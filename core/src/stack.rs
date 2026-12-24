//! Stacking a sequence of same-size frames: star trails (lighten), comet trails, a mean, the darkest
//! values, and a scene without the people passing through it.
//!
//! Frames are added in shooting order. JPEGs are decoded on every core at once ([`Stacker::add_jpegs`])
//! and added one by one as they are ready, in order, because comet trails depend on the order. A stack
//! can be saved part way
//! ([`Stacker::save`]) and loaded again ([`Stacker::load`]) to carry on after the app was stopped.
//!
//! Removing passers-by needs every frame at once: the frames are kept on disk as they are added, and
//! the stack is finished at the end, strip by strip ([`Stacker::finish_step`]).

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, mpsc};

use rayon::prelude::*;
use serde_json::{Value, json};

use crate::blend;
use crate::decode::decode_jpeg;
use crate::framestore::{self, FrameStore};
use crate::image::Rgb;
use crate::metadata::icc_profile;
use crate::video::Levels;

pub use crate::integrate::{MAX_FRAMES, Noise};

/// What most of `frames` frames show, for rows of theirs from [`Stacker::strip`].
pub fn compare_strip(data: &[u8], frames: usize, noise: &Noise) -> Result<Vec<u16>, String> {
    if frames == 0 || frames > MAX_FRAMES || data.is_empty() || data.len() % (frames * 3) != 0 {
        return Err(format!("{} samples of {frames} frames", data.len()));
    }
    Ok(framestore::compare(&data.chunks_exact(data.len() / frames).collect::<Vec<_>>(), noise))
}

const CHUNK: usize = 1 << 16;
/// Memory for decoded frames waiting to be added, on top of the stack itself, unless the caller sets
/// another with [`Stacker::set_decode_memory`].
const DECODE_MEMORY: usize = 1 << 30;
/// In comet mode a trail fades to this fraction of its brightness over `length` frames.
const COMET_FADE: f64 = 0.02;
const MAGIC: &[u8] = b"Timestack checkpoint 1\n";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// The brightest value of each pixel: star trails.
    Lighten,
    /// Lighten, but older frames fade, so trails taper like comets. `length` is the number of frames
    /// a trail takes to fade away.
    Comet { length: f32 },
    /// The average of all frames: less noise, and moving things smoothed away.
    Mean,
    /// The latest frame as it is: with a video frame after each one, a plain time lapse.
    Latest,
    /// The darkest value of each pixel: lights passing through disappear.
    Darken,
    /// What most frames show at each pixel: the mean of the values within a few robust standard
    /// deviations of their median, so people, cars and anything else passing through disappear.
    /// The frames are kept on disk (see [`Stacker::set_frame_dir`]), at most [`MAX_FRAMES`] of them,
    /// and the stack is finished at the end ([`Stacker::finish_step`]).
    Median,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Lighten => "lighten",
            Mode::Comet { .. } => "comet",
            Mode::Mean => "mean",
            Mode::Latest => "latest",
            Mode::Darken => "darken",
            Mode::Median => "median",
        }
    }

    /// The mode called `name`; `length` is only used for comet trails.
    pub fn from_name(name: &str, length: f32) -> Result<Mode, String> {
        match name {
            "lighten" => Ok(Mode::Lighten),
            "comet" if length.is_finite() && length >= 1.0 => Ok(Mode::Comet { length }),
            "comet" => Err(format!("comet trail length {length} is not 1 or more frames")),
            "mean" => Ok(Mode::Mean),
            "latest" => Ok(Mode::Latest),
            "darken" => Ok(Mode::Darken),
            "median" => Ok(Mode::Median),
            _ => Err(format!("unknown stacking mode {name:?}")),
        }
    }
}

/// The running stack, in a form that keeps each mode exact.
enum Acc {
    Empty,
    /// 8-bit values: the brightest so far (lighten), the darkest (darken) or the latest frame's.
    Levels(Vec<u8>),
    /// Comet: 8-bit values with 8 fractional bits, so the fading stays smooth.
    Comet(Vec<u16>),
    /// Mean: the sum of all values.
    Sum(Vec<u32>),
    /// Median: every frame, on disk.
    Frames(Box<FrameStore>),
}

pub struct Stacker {
    mode: Mode,
    /// Comet mode: each frame multiplies the stack by `decay / 65536`.
    decay: u32,
    width: usize,
    height: usize,
    frames: usize,
    acc: Acc,
    decode_memory: usize,
    /// Where [`Mode::Median`] keeps its frames.
    frame_dir: Option<PathBuf>,
    /// The photos' colour profile (ICC), from the first one; `None` is sRGB. [`Stacker::add_jpegs`] sets
    /// it, and checkpoints keep it. The result is in the same colours, so save it with this profile.
    pub profile: Option<Vec<u8>>,
    /// The caller's notes, saved and loaded with checkpoints (for example which files are done).
    pub note: Value,
}

impl Stacker {
    pub fn new(mode: Mode) -> Stacker {
        let decay = match mode {
            Mode::Comet { length } => (COMET_FADE.powf(1.0 / length.max(1.0) as f64) * 65536.0).round().min(65535.0) as u32,
            _ => 0,
        };
        Stacker { mode, decay, width: 0, height: 0, frames: 0, acc: Acc::Empty, decode_memory: DECODE_MEMORY, frame_dir: None, profile: None, note: Value::Null }
    }

