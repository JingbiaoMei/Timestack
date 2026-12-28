//! Writing results: JPEG to view and share, 16-bit TIFF to edit further.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use flate2::write::ZlibEncoder;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use rayon::prelude::*;

use crate::image::Rgb;

/// Saves `img` as a JPEG: see [`encode_jpeg`].
pub fn write_jpeg(img: &Rgb<u8>, path: &Path, quality: u8, profile: Option<&[u8]>) -> Result<(), String> {
    let bytes = encode_jpeg(img, quality, profile, None)?;
    std::fs::write(path, &bytes).map_err(|e| format!("saving the JPEG: {e}"))
}

/// `img` as a JPEG at `quality` (1 to 100), with full-resolution colour (4:4:4), so thin coloured star
/// trails keep their colour. `profile` is the photos' colour profile (ICC; sRGB if `None`) and `exif`
/// a block from [`stack_exif`](crate::metadata::stack_exif).
pub fn encode_jpeg(img: &Rgb<u8>, quality: u8, profile: Option<&[u8]>, exif: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let (w, h) = jpeg_size(img)?;
    let err = |e: jpeg_encoder::EncodingError| format!("JPEG: {e}");
    let mut bytes = Vec::with_capacity(img.data.len() / 4);
    let mut encoder = Encoder::new(&mut bytes, quality.clamp(1, 100));
    encoder.set_sampling_factor(SamplingFactor::R_4_4_4);
    if let Some(exif) = exif {
        encoder.add_exif_metadata(exif).map_err(err)?;
    }
    if let Some(profile) = profile {
        encoder.add_icc_profile(profile).map_err(err)?;
    }
    encoder.encode(&img.data, w, h, ColorType::Rgb).map_err(err)?;
    Ok(bytes)
}

fn jpeg_size(img: &Rgb<u8>) -> Result<(u16, u16), String> {
    match (u16::try_from(img.width), u16::try_from(img.height)) {
        (Ok(w), Ok(h)) if img.data.len() == img.width * img.height * 3 => Ok((w, h)),
        _ => Err(format!("a JPEG cannot hold a {}x{} image", img.width, img.height)),
    }
}

/// Rows per TIFF strip: strips are compressed in parallel.
const STRIP_ROWS: usize = 32;

/// Saves `img` as a 16-bit TIFF: see [`tiff16_to`].
pub fn write_tiff16(img: &Rgb<u16>, path: &Path, orientation: u16, profile: Option<&[u8]>) -> Result<(), String> {
    let err = |e: std::io::Error| format!("saving the TIFF: {e}");
    let mut out = BufWriter::with_capacity(1 << 20, File::create(path).map_err(err)?);
    tiff16_to(&mut out, img, orientation, profile)?;
    out.flush().map_err(err)
}

/// Writes `img` to `out` as a 16-bit RGB TIFF, compressed without loss (Deflate with a horizontal
/// predictor). `orientation` is the EXIF/TIFF orientation of the source photos (1 = upright), so
/// viewers turn the picture the same way as the photos; `profile` is their colour profile (ICC; sRGB
/// if `None`).
///
/// The strips are compressed on all cores, a batch at a time, and written in order, so memory stays
/// at a few strips beyond the picture itself. The directory goes before them: Android's gallery
/// reads a file up to its directory, which took 20 seconds with a big picture in front of it.
pub fn tiff16_to(out: &mut (impl Write + Seek), img: &Rgb<u16>, orientation: u16, profile: Option<&[u8]>) -> Result<(), String> {
    tiff_with_details(out, img, orientation, profile, &[])
}

