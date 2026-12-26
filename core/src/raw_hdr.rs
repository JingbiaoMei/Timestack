//! HDR from raw exposures. Add the middle exposure first. Only the result and one strip of
//! inputs need to fit in memory at once. The display picture comes from exposing that result
//! again, with the same fusion used for JPEG brackets.

mod merge;
mod save;

use std::path::Path;
use rayon::prelude::*;

use crate::color::{Look, srgb_curve};
use crate::develop::{self, Developed};
use crate::framefile::FrameFile;
use crate::fusion::Fusion;
use crate::geometry::Homography;
use crate::image::Rgb;
use crate::metadata;
use crate::register::{Detail, Guide, Reference, Verdict};
use crate::stack::{self, Fitted};
use crate::warp::cubic_rgb;
use merge::{Frame, WHITE};

/// A camera-colour preview for a raw input without an embedded JPEG.
pub fn preview_file(bytes: &[u8], side: usize) -> Result<(Rgb<u8>, u16), String> {
    let (photo, _) = decode(bytes)?;
    let look = Look::camera(photo.white_balance, photo.xyz_to_camera.as_ref(), 1.0);
    Ok((small(&photo.image, &look, side), photo.orientation))
}

fn decode(bytes: &[u8]) -> Result<(Developed, Option<f64>), String> {
    let mut photo = std::panic::catch_unwind(|| develop::develop(bytes))
        .map_err(|_| "the raw photo could not be decoded")??;
    // Some decoders report upright even when the file's main directory says portrait.
    // Use the same orientation as the EXIF copied to the rendered JPEG.
    let shot = metadata::shot(bytes);
    photo.orientation = shot.orientation;
    Ok((photo, shot.exposure))
}

/// Only the reference's colour information and geometry survive the first pass.
struct Camera {
    width: usize,
    height: usize,
    orientation: u16,
    make: String,
    model: String,
    white_balance: [f32; 3],
    xyz_to_camera: Option<crate::color::Matrix>,
}

/// One bracket. The temporary file is removed on drop, including after an error.
pub struct RawHdr {
    file: FrameFile,
    line_up: bool,
    reference: Option<(Reference, Detail)>,
    near: Option<Homography>,
    samples: Vec<u16>,
    stops: Option<f64>,
    first: Option<Camera>,
    exif: Vec<u8>,
    frames: Vec<Frame>,
    fitted: Vec<Fitted>,
    preview: Option<Rgb<u8>>,
    linear: Rgb<f32>,
    rows: usize,
    fusion: Option<Fusion>,
    rendered: usize,
}

impl Drop for RawHdr {
    fn drop(&mut self) {
        self.file.remove();
    }
}

impl RawHdr {
    pub fn new(dir: &Path, line_up: bool) -> Result<Self, String> {
        Ok(Self {
            file: FrameFile::create(dir)?, line_up, reference: None, near: None,
            samples: Vec::new(), stops: None, first: None, exif: Vec::new(),
            frames: Vec::new(), fitted: Vec::new(), preview: None,
            linear: Rgb::new(0, 0), rows: 0, fusion: None, rendered: 0,
        })
    }

    pub fn size(&self) -> Option<(usize, usize)> {
        self.first.as_ref().map(|p| (p.width, p.height))
    }

    pub fn orientation(&self) -> u16 {
        self.first.as_ref().map_or(1, |p| p.orientation)
    }

    pub fn fitted(&self) -> &[Fitted] {
        &self.fitted
    }

    pub fn blurred(&self) -> Vec<usize> {
        stack::blurred(&self.fitted)
    }

    /// The reference's camera, lens, settings, time and place.
    fn exif(&self, software: &str) -> Vec<u8> {
        metadata::rendered_exif(&self.exif, &format!("HDR: a stack of {} photos", self.frames.len()), software)
    }

    pub fn add(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (photo, exposure) = decode(bytes)?;
        let first = self.frames.is_empty();
        self.add_frame(photo, exposure)?;
        if first {
            self.exif = metadata::stack_exif(bytes, "", "");
        }
        Ok(())
    }

