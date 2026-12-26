//! Frames kept on disk, for a stack that needs every frame at once: removing passers-by
//! ([`Mode::Median`](crate::stack::Mode::Median)) keeps what most frames show at each pixel, which is
//! only known once the last frame is in.
//!
//! The frames go into one file, one after another, as 8-bit RGB (a 50 MP photo takes 150 MB).
//! Memory holds one 16-bit value per sample: the sum of the frames so far (255 x 256 frames still
//! fits), for previews. At the end the stack is finished strip by strip ([`FrameStore::finish_step`]):
//! each strip reads its rows from every frame, takes the median-clipped mean of each sample (with
//! the spread never below the frames' own noise, nor below one level, as JPEG values are whole
//! levels), and puts the result in place of the strip's sums. A checkpoint can be saved part way through either.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;

use crate::image::Rgb;
use crate::framefile::FrameFile;
use crate::integrate::{MAX_FRAMES, Noise, median_clipped_mean_u8};

/// Values further than this many robust standard deviations from the median of a pixel's frames
/// are left out of its mean.
const KAPPA: f32 = 3.0;
/// Finishing takes at least this many steps, so its progress can be shown.
const STEPS: usize = 20;
/// The noise is measured on up to this many pairs of frames, on this many rows spread down each.
const NOISE_PAIRS: usize = 8;
const NOISE_ROWS: usize = 64;
const CHUNK: usize = 1 << 12;

pub(crate) struct FrameStore {
    file: FrameFile,
    width: usize,
    height: usize,
    frames: usize,
    /// Per sample: the sum of the frames, for rows from `rows_done` on; above them, the result
    /// (0 to 65535).
    values: Vec<u16>,
    rows_done: usize,
    /// A saved checkpoint names the file, so the file must outlive the store.
    kept: AtomicBool,
    /// The frames' noise by brightness, once measured.
    noise: OnceLock<Noise>,
}

impl FrameStore {
    /// A store in a new file in `dir`, holding `first`.
    pub(crate) fn new(dir: &Path, first: &Rgb<u8>) -> Result<FrameStore, String> {
        let mut store = FrameStore {
            file: FrameFile::create(dir)?,
            width: first.width,
            height: first.height,
            frames: 0,
            values: vec![0; first.data.len()],
            rows_done: 0,
            kept: AtomicBool::new(false),
            noise: OnceLock::new(),
        };
        store.add(first)?;
        Ok(store)
    }

    fn frame_bytes(&self) -> usize {
        self.width * self.height * 3
    }

    pub(crate) fn path(&self) -> &Path {
        self.file.path()
    }

    /// Adds a frame of the store's size. Refused once finishing has begun, and beyond
    /// [`MAX_FRAMES`]; a frame that cannot be written changes nothing.
    pub(crate) fn add(&mut self, frame: &Rgb<u8>) -> Result<(), String> {
        if self.frames >= MAX_FRAMES {
            return Err(format!("only {MAX_FRAMES} photos can be compared to remove passers-by"));
        }
        if self.rows_done > 0 {
            return Err("the stack is already being finished".into());
        }
        let at = self.frames as u64 * self.frame_bytes() as u64;
        self.file
            .write_at(&frame.data, at)
            .map_err(|e| format!("keeping the photo to compare with the others: {e}"))?;
        self.values.par_chunks_mut(CHUNK).zip(frame.data.par_chunks(CHUNK)).for_each(|(a, f)| {
            for (a, &f) in a.iter_mut().zip(f) {
                *a += f as u16;
            }
        });
        self.frames += 1;
        Ok(())
    }

    /// Gives the pixels of a lined-up `frame` that are not `inside` it what the frames so far show there
    /// on average, so that they do not change what most frames show.
    pub(crate) fn fill_outside(&self, frame: &mut Rgb<u8>, inside: &[bool]) {
        let n = self.frames.max(1) as u32;
        frame.data.par_chunks_mut(CHUNK * 3).zip(self.values.par_chunks(CHUNK * 3)).zip(inside.par_chunks(CHUNK)).for_each(|((f, sums), inside)| {
            for ((f, sums), _) in f.chunks_exact_mut(3).zip(sums.chunks_exact(3)).zip(inside).filter(|(_, inside)| !**inside) {
                f.iter_mut().zip(sums).for_each(|(f, &s)| *f = ((s as u32 + n / 2) / n) as u8);
            }
        });
    }