/// The details (from developed_exif or rendered_exif) go first, so that offsets into them stay valid. The final
/// directory, right after them, can then point to the same values and subdirectories without moving them.
pub(crate) fn tiff_with_details(
    out: &mut (impl Write + Seek), img: &Rgb<u16>, orientation: u16, profile: Option<&[u8]>, details: &[u8],
) -> Result<(), String> {
    let (w, h) = (img.width, img.height);
    if img.data.len() != w * h * 3 || w == 0 || h == 0 {
        return Err(format!("{} samples for a {}x{} RGB image", img.data.len(), w, h));
    }
    if w > u32::MAX as usize || h > u32::MAX as usize {
        return Err(format!("a TIFF cannot hold a {w}x{h} image"));
    }
    let err = |e: std::io::Error| format!("saving the TIFF: {e}");
    let details_end = if details.is_empty() { 8 } else { details.len() as u64 };
    let base = details_end + details_end % 2;
    let strips = h.div_ceil(STRIP_ROWS);
    // The directory is as long whatever the strips' sizes: keep its place, and fill it in at the end.
    let (empty, directory) = tiff_directory(w, h, orientation, profile, details, base, &vec![0; strips], &vec![0; strips])?;
    // Header: little-endian, TIFF 42, the directory's offset.
    out.write_all(b"II\x2a\x00").map_err(err)?;
    out.write_all(&directory.to_le_bytes()).map_err(err)?;
    if !details.is_empty() {
        out.write_all(details.get(8..).ok_or("incomplete picture details")?).map_err(err)?;
    }
    out.write_all(&vec![0; (base - details_end) as usize + empty.len()]).map_err(err)?;
    let mut at = base + empty.len() as u64;
    let (mut offsets, mut counts) = (Vec::with_capacity(strips), Vec::with_capacity(strips));
    let batch = rayon::current_num_threads().max(1) * 2;
    for first in (0..strips).step_by(batch) {
        let packed: Vec<Vec<u8>> = (first..(first + batch).min(strips)).into_par_iter().map(|s| deflate_strip(img, s * STRIP_ROWS, ((s + 1) * STRIP_ROWS).min(h))).collect();
        for bytes in packed {
            offsets.push(at);
            counts.push(bytes.len() as u64);
            out.write_all(&bytes).map_err(err)?;
            at += bytes.len() as u64;
        }
    }
    let (filled, _) = tiff_directory(w, h, orientation, profile, details, base, &offsets, &counts)?;
    out.seek(SeekFrom::Start(base)).map_err(err)?;
    out.write_all(&filled).map_err(err)?;
    out.seek(SeekFrom::End(0)).map(|_| ()).map_err(err)
}

