//! Two passes over the cached photos. The first gives a clean, stationary image
//! for the silhouette. The second can then test visibility in every source.

use super::*;
use super::mask::Samples;
use crate::warp::cubic;

pub struct Layers {
    pub sky: Rgb<u16>,
    pub ground: Rgb<u16>,
    /// White for sky. The layers and mask use sensor coordinates.
    pub mask: Plane<u8>,
    /// When the sky could not be stacked, only the ground is available.
    pub warning: Option<&'static str>,
    pub aligned: usize,
    /// An uncertain boundary still has both layers available for edits.
    pub check_border: bool,
}

/// Allow 240 MiB for all the resampled strips together. A 61 MP pair of
/// layers and two byte masks take another 854 MB. Source bands are read in
/// batches limited separately, including when a rotation spans many rows.
fn strip(w: usize, n: usize, bin: usize) -> usize {
    ((240 << 20) / (7 * w * n)).min(384).max(bin) / bin * bin
}

/// In a lit foreground every one of the brightest detections can be
/// stationary. Exclude edges before taking the brightest stars.
fn alignment_stars(stars: &[Star], foreground: Option<&Plane<u8>>, margin: usize) -> Vec<Star> {
    let clear = |s: &&Star| foreground.is_none_or(|mask| {
        let (x, y) = (s.x.round() as usize, s.y.round() as usize);
        let left = x.saturating_sub(margin);
        let right = (x + margin).min(mask.width - 1);
        (y.saturating_sub(margin)..=(y + margin).min(mask.height - 1)).all(|j| {
            !mask.data[j * mask.width + left..=j * mask.width + right].contains(&0)
        })
    });
    stars.iter().filter(clear).take(stars::Params::default().max_stars).copied().collect()
}

#[test]
fn foreground_lights_cannot_fill_the_list_before_any_stars_are_considered() {
    let mut mask = Plane::new(120, 80);
    mask.data[..120 * 50].fill(255);
    let light = Star { x: 54., y: 62., peak: 50000., flux: 150000., fwhm: 3., elongation: 1. };
    let mut list = vec![light; stars::Params::default().max_stars];
    let faint = Star { y: 7., peak: 3000., flux: 9000., ..light };
    list.push(Star { y: 49., ..light });
    list.push(faint);
    assert_eq!(alignment_stars(&list, Some(&mask), 4), [faint]);
    assert!(!alignment_stars(&list, None, 4).contains(&faint));
}