    /// Rows finished so far, and rows in all.
    pub(crate) fn progress(&self) -> (usize, usize) {
        (self.rows_done, self.height)
    }

    /// Finishes the next strip, its frames' rows taking at most about `memory` bytes. Returns
    /// [`FrameStore::progress`].
    pub(crate) fn finish_step(&mut self, memory: usize) -> Result<(usize, usize), String> {
        if self.rows_done < self.height {
            let (y0, y1) = (self.rows_done, (self.rows_done + self.strip_rows(memory)).min(self.height));
            let rows = self.combine(y0, y1)?;
            let row = self.width * 3;
            self.values[y0 * row..y1 * row].copy_from_slice(&rows);
            self.rows_done = y1;
        }
        Ok(self.progress())
    }

    fn strip_rows(&self, memory: usize) -> usize {
        let per_row = self.frames * self.width * 3;
        (memory / per_row.max(1)).clamp(1, self.height.div_ceil(STEPS).max(1))
    }

    /// Rows `y0..y1` of frame `k`.
    fn read_rows(&self, k: usize, y0: usize, y1: usize) -> Result<Vec<u8>, String> {
        let row = self.width * 3;
        let mut buf = vec![0u8; (y1 - y0) * row];
        self.file
            .read_at(&mut buf, k as u64 * self.frame_bytes() as u64 + (y0 * row) as u64)
            .map(|_| buf)
            .map_err(|e| format!("reading the photos kept to compare: {e}"))
    }

    /// The frames' noise by brightness, from the differences between pairs of frames (the first and
    /// second, third and fourth, and so on) on rows spread down the picture: the same camera
    /// settings give the same noise everywhere, and the many pairs outvote a change of light
    /// between two frames.
    fn noise(&self) -> Result<Noise, String> {
        if let Some(noise) = self.noise.get() {
            return Ok(*noise);
        }
        let pairs = (self.frames / 2).min(NOISE_PAIRS);
        let rows: Vec<usize> = (0..NOISE_ROWS.min(self.height)).map(|i| i * self.height / NOISE_ROWS.min(self.height)).collect();
        let sides: Vec<Vec<u8>> = (0..pairs * 2)
            .into_par_iter()
            .map(|k| rows.iter().map(|&y| self.read_rows(k, y, y + 1)).collect::<Result<Vec<_>, _>>().map(|r| r.concat()))
            .collect::<Result<_, _>>()?;
        let (a, b): (Vec<u8>, Vec<u8>) = (sides.iter().step_by(2).flatten().copied().collect(), sides.iter().skip(1).step_by(2).flatten().copied().collect());
        let noise = Noise::measure(&[(a.as_slice(), None), (b.as_slice(), None)], a.len() / 3, 257.0);
        Ok(*self.noise.get_or_init(|| noise))
    }

    /// Rows `y0..y1` of the result: for each sample, the mean of the frames' values near their median.
    fn combine(&self, y0: usize, y1: usize) -> Result<Vec<u16>, String> {
        let noise = self.noise()?;
        let strips: Vec<Vec<u8>> = (0..self.frames).into_par_iter().map(|k| self.read_rows(k, y0, y1)).collect::<Result<_, _>>()?;
        Ok(compare(&strips.iter().map(|s| s.as_slice()).collect::<Vec<_>>(), &noise))
    }

    /// Rows `y0..y1` of every frame, one frame after another, and the frames' noise: what [`compare`]
    /// needs, to run it elsewhere.
    pub(crate) fn strip(&self, y0: usize, y1: usize) -> Result<(Vec<u8>, Noise), String> {
        if self.rows_done > y0 || y0 >= y1 || y1 > self.height {
            return Err(format!("rows {y0} to {y1} are not there to finish"));
        }
        let mut data = Vec::with_capacity(self.frames * (y1 - y0) * self.width * 3);
        for k in 0..self.frames {
            data.extend(self.read_rows(k, y0, y1)?);
        }
        Ok((data, self.noise()?))
    }

    /// Takes the next rows of the result, from [`compare`]. Returns [`FrameStore::progress`].
    pub(crate) fn finish_rows(&mut self, rows: &[u16]) -> Result<(usize, usize), String> {
        let row = self.width * 3;
        let to = self.values.get_mut(self.rows_done * row..).and_then(|v| v.get_mut(..rows.len())).filter(|_| rows.len() % row == 0);
        to.ok_or("these rows do not fit the picture")?.copy_from_slice(rows);
        self.rows_done += rows.len() / row;
        Ok(self.progress())
    }

