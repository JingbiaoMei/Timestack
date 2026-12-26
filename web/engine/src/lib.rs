//! The engine for web pages, as WebAssembly with a plain C interface: numbers and pointers only, so the
//! page needs no generated glue. `web/js/engine.js` wraps it.
//!
//! Each worker of the page has an instance of its own, used from one thread: decoders turn JPEGs into
//! pixels ([`decode`]), and one stacker adds them in order and saves the result. A result (pixels, a
//! file, a video frame) is left in the output buffer ([`out_ptr`], [`out_len`]) until the next call that
//! makes one. Photos taken by hand are lined up by the decoders too ([`line_up`]), once the stacker has
//! the first one. Calls that can fail return 0 and leave the reason in [`error_ptr`], [`error_len`].

use std::cell::RefCell;
use std::io::Cursor;
use std::path::Path;

use timestack_core::decode::decode_jpeg;
use timestack_core::image::Rgb;
use timestack_core::metadata;
use timestack_core::output::{encode_jpeg, tiff16_to};
use timestack_core::profile::ToSrgb;
use timestack_core::stack::{Aligner, Lined, Mode, Noise, Stacker, compare_strip, middle_exposure};
use timestack_core::video::{self, FrameMaker};

#[derive(Default)]
struct State {
    stacker: Option<Stacker>,
    /// The frame being filled in by the page, then the last one added.
    frame: Option<Rgb<u8>>,
    /// The first photo's file, for the details its result carries over.
    first: Vec<u8>,
    /// From the photos' colours to sRGB, for the page's canvas; `None` if they are sRGB.
    to_srgb: Option<ToSrgb>,
    video: Option<FrameMaker>,
    /// In a decoder: what lines up its photos.
    aligner: Option<Aligner>,
    out: Vec<u8>,
    /// What [`line_up`] made beside the pixels.
    extra: Vec<u8>,
    out_size: (usize, usize),
    error: String,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    /// Set by a panic, when [`STATE`] may be in use. The page reads it after the call has trapped.
    static PANIC: RefCell<String> = RefCell::default();
}

/// Runs `f`; 1, or 0 with the reason kept.
fn run(f: impl FnOnce(&mut State) -> Result<(), String>) -> u32 {
    STATE.with_borrow_mut(|s| match f(s) {
        Ok(()) => 1,
        Err(e) => {
            s.error = e;
            0
        }
    })
}

/// Takes back a buffer from [`alloc`] that the page has filled.
///
/// # Safety
/// `ptr` and `len` must come from [`alloc`], and be handed over only once.
unsafe fn taken(ptr: *mut u8, len: usize) -> Vec<u8> {
    if len == 0 { Vec::new() } else { unsafe { Vec::from_raw_parts(ptr, len, len) } }
}

/// To call once, before anything else: keeps the reason for a crash where the page can read it.
#[unsafe(no_mangle)]
pub extern "C" fn init() {
    std::panic::set_hook(Box::new(|info| PANIC.with_borrow_mut(|p| *p = info.to_string())));
}

/// A buffer of `len` bytes for the page to fill, and hand to one of the calls that take one.
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut buffer = vec![0u8; len].into_boxed_slice();
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    ptr
}

