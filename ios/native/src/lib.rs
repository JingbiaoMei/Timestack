//! C interface for the Swift package. The app supplies HEIC pixels, the engine decodes JPEGs.
//! Safety for all exports: see Timestack.h. In particular handles must be live, and buffers
//! readable (writable and disjoint for NV12) for the stated lengths.

use std::ffi::{CStr, CString, c_char};
use std::fs::{File, write};
use std::io::{BufWriter, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::ptr;

use timestack_core::{decode, metadata, output, stack, video};
use timestack_core::image::Rgb;
use timestack_core::stack::{Mode, Stacker};
use timestack_core::video::{FrameMaker, Yuv420};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    data: *const u8,
    len: usize,
}

impl Bytes {
    unsafe fn get(&self) -> Result<&[u8], String> {
        if self.len == 0 {
            return Ok(&[]);
        }
        if self.data.is_null() || self.len > isize::MAX as usize {
            return Err("invalid buffer".into());
        }
        Ok(unsafe { std::slice::from_raw_parts(self.data, self.len) })
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Size {
    width: usize,
    height: usize,
}

#[repr(C)]
pub struct Info {
    size: Size,
    frames: usize,
    rows: usize,
}

pub struct Stack {
    engine: Stacker,
    checkpoint: PathBuf,
    video: Option<(FrameMaker, bool, Yuv420)>,
}

pub struct Photo {
    frame: Rgb<u8>,
    profile: Option<Vec<u8>>,
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_add(s: &mut Stack, photo: &Photo) -> Error {
    attempt(|| {
        s.engine.add(&photo.frame)?;
        if s.engine.frames() == 1 {
            s.engine.profile.clone_from(&photo.profile);
        }
        if let Some((maker, plain, current)) = &mut s.video {
            *current = if *plain { maker.frame(&photo.frame) } else { maker.frame(&s.engine) }.unwrap();
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_release(photo: *mut Photo) {
    if !photo.is_null() {
        drop(unsafe { Box::from_raw(photo) });
    }
}

fn string(s: String) -> *mut c_char {
    CString::new(s.replace('\0', " ")).unwrap().into_raw()
}

unsafe fn text<'a>(s: *const c_char) -> Result<&'a str, String> {
    if s.is_null() {
        return Err("no string".into());
    }
    unsafe { CStr::from_ptr(s) }.to_str().map_err(|e| e.to_string())
}

type Error = *mut c_char;

fn attempt(f: impl FnOnce() -> Result<(), String>) -> Error {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => ptr::null_mut(),
        Ok(Err(e)) => string(e),
        Err(_) => string("the engine could not process this photo".into()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_free(s: *mut c_char) {
    if !s.is_null() {
        drop(unsafe { CString::from_raw(s) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_max_median() -> usize {
    stack::MAX_FRAMES
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_open(out: *mut *mut Stack, mode: *const c_char, length: f32, line_up: bool,
                                directory: *const c_char, resume: bool, memory: usize) -> Error {
    attempt(|| {
        let dir = Path::new(unsafe { text(directory)? });
        let checkpoint = dir.join("stack.checkpoint");
        let mode = Mode::from_name(unsafe { text(mode)? }, length)?;
        let mut engine = if resume {
            let saved = Stacker::load(&checkpoint)?;
            if saved.mode() != mode || saved.line_up() != line_up {
                return Err("different checkpoint".into());
            }
            saved
        } else {
            let mut s = Stacker::new(mode);
            s.set_line_up(line_up);
            s
        };
        engine.set_frame_dir(dir);
        engine.set_decode_memory(memory);
        unsafe { *out = Box::into_raw(Box::new(Stack { engine, checkpoint, video: None })) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_close(s: *mut Stack) {
    if !s.is_null() {
        drop(unsafe { Box::from_raw(s) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_info(s: &Stack) -> Info {
    let (width, height) = s.engine.size().unwrap_or_default();
    Info { size: Size { width, height }, frames: s.engine.frames(), rows: s.engine.finishing().0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_note(s: &Stack) -> *mut c_char {
    string(s.engine.note.to_string())
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_blurred(s: &Stack) -> *mut c_char {
    string(serde_json::json!(s.engine.blurred()).to_string())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_checkpoint(s: &mut Stack, note: *const c_char) -> Error {
    attempt(|| {
        s.engine.note = serde_json::from_str(unsafe { text(note)? }).map_err(|e| e.to_string())?;
        s.engine.save(&s.checkpoint)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_memory(s: &mut Stack, bytes: usize) {
    s.engine.set_decode_memory(bytes);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_exposure(header: Bytes) -> f64 {
    metadata::exposure(unsafe { header.get() }.unwrap_or_default()).unwrap_or(f64::NAN)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_orientation(header: Bytes) -> u16 {
    metadata::orientation(unsafe { header.get() }.unwrap_or_default())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_middle(exposures: *const f64, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let values = unsafe { std::slice::from_raw_parts(exposures, count) };
    stack::middle_exposure(&values.iter().map(|&v| v.is_finite().then_some(v)).collect::<Vec<_>>())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_jpeg(out: &mut *mut Photo, bytes: Bytes) -> Error {
    attempt(|| {
        let jpeg = unsafe { bytes.get()? };
        let frame = decode::decode_jpeg(jpeg)?;
        *out = Box::into_raw(Box::new(Photo { frame, profile: metadata::photo_profile(jpeg) }));
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_rgba(out: &mut *mut Photo, size: Size, pixels: Bytes, icc: Bytes) -> Error {
    attempt(|| {
        let Size { width, height } = size;
        let (rgba, profile) = unsafe { (pixels.get()?, icc.get()?) };
        if rgba.is_empty() || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(rgba.len()) {
            return Err("wrong size for RGBA".into());
        }
        let mut data = Vec::with_capacity(rgba.len() / 4 * 3);
        for pixel in rgba.chunks_exact(4) {
            data.extend_from_slice(&pixel[..3]);
        }
        let frame = Rgb { width, height, data };
        let profile = (!profile.is_empty()).then(|| profile.to_vec());
        *out = Box::into_raw(Box::new(Photo { frame, profile }));
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_finish_step(s: &mut Stack) -> Error {
    attempt(|| s.engine.finish_step().map(|_| ()))
}

fn exif(header: &[u8], description: &str) -> Vec<u8> {
    metadata::stack_exif(header, description, &format!("Timestack {}", timestack_core::version()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_preview(s: &mut Stack, path: *const c_char, header: Bytes) -> Error {
    attempt(|| {
        let small = s.engine.preview(1600).ok_or("nothing stacked")?;
        let exif = exif(unsafe { header.get()? }, "");
        let bytes = output::encode_jpeg(&small, 90, s.engine.profile.as_deref(), Some(&exif))?;
        write(unsafe { text(path)? }, bytes).map_err(|e| e.to_string())
    })
}

// At export the pixels are already in memory. Put them in tile order for the viewer so
// even a corner of a 60 MP TIFF takes a single short read. Edge tiles have no padding.
fn tiles<T: Copy>(dir: &Path, image: &Rgb<T>, sample: impl Fn(T) -> u8) -> std::io::Result<()> {
    const SIDE: usize = 512;
    let mut out = BufWriter::with_capacity(1 << 20, File::create(dir.join("tiles.rgb"))?);
    let mut line = Vec::with_capacity(SIDE * 3);
    for top in (0..image.height).step_by(SIDE) {
        for left in (0..image.width).step_by(SIDE) {
            for y in top..image.height.min(top + SIDE) {
                line.clear();
                line.extend(image.row(y)[3 * left..3 * image.width.min(left + SIDE)].iter().copied().map(&sample));
                out.write_all(&line)?;
            }
        }
    }
    out.flush()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_write(s: &mut Stack, directory: *const c_char, filename: *const c_char,
                                 tiff: bool, header: Bytes, description: *const c_char) -> Error {
    attempt(|| {
        let (dir, filename, header) = unsafe { (Path::new(text(directory)?), text(filename)?, header.get()?) };
        let path = dir.join(filename);
        let profile = s.engine.profile.as_deref();
        if let Some(icc) = profile {
            write(dir.join("colour.icc"), icc).map_err(|e| e.to_string())?;
        }
        if tiff {
            let result = s.engine.result_u16()?;
            output::write_tiff16(&result, &path, metadata::orientation(header), profile)?;
            tiles(dir, &result, |x| ((x as u32 + 128) / 257) as u8)
        } else {
            let exif = exif(header, unsafe { text(description)? });
            let bytes = output::encode_jpeg(&s.engine.result_u8()?, 95, profile, Some(&exif))?;
            write(path, &bytes).map_err(|e| e.to_string())?;
            // Show exactly what a reader of the finished JPEG gets.
            tiles(dir, &decode::decode_jpeg(&bytes)?, |x| x)
        }.map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_video_size(s: &Stack, short_side: usize) -> Size {
    let (width, height) = s.engine.size().and_then(|(w,h)| video::video_size(w,h,short_side)).unwrap_or_default();
    Size { width, height }
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_start_video(s: &mut Stack, size: Size, plain: bool) -> Error {
    attempt(|| {
        let (w, h) = s.engine.size().ok_or("nothing stacked")?;
        if s.engine.frames() != 1 || size.width > w || size.height > h {
            return Err("start the video after the first photo, at most its size".into());
        }
        let maker = FrameMaker::new(w, h, size.width, size.height)?.with_profile(s.engine.profile.as_deref());
        let first = maker.frame(&s.engine).ok_or("no frame")?;
        s.video = Some((maker, plain, first));
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn ts_stop_video(s: &mut Stack) {
    s.video = None;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_nv12(s: &mut Stack, y: *mut u8, ys: usize, yn: usize,
                                uv: *mut u8, uvs: usize, uvn: usize) -> Error {
    attempt(|| {
        let (_, _, frame) = s.video.as_ref().ok_or("no video frame")?;
        let (w, h) = (frame.width, frame.height);
        let valid = |p: *mut u8, stride: usize, n: usize, rows: usize| {
            !p.is_null() && stride >= w && n <= isize::MAX as usize && stride.checked_mul(rows).is_some_and(|len| len <= n)
        };
        if !valid(y, ys, yn, h) || !valid(uv, uvs, uvn, h/2) {
            return Err("the video buffer is too small".into());
        }
        for (src, dst) in frame.y.chunks_exact(w).zip(unsafe { std::slice::from_raw_parts_mut(y, yn) }.chunks_exact_mut(ys)) {
            dst[..w].copy_from_slice(src);
        }
        for (row, dst) in unsafe { std::slice::from_raw_parts_mut(uv, uvn) }.chunks_exact_mut(uvs).take(h/2).enumerate() {
            for (col, pair) in dst[..w].chunks_exact_mut(2).enumerate() {
                let i = row * (w/2) + col;
                pair.copy_from_slice(&[frame.u[i], frame.v[i]]);
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(data: &[u8]) -> Bytes {
        Bytes { data: data.as_ptr(), len: data.len() }
    }

    fn check(err: Error) {
        if !err.is_null() {
            panic!("{:?}", unsafe { CString::from_raw(err) });
        }
    }

    #[test]
    fn all_modes_match_core_after_resume() {
        let dir = std::env::temp_dir().join(format!("ios-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let folder = CString::new(dir.to_str().unwrap()).unwrap();
        for name in ["lighten", "comet", "mean", "median", "darken", "hdr", "latest"] {
            let mode = Mode::from_name(name, 19.0).unwrap();
            let mut reference = Stacker::new(mode);
            reference.set_frame_dir(&dir);
            reference.set_line_up(mode.can_line_up());
            let name = CString::new(name).unwrap();
            let mut handle = ptr::null_mut();
            unsafe {
                let open = |out, resume| ts_open(out, name.as_ptr(), 19.0, mode.can_line_up(), folder.as_ptr(), resume, 4000);
                check(open(&mut handle, false));
                for i in 0..5 {
                    let mut image = Rgb::new(120, 83);
                    for (j, v) in image.data.iter_mut().enumerate() {
                        *v = (j*7 + i*13) as u8;
                    }
                    let data = output::encode_jpeg(&image, 94, None, None).unwrap();
                    reference.add_jpegs(std::slice::from_ref(&data))[0].as_ref().unwrap();
                    let mut photo = ptr::null_mut();
                    check(ts_jpeg(&mut photo, bytes(&data)));
                    check(ts_add(&mut *handle, &*photo));
                    ts_release(photo);
                    if i == 2 {
                        check(ts_checkpoint(&mut *handle, c"3".as_ptr()));
                        ts_close(handle);
                        check(open(&mut handle, true));
                        assert_eq!(CString::from_raw(ts_note(&*handle)).as_bytes(), b"3");
                    }
                }
                while ts_info(&*handle).rows < 83 {
                    check(ts_finish_step(&mut *handle));
                }
                for tiff in [false, true] {
                    check(ts_write(&mut *handle, folder.as_ptr(), c"out".as_ptr(), tiff, bytes(&[]), c"test".as_ptr()));
                    let actual = std::fs::read(dir.join("tiles.rgb")).unwrap();
                    if tiff {
                        let expected: Vec<_> = reference.result_u16().unwrap().data.iter().map(|&v| ((v as u32+128)/257) as u8).collect();
                        assert_eq!(actual, expected);
                    } else {
                        let expected = output::encode_jpeg(&reference.result_u8().unwrap(), 95, None, None).unwrap();
                        assert_eq!(actual, decode::decode_jpeg(&expected).unwrap().data);
                    }
                }
                ts_close(handle);
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rgba_and_padded_video() {
        let mut handle = ptr::null_mut();
        let size = Size { width: 32, height: 24 };
        unsafe {
            check(ts_open(&mut handle, c"latest".as_ptr(), 30.0, false, c".".as_ptr(), false, 1000));
            let s = &mut *handle;
            let mut photo = ptr::null_mut();
            ts_free(ts_rgba(&mut photo, size, bytes(&[1]), bytes(&[])));
            assert!(photo.is_null());
            assert_eq!(ts_info(s).frames, 0);
            let pixels = [17, 81, 249, 255].repeat(32*24);
            check(ts_rgba(&mut photo, size, bytes(&pixels), bytes(&[])));
            check(ts_add(s, &*photo));
            ts_release(photo);
            check(ts_start_video(s, size, true));
            let (mut y, mut uv) = ([0; 48*24], [0; 48*12]);
            let short = ts_nv12(s, y.as_mut_ptr(), 48, 10, uv.as_mut_ptr(), 48, uv.len());
            assert!(!short.is_null());
            ts_free(short);
            check(ts_nv12(s, y.as_mut_ptr(), 48, y.len(), uv.as_mut_ptr(), 48, uv.len()));
            let expected = FrameMaker::new(32,24,32,24).unwrap().frame(&Rgb { width: 32, height: 24, data: [17,81,249].repeat(32*24) }).unwrap();
            assert_eq!(&y[48..80], &expected.y[..32]);
            assert_eq!(&uv[48..50], &[expected.u[0], expected.v[0]]);
            assert_eq!(&uv[32..48], &[0;16]);
            ts_close(handle);
        }
    }
}
