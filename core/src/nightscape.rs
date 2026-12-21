//! Stacking a nightscape: the sky lined up on its stars, the ground as it stands.
//!
//! [`prepare`] develops each raw file, finds its stars and stores the frame in a cache file, so
//! memory holds one frame at a time. [`crate::align::align_sequence`] then lines the frames up with
//! a reference. [`stack`] goes down the picture in strips: for each strip it reads the rows each
//! frame needs from the cache, warps them onto the reference and takes the median-clipped mean (the
//! sky), and the same mean of the rows as they are (the ground). [`blend`]
//! joins the two along a mask.

use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rayon::prelude::*;

use crate::align;
use crate::develop::{Developed, develop};
use crate::geometry::Homography;
use crate::image::{Plane, Rgb};
use crate::integrate::{MAX_FRAMES, robust_mean};
use crate::stars::{self, Star};

#[derive(Clone, Debug)]
pub struct Settings {
    /// Stars are found on the luminance binned by this much.
    pub bin: usize,
    pub stars: stars::Params,
    pub align: align::Params,
    /// Values further than `kappa` robust standard deviations from the median of a pixel's frames
    /// are dropped before averaging (satellites, planes, hot pixels).
    pub kappa: f32,
    /// Rows per strip when stacking.
    pub strip_rows: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self { bin: 2, stars: stars::Params::default(), align: align::Params::default(), kappa: 3.0, strip_rows: 256 }
    }
}

/// A frame ready to stack: developed into a cache file, with its stars.
#[derive(Clone, Debug)]
pub struct Prepared {
    /// Linear camera RGB, 16-bit little-endian, row by row.
    pub cache: PathBuf,
    pub width: usize,
    pub height: usize,
    /// In full-size pixel coordinates, brightest first.
    pub stars: Vec<Star>,
    pub white_balance: [f32; 3],
    pub xyz_to_camera: Option<[[f32; 3]; 3]>,
    pub orientation: u16,
}

/// Develops a raw file, finds its stars and writes it to `cache`.
pub fn prepare(raw: &[u8], cache: &Path, s: &Settings) -> Result<Prepared, String> {
    prepare_developed(develop(raw)?, cache, s)
}

/// As [`prepare`], for a frame already developed.
pub fn prepare_developed(dev: Developed, cache: &Path, s: &Settings) -> Result<Prepared, String> {
    let lum = stars::luminance(&dev.image, s.bin);
    let found = stars::detect(&lum, &s.stars).iter().map(|st| stars::unbin(st, s.bin)).collect();
    drop(lum);
    write_cache(&dev.image, cache)?;
    Ok(Prepared {
        cache: cache.to_path_buf(),
        width: dev.image.width,
        height: dev.image.height,
        stars: found,
        white_balance: dev.white_balance,
        xyz_to_camera: dev.xyz_to_camera,
        orientation: dev.orientation,
    })
}

fn write_cache(img: &Rgb<u16>, path: &Path) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut out = BufWriter::with_capacity(1 << 20, File::create(path).map_err(err)?);
    let mut bytes = Vec::with_capacity(1 << 20);
    for chunk in img.data.chunks(1 << 19) {
        bytes.clear();
        bytes.extend(chunk.iter().flat_map(|v| v.to_le_bytes()));
        out.write_all(&bytes).map_err(err)?;
    }
    out.flush().map_err(err)
}

/// Rows `y0..y1` of a cached frame `width` pixels wide.
fn read_rows(file: &mut File, width: usize, y0: usize, y1: usize) -> Result<Vec<u16>, String> {
    let row_bytes = width * 3 * 2;
    let mut bytes = vec![0u8; (y1 - y0) * row_bytes];
    file.seek(SeekFrom::Start((y0 * row_bytes) as u64)).map_err(|e| e.to_string())?;
    file.read_exact(&mut bytes).map_err(|e| format!("reading the cache: {e}"))?;
    Ok(bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect())
}

/// The sky and ground stacks, in the frames' linear camera RGB (no white balance).
pub struct Stacks {
    /// Frames lined up on the stars.
    pub sky: Rgb<u16>,
    /// Frames as they were taken.
    pub ground: Rgb<u16>,
    /// How many frames covered each pixel of the sky: fewer near the edges, where the sky has moved
    /// out of some frames.
    pub sky_frames: Plane<u8>,
}