    /// Calls `f` with the whole result (16-bit), finishing whatever rows are not finished yet.
    pub(crate) fn with_result<R>(&self, memory: usize, f: impl FnOnce(&[u16]) -> R) -> Result<R, String> {
        if self.rows_done == self.height {
            return Ok(f(&self.values));
        }
        let row = self.width * 3;
        let mut out = Vec::with_capacity(self.values.len());
        out.extend_from_slice(&self.values[..self.rows_done * row]);
        let rows = self.strip_rows(memory);
        let mut y = self.rows_done;
        while y < self.height {
            let y1 = (y + rows).min(self.height);
            out.extend(self.combine(y, y1)?);
            y = y1;
        }
        Ok(f(&out))
    }

    /// Sample `i` in 1/256 steps of an 8-bit level: the result where finished, the mean so far
    /// elsewhere.
    pub(crate) fn sample_256(&self, i: usize) -> u64 {
        if i < self.rows_done * self.width * 3 {
            (self.values[i] as u64 * 256 + 128) / 257
        } else {
            ((self.values[i] as u64) << 8) / self.frames.max(1) as u64
        }
    }

    /// Adds `weight` times the 8-bit levels of pixels `x0..x1` of row `y` (as
    /// [`FrameStore::sample_256`]) to `out`.
    pub(crate) fn add_row_levels(&self, y: usize, x0: usize, x1: usize, weight: f32, out: &mut [f32]) {
        let row = y * self.width;
        let w = if y < self.rows_done { weight / 257.0 } else { weight / self.frames.max(1) as f32 };
        out.iter_mut().zip(&self.values[(row + x0) * 3..(row + x1) * 3]).for_each(|(o, &v)| *o += w * v as f32);
    }

    /// What a checkpoint needs besides the values: the file and the rows finished. The frames are
    /// flushed to storage first, and the file is then kept when the store is dropped.
    pub(crate) fn checkpoint_header(&self) -> Result<serde_json::Value, String> {
        self.file.sync().map_err(|e| format!("saving the kept photos: {e}"))?;
        self.kept.store(true, Ordering::Relaxed);
        Ok(serde_json::json!({ "frame_file": self.path().to_string_lossy(), "rows_done": self.rows_done }))
    }

    pub(crate) fn values(&self) -> &[u16] {
        &self.values
    }

    /// A store saved in a checkpoint: `frames` frames of `width` x `height` in the file at `path`
    /// (anything after them is dropped), with `values` and `rows_done` as they were saved.
    pub(crate) fn load(path: PathBuf, width: usize, height: usize, frames: usize, rows_done: usize, values: Vec<u16>) -> Result<FrameStore, String> {
        let bad = |what: String| format!("the photos kept for removing passers-by are lost ({what})");
        if frames == 0 || frames > MAX_FRAMES || rows_done > height || values.len() != width * height * 3 {
            return Err(bad("the checkpoint does not fit".into()));
        }
        let file = FrameFile::open(path, (frames * width * height * 3) as u64).map_err(bad)?;
        Ok(FrameStore { file, width, height, frames, values, rows_done, kept: AtomicBool::new(true), noise: OnceLock::new() })
    }
}

/// For each sample of the same rows of several frames (at most [`MAX_FRAMES`]), the mean of the values
/// near their median, 0 to 65535.
pub(crate) fn compare(strips: &[&[u8]], noise: &Noise) -> Vec<u16> {
    let n = strips.len();
    let mut out = vec![0u16; strips.first().map_or(0, |s| s.len())];
    out.par_chunks_mut(CHUNK).enumerate().for_each(|(ci, chunk)| {
        let mut values = [0u8; MAX_FRAMES];
        for (j, o) in chunk.iter_mut().enumerate() {
            let i = ci * CHUNK + j;
            for (v, s) in values.iter_mut().zip(strips) {
                *v = s[i];
            }
            let c = i % 3;
            let mean = median_clipped_mean_u8(&mut values[..n], KAPPA, |level| noise.sd(c, level * 257.0) / 257.0);
            *o = (mean * 257.0 + 0.5).min(65535.0) as u16;
        }
    });
    out
}

impl Drop for FrameStore {
    fn drop(&mut self) {
        if !self.kept.load(Ordering::Relaxed) {
            self.file.remove();
        }
    }
}