/// Stacks both layers and finds their mask. Return false from progress to cancel.
/// A rejected sky still leaves a usable stationary stack.
pub fn integrate(frames: &[Prepared], mut progress: impl FnMut(usize, usize) -> bool) -> Result<Layers, String> {
    let n = frames.len();
    let first = frames.first().ok_or("Choose some photos.")?;
    let (w, h) = (first.width, first.height);
    if n > MAX_FRAMES || w.min(h) < 16 || w.max(h) > 32768 || w * h > 70_000_000 {
        return Err("The photos are too small, too large or too many.".into());
    }
    if frames.iter().any(|f| (f.width, f.height, f.orientation) != (w, h, first.orientation)) {
        return Err("Choose photos of the same size and orientation.".into());
    }
    let mut files = frames.iter().map(|f| File::open(&f.cache)).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let mut ground = Rgb::new(w, h);
    let mut samples = Samples::new(w, h);
    let rows = strip(w, n, samples.bin).min(h);
    let mut parts = vec![vec![0u16; rows * w * 3]; n];
    for y in (0..h).step_by(rows) {
        let end = (y + rows).min(h);
        parts.par_iter_mut().zip(files.par_iter_mut()).try_for_each(|(part, f)| {
            part.truncate((end - y) * w * 3);
            read_into(f, w, y, part)
        })?;
        samples.collect(&parts, y, w, h);
        let refs: Vec<_> = parts.iter().map(|p| (p.as_slice(), None)).collect();
        combine(&refs, 3.0, &mut ground.data[y * w * 3..end * w * 3], None);
        if !progress(end, 2 * h) { return Err("Cancelled".into()); }
    }
    let mid = n / 2;
    let guide = stars::luminance(&ground, samples.bin);
    let foreground = samples.foreground(&guide, &ground, first.orientation);
    let provisional = foreground.as_ref().map(|(mask, _)| mask);
    let lists: Vec<_> = frames.iter()
        .map(|f| alignment_stars(&f.stars, provisional, samples.bin * 2)).collect();
    let params = align::Params::default();
    let transforms: Vec<_> = align::align_sequence(&lists, mid, &params).into_iter().map(|a| a.ok().map(|a| a.transform)).collect();
    let aligned = transforms.iter().flatten().count();
    let warning = if n < 3 {
        Some("few")
    } else if samples.moved(first.orientation, mid) {
        Some("moved")
    } else if lists[mid].len() < params.min_matches || lists.iter().filter(|s| s.len() >= params.min_matches).count() < 3 {
        Some("stars")
    } else if aligned < 3 || aligned * 2 < n {
        Some("clouds")
    } else {
        None
    };
    if warning.is_some() {
        return Ok(Layers { sky: Rgb::new(0, 0), ground, mask: Plane::new(w, h), warning, aligned, check_border: false });
    }
    let all: Vec<_> = frames.iter().map(|f| f.stars.as_slice()).collect();
    let anchors = align::tracks(&all, &transforms, params.fit);
    let (mask, check_border) = if let Some((mut mask, mut disputed)) = foreground {
        // A track can fall in a slit too small for a texture window.
        for star in &anchors {
            let (x, y) = (star.x.round() as usize, star.y.round() as usize);
            if mask.at(x, y) != 0 { continue; }
            disputed = true;
            // A lone pixel from the sky layer would leave a coloured speck.
            for j in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                mask.data[j * w + x.saturating_sub(1)..=j * w + (x + 1).min(w - 1)].fill(255);
            }
        }
        (mask, disputed || anchors.len() < 24)
    } else {
        samples.find(&guide, &ground, &transforms, &anchors, first.orientation)
    };
    drop(guide);
    let clear = footprint(&mask);
    let mut sky = Rgb::new(w, h);
    // Reuse the strip buffers and a fixed pool of source bands. Allocating a
    // different length for each slightly different rotation can leave hundreds
    // of MB stranded in the workers' allocators.
    for p in &mut parts { p.resize(rows * w * 3, 0); }
    let mut have = vec![vec![false; rows * w]; n];
    let largest = (0..h).step_by(rows).map(|y| {
        transforms.iter().map(|t| {
            let (lo, hi) = source(t.as_ref(), y, (y + rows).min(h), w, h);
            hi - lo
        }).max().unwrap()
    }).max().unwrap();
    let batch = ((128 << 20) / (largest * w * 6)).clamp(1, n);
    let mut buffers = vec![vec![0u16; largest * w * 3]; batch];
    for y in (0..h).step_by(rows) {
        let end = (y + rows).min(h);
        let pixels = (end - y) * w;
        for (k, ((group, dest), flags)) in files.chunks_mut(batch).zip(parts.chunks_mut(batch)).zip(have.chunks_mut(batch)).enumerate() {
            group.par_iter_mut().zip(dest).zip(flags).zip(&mut buffers).enumerate().try_for_each(|(j, (((file, values), ok), buf))| {
                let i = k * batch + j;
                let Some(t) = &transforms[i] else { return Ok::<(), String>(()) };
                let (lo, hi) = source(Some(t), y, end, w, h);
                let values = &mut values[..pixels * 3];
                let ok = &mut ok[..pixels];
                if i == mid {
                    // In a narrow slit between branches the reference may be the
                    // only view. Its pixels need no interpolation.
                    read_into(file, w, y, values)?;
                    ok.fill(true);
                } else {
                    let data = &mut buf[..(hi - lo) * w * 3];
                    read_into(file, w, lo, data)?;
                    resample(data, lo, t, y, &mask, &clear, values, ok);
                }
                Ok(())
            })?;
        }
        let refs: Vec<_> = parts.iter().zip(&have).zip(&transforms).filter(|(_, t)| t.is_some())
            .map(|((v, ok), _)| (v.as_slice(), Some(ok.as_slice()))).collect();
        combine(&refs, 3.0, &mut sky.data[y * w * 3..end * w * 3], None);
        if !progress(h + end, 2 * h) { return Err("Cancelled".into()); }
    }
    drop((parts, have, buffers));
    samples.restore_glow(&mut sky, &mask, mid);
    Ok(Layers { sky, ground, mask, warning, aligned, check_border })
}

/// Only the warped rows, with space for the cubic filter. The identity
/// transform is also the reference strip, read exactly once without padding.
fn source(t: Option<&Homography>, y: usize, end: usize, w: usize, h: usize) -> (usize, usize) {
    let Some(t) = t else { return (0, 0) };
    if *t == Homography::identity() { return (y, end); }
    let (mut lo, mut hi) = (h, 0);
    for x in [0, w - 1] {
        for r in [y, end - 1] {
            let (_, v) = t.apply((x as f64, r as f64));
            lo = lo.min((v.floor() - 1.0) as usize);
            hi = hi.max(((v.floor() + 3.0) as usize).min(h));
        }
    }
    (lo.min(hi), hi)
}