/// Source rows a strip needs: rows `y0..y1` themselves (for the ground) and, through `t`, the rows
/// its sky comes from, with a row to spare each side for interpolation.
fn band(t: Option<&Homography>, y0: usize, y1: usize, w: usize, h: usize) -> (usize, usize) {
    let (mut lo, mut hi) = (y0, y1);
    if let Some(t) = t {
        // A homography takes the strip's rectangle to a four-sided shape: its corners are the extremes.
        let (mut top, mut bottom) = (f64::MAX, f64::MIN);
        for (x, y) in [(0, y0), (w - 1, y0), (0, y1 - 1), (w - 1, y1 - 1)] {
            let (_, sy) = t.apply((x as f64, y as f64));
            if sy.is_finite() {
                (top, bottom) = (top.min(sy), bottom.max(sy));
            }
        }
        if top <= bottom && bottom >= 0.0 && top < h as f64 {
            lo = lo.min((top.floor() - 1.0).max(0.0) as usize);
            hi = hi.max(((bottom.ceil() + 2.0) as usize).min(h));
        }
    }
    (lo, hi)
}

/// Rows `y0..y1` of the reference view, read through `t` from rows `b0..` of a frame (bilinear).
/// Pixels whose sky lies outside the frame are marked missing.
fn warp_rows(band: &[u16], b0: usize, w: usize, h: usize, t: &Homography, y0: usize, y1: usize) -> (Vec<u16>, Vec<bool>) {
    let b1 = b0 + band.len() / (w * 3);
    let mut values = vec![0u16; (y1 - y0) * w * 3];
    let mut have = vec![false; (y1 - y0) * w];
    values.par_chunks_mut(w * 3).zip(have.par_chunks_mut(w)).enumerate().for_each(|(r, (row, ok))| {
        let y = (y0 + r) as f64;
        for x in 0..w {
            let (sx, sy) = t.apply((x as f64, y));
            if !(sx >= 0.0 && sy >= 0.0 && sx <= (w - 1) as f64 && sy <= (h - 1) as f64) {
                continue;
            }
            let (x0, ya) = (sx as usize, sy as usize);
            if ya < b0 || ya >= b1 {
                continue;
            }
            let (x1, yb) = ((x0 + 1).min(w - 1), (ya + 1).min(b1 - 1));
            let (fx, fy) = ((sx - x0 as f64) as f32, (sy - ya as f64) as f32);
            let (i00, i01) = (((ya - b0) * w + x0) * 3, ((ya - b0) * w + x1) * 3);
            let (i10, i11) = (((yb - b0) * w + x0) * 3, ((yb - b0) * w + x1) * 3);
            for c in 0..3 {
                let top = band[i00 + c] as f32 * (1.0 - fx) + band[i01 + c] as f32 * fx;
                let bottom = band[i10 + c] as f32 * (1.0 - fx) + band[i11 + c] as f32 * fx;
                row[x * 3 + c] = (top * (1.0 - fy) + bottom * fy + 0.5) as u16;
            }
            ok[x] = true;
        }
    });
    (values, have)
}

/// Mean without outliers ([`robust_mean`]) per sample of the frames that have each pixel; a pixel
/// no frame has is black.
fn combine(frames: &[(&[u16], Option<&[bool]>)], kappa: f32, out: &mut [u16], mut counts: Option<&mut [u8]>) {
    const CHUNK: usize = 2048;
    let combine_chunk = |ci: usize, chunk: &mut [u16], count: Option<&mut [u8]>| {
        let mut values = [0f32; MAX_FRAMES];
        let mut count = count;
        for (j, px) in chunk.chunks_exact_mut(3).enumerate() {
            let p = ci * CHUNK + j;
            for c in 0..3 {
                let mut n = 0;
                for (v, have) in frames {
                    if have.is_none_or(|h| h[p]) {
                        values[n] = v[p * 3 + c] as f32;
                        n += 1;
                    }
                }
                px[c] = if n == 0 { 0 } else { (robust_mean(&mut values[..n], kappa) + 0.5) as u16 };
                if c == 0
                    && let Some(cnt) = count.as_deref_mut()
                {
                    cnt[j] = n as u8;
                }
            }
        }
    };
    match counts.as_deref_mut() {
        Some(cnt) => out.par_chunks_mut(CHUNK * 3).zip(cnt.par_chunks_mut(CHUNK)).enumerate().for_each(|(ci, (chunk, cnt))| combine_chunk(ci, chunk, Some(cnt))),
        None => out.par_chunks_mut(CHUNK * 3).enumerate().for_each(|(ci, chunk)| combine_chunk(ci, chunk, None)),
    }
}