/// Values too long for a directory entry, then the directory, each on an even offset, to go at
/// `base`; and the directory's own offset in the file.
#[allow(clippy::too_many_arguments)]
fn tiff_directory(
    w: usize, h: usize, orientation: u16, profile: Option<&[u8]>, details: &[u8], base: u64, offsets: &[u64], counts: &[u64],
) -> Result<(Vec<u8>, u32), String> {
    let strips = offsets.len();
    let too_big = || "saving the TIFF: over 4 GB, too big for a TIFF".to_string();
    let mut tail = Vec::new();
    let place = |tail: &mut Vec<u8>, bytes: &[u8]| -> u64 {
        let offset = base + tail.len() as u64;
        tail.extend_from_slice(bytes);
        if tail.len() % 2 == 1 {
            tail.push(0);
        }
        offset
    };
    let le32 = |v: &[u64]| -> Option<Vec<u8>> { v.iter().map(|&x| u32::try_from(x).ok().map(u32::to_le_bytes)).collect::<Option<Vec<_>>>().map(|v| v.concat()) };
    let bits = place(&mut tail, &[16, 0, 16, 0, 16, 0]);
    let resolution = place(&mut tail, &[72, 0, 0, 0, 1, 0, 0, 0]);
    let strip_offsets = if strips == 1 { offsets[0] } else { place(&mut tail, &le32(offsets).ok_or_else(too_big)?) };
    let strip_counts = if strips == 1 { counts[0] } else { place(&mut tail, &le32(counts).ok_or_else(too_big)?) };
    // A directory entry holds up to 4 bytes itself; a profile is always longer.
    let profile = profile.filter(|p| p.len() > 4).map(|p| (p.len() as u32, place(&mut tail, p)));
    const SHORT: u16 = 3;
    const LONG: u16 = 4;
    const RATIONAL: u16 = 5;
    const UNDEFINED: u16 = 7;
    // (tag, type, count, value or offset), in tag order.
    let mut entries: Vec<(u16, u16, u32, u64)> = vec![
        (256, LONG, 1, w as u64),
        (257, LONG, 1, h as u64),
        (258, SHORT, 3, bits),
        (259, SHORT, 1, 8), // Deflate
        (262, SHORT, 1, 2), // RGB
        (273, LONG, strips as u32, strip_offsets),
    ];
    if (2..=8).contains(&orientation) {
        entries.push((274, SHORT, 1, orientation as u64));
    }
    entries.extend([
        (277, SHORT, 1, 3),
        (278, LONG, 1, STRIP_ROWS.min(h) as u64),
        (279, LONG, strips as u32, strip_counts),
        (282, RATIONAL, 1, resolution),
        (283, RATIONAL, 1, resolution),
        (284, SHORT, 1, 1), // samples interleaved
        (296, SHORT, 1, 2), // inches
        (317, SHORT, 1, 2), // horizontal predictor
    ]);
    if let Some((length, at)) = profile {
        entries.push((34675, UNDEFINED, length, at));
    }
    if !details.is_empty() {
        let count = u16::from_le_bytes(details.get(8..10).ok_or("missing directory")?.try_into().unwrap());
        for entry in details.get(10..10 + count as usize * 12).ok_or("incomplete directory")?.chunks_exact(12) {
            let tag = u16::from_le_bytes(entry[..2].try_into().unwrap());
            if tag != 274 {
                let kind = u16::from_le_bytes(entry[2..4].try_into().unwrap());
                let n = u32::from_le_bytes(entry[4..8].try_into().unwrap());
                let value = u32::from_le_bytes(entry[8..].try_into().unwrap());
                entries.push((tag, kind, n, value as u64));
            }
        }
        entries.sort_by_key(|e| e.0);
    }
    let directory = base + tail.len() as u64;
    tail.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, kind, count, value) in entries {
        let value = u32::try_from(value).map_err(|_| too_big())?;
        tail.extend_from_slice(&tag.to_le_bytes());
        tail.extend_from_slice(&kind.to_le_bytes());
        tail.extend_from_slice(&count.to_le_bytes());
        // A single SHORT sits in the first two bytes of the value field.
        if kind == SHORT && count == 1 {
            tail.extend_from_slice(&(value as u16).to_le_bytes());
            tail.extend_from_slice(&[0, 0]);
        } else {
            tail.extend_from_slice(&value.to_le_bytes());
        }
    }
    tail.extend_from_slice(&[0; 4]); // no further directories
    if tail.len() % 2 == 1 {
        tail.push(0);
    }
    Ok((tail, u32::try_from(directory).map_err(|_| too_big())?))
}