/// Every sample touched by the cubic, plus one pixel for colour interpolation,
/// must be sky. Precompute this once in sensor space for the whole sequence.
fn footprint(mask: &Plane<u8>) -> Vec<bool> {
    let (w, h) = (mask.width, mask.height);
    let mut clear = vec![false; w * h];
    clear.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, dst) in row.iter_mut().enumerate() {
            *dst = (y.saturating_sub(2)..=(y + 3).min(h - 1)).all(|r| {
                !mask.data[r * w + x.saturating_sub(2)..=r * w + (x + 3).min(w - 1)].contains(&0)
            });
        }
    });
    clear
}

fn resample(data: &[u16], lo: usize, t: &Homography, start: usize, mask: &Plane<u8>, clear: &[bool], values: &mut [u16], have: &mut [bool]) {
    let (w, h) = (mask.width, mask.height);
    let hi = lo + data.len() / (w * 3);
    have.fill(false);
    values.par_chunks_mut(w * 3).zip(have.par_chunks_mut(w)).enumerate().for_each(|(r, (row, valid))| {
        let y = start + r;
        for (x, (px, ok)) in row.chunks_exact_mut(3).zip(valid).enumerate() {
            let (u, v) = t.apply((x as f64, y as f64));
            if !(u >= 0.0 && u <= (w - 1) as f64 && v >= lo as f64 && v < hi as f64 && v <= (h - 1) as f64) { continue; }
            let (a, b) = (u as usize, v as usize);
            // A brush stroke can reveal sky anywhere. Even below the estimated
            // horizon use only clear source views, or the reference alone.
            if !clear[b * w + a] { continue; }
            let (wx, wy) = (cubic((u - a as f64) as f32), cubic((v - b as f64) as f32));
            let xs = [a.saturating_sub(1), a, (a + 1).min(w - 1), (a + 2).min(w - 1)];
            let mut sum = [0.0; 3];
            for (j, weight) in wy.iter().enumerate() {
                let at = (b + j).saturating_sub(1).clamp(lo, hi - 1) - lo;
                let line = &data[at * w * 3..][..w * 3];
                let mut part = [0.0; 3];
                for k in 0..4 {
                    let sample = &line[xs[k] * 3..][..3];
                    for c in 0..3 {
                        part[c] += wx[k] * sample[c] as f32;
                    }
                }
                for c in 0..3 {
                    sum[c] += part[c] * weight;
                }
            }
            for c in 0..3 {
                px[c] = (sum[c] + 0.5) as u16;
            }
            *ok = true;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn painting_sky_cannot_reveal_a_second_ridge() {
        let (w, h) = (32, 32);
        let mut mask = Plane { width: w, height: h, data: vec![255; w * h] };
        mask.data[16 * w..].fill(0);
        let clear = footprint(&mask);
        let mut samples = vec![1200; 3 * w * h];
        samples[16 * w * 3..].fill(10);
        let mut values = vec![0; samples.len()];
        let mut ok = vec![false; w * h];
        // A missed gap at row 16. The same star is clear in one frame,
        // partly hidden in another, and behind the ridge in the last.
        let p = 16 * w + 8;
        for (dy, visible) in [(-6.5, true), (-0.5, false), (3.0, false)] {
            let t = Homography::similarity(1.0, 0.0, 0.0, dy);
            resample(&samples, 0, &t, 0, &mask, &clear, &mut values, &mut ok);
            assert_eq!(ok[p], visible);
            if visible { assert_eq!(values[3 * p], 1200); }
        }
    }

    #[test]
    fn a_half_pixel_star_keeps_more_of_its_peak() {
        let (w, h) = (32, 32);
        let mut samples = vec![0; 3 * w * h];
        for (p, rgb) in samples.chunks_exact_mut(3).enumerate() {
            let d2 = (p as f32 % 32.0 - 15.5).powi(2) + ((p / w) as f32 - 15.5).powi(2);
            rgb.fill((30000.0 * (-d2 / (2.0 * 1.35f32.powi(2))).exp()) as u16);
        }
        let t = Homography::similarity(1.0, 0.0, 0.5, 0.5);
        let mut mask = Plane { width: w, height: h, data: vec![255; w * h] };
        let p = 15 * w + 15;
        let linear = warp_rows(&samples, 0, w, h, &t, 0, h).0[3 * p];
        let mut values = vec![0; samples.len()];
        let mut ok = vec![false; w * h];
        resample(&samples, 0, &t, 0, &mask, &footprint(&mask), &mut values, &mut ok);
        let cubic = values[3 * p];
        eprintln!("half-pixel star peak 30000, bilinear {linear}, cubic {cubic}");
        assert!(cubic > linear + 2000 && cubic <= 30000);
        mask.data[p + 2] = 0;
        resample(&samples, 0, &t, 0, &mask, &footprint(&mask), &mut values, &mut ok);
        assert!(!ok[p]);
    }
}