    fn add_frame(&mut self, mut photo: Developed, stops: Option<f64>) -> Result<(), String> {
        if self.rows > 0 {
            return Err("the stack is already being finished".into());
        }
        let (w, h) = (photo.image.width, photo.image.height);
        if w == 0 || h == 0 || self.size().is_some_and(|s| s != (w, h)) {
            return Err("the raw files are not all the same size".into());
        }
        if self.first.as_ref().is_some_and(|p| p.make != photo.make || p.model != photo.model) {
            return Err("the raw files are from different cameras".into());
        }
        let mut inside = vec![0..w; h];
        let mut fitted = Fitted::default();
        let mut transform = None;
        let noise = merge::noise(&photo.image);
        let mut reference = None;
        let mut preview = None;
        if self.first.is_none() {
            if self.line_up {
                let guide = guide_image(&photo.image);
                let r = Reference::new(Guide::new(&guide));
                let detail = Detail::new(&r, &guide);
                reference = Some((r, detail));
                fitted.detail = Some(1.0);
            }
            let look = Look::camera(photo.white_balance, photo.xyz_to_camera.as_ref(), 1.0);
            preview = Some(small(&photo.image, &look, 1600));
        } else if let Some((r, detail)) = &self.reference && r.sees_enough() {
            let fit = r.line_up(&Guide::new(&guide_image(&photo.image)), self.near.as_ref());
            if fit.verdict == Verdict::No {
                return Err(stack::DOES_NOT_FIT.into());
            }
            if !fit.still {
                let mut aligned = Rgb::new(w, h);
                let covered = cubic_rgb(&photo.image, &fit.transform, &mut aligned, |v| v as u16);
                photo.image = aligned;
                // The projected rectangle intersects each row in at most one interval.
                for (range, row) in inside.iter_mut().zip(covered.chunks_exact(w)) {
                    *range = row.iter().position(|&b| b).unwrap_or(w)..row.iter().rposition(|&b| b).map_or(w, |x| x + 1);
                }
            }
            transform = Some(fit.transform);
            fitted = Fitted {
                moved: fit.movement(w, h) as f32, alike: fit.alike,
                detail: detail.compare(&guide_image(&photo.image), &fit),
            };
        }
        let samples = merge::samples(&photo.image, &inside);
        let offset = self.frames.len() as u64 * (w * h * 6) as u64;
        self.file.write_at(bytes_of(&mut photo.image.data), offset).map_err(|e| format!("keeping the raw photo: {e}"))?;
        let exposure = if self.first.is_none() {
            self.stops = stops;
            self.samples = samples;
            self.reference = reference;
            self.preview = preview;
            self.first = Some(Camera {
                width: w, height: h, orientation: photo.orientation, make: photo.make, model: photo.model,
                white_balance: photo.white_balance, xyz_to_camera: photo.xyz_to_camera,
            });
            1.0
        } else {
            merge::exposure(&self.samples, &samples, stops.zip(self.stops).map(|(b, a)| b - a))
        };
        self.near = transform;
        self.frames.push(Frame { exposure, noise, inside, sharp: fitted.detail.unwrap_or(1.0).powi(4).clamp(0.05, 4.0) });
        self.fitted.push(fitted);
        Ok(())
    }

    /// Merge another strip, or render another exposure. Stop after merging for a linear DNG.
    /// Returns work done and total work, equal when ready.
    pub fn finish_step(&mut self, linear_only: bool) -> Result<(usize, usize), String> {
        let (w, h) = self.size().ok_or("there are no raw photos")?;
        let count = self.frames.len();
        if self.rows < h {
            self.reference = None;
            if self.linear.data.is_empty() {
                self.linear = Rgb::new(w, h);
            }
            let wb = self.first.as_ref().unwrap().white_balance;
            let y0 = self.rows;
            // Read overlapping strips so both the motion mask and the highlight handover
            // see exactly the same neighbours on either side of a strip boundary.
            let rows = ((128 << 20) / (count * w * 6)).saturating_sub(2 * merge::BORDER).max(1);
            let y1 = h.min(y0 + rows);
            let top = y0.saturating_sub(merge::BORDER);
            let end = (y1 + merge::BORDER).min(h);
            let strips = (0..count).into_par_iter().map(|i| {
                let mut strip = vec![0u16; (end - top) * w * 3];
                let offset = (i as u64 * h as u64 + top as u64) * (w * 6) as u64;
                self.file.read_at(bytes_of(&mut strip), offset).map_err(|e| format!("reading a raw photo: {e}"))?;
                Ok(strip)
            }).collect::<Result<Vec<_>, String>>()?;
            merge::strip(&mut self.linear.data[y0 * w * 3..y1 * w * 3], w, &self.frames, &strips, top, y0, wb);
            self.rows = y1;
        } else if !linear_only && self.rendered < count {
            let first = self.first.as_ref().unwrap();
            let look = Look::camera(first.white_balance, first.xyz_to_camera.as_ref(), self.frames[self.rendered].exposure);
            let image = render(&self.linear, &look);
            self.fusion.get_or_insert_with(|| Fusion::new(w, h)).add(&image, None, None);
            self.rendered += 1;
            if self.rendered == count {
                self.linear = Rgb::new(0, 0);
            }
        }
        Ok(if linear_only { (self.rows, h) } else { (self.rows * count + self.rendered * h, 2 * h * count) })
    }