    /// Sets the memory decoded frames may use while they wait to be added (1 GB unless set). More lets
    /// more cores decode at once.
    pub fn set_decode_memory(&mut self, bytes: usize) {
        self.decode_memory = bytes;
    }

    /// Sets the folder where a stack that removes passers-by keeps its frames (the system's
    /// temporary folder unless set), before the first frame. It needs room for every frame,
    /// uncompressed: width x height x 3 bytes each. The file is deleted with the stack, unless a
    /// checkpoint was saved: then it belongs to the checkpoint ([`Stacker::frame_file`]).
    pub fn set_frame_dir(&mut self, dir: &Path) {
        self.frame_dir = Some(dir.to_path_buf());
    }

    /// The file where a stack that removes passers-by keeps its frames, once it has one.
    pub fn frame_file(&self) -> Option<&Path> {
        match &self.acc {
            Acc::Frames(store) => Some(store.path()),
            _ => None,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Frames added so far.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The frame size, once the first frame is in.
    pub fn size(&self) -> Option<(usize, usize)> {
        (self.frames > 0).then_some((self.width, self.height))
    }

    /// Adds the next frame. A frame of a different size from the first is refused and changes nothing.
    pub fn add(&mut self, frame: &Rgb<u8>) -> Result<(), String> {
        if frame.data.len() != frame.width * frame.height * 3 {
            return Err(format!("{} samples for a {}x{} RGB frame", frame.data.len(), frame.width, frame.height));
        }
        if self.frames == 0 {
            self.width = frame.width;
            self.height = frame.height;
            self.acc = match self.mode {
                Mode::Lighten | Mode::Latest | Mode::Darken => Acc::Levels(frame.data.clone()),
                Mode::Comet { .. } => Acc::Comet(frame.data.par_iter().map(|&v| (v as u16) << 8).collect()),
                Mode::Mean => Acc::Sum(frame.data.par_iter().map(|&v| v as u32).collect()),
                Mode::Median => {
                    let dir = self.frame_dir.clone().unwrap_or_else(std::env::temp_dir);
                    Acc::Frames(Box::new(FrameStore::new(&dir, frame)?))
                }
            };
            self.frames = 1;
            return Ok(());
        }
        if (frame.width, frame.height) != (self.width, self.height) {
            return Err(format!(
                "{}x{} is not the size of the first frame ({}x{})",
                frame.width, frame.height, self.width, self.height
            ));
        }
        match &mut self.acc {
            Acc::Levels(acc) if self.mode == Mode::Latest => {
                acc.par_chunks_mut(CHUNK).zip(frame.data.par_chunks(CHUNK)).for_each(|(a, f)| a.copy_from_slice(f));
            }
            Acc::Levels(acc) if self.mode == Mode::Darken => blend::min_into(acc, &frame.data),
            Acc::Levels(acc) => blend::max_into(acc, &frame.data),
            Acc::Comet(acc) => {
                let decay = self.decay;
                acc.par_chunks_mut(CHUNK).zip(frame.data.par_chunks(CHUNK)).for_each(|(a, f)| {
                    for (a, &f) in a.iter_mut().zip(f) {
                        let faded = ((*a as u32 * decay + 32768) >> 16) as u16;
                        *a = faded.max((f as u16) << 8);
                    }
                });
            }
            Acc::Sum(acc) => blend::add_into(acc, &frame.data),
            Acc::Frames(store) => store.add(frame)?,
            Acc::Empty => unreachable!("frames > 0 but the stack is empty"),
        }
        self.frames += 1;
        Ok(())
    }

    /// [`Stacker::add`] for a frame decoded from `jpeg`: the first one's colour profile is kept.
    fn add_from(&mut self, frame: &Rgb<u8>, jpeg: &[u8]) -> Result<(), String> {
        self.add(frame)?;
        if self.frames == 1 {
            self.profile = icc_profile(jpeg);
        }
        Ok(())
    }

    /// Decodes JPEG files in parallel, then adds them in order. Returns one result per file: a file
    /// that cannot be decoded, or has the wrong size, is skipped and the others are still added.
    pub fn add_jpegs(&mut self, files: &[Vec<u8>]) -> Vec<Result<(), String>> {
        self.add_jpegs_then(files, |_, _| {})
    }

    /// [`Stacker::add_jpegs`], calling `after_each` with the stack and the frame just added, after each
    /// frame (to make a video of the stack growing, or of the frames themselves).
    ///
    /// One decoder per core takes the next file as soon as it is free, and each frame is added as soon
    /// as it and the frames before it are decoded, so fast cores are not held up by slow ones. At most
    /// [`Stacker::window`] frames are decoded or waiting at once, counting the one `after_each` is given.
    pub fn add_jpegs_then(&mut self, files: &[Vec<u8>], mut after_each: impl FnMut(&Stacker, &Rgb<u8>)) -> Vec<Result<(), String>> {
        let n = files.len();
        let window = self.window();
        let decoders = rayon::current_num_threads().max(1).min(window).min(n);
        if decoders <= 1 {
            return files
                .iter()
                .map(|bytes| {
                    decode_jpeg(bytes).and_then(|f| {
                        self.add_from(&f, bytes)?;
                        after_each(self, &f);
                        Ok(())
                    })
                })
                .collect();
        }
        let slots = Slots::new(window);
        let next = AtomicUsize::new(0);
        let (sender, decoded) = mpsc::channel::<(usize, Result<Rgb<u8>, String>)>();
        std::thread::scope(|scope| {
            for _ in 0..decoders {
                let (sender, slots, next) = (sender.clone(), &slots, &next);
                scope.spawn(move || {
                    while slots.take() {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n || sender.send((i, decode_jpeg(&files[i]))).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(sender);
            // If adding panics, the decoders must not wait for slots forever.
            let _close = CloseOnDrop(&slots);
            let mut waiting = BTreeMap::new();
            let mut results = Vec::with_capacity(n);
            for (i, frame) in decoded {
                waiting.insert(i, frame);
                while let Some(frame) = waiting.remove(&results.len()) {
                    let added = frame.and_then(|f| {
                        self.add_from(&f, &files[results.len()])?;
                        after_each(self, &f);
                        Ok(())
                    });
                    slots.give_back();
                    results.push(added);
                }
            }
            results
        })
    }

    /// How many frames to decode or keep waiting at once: one per core and one being added, within the
    /// decode memory.
    fn window(&self) -> usize {
        if self.frames == 0 {
            return 1;
        }
        (self.decode_memory / (self.width * self.height * 3).max(1)).clamp(1, rayon::current_num_threads().max(1) + 1)
    }

    /// How many files to hand [`Stacker::add_jpegs`] at once: twice the frames decoded at once, so the
    /// decoders rarely wait between calls. Before the first frame the size is unknown, so one.
    pub fn batch_size(&self) -> usize {
        if self.frames == 0 { 1 } else { self.window() * 2 }
    }

    /// Finishes the next strip of a stack that removes passers-by, and returns the rows finished and
    /// the rows in all; call it until they are equal, showing the progress. Other stacks have nothing
    /// to finish. Once finishing has begun, no more frames can be added; a checkpoint saved part way
    /// carries on finishing where it was.
    pub fn finish_step(&mut self) -> Result<(usize, usize), String> {
        let memory = self.decode_memory;
        match &mut self.acc {
            Acc::Frames(store) => store.finish_step(memory),
            _ => Ok((self.height, self.height)),
        }
    }

    /// Rows `y0..y1` of every frame of a stack that removes passers-by, one frame after another, and
    /// the frames' noise, for [`compare_strip`]: to finish the stack somewhere else, such as in a web
    /// page's other workers. The rows it gives go to [`Stacker::finish_rows`], from the top down.
    pub fn strip(&self, y0: usize, y1: usize) -> Result<(Vec<u8>, Noise), String> {
        match &self.acc {
            Acc::Frames(store) => store.strip(y0, y1),
            _ => Err("nothing to compare in this kind of stack".into()),
        }
    }

    /// Takes the next finished rows, from [`compare_strip`]. Returns the rows finished and in all.
    pub fn finish_rows(&mut self, rows: &[u16]) -> Result<(usize, usize), String> {
        match &mut self.acc {
            Acc::Frames(store) => store.finish_rows(rows),
            _ => Err("nothing to finish in this kind of stack".into()),
        }
    }

    /// Rows finished and rows in all, as [`Stacker::finish_step`] returns them.
    pub fn finishing(&self) -> (usize, usize) {
        match &self.acc {
            Acc::Frames(store) => store.progress(),
            _ => (self.height, self.height),
        }
    }

    /// The stack as 8-bit RGB, rounded. A stack that removes passers-by is finished first if it is
    /// not yet ([`Stacker::finish_step`]).
    pub fn result_u8(&self) -> Result<Rgb<u8>, String> {
        let n = self.frames as u64;
        let data = match &self.acc {
            Acc::Empty => return Err("nothing stacked".into()),
            Acc::Levels(acc) => acc.clone(),
            Acc::Comet(acc) => acc.par_iter().map(|&v| ((v as u32 + 128) >> 8).min(255) as u8).collect(),
            Acc::Sum(acc) => acc.par_iter().map(|&s| ((s as u64 + n / 2) / n) as u8).collect(),
            Acc::Frames(store) => store.with_result(self.decode_memory, |r| r.par_iter().map(|&v| ((v as u32 + 128) / 257) as u8).collect())?,
        };
        Ok(Rgb { width: self.width, height: self.height, data })
    }

    /// The stack as 16-bit RGB (0 to 65535). A mean keeps the extra precision of many frames.
    pub fn result_u16(&self) -> Result<Rgb<u16>, String> {
        let n = self.frames as u64;
        let data = match &self.acc {
            Acc::Empty => return Err("nothing stacked".into()),
            Acc::Levels(acc) => acc.par_iter().map(|&v| v as u16 * 257).collect(),
            Acc::Comet(acc) => acc.par_iter().map(|&v| ((v as u32 * 257 + 128) >> 8).min(65535) as u16).collect(),
            Acc::Sum(acc) => acc.par_iter().map(|&s| ((s as u64 * 257 + n / 2) / n) as u16).collect(),
            Acc::Frames(store) => store.with_result(self.decode_memory, |r| r.to_vec())?,
        };
        Ok(Rgb { width: self.width, height: self.height, data })
    }

    /// A small 8-bit copy of the stack, at most `max_side` pixels wide and high, for showing progress.
    /// Each pixel is the average of a square block. A stack that removes passers-by shows the mean
    /// of the frames so far where it is not finished.
    pub fn preview(&self, max_side: usize) -> Option<Rgb<u8>> {
        if self.frames == 0 {
            return None;
        }
        let n = self.frames as u64;
        // Each sample in 1/256 steps of an 8-bit level.
        let sample = |i: usize| -> u64 {
            match &self.acc {
                Acc::Levels(acc) => (acc[i] as u64) << 8,
                Acc::Comet(acc) => acc[i] as u64,
                Acc::Sum(acc) => ((acc[i] as u64) << 8) / n,
                Acc::Frames(store) => store.sample_256(i),
                Acc::Empty => 0,
            }
        };
        let factor = self.width.max(self.height).div_ceil(max_side.max(1)).max(1);
        let (pw, ph) = ((self.width / factor).max(1), (self.height / factor).max(1));
        let (bw, bh) = (factor.min(self.width), factor.min(self.height));
        let divisor = (bw * bh) as u64 * 256;
        let mut data = vec![0u8; pw * ph * 3];
        data.par_chunks_mut(pw * 3).enumerate().for_each(|(py, out)| {
            for px in 0..pw {
                let mut sum = [0u64; 3];
                for y in py * bh..py * bh + bh {
                    let row = y * self.width * 3;
                    for x in px * bw..px * bw + bw {
                        for (c, s) in sum.iter_mut().enumerate() {
                            *s += sample(row + x * 3 + c);
                        }
                    }
                }
                for c in 0..3 {
                    out[px * 3 + c] = ((sum[c] + divisor / 2) / divisor).min(255) as u8;
                }
            }
        });
        Some(Rgb { width: pw, height: ph, data })
    }

    /// Saves the stack so far, to carry on later with [`Stacker::load`]. The file is written beside
    /// `path` first and then renamed, so a crash part way leaves the previous checkpoint intact.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let tmp = path.with_extension("partial");
        let write = || -> std::io::Result<()> {
            let mut w = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
            w.write_all(MAGIC)?;
            let length = match self.mode {
                Mode::Comet { length } => length,
                _ => 0.0,
            };
            let mut header = json!({
                "mode": self.mode.name(),
                "comet_length": length,
                "width": self.width,
                "height": self.height,
                "frames": self.frames,
                "note": self.note,
                "profile": self.profile.as_ref().map(|p| p.iter().map(|b| format!("{b:02x}")).collect::<String>()),
            });
            if let Acc::Frames(store) = &self.acc {
                let more = store.checkpoint_header().map_err(std::io::Error::other)?;
                header.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            }
            writeln!(w, "{header}")?;
            match &self.acc {
                Acc::Empty => {}
                Acc::Levels(acc) => w.write_all(acc)?,
                Acc::Comet(acc) => {
                    for chunk in acc.chunks(CHUNK) {
                        w.write_all(&chunk.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())?;
                    }
                }
                Acc::Sum(acc) => {
                    for chunk in acc.chunks(CHUNK) {
                        w.write_all(&chunk.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())?;
                    }
                }
                Acc::Frames(store) => {
                    for chunk in store.values().chunks(CHUNK) {
                        w.write_all(&chunk.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())?;
                    }
                }
            }
            w.into_inner().map_err(|e| e.into_error())?.sync_all()
        };
        write().map_err(|e| format!("saving the checkpoint: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("saving the checkpoint: {e}"))
    }

    /// Loads a stack saved with [`Stacker::save`].
    pub fn load(path: &Path) -> Result<Stacker, String> {
        let bad = |what: &str| format!("{} is not a Timestack checkpoint ({what})", path.display());
        let mut r = BufReader::with_capacity(1 << 20, File::open(path).map_err(|e| format!("opening the checkpoint: {e}"))?);
        let mut magic = vec![0u8; MAGIC.len()];
        r.read_exact(&mut magic).map_err(|_| bad("too short"))?;
        if magic != MAGIC {
            return Err(bad("wrong start"));
        }
        let mut line = String::new();
        r.read_line(&mut line).map_err(|_| bad("no header"))?;
        let header: Value = serde_json::from_str(&line).map_err(|_| bad("bad header"))?;
        let field = |k: &str| header[k].as_u64().map(|v| v as usize).ok_or_else(|| bad(k));
        let mode = Mode::from_name(header["mode"].as_str().unwrap_or(""), header["comet_length"].as_f64().unwrap_or(0.0) as f32)?;
        let (width, height, frames) = (field("width")?, field("height")?, field("frames")?);
        let mut stacker = Stacker::new(mode);
        stacker.note = header["note"].clone();
        // Checkpoints from before 1.0.1 have no profile.
        stacker.profile = header["profile"].as_str().and_then(|hex| {
            (0..hex.len()).step_by(2).map(|i| hex.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok())).collect()
        });
        if frames == 0 {
            return Ok(stacker);
        }
        let samples = width.checked_mul(height).and_then(|p| p.checked_mul(3)).ok_or_else(|| bad("size"))?;
        let read_err = |e: std::io::Error| format!("reading the checkpoint: {e}");
        stacker.acc = match mode {
            Mode::Lighten | Mode::Latest | Mode::Darken => {
                let mut acc = vec![0u8; samples];
                r.read_exact(&mut acc).map_err(read_err)?;
                Acc::Levels(acc)
            }
            Mode::Comet { .. } => {
                let mut bytes = vec![0u8; samples * 2];
                r.read_exact(&mut bytes).map_err(read_err)?;
                Acc::Comet(bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect())
            }
            Mode::Mean => {
                let mut bytes = vec![0u8; samples * 4];
                r.read_exact(&mut bytes).map_err(read_err)?;
                Acc::Sum(bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
            }
            Mode::Median => {
                let mut bytes = vec![0u8; samples * 2];
                r.read_exact(&mut bytes).map_err(read_err)?;
                let values = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
                let file = PathBuf::from(header["frame_file"].as_str().ok_or_else(|| bad("frame_file"))?);
                Acc::Frames(Box::new(FrameStore::load(file, width, height, frames, field("rows_done")?, values)?))
            }
        };
        stacker.width = width;
        stacker.height = height;
        stacker.frames = frames;
        Ok(stacker)
    }
}

impl Levels for Stacker {
    fn levels_size(&self) -> Option<(usize, usize)> {
        self.size()
    }

    fn add_row_levels(&self, y: usize, x0: usize, x1: usize, weight: f32, out: &mut [f32]) {
        let row = y * self.width;
        let range = (row + x0) * 3..(row + x1) * 3;
        match &self.acc {
            Acc::Levels(acc) => out.iter_mut().zip(&acc[range]).for_each(|(o, &v)| *o += weight * v as f32),
            Acc::Comet(acc) => {
                let w = weight / 256.0;
                out.iter_mut().zip(&acc[range]).for_each(|(o, &v)| *o += w * v as f32);
            }
            Acc::Sum(acc) => {
                let w = weight / self.frames.max(1) as f32;
                out.iter_mut().zip(&acc[range]).for_each(|(o, &v)| *o += w * v as f32);
            }
            Acc::Frames(store) => store.add_row_levels(y, x0, x1, weight, out),
            Acc::Empty => {}
        }
    }
}

/// Counts frames decoded or waiting to be added, so decoders stop when the window is full.
struct Slots {
    state: Mutex<(usize, bool)>,
    changed: Condvar,
}

impl Slots {
    fn new(free: usize) -> Slots {
        Slots { state: Mutex::new((free, false)), changed: Condvar::new() }
    }

    /// Waits for a free slot and takes it; false once closed.
    fn take(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if state.1 {
                return false;
            }
            if state.0 > 0 {
                state.0 -= 1;
                return true;
            }
            state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn give_back(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).0 += 1;
        self.changed.notify_one();
    }

    fn close(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
        self.changed.notify_all();
    }
}

struct CloseOnDrop<'a>(&'a Slots);

impl Drop for CloseOnDrop<'_> {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: usize, height: usize, f: impl Fn(usize) -> u8) -> Rgb<u8> {
        Rgb { width, height, data: (0..width * height * 3).map(f).collect() }
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("timestack-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn lighten_keeps_the_brightest() {
        let mut s = Stacker::new(Mode::Lighten);
        s.add(&frame(2, 1, |i| [10, 200, 0, 5, 5, 5][i])).unwrap();
        s.add(&frame(2, 1, |i| [50, 100, 0, 255, 0, 6][i])).unwrap();
        assert_eq!(s.frames(), 2);
        assert_eq!(s.result_u8().unwrap().data, [50, 200, 0, 255, 5, 6]);
        assert_eq!(s.result_u16().unwrap().data, [50 * 257, 200 * 257, 0, 65535, 5 * 257, 6 * 257]);
    }

    #[test]
    fn latest_is_the_last_frame_as_it_is() {
        let mut s = Stacker::new(Mode::Latest);
        s.add(&frame(2, 1, |i| [10, 200, 0, 5, 5, 5][i])).unwrap();
        s.add(&frame(2, 1, |i| [50, 100, 0, 255, 0, 6][i])).unwrap();
        assert_eq!(s.frames(), 2);
        assert_eq!(s.result_u8().unwrap().data, [50, 100, 0, 255, 0, 6]);
        assert_eq!(Mode::from_name("latest", 0.0), Ok(Mode::Latest));
    }

    #[test]
    fn mean_rounds_and_keeps_precision() {
        let mut s = Stacker::new(Mode::Mean);
        for v in [10u8, 11, 11] {
            s.add(&frame(1, 1, |_| v)).unwrap();
        }
        // 32 / 3 = 10.67
        assert_eq!(s.result_u8().unwrap().data, [11, 11, 11]);
        assert_eq!(s.result_u16().unwrap().data[0], ((32 * 257) as f64 / 3.0).round() as u16);
    }

    #[test]
    fn comet_trails_fade_behind_the_head() {
        // A bright dot moves one pixel per frame along a row of 8.
        let length = 4.0;
        let mut s = Stacker::new(Mode::Comet { length });
        for step in 0..8 {
            s.add(&frame(8, 1, |i| if i / 3 == step { 255 } else { 0 })).unwrap();
        }
        let out: Vec<u8> = s.result_u8().unwrap().data.iter().step_by(3).copied().collect();
        assert_eq!(out[7], 255, "the head is at full brightness");
        for x in 0..7 {
            assert!(out[x] < out[x + 1], "the trail gets brighter towards the head: {out:?}");
        }
        // After `length` frames the trail is at about 2 %.
        let expected = 255.0 * COMET_FADE;
        assert!((out[3] as f64 - expected).abs() <= 1.0, "{} vs {expected}: {out:?}", out[3]);
    }

    #[test]
    fn a_frame_of_another_size_is_refused() {
        let mut s = Stacker::new(Mode::Lighten);
        s.add(&frame(2, 2, |_| 1)).unwrap();
        let err = s.add(&frame(2, 3, |_| 9)).unwrap_err();
        assert!(err.contains("2x3"), "{err}");
        assert_eq!(s.frames(), 1);
        assert_eq!(s.result_u8().unwrap().data, vec![1; 12]);
    }

    #[test]
    fn bad_jpegs_are_skipped_and_the_order_kept() {
        let good = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/gradient.jpg")).unwrap();
        let mut s = Stacker::new(Mode::Lighten);
        let results = s.add_jpegs(&[good.clone(), b"not a jpeg".to_vec(), good]);
        assert!(results[0].is_ok() && results[1].is_err() && results[2].is_ok(), "{results:?}");
        assert_eq!(s.frames(), 2);
        assert_eq!(s.size(), Some((32, 24)));
    }

    #[test]
    fn decoding_on_every_core_keeps_the_order() {
        // Comet trails depend on the order, so any frame added out of turn changes the result.
        let jpeg = |k: usize| {
            let (w, h) = (24u16, 16u16);
            let data: Vec<u8> = (0..w as usize * h as usize * 3).map(|i| ((i * 7 + k * 53) % 256) as u8).collect();
            let mut bytes = Vec::new();
            jpeg_encoder::Encoder::new(&mut bytes, 90).encode(&data, w, h, jpeg_encoder::ColorType::Rgb).unwrap();
            bytes
        };
        let mut files: Vec<Vec<u8>> = (0..40).map(jpeg).collect();
        files[7] = b"not a jpeg".to_vec();
        files[23] = Vec::new();
        let mode = Mode::Comet { length: 5.0 };

        let mut one_by_one = Stacker::new(mode);
        let mut decoded = Vec::new();
        for f in &files {
            if let Ok(frame) = decode_jpeg(f) {
                one_by_one.add(&frame).unwrap();
                decoded.push(frame);
            }
        }
        let mut piped = Stacker::new(mode);
        piped.set_decode_memory(1 << 20);
        let first = piped.add_jpegs(&files[..1]);
        let (mut frames_seen, mut given) = (Vec::new(), Vec::new());
        let rest = piped.add_jpegs_then(&files[1..], |s, frame| {
            frames_seen.push(s.frames());
            given.push(frame.clone());
        });
        let results: Vec<bool> = first.iter().chain(&rest).map(|r| r.is_ok()).collect();

        assert_eq!(results.iter().filter(|ok| !**ok).count(), 2);
        assert!(!results[7] && !results[23], "{results:?}");
        assert_eq!(frames_seen, (2..=38).collect::<Vec<_>>(), "one call after each frame, in order");
        assert!(given == decoded[1..], "each call gets the frame just added");
        assert_eq!(piped.result_u16(), one_by_one.result_u16());
    }

    #[test]
    fn preview_averages_blocks() {
        let mut s = Stacker::new(Mode::Mean);
        // 4x2, left half 0 and right half 100, then the same again: the mean is the same picture.
        let f = frame(4, 2, |i| if (i / 3) % 4 >= 2 { 100 } else { 0 });
        s.add(&f).unwrap();
        s.add(&f).unwrap();
        let p = s.preview(2).unwrap();
        assert_eq!((p.width, p.height), (2, 1));
        assert_eq!(p.data, [0, 0, 0, 100, 100, 100]);
        // Larger than the frame: the frame itself.
        assert_eq!(s.preview(100).unwrap().data, f.data);
    }

    #[test]
    fn a_saved_stack_carries_on_exactly() {
        let frames: Vec<Rgb<u8>> = (0..6).map(|k| frame(5, 3, |i| ((i * 37 + k * 91) % 256) as u8)).collect();
        for mode in [Mode::Lighten, Mode::Comet { length: 3.0 }, Mode::Mean, Mode::Latest, Mode::Darken] {
            let mut whole = Stacker::new(mode);
            frames.iter().for_each(|f| whole.add(f).unwrap());

            let mut first = Stacker::new(mode);
            frames[..4].iter().for_each(|f| first.add(f).unwrap());
            first.note = json!({ "done": 4, "skipped": ["a.jpg"] });
            let path = temp_path(&format!("{}.ckpt", mode.name()));
            first.save(&path).unwrap();
            let mut resumed = Stacker::load(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            assert_eq!((resumed.mode(), resumed.frames()), (mode, 4));
            assert_eq!(resumed.note, first.note);
            frames[4..].iter().for_each(|f| resumed.add(f).unwrap());

            assert_eq!(resumed.result_u16(), whole.result_u16(), "{mode:?}");
        }
    }

    #[test]
    fn the_first_photos_colour_profile_is_kept() {
        let photo = |level: u8, profile: Option<&[u8]>| {
            let img = Rgb { width: 32, height: 24, data: vec![level; 32 * 24 * 3] };
            crate::output::encode_jpeg(&img, 95, profile, None).unwrap()
        };
        let p3: Vec<u8> = (0..500).map(|i| (i % 251) as u8).collect();
        let path = std::env::temp_dir().join(format!("timestack-profile-{}.ckpt", std::process::id()));
        // The first photo that can be read counts, whatever comes before and after it.
        let files = [b"not a photo".to_vec(), photo(10, Some(&p3)), photo(20, None), photo(30, None)];
        let mut stacker = Stacker::new(Mode::Lighten);
        let results = stacker.add_jpegs(&files);
        assert_eq!(results.iter().map(|r| r.is_ok()).collect::<Vec<_>>(), [false, true, true, true]);
        assert_eq!(stacker.profile.as_deref(), Some(p3.as_slice()));
        stacker.save(&path).unwrap();
        assert_eq!(Stacker::load(&path).unwrap().profile, stacker.profile);
        std::fs::remove_file(&path).unwrap();
        let mut plain = Stacker::new(Mode::Mean);
        plain.add_jpegs(&[photo(10, None), photo(20, Some(&p3))]);
        assert_eq!(plain.profile, None);
    }

    #[test]
    fn a_file_that_is_not_a_checkpoint_is_refused() {
        let path = temp_path("not.ckpt");
        std::fs::write(&path, b"hello").unwrap();
        let err = Stacker::load(&path).err().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(err.contains("not a Timestack checkpoint"), "{err}");
    }

    #[test]
    fn modes_by_name() {
        assert_eq!(Mode::from_name("comet", 30.0), Ok(Mode::Comet { length: 30.0 }));
        assert!(Mode::from_name("comet", 0.0).is_err());
        assert_eq!(Mode::from_name("darken", 0.0), Ok(Mode::Darken));
        assert_eq!(Mode::from_name("median", 0.0), Ok(Mode::Median));
        assert!(Mode::from_name("range", 0.0).is_err());
    }

    #[test]
    fn darken_keeps_the_darkest() {
        let mut s = Stacker::new(Mode::Darken);
        s.add(&frame(2, 1, |i| [10, 200, 0, 5, 5, 5][i])).unwrap();
        s.add(&frame(2, 1, |i| [50, 100, 0, 255, 0, 6][i])).unwrap();
        assert_eq!(s.result_u8().unwrap().data, [10, 100, 0, 5, 0, 5]);
    }

    /// A folder of its own for a test's kept frames, emptied when dropped.
    struct FrameDir(std::path::PathBuf);

    impl FrameDir {
        fn new(name: &str) -> FrameDir {
            let dir = temp_path(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            FrameDir(dir)
        }

        fn files(&self) -> usize {
            std::fs::read_dir(&self.0).unwrap().count()
        }
    }

    impl Drop for FrameDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A street with noise, and in each frame a few people (bright or dark blocks) somewhere else:
    /// no pixel has someone in more than a third of the frames. Returns the frames and, per sample,
    /// the mean of the frames with nobody there: what removing the passers-by should give.
    fn busy_street(frames_n: usize, w: usize, h: usize) -> (Vec<Rgb<u8>>, Vec<f64>) {
        let street: Vec<f64> = (0..w * h * 3).map(|i| 60.0 + ((i / 3 * 7) % 90) as f64 + (i % 3) as f64 * 10.0).collect();
        // Uniform noise of -3 to 3 levels, from splitmix64.
        let mut seed = 99u64;
        let mut noise = move || {
            seed = seed.wrapping_add(0x9e3779b97f4a7c15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            ((z ^ (z >> 31)) % 7) as f64 - 3.0
        };
        let mut clean = Vec::new();
        let frames = (0..frames_n)
            .map(|k| {
                let mut data: Vec<u8> = street.iter().map(|&v| (v + noise()).round() as u8).collect();
                clean.push(data.clone());
                for person in 0..3 {
                    // Blocks 4 px wide, each on its own rows, walking left to right; the third stands
                    // still for the first third of the frames, then walks on.
                    let x = match person {
                        0 => k * 4,
                        1 => k * 3 + 9,
                        _ => 20 + k.saturating_sub(frames_n / 3 - 1) * 5,
                    };
                    let (px, py) = (x % w, (person * 5 + 2) % h);
                    let shade = if person == 1 { 10 } else { 250 };
                    for y in py..(py + 4).min(h) {
                        for x in px..(px + 4).min(w) {
                            data[(y * w + x) * 3..(y * w + x) * 3 + 3].fill(shade);
                        }
                    }
                }
                Rgb { width: w, height: h, data }
            })
            .collect::<Vec<_>>();
        let empty = (0..w * h * 3)
            .map(|i| {
                let seen: Vec<f64> = frames.iter().zip(&clean).filter(|(f, c)| f.data[i] == c[i]).map(|(_, c)| c[i] as f64).collect();
                seen.iter().sum::<f64>() / seen.len() as f64
            })
            .collect();
        (frames, empty)
    }

    #[test]
    fn median_removes_passers_by() {
        let dir = FrameDir::new("median");
        // Large enough to measure the noise on.
        let (w, h) = (160, 60);
        let (frames, empty) = busy_street(15, w, h);
        let mut median = Stacker::new(Mode::Median);
        median.set_frame_dir(&dir.0);
        let mut mean = Stacker::new(Mode::Mean);
        for f in &frames {
            median.add(f).unwrap();
            mean.add(f).unwrap();
        }
        assert_eq!(dir.files(), 1, "the frames are kept in one file");
        let worst = |img: &Rgb<u16>| img.data.iter().zip(&empty).map(|(&v, &e)| (v as f64 / 257.0 - e).abs()).fold(0.0, f64::max);
        let ghosts = worst(&mean.result_u16().unwrap());
        assert!(ghosts > 30.0, "the people show in the mean ({ghosts:.1} levels off)");
        // Unfinished, the result is worked out on the spot; finished step by step, it is the same.
        let at_once = median.result_u16().unwrap();
        assert!(worst(&at_once) < 0.01, "the people are gone: {:.3} levels off", worst(&at_once));
        let mut steps = 0;
        loop {
            let (done, all) = median.finish_step().unwrap();
            steps += 1;
            assert!(done <= all && all == h);
            if done == all {
                break;
            }
            // The preview is finished where the rows are.
            assert!(median.preview(w).is_some());
        }
        assert!(steps >= 2, "finishing is shown in steps: {steps}");
        assert_eq!(median.finishing(), (h, h));
        assert_eq!(median.result_u16().unwrap(), at_once);
        // Finished elsewhere, strip by strip, it is the same again.
        let mut elsewhere = Stacker::new(Mode::Median);
        elsewhere.set_frame_dir(&dir.0);
        frames.iter().for_each(|f| elsewhere.add(f).unwrap());
        for y in (0..h).step_by(7) {
            let (data, noise) = elsewhere.strip(y, (y + 7).min(h)).unwrap();
            let rows = compare_strip(&data, frames.len(), &Noise::from_array(noise.to_array())).unwrap();
            assert!(elsewhere.finish_rows(&rows[1..]).is_err(), "only whole rows are taken");
            assert_eq!(elsewhere.finish_rows(&rows).unwrap(), ((y + 7).min(h), h));
        }
        assert_eq!(elsewhere.result_u16().unwrap(), at_once);
        assert!(elsewhere.strip(0, 7).is_err());
        assert!(elsewhere.finish_rows(&vec![0; w * 3]).is_err());
        drop(elsewhere);
        let eight = median.result_u8().unwrap();
        assert!(eight.data.iter().zip(&at_once.data).all(|(&a, &b)| (a as f64 - b as f64 / 257.0).abs() <= 0.5));
        assert!(median.add(&frames[0]).is_err(), "no frames once finishing has begun");
        drop(median);
        assert_eq!(dir.files(), 0, "the frames are deleted with the stack");
    }

    #[test]
    fn median_checkpoints_carry_on_adding_and_finishing() {
        let dir = FrameDir::new("median-ckpt");
        let (frames, _) = busy_street(9, 30, 12);
        let mut whole = Stacker::new(Mode::Median);
        whole.set_frame_dir(&dir.0);
        frames.iter().for_each(|f| whole.add(f).unwrap());
        let want = whole.result_u16().unwrap();
        drop(whole);

        // Stopped while adding: the frames after the checkpoint are dropped from the file.
        let mut first = Stacker::new(Mode::Median);
        first.set_frame_dir(&dir.0);
        frames[..6].iter().for_each(|f| first.add(f).unwrap());
        let ckpt = dir.0.join("adding.ckpt");
        first.save(&ckpt).unwrap();
        first.add(&frames[6]).unwrap();
        let file = first.frame_file().unwrap().to_path_buf();
        drop(first);
        assert!(file.exists(), "a checkpoint keeps the frames");
        let mut resumed = Stacker::load(&ckpt).unwrap();
        assert_eq!(resumed.frames(), 6);
        frames[6..].iter().for_each(|f| resumed.add(f).unwrap());
        assert_eq!(resumed.result_u16().unwrap(), want);

        // Stopped while finishing: it carries on from the rows already done.
        resumed.finish_step().unwrap();
        resumed.finish_step().unwrap();
        let rows = resumed.finishing().0;
        assert!(rows > 0 && rows < 12);
        let ckpt = dir.0.join("finishing.ckpt");
        resumed.save(&ckpt).unwrap();
        drop(resumed);
        let mut again = Stacker::load(&ckpt).unwrap();
        assert_eq!(again.finishing().0, rows);
        while again.finish_step().unwrap().0 < 12 {}
        assert_eq!(again.result_u16().unwrap(), want);
    }

    #[test]
    fn median_takes_at_most_256_frames() {
        let dir = FrameDir::new("median-max");
        let mut s = Stacker::new(Mode::Median);
        s.set_frame_dir(&dir.0);
        for k in 0..MAX_FRAMES {
            s.add(&frame(1, 1, |_| (k % 256) as u8)).unwrap();
        }
        let err = s.add(&frame(1, 1, |_| 255)).unwrap_err();
        assert!(err.contains("256"), "{err}");
        assert_eq!(s.frames(), MAX_FRAMES);
        // 255 x 256 still fits the sums.
        assert!(s.preview(4).is_some());
        let r = s.result_u8().unwrap();
        assert!((r.data[0] as i32 - 128).abs() <= 1, "{:?}", r.data);
    }
}