/// Rows `y0..y1`, each sample replaced by its difference from the one to its left (the TIFF
/// horizontal predictor), little-endian and zlib-compressed.
fn deflate_strip(img: &Rgb<u16>, y0: usize, y1: usize) -> Vec<u8> {
    let row = img.width * 3;
    let mut raw = Vec::with_capacity((y1 - y0) * row * 2);
    for y in y0..y1 {
        let line = &img.data[y * row..][..row];
        for (i, &v) in line.iter().enumerate() {
            let left = if i >= 3 { line[i - 3] } else { 0 };
            raw.extend_from_slice(&v.wrapping_sub(left).to_le_bytes());
        }
    }
    let mut z = ZlibEncoder::new(Vec::with_capacity(raw.len() / 2), flate2::Compression::fast());
    z.write_all(&raw).expect("compressing into memory");
    z.finish().expect("compressing into memory")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::decode_jpeg;
    use tiff::decoder::{Decoder, DecodingResult};
    use tiff::tags::Tag;

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("timestack-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn jpeg_round_trip_is_close() {
        let (w, h) = (48, 32);
        let img = Rgb { width: w, height: h, data: (0..w * h * 3).map(|i| ((i / 3 % w) * 5 + (i % 3) * 20) as u8).collect() };
        let path = temp_path("out.jpg");
        write_jpeg(&img, &path, 95, None).unwrap();
        let back = decode_jpeg(&std::fs::read(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((back.width, back.height), (w, h));
        let worst = img.data.iter().zip(&back.data).map(|(&a, &b)| (a as i32 - b as i32).abs()).max().unwrap();
        assert!(worst <= 6, "worst difference {worst}");
    }

    #[test]
    fn jpeg_refuses_huge_images() {
        let img = Rgb { width: 70_000, height: 1, data: vec![0u8; 210_000] };
        assert!(write_jpeg(&img, &temp_path("huge.jpg"), 90, None).unwrap_err().contains("cannot hold"));
    }

    fn read_tiff(path: &Path) -> (u32, u32, Option<u32>, Vec<u16>) {
        let mut decoder = Decoder::new(File::open(path).unwrap()).unwrap();
        let (w, h) = decoder.dimensions().unwrap();
        let orientation = decoder.get_tag_u32(Tag::Orientation).ok();
        let data = match decoder.read_image().unwrap() {
            DecodingResult::U16(d) => d,
            _ => panic!("not 16-bit"),
        };
        (w, h, orientation, data)
    }

    #[test]
    fn tiff_round_trip_is_exact() {
        // One strip, several with a short last one, and a single row.
        for (w, h, orientation) in [(37, 11, 6), (53, STRIP_ROWS * 3 + 5, 1), (5, 1, 8)] {
            let img = Rgb { width: w, height: h, data: (0..w * h * 3).map(|i| (i * 977 % 65536) as u16).collect() };
            let path = temp_path(&format!("out-{w}x{h}.tif"));
            write_tiff16(&img, &path, orientation, None).unwrap();
            let (rw, rh, ro, data) = read_tiff(&path);
            // The directory comes before the picture, for Android's gallery.
            let bytes = std::fs::read(&path).unwrap();
            assert!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) < 1000);
            std::fs::remove_file(&path).unwrap();
            assert_eq!((rw, rh), (w as u32, h as u32));
            assert_eq!(ro, (orientation != 1).then_some(orientation as u32));
            assert_eq!(data, img.data);
        }
    }

    #[test]
    fn both_keep_a_colour_profile() {
        let profile: Vec<u8> = (0..1001).map(|i| (i * 7) as u8).collect();
        let img = Rgb { width: 16, height: 16, data: vec![90u8; 768] };
        let exif = crate::metadata::stack_exif(&[], "a stack", "Timestack");
        let bytes = encode_jpeg(&img, 90, Some(&profile), Some(&exif)).unwrap();
        assert_eq!(crate::metadata::icc_profile(&bytes).unwrap(), profile);
        assert_eq!(decode_jpeg(&bytes).unwrap().width, 16);
        let deep = Rgb { width: 16, height: 16, data: vec![9000u16; 768] };
        let mut out = std::io::Cursor::new(Vec::new());
        tiff16_to(&mut out, &deep, 1, Some(&profile)).unwrap();
        let mut decoder = Decoder::new(std::io::Cursor::new(out.into_inner())).unwrap();
        assert_eq!(decoder.get_tag_u8_vec(Tag::Unknown(34675)).unwrap(), profile);
        assert!(matches!(decoder.read_image().unwrap(), DecodingResult::U16(d) if d == deep.data));
    }

    #[test]
    fn tiff_refuses_a_wrong_size() {
        let img = Rgb { width: 4, height: 4, data: vec![0u16; 47] };
        assert!(write_tiff16(&img, &temp_path("bad.tif"), 1, None).is_err());
    }
}

#[cfg(all(test, feature = "raw"))]
#[test]
fn developed_tiff_keeps_the_shooting_details() {
    let exif = crate::metadata::developed_exif(b"MM\0*\0\0\0\x08\0\x01\x01\x0f\0\x02\0\0\0\x04ABC\0", "Nightscape", 6);
    let mut file = std::io::Cursor::new(Vec::new());
    tiff_with_details(&mut file, &Rgb::new(8, 8), 6, None, &exif).unwrap();
    file.set_position(0);
    let mut reader = tiff::decoder::Decoder::new(file).unwrap();
    use tiff::tags::Tag;
    assert_eq!(reader.get_tag_ascii_string(Tag::ImageDescription).unwrap(), "Nightscape");
    assert_eq!(reader.get_tag_ascii_string(Tag::Make).unwrap(), "ABC");
    assert_eq!(reader.get_tag_unsigned::<u16>(Tag::Orientation).unwrap(), 6);
    reader.read_image().unwrap();
}