    pub fn preview(&self, side: usize) -> Option<Rgb<u8>> {
        if let Some(f) = &self.fusion {
            let small = f.small(side);
            Some(stack::shrunk(small.width, small.height, side, |i| (small.data[i] as u64) << 8))
        } else if self.rows > 0 && self.rows == self.linear.height {
            let first = self.first.as_ref()?;
            Some(small(&self.linear, &Look::camera(first.white_balance, first.xyz_to_camera.as_ref(), 1.0), side))
        } else {
            self.preview.clone()
        }
    }

    pub fn result_u8(&self) -> Result<Rgb<u8>, String> {
        self.finished().map(Fusion::result_u8)
    }

    pub fn result_u16(&self) -> Result<Rgb<u16>, String> {
        self.finished().map(Fusion::result_u16)
    }

    fn finished(&self) -> Result<&Fusion, String> {
        self.fusion.as_ref().filter(|_| self.rendered == self.frames.len()).ok_or_else(|| "finish the raw stack first".into())
    }
}

/// The file is temporary and read on the same machine. All bit patterns are valid u16.
fn bytes_of(samples: &mut [u16]) -> &mut [u8] {
    // Safety: the byte slice has the same lifetime and byte extent as the exclusive slice.
    unsafe { std::slice::from_raw_parts_mut(samples.as_mut_ptr().cast(), std::mem::size_of_val(samples)) }
}

/// Register on camera RGB, before the colour matrix can clip highlights.
fn guide_image(image: &Rgb<u16>) -> Rgb<u8> {
    let curve: Vec<u8> = (0..=65535).map(|i| (srgb_curve(i as f32 / WHITE) * 255.0 + 0.5) as u8).collect();
    let data = image.data.par_iter().map(|&v| curve[v as usize]).collect();
    Rgb { width: image.width, height: image.height, data }
}

/// Reduce in linear light before applying the display curve, including for a DNG preview.
fn small<T: Copy + Into<f32> + Sync>(image: &Rgb<T>, look: &Look, side: usize) -> Rgb<u8> {
    let factor = image.width.max(image.height).div_ceil(side.max(1));
    let mut tiny = Rgb::new(image.width.div_ceil(factor), image.height.div_ceil(factor));
    tiny.data.par_chunks_mut(tiny.width * 3).enumerate().for_each(|(y, row)| {
        let y0 = y * factor;
        let y1 = (y0 + factor).min(image.height);
        for (x, p) in row.chunks_exact_mut(3).enumerate() {
            let x0 = x * factor;
            let x1 = (x0 + factor).min(image.width);
            for yy in y0..y1 {
                for src in image.row(yy)[x0 * 3..x1 * 3].chunks_exact(3) {
                    for c in 0..3 {
                        p[c] += src[c].into();
                    }
                }
            }
            p.iter_mut().for_each(|v| *v /= ((x1 - x0) * (y1 - y0)) as f32);
        }
    });
    render(&tiny, look)
}

fn render(image: &Rgb<f32>, look: &Look) -> Rgb<u8> {
    let curve: Vec<u8> = (0..=65535).map(|i| (srgb_curve(i as f32 / WHITE) * 255.0 + 0.5) as u8).collect();
    let mut m = look.matrix;
    for row in &mut m {
        for c in 0..3 {
            row[c] *= look.white_balance[c] * look.gain;
        }
    }
    let mut out = Rgb::new(image.width, image.height);
    out.data.par_chunks_mut(3 * 4096).zip(image.data.par_chunks(3 * 4096)).for_each(|(o, i)| {
        for (dst, src) in o.chunks_exact_mut(3).zip(i.chunks_exact(3)) {
            for c in 0..3 {
                let v = m[c][0] * src[0] + m[c][1] * src[1] + m[c][2] * src[2];
                dst[c] = curve[(v as u16) as usize];
            }
        }
    });
    out
}

#[cfg(test)]
mod tests;