/// Stacks prepared frames: the sky through `transforms` (from the reference to each frame; `None`
/// leaves a frame out of the sky), and the ground as it is. `progress` hears the rows done and the
/// rows in all.
pub fn stack(frames: &[Prepared], transforms: &[Option<Homography>], s: &Settings, mut progress: impl FnMut(usize, usize)) -> Result<Stacks, String> {
    let first = frames.first().ok_or("no frames to stack")?;
    let (w, h) = (first.width, first.height);
    if frames.iter().any(|f| (f.width, f.height) != (w, h)) {
        return Err("the frames are not all the same size".into());
    }
    if transforms.len() != frames.len() {
        return Err("one transform per frame is needed".into());
    }
    if frames.len() > MAX_FRAMES {
        return Err(format!("at most {MAX_FRAMES} frames"));
    }
    if transforms.iter().all(Option::is_none) {
        return Err("no frame is lined up with the stars".into());
    }
    let files = frames
        .iter()
        .map(|f| File::open(&f.cache).map(Mutex::new).map_err(|e| format!("{}: {e}", f.cache.display())))
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Stacks { sky: Rgb::new(w, h), ground: Rgb::new(w, h), sky_frames: Plane::new(w, h) };
    let rows = s.strip_rows.max(1);
    for y0 in (0..h).step_by(rows) {
        let y1 = (y0 + rows).min(h);
        type Part = (Vec<u16>, Option<(Vec<u16>, Vec<bool>)>);
        let parts: Vec<Part> = files
            .par_iter()
            .zip(transforms)
            .map(|(file, t)| -> Result<Part, String> {
                let (b0, b1) = band(t.as_ref(), y0, y1, w, h);
                let rows_read = read_rows(&mut file.lock().unwrap(), w, b0, b1)?;
                let ground = rows_read[(y0 - b0) * w * 3..(y1 - b0) * w * 3].to_vec();
                let sky = t.as_ref().map(|t| warp_rows(&rows_read, b0, w, h, t, y0, y1));
                Ok((ground, sky))
            })
            .collect::<Result<_, _>>()?;
        let ground: Vec<(&[u16], Option<&[bool]>)> = parts.iter().map(|p| (p.0.as_slice(), None)).collect();
        combine(&ground, s.kappa, &mut out.ground.data[y0 * w * 3..y1 * w * 3], None);
        let sky: Vec<(&[u16], Option<&[bool]>)> = parts.iter().filter_map(|p| p.1.as_ref().map(|(v, ok)| (v.as_slice(), Some(ok.as_slice())))).collect();
        combine(&sky, s.kappa, &mut out.sky.data[y0 * w * 3..y1 * w * 3], Some(&mut out.sky_frames.data[y0 * w..y1 * w]));
        progress(y1, h);
    }
    Ok(out)
}

/// Softens a mask's edge: three box blurs of `radius` pixels each way, close to a Gaussian.
pub fn feather(mask: &Plane<f32>, radius: usize) -> Plane<f32> {
    if radius == 0 || mask.width == 0 || mask.height == 0 {
        return mask.clone();
    }
    let rows = |p: Plane<f32>| (0..3).fold(p, |p, _| box_blur_rows(&p, radius));
    transpose(&rows(transpose(&rows(mask.clone()))))
}

/// Each row's mean over `radius` pixels either side (fewer at the ends).
fn box_blur_rows(p: &Plane<f32>, radius: usize) -> Plane<f32> {
    let w = p.width;
    let mut out = Plane::new(w, p.height);
    out.data.par_chunks_mut(w).zip(p.data.par_chunks(w)).for_each(|(row, src)| {
        let mut prefix = vec![0f32; w + 1];
        for x in 0..w {
            prefix[x + 1] = prefix[x] + src[x];
        }
        for (x, o) in row.iter_mut().enumerate() {
            let (l, r) = (x.saturating_sub(radius), (x + radius + 1).min(w));
            *o = (prefix[r] - prefix[l]) / (r - l) as f32;
        }
    });
    out
}