#[unsafe(no_mangle)]
pub extern "C" fn error_ptr() -> *const u8 {
    if PANIC.with_borrow(|p| !p.is_empty()) { PANIC.with_borrow(|p| p.as_ptr()) } else { STATE.with_borrow(|s| s.error.as_ptr()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn error_len() -> usize {
    if PANIC.with_borrow(|p| !p.is_empty()) { PANIC.with_borrow(|p| p.len()) } else { STATE.with_borrow(|s| s.error.len()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn out_ptr() -> *const u8 {
    STATE.with_borrow(|s| s.out.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn out_len() -> usize {
    STATE.with_borrow(|s| s.out.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn out_width() -> usize {
    STATE.with_borrow(|s| s.out_size.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn out_height() -> usize {
    STATE.with_borrow(|s| s.out_size.1)
}

/// Frees the output buffer.
#[unsafe(no_mangle)]
pub extern "C" fn out_free() {
    STATE.with_borrow_mut(|s| s.out = Vec::new());
}

#[unsafe(no_mangle)]
pub extern "C" fn extra_ptr() -> *const u8 {
    STATE.with_borrow(|s| s.extra.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn extra_len() -> usize {
    STATE.with_borrow(|s| s.extra.len())
}

/// How much light a photo got, in stops, or NaN if it does not say. The first 256 KB of its file are
/// enough.
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn exposure(ptr: *mut u8, len: usize) -> f64 {
    metadata::exposure(&unsafe { taken(ptr, len) }).unwrap_or(f64::NAN)
}

/// Which photo of a set the others are lined up on, given their exposures (64-bit numbers, NaN for one
/// that is unknown).
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn middle(ptr: *mut u8, len: usize) -> usize {
    let bytes = unsafe { taken(ptr, len) };
    let exposures: Vec<Option<f64>> = bytes.as_chunks::<8>().0.iter().map(|&b| Some(f64::from_le_bytes(b)).filter(|e| e.is_finite())).collect();
    middle_exposure(&exposures)
}

/// In a decoder: takes what [`stack_aligner`] made, to line up photos with.
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn aligner(ptr: *mut u8, len: usize) -> u32 {
    let bytes = unsafe { taken(ptr, len) };
    run(|s| {
        s.aligner = Some(Aligner::from_bytes(&bytes)?);
        Ok(())
    })
}

/// Lines up the photo just decoded: the output is then its pixels in their new place, and beside it
/// ([`extra_ptr`], [`extra_len`]) is what [`stack_add_lined`] takes. Fails if the photo does not fit.
#[unsafe(no_mangle)]
pub extern "C" fn line_up() -> u32 {
    run(|s| {
        let (width, height) = s.out_size;
        let photo = Rgb { width, height, data: std::mem::take(&mut s.out) };
        let lined = s.aligner.as_mut().ok_or("nothing to line up on")?.line_up(&photo, None)?;
        s.extra = lined.to_bytes();
        s.out = lined.frame.unwrap_or(photo).data;
        Ok(())
    })
}

/// Decodes a JPEG file. The output is its pixels, RGB.
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn decode(ptr: *mut u8, len: usize) -> u32 {
    let file = unsafe { taken(ptr, len) };
    run(|s| {
        s.out = Vec::new();
        let image = decode_jpeg(&file)?;
        s.out_size = (image.width, image.height);
        s.out = image.data;
        Ok(())
    })
}

/// Starts a new stack. `mode` is a [`Mode`]'s name; `length` is for comet trails. `memory` is how many
/// bytes finishing a stack without passers-by may use at a time. `line_up` is 1 to line up the photos.
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stack_new(mode: *mut u8, mode_len: usize, length: f32, memory: usize, line_up: u32) -> u32 {
    let mode = unsafe { taken(mode, mode_len) };
    run(|s| {
        *s = State::default();
        let mut stacker = Stacker::new(Mode::from_name(&String::from_utf8_lossy(&mode), length)?);
        stacker.set_decode_memory(memory);
        stacker.set_line_up(line_up != 0);
        // Unused in a page, where asking for the usual temporary folder would crash.
        if cfg!(target_arch = "wasm32") {
            stacker.set_frame_dir(Path::new(""));
        }
        s.stacker = Some(stacker);
        Ok(())
    })
}

/// Where to put the next frame's pixels: `width` x `height` x 3 bytes.
#[unsafe(no_mangle)]
pub extern "C" fn frame(width: usize, height: usize) -> *mut u8 {
    STATE.with_borrow_mut(|s| {
        if s.frame.as_ref().is_none_or(|f| (f.width, f.height) != (width, height)) {
            s.frame = None;
            s.frame = Some(Rgb::new(width, height));
        }
        s.frame.as_mut().map_or(std::ptr::null_mut(), |f| f.data.as_mut_ptr())
    })
}

/// Adds the frame put where [`frame`] said.
#[unsafe(no_mangle)]
pub extern "C" fn stack_add() -> u32 {
    run(|s| {
        let (stacker, frame) = (s.stacker.as_mut().ok_or("no stack")?, s.frame.as_ref().ok_or("no frame")?);
        stacker.add(frame)
    })
}

/// The output is what decoders line up the next photos with ([`aligner`]); empty if they are not.
#[unsafe(no_mangle)]
pub extern "C" fn stack_aligner() -> u32 {
    run(|s| {
        s.out = s.stacker.as_ref().and_then(|st| st.aligner()).map(Aligner::to_bytes).unwrap_or_default();
        Ok(())
    })
}

/// Adds the frame put where [`frame`] said, lined up by a decoder; the buffer is what that left beside it.
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stack_add_lined(ptr: *mut u8, len: usize) -> u32 {
    let extra = unsafe { taken(ptr, len) };
    run(|s| {
        let stacker = s.stacker.as_mut().ok_or("no stack")?;
        let mut lined = Lined::from_bytes(s.frame.take().ok_or("no frame")?, &extra)?;
        let added = stacker.add_lined(&lined);
        s.frame = lined.frame.take();
        added
    })
}

/// The output is a list of the photos blurred by camera shake (HDR): their numbers among those added,
/// from 0, 32 bits each.
#[unsafe(no_mangle)]
pub extern "C" fn stack_blurred() -> u32 {
    run(|s| {
        s.out = s.stacker.as_ref().map(|st| st.blurred()).unwrap_or_default().iter().flat_map(|&i| (i as u32).to_le_bytes()).collect();
        Ok(())
    })
}

/// Takes the file of the first photo added, for its colour profile and details. Returns its
/// orientation (EXIF, 1 to 8).
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stack_first(ptr: *mut u8, len: usize) -> u32 {
    let file = unsafe { taken(ptr, len) };
    STATE.with_borrow_mut(|s| {
        if let Some(stacker) = &mut s.stacker {
            stacker.profile = metadata::photo_profile(&file);
            s.to_srgb = stacker.profile.as_deref().and_then(ToSrgb::new);
        }
        s.first = file;
        metadata::orientation(&s.first) as u32
    })
}

/// Finishes the next strip of a stack without passers-by. Returns how much is finished, from 0 to 1
/// (at once for other stacks), or -1 if it failed.
#[unsafe(no_mangle)]
pub extern "C" fn stack_finish_step() -> f64 {
    let mut done = -1.0;
    run(|s| {
        let (rows, of) = s.stacker.as_mut().ok_or("no stack")?.finish_step()?;
        done = rows as f64 / of.max(1) as f64;
        Ok(())
    });
    done
}

/// The output is rows `y0..y1` of every frame of a stack without passers-by, and how noisy the frames
/// are: what [`compare`] takes, in another worker.
#[unsafe(no_mangle)]
pub extern "C" fn stack_strip(y0: usize, y1: usize) -> u32 {
    run(|s| {
        let (mut data, noise) = s.stacker.as_ref().ok_or("no stack")?.strip(y0, y1)?;
        data.extend(noise.to_array().iter().flat_map(|v| v.to_le_bytes()));
        s.out = data;
        Ok(())
    })
}

/// Compares the frames' rows from [`stack_strip`]. The output is the finished rows, 16-bit.
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn compare(ptr: *mut u8, len: usize, frames: usize) -> u32 {
    let strip = unsafe { taken(ptr, len) };
    run(|s| {
        let (data, noise) = strip.split_last_chunk::<24>().ok_or("no strip")?;
        let mut numbers = [0f32; 6];
        numbers.iter_mut().zip(noise.chunks_exact(4)).for_each(|(n, b)| *n = f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        s.out = compare_strip(data, frames, &Noise::from_array(numbers))?.iter().flat_map(|v| v.to_le_bytes()).collect();
        Ok(())
    })
}

/// Takes the next finished rows, from [`compare`], from the top of the picture down.
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stack_finish_rows(ptr: *mut u8, len: usize) -> u32 {
    let rows = unsafe { taken(ptr, len) };
    run(|s| {
        let rows: Vec<u16> = rows.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        s.stacker.as_mut().ok_or("no stack")?.finish_rows(&rows).map(|_| ())
    })
}

/// The output is a small copy of the stack so far, at most `max_side` pixels on its longer side: RGBA,
/// in sRGB.
#[unsafe(no_mangle)]
pub extern "C" fn stack_preview(max_side: usize) -> u32 {
    run(|s| {
        let mut image = s.stacker.as_ref().and_then(|st| st.preview(max_side)).ok_or("nothing stacked yet")?;
        if let Some(to_srgb) = &s.to_srgb {
            to_srgb.apply_to_u8(&mut image.data);
        }
        s.out_size = (image.width, image.height);
        s.out = image.data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
        Ok(())
    })
}

/// The output is the finished picture as a file: a JPEG at `quality` with the first photo's details
/// and `description` (ASCII), or a 16-bit TIFF if `quality` is 0.
///
/// # Safety
/// The buffer must come from [`alloc`]; it is taken.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stack_save(quality: u32, description: *mut u8, description_len: usize) -> u32 {
    let description = unsafe { taken(description, description_len) };
    run(|s| {
        s.out = Vec::new();
        let stacker = s.stacker.as_ref().ok_or("no stack")?;
        let profile = stacker.profile.as_deref();
        s.out = if quality == 0 {
            let mut file = Cursor::new(Vec::new());
            tiff16_to(&mut file, &stacker.result_u16()?, metadata::orientation(&s.first), profile)?;
            file.into_inner()
        } else {
            let software = format!("Timestack {} (web)", timestack_core::version());
            let exif = metadata::stack_exif(&s.first, &String::from_utf8_lossy(&description), &software);
            encode_jpeg(&stacker.result_u8()?, quality.min(100) as u8, profile, Some(&exif))?
        };
        Ok(())
    })
}

/// The size of a video of photos of `width` x `height`, its shorter side at most `short_side`: the
/// width times 65536, plus the height. 0 if the photos are too small.
#[unsafe(no_mangle)]
pub extern "C" fn video_size(width: usize, height: usize, short_side: usize) -> u32 {
    video::video_size(width, height, short_side).map_or(0, |(w, h)| (w as u32) << 16 | h as u32)
}

/// Prepares to make video frames of `width` x `height`, once a photo is in.
#[unsafe(no_mangle)]
pub extern "C" fn video_start(width: usize, height: usize) -> u32 {
    run(|s| {
        let stacker = s.stacker.as_ref().ok_or("no stack")?;
        let (w, h) = stacker.size().ok_or("no photo yet")?;
        s.video = Some(FrameMaker::new(w, h, width, height)?.with_profile(stacker.profile.as_deref()));
        Ok(())
    })
}

/// The output is a video frame of the last photo (if `plain`) or of the stack so far: YUV 4:2:0, the
/// Y, U and V planes one after another (BT.709, limited range).
#[unsafe(no_mangle)]
pub extern "C" fn video_frame(plain: u32) -> u32 {
    run(|s| {
        let maker = s.video.as_ref().ok_or("no video")?;
        let made = if plain != 0 { s.frame.as_ref().and_then(|f| maker.frame(f)) } else { s.stacker.as_ref().and_then(|st| maker.frame(st)) };
        let yuv = made.ok_or("the photo's size does not fit the video")?;
        s.out_size = (yuv.width, yuv.height);
        s.out.clear();
        s.out.extend_from_slice(&yuv.y);
        s.out.extend_from_slice(&yuv.u);
        s.out.extend_from_slice(&yuv.v);
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use timestack_core::profile::adobe_rgb;

    fn hand_over(bytes: &[u8]) -> (*mut u8, usize) {
        let ptr = alloc(bytes.len());
        // Safety: `alloc` gave this many bytes.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len()) };
        (ptr, bytes.len())
    }

    fn output() -> Vec<u8> {
        STATE.with_borrow(|s| s.out.clone())
    }

    fn error() -> String {
        STATE.with_borrow(|s| s.error.clone())
    }

    fn photo(level: u8) -> Vec<u8> {
        encode_jpeg(&Rgb { width: 64, height: 48, data: vec![level; 64 * 48 * 3] }, 95, None, None).unwrap()
    }

    /// The same green, as an Adobe RGB photo has it.
    fn green() -> Vec<u8> {
        encode_jpeg(&Rgb { width: 64, height: 48, data: [120, 200, 100].repeat(64 * 48) }, 95, Some(&adobe_rgb()), None).unwrap()
    }

    /// Decodes and adds a photo, as the page does (there, in two workers).
    fn add(file: &[u8]) -> u32 {
        let (ptr, len) = hand_over(file);
        if unsafe { decode(ptr, len) } == 0 {
            return 0;
        }
        let (pixels, w, h) = (output(), out_width(), out_height());
        let to = frame(w, h);
        unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), to, pixels.len()) };
        stack_add()
    }

    fn start(mode: &str) -> u32 {
        let (ptr, len) = hand_over(mode.as_bytes());
        unsafe { stack_new(ptr, len, 10.0, 1 << 20, 0) }
    }

    #[test]
    fn a_stack_from_files_to_file() {
        for (mode, level) in [("lighten", 200), ("darken", 40), ("mean", 120), ("median", 120)] {
            assert_eq!(start(mode), 1);
            for v in [40, 120, 200] {
                assert_eq!(add(&photo(v)), 1, "{}", error());
            }
            assert_eq!(add(b"not a photo"), 0);
            assert!(error().contains("JPEG"));
            let (ptr, len) = hand_over(&photo(40));
            assert_eq!(unsafe { stack_first(ptr, len) }, 1);
            if mode == "median" {
                // As the page does it: a strip at a time, compared by other workers.
                for y in (0..48).step_by(20) {
                    assert_eq!(stack_strip(y, (y + 20).min(48)), 1, "{}", error());
                    let (ptr, len) = hand_over(&output());
                    assert_eq!(unsafe { compare(ptr, len, 3) }, 1, "{}", error());
                    let (ptr, len) = hand_over(&output());
                    assert_eq!(unsafe { stack_finish_rows(ptr, len) }, 1, "{}", error());
                }
            }
            assert_eq!(stack_finish_step(), 1.0);
            let (ptr, len) = hand_over(b"a stack of 3 photos");
            assert_eq!(unsafe { stack_save(95, ptr, len) }, 1, "{}", error());
            let file = output();
            assert_eq!(metadata::icc_profile(&file), None);
            let back = decode_jpeg(&file).unwrap();
            assert!(back.data.iter().all(|&v| (v as i32 - level).abs() <= 1), "{mode}: {}", back.data[0]);
            assert_eq!(stack_preview(32), 1);
            assert_eq!((out_width(), out_height(), out_len()), (32, 24, 32 * 24 * 4));
            assert_eq!(unsafe { stack_save(0, std::ptr::null_mut(), 0) }, 1);
            assert_eq!(&output()[..4], b"II\x2a\0");
        }
    }

    #[test]
    fn video_frames_of_the_stack_and_the_photo() {
        assert_eq!(start("lighten"), 1);
        assert_eq!(add(&photo(200)), 1);
        assert_eq!(add(&photo(40)), 1);
        let size = video_size(64, 48, 1080);
        assert_eq!((size >> 16, size & 0xFFFF), (64, 48));
        assert_eq!(video_start(64, 48), 1);
        assert_eq!(video_frame(0), 1);
        let bright = output();
        assert_eq!(bright.len(), 64 * 48 * 3 / 2);
        assert_eq!(video_frame(1), 1);
        assert!(output()[0] < bright[0], "the plain frame shows the last photo");
        assert_eq!(video_size(10, 10, 1080), 0);
    }

    #[test]
    fn other_colours_are_kept_or_converted() {
        assert_eq!(start("lighten"), 1);
        assert_eq!(add(&green()), 1);
        let (ptr, len) = hand_over(&green());
        assert_eq!(unsafe { stack_first(ptr, len) }, 1);
        // The picture keeps them, with their profile...
        assert_eq!(unsafe { stack_save(95, std::ptr::null_mut(), 0) }, 1);
        assert_eq!(metadata::icc_profile(&output()).unwrap(), adobe_rgb());
        assert!((decode_jpeg(&output()).unwrap().data[0] as i32 - 120).abs() <= 2);
        // ...and what the page shows and the video are sRGB: (51, 201, 92), says LittleCMS.
        assert_eq!(stack_preview(32), 1);
        let shown = output();
        assert!(shown[..4].iter().zip([51, 201, 92, 255]).all(|(&a, b)| (a as i32 - b).abs() <= 6), "{:?}", &shown[..4]);
        assert_eq!(video_start(64, 48), 1);
        for plain in [0, 1] {
            assert_eq!(video_frame(plain), 1);
            let frame = output();
            let (y, u, v) = (frame[0] as f32 - 16.0, frame[64 * 48] as f32 - 128.0, frame[64 * 48 * 5 / 4] as f32 - 128.0);
            let red = y * 1.164 + v * 1.793;
            assert!((red - 51.0).abs() < 8.0, "red {red} from {y} {u} {v}");
        }
    }

    /// A pattern with plenty to line up on, moved by some pixels.
    fn scene(dx: usize, stops: f32, seed: usize) -> Vec<u8> {
        let (w, h) = (640, 480);
        let block = |x: usize, y: usize| (x * 7919 + y * 104_729 + seed * 31 + (x * y) % 97 * 541) % 251;
        let level = |x: usize, y: usize| (((40 + block((x + dx) / 24, y / 24) / 2) as f32) * 2f32.powf(stops / 2.2)).min(255.0) as u8;
        encode_jpeg(&Rgb { width: w, height: h, data: (0..w * h).flat_map(|i| [level(i % w, i / w); 3]).collect() }, 95, None, None).unwrap()
    }

    #[test]
    fn photos_are_lined_up_by_decoders() {
        for mode in ["mean", "hdr"] {
            let (ptr, len) = hand_over(mode.as_bytes());
            assert_eq!(unsafe { stack_new(ptr, len, 10.0, 1 << 20, 1) }, 1);
            assert_eq!(add(&scene(0, 0.0, 1)), 1, "{}", error());
            assert_eq!(stack_aligner(), 1);
            let (ptr, len) = hand_over(&output());
            assert_eq!(unsafe { aligner(ptr, len) }, 1, "{}", error());
            for (dx, stops) in [(6, -1.0), (3, 0.8)] {
                let (ptr, len) = hand_over(&scene(dx, stops, 1));
                assert_eq!(unsafe { decode(ptr, len) }, 1);
                assert_eq!(line_up(), 1, "{}", error());
                let (pixels, extra) = (output(), STATE.with_borrow(|s| s.extra.clone()));
                let to = frame(640, 480);
                unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), to, pixels.len()) };
                let (ptr, len) = hand_over(&extra);
                assert_eq!(unsafe { stack_add_lined(ptr, len) }, 1, "{}", error());
            }
            let moved: Vec<f32> = STATE.with_borrow(|s| s.stacker.as_ref().unwrap().fitted().iter().map(|f| f.moved).collect());
            assert!((moved[1] - 6.0).abs() < 0.5 && (moved[2] - 3.0).abs() < 0.5, "{moved:?}");
            assert_eq!(stack_blurred(), 1);
            assert_eq!(out_len(), 0);
            // Something else is refused, by the decoder.
            let (ptr, len) = hand_over(&scene(0, 0.0, 77));
            assert_eq!(unsafe { decode(ptr, len) }, 1);
            assert_eq!(line_up(), 0);
            assert!(error().contains("does not fit"), "{}", error());
        }
    }

    #[test]
    fn the_middle_exposure_is_found() {
        let (ptr, len) = hand_over(&photo(9));
        assert!(unsafe { exposure(ptr, len) }.is_nan());
        let ask = |all: [f64; 3]| {
            let (ptr, len) = hand_over(&all.map(f64::to_le_bytes).concat());
            unsafe { middle(ptr, len) }
        };
        assert_eq!((ask([-2.0, 2.0, 0.0]), ask([-2.0, f64::NAN, 0.0])), (2, 0));
    }

    #[test]
    fn mistakes_are_explained() {
        assert_eq!(start("sideways"), 0);
        assert!(error().contains("sideways"));
        assert_eq!(start("lighten"), 1);
        assert_eq!(stack_preview(100), 0);
        assert_eq!(video_start(64, 48), 0);
        assert_eq!(add(&photo(1)), 1);
        frame(10, 10);
        assert_eq!(stack_add(), 0);
        assert!(error().contains("not the size"));
    }
}