fn transpose(p: &Plane<f32>) -> Plane<f32> {
    let mut t = Plane::new(p.height, p.width);
    t.data.par_chunks_mut(p.height).enumerate().for_each(|(x, col)| {
        for (y, v) in col.iter_mut().enumerate() {
            *v = p.data[y * p.width + x];
        }
    });
    t
}

/// Joins the two stacks: `mask` is 1 for sky and 0 for ground (in between along a feathered edge).
pub fn blend(sky: &Rgb<u16>, ground: &Rgb<u16>, mask: &Plane<f32>) -> Rgb<u16> {
    assert_eq!((sky.width, sky.height), (ground.width, ground.height));
    assert_eq!((sky.width, sky.height), (mask.width, mask.height));
    let mut out = Rgb::new(sky.width, sky.height);
    out.data.par_chunks_mut(3).enumerate().for_each(|(p, px)| {
        let m = mask.data[p].clamp(0.0, 1.0);
        for c in 0..3 {
            px[c] = (sky.data[p * 3 + c] as f32 * m + ground.data[p * 3 + c] as f32 * (1.0 - m) + 0.5) as u16;
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::tests::{Rng, add_star};

    /// A scratch folder for one test, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("nightstack-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const W: usize = 400;
    const H: usize = 300;
    const GROUND: usize = 230;

    /// Frame `i` of a scene: stars turning about (200, -600) by `turn` degrees a frame, a textured
    /// ground below row 230 that does not move, and noise.
    fn scene(i: usize, mid: usize, turn: f64, sky_stars: &[(f64, f64, f64)], rng: &mut Rng) -> (Developed, Homography) {
        let angle = ((i as f64 - mid as f64) * turn).to_radians();
        let pivot = (200.0, -600.0);
        let t = Homography::similarity(1.0, 0.0, pivot.0, pivot.1).after(&Homography::similarity(1.0, angle, 0.0, 0.0).after(&Homography::similarity(1.0, 0.0, -pivot.0, -pivot.1)));
        let mut plane = Plane::<f32>::new(W, H);
        for &(x, y, light) in sky_stars {
            let (sx, sy) = t.apply((x, y));
            if sy < GROUND as f64 - 4.0 {
                add_star(&mut plane, sx, sy, light, 1.2);
            }
        }
        let mut image = Rgb::<u16>::new(W, H);
        for y in 0..H {
            for x in 0..W {
                let base = if y >= GROUND { 3000.0 + 1500.0 * (((x / 10) + (y / 10)) % 2) as f64 } else { 1000.0 };
                let v = base + plane.data[y * W + x] as f64 + 30.0 * rng.normal();
                image.data[(y * W + x) * 3..][..3].fill(v.clamp(0.0, 65535.0) as u16);
            }
        }
        let dev = Developed { image, white_balance: [1.0; 3], xyz_to_camera: None, orientation: 1, make: "Test".into(), model: "Scene".into() };
        (dev, t)
    }

    #[test]
    fn sky_lines_up_and_ground_stays_sharp() {
        let scratch = Scratch::new("stack");
        let mut rng = Rng(31);
        let stars: Vec<(f64, f64, f64)> = (0..120).map(|_| (rng.next() * W as f64, rng.next() * GROUND as f64, 3000.0 + 60000.0 * rng.next().powi(2))).collect();
        let (n, mid) = (7, 3);
        let settings = Settings { stars: stars::Params { tile: 32, ..Default::default() }, strip_rows: 37, ..Default::default() };
        let mut frames = Vec::new();
        let mut truth = Vec::new();
        for i in 0..n {
            let (mut dev, t) = scene(i, mid, 0.4, &stars, &mut rng);
            if i == 5 {
                // A satellite crosses frame 5.
                for x in 50..350 {
                    let y = 40 + x / 10;
                    dev.image.data[(y * W + x) * 3..][..3].fill(40000);
                }
            }
            frames.push(prepare_developed(dev, &scratch.0.join(format!("{i}.cache")), &settings).unwrap());
            truth.push(t);
        }
        let star_lists: Vec<Vec<Star>> = frames.iter().map(|f| f.stars.clone()).collect();
        let aligned = align::align_sequence(&star_lists, mid, &settings.align);
        let transforms: Vec<Option<Homography>> = aligned.iter().map(|a| a.as_ref().ok().map(|a| a.transform)).collect();
        assert!(transforms.iter().all(Option::is_some), "{:?}", aligned.iter().map(|a| a.as_ref().err()).collect::<Vec<_>>());
        let mut last = 0;
        let stacks = stack(&frames, &transforms, &settings, |done, all| {
            assert!(done > last && all == H);
            last = done;
        })
        .unwrap();
        assert_eq!(last, H);

        // The sky stack is the reference frame's sky with less noise: bright stars stay as tall.
        let reference = scene(mid, mid, 0.4, &stars, &mut Rng(99)).0.image;
        let at = |img: &Rgb<u16>, x: usize, y: usize| img.data[(y * W + x) * 3 + 1] as f64;
        let mut checked = 0;
        for &(x, y, light) in &stars {
            let (x, y) = (x.round() as usize, y.round() as usize);
            if light > 30000.0 && (20..W - 20).contains(&x) && (20..GROUND - 20).contains(&y) {
                let (want, got) = (at(&reference, x, y) - 1000.0, at(&stacks.sky, x, y) - 1000.0);
                assert!(got > 0.8 * want, "star at {x},{y}: {got:.0} in the stack, {want:.0} in a frame");
                checked += 1;
            }
        }
        assert!(checked >= 5, "only {checked} bright stars checked");
        // The satellite is gone from where the warp puts it.
        let back = truth[5].inverse().unwrap();
        for sx in (60..340).step_by(20) {
            let (x, y) = back.apply((sx as f64, (40 + sx / 10) as f64));
            let (x, y) = (x.round() as usize, y.round() as usize);
            let star_near = stars.iter().any(|s| (s.0 - x as f64).abs() < 5.0 && (s.1 - y as f64).abs() < 5.0);
            assert!(star_near || at(&stacks.sky, x, y) < 1100.0, "satellite left at {x},{y}: {}", at(&stacks.sky, x, y));
        }
        // The ground is the checkerboard, not smeared.
        for (x, y) in [(105, 255), (115, 255), (305, 285), (315, 285)] {
            let want = 3000.0 + 1500.0 * (((x / 10) + (y / 10)) % 2) as f64;
            assert!((at(&stacks.ground, x, y) - want).abs() < 60.0, "ground at {x},{y}");
        }
        // Every frame covers the middle; near the top corners the sky has moved out of some.
        assert_eq!(stacks.sky_frames.at(200, 150), n as u8);
        assert!(stacks.sky_frames.at(0, 0) < n as u8);
    }

    #[test]
    fn band_covers_the_rows_a_turn_needs() {
        let t = Homography::similarity(1.0, 2f64.to_radians(), 0.0, 30.0);
        let (b0, b1) = band(Some(&t), 100, 120, 400, 300);
        for (x, y) in [(0.0, 100.0), (399.0, 100.0), (0.0, 119.0), (399.0, 119.0)] {
            let (_, sy) = t.apply((x, y));
            assert!(sy.floor() as usize >= b0 && (sy.ceil() as usize) < b1);
        }
        assert!(b0 <= 100 && b1 >= 120);
        assert_eq!(band(None, 10, 20, 400, 300), (10, 20));
        // A transform that leaves the frame entirely only needs the strip itself.
        assert_eq!(band(Some(&Homography::similarity(1.0, 0.0, 0.0, 5000.0)), 10, 20, 400, 300), (10, 20));
    }

    #[test]
    fn feathered_mask_blends_smoothly() {
        let mut mask = Plane::<f32>::new(40, 30);
        for y in 0..15 {
            mask.data[y * 40..(y + 1) * 40].fill(1.0);
        }
        let soft = feather(&mask, 3);
        assert!(soft.at(20, 2) > 0.99 && soft.at(20, 27) < 0.01);
        assert!((soft.at(20, 14) - 0.5).abs() < 0.2 && (soft.at(20, 15) - 0.5).abs() < 0.2);
        let sky = Rgb { width: 40, height: 30, data: vec![1000; 40 * 30 * 3] };
        let ground = Rgb { width: 40, height: 30, data: vec![3000; 40 * 30 * 3] };
        let joined = blend(&sky, &ground, &soft);
        assert_eq!(joined.data[(2 * 40 + 20) * 3], 1000);
        assert_eq!(joined.data[(27 * 40 + 20) * 3], 3000);
    }
}
