//! Writing results: JPEG to view and share, 16-bit TIFF to edit further.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use tiff::encoder::{Compression, DeflateLevel, TiffEncoder, colortype};
use tiff::tags::{Predictor, Tag};

use crate::image::Rgb;

/// Saves `img` as a JPEG at `quality` (1 to 100), with full-resolution colour (4:4:4), so thin
/// coloured star trails keep their colour.
pub fn write_jpeg(img: &Rgb<u8>, path: &Path, quality: u8) -> Result<(), String> {
    let (w, h) = jpeg_size(img)?;
    let mut bytes = Vec::with_capacity(img.data.len() / 4);
    let mut encoder = Encoder::new(&mut bytes, quality.clamp(1, 100));
    encoder.set_sampling_factor(SamplingFactor::R_4_4_4);
    encoder.encode(&img.data, w, h, ColorType::Rgb).map_err(|e| format!("JPEG: {e}"))?;
    std::fs::write(path, &bytes).map_err(|e| format!("saving the JPEG: {e}"))
}

fn jpeg_size(img: &Rgb<u8>) -> Result<(u16, u16), String> {
    match (u16::try_from(img.width), u16::try_from(img.height)) {
        (Ok(w), Ok(h)) if img.data.len() == img.width * img.height * 3 => Ok((w, h)),
        _ => Err(format!("a JPEG cannot hold a {}x{} image", img.width, img.height)),
    }
}

/// Saves `img` as a 16-bit RGB TIFF, compressed without loss (Deflate with a horizontal predictor).
/// `orientation` is the EXIF/TIFF orientation of the source photos (1 = upright), so viewers turn the
/// picture the same way as the photos.
pub fn write_tiff16(img: &Rgb<u16>, path: &Path, orientation: u16) -> Result<(), String> {
    if img.data.len() != img.width * img.height * 3 {
        return Err(format!("{} samples for a {}x{} RGB image", img.data.len(), img.width, img.height));
    }
    let err = |e: String| format!("saving the TIFF: {e}");
    let mut w = BufWriter::with_capacity(1 << 20, File::create(path).map_err(|e| err(e.to_string()))?);
    let mut encoder = TiffEncoder::new(&mut w)
        .map_err(|e| err(e.to_string()))?
        .with_compression(Compression::Deflate(DeflateLevel::Fast))
        .with_predictor(Predictor::Horizontal);
    let mut image = encoder.new_image::<colortype::RGB16>(img.width as u32, img.height as u32).map_err(|e| err(e.to_string()))?;
    if (2..=8).contains(&orientation) {
        image.encoder().write_tag(Tag::Orientation, orientation).map_err(|e| err(e.to_string()))?;
    }
    image.write_data(&img.data).map_err(|e| err(e.to_string()))?;
    drop(encoder);
    w.flush().map_err(|e| err(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::decode_jpeg;
    use tiff::decoder::{Decoder, DecodingResult};

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("nightstack-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn jpeg_round_trip_is_close() {
        let (w, h) = (48, 32);
        let img = Rgb { width: w, height: h, data: (0..w * h * 3).map(|i| ((i / 3 % w) * 5 + (i % 3) * 20) as u8).collect() };
        let path = temp_path("out.jpg");
        write_jpeg(&img, &path, 95).unwrap();
        let back = decode_jpeg(&std::fs::read(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((back.width, back.height), (w, h));
        let worst = img.data.iter().zip(&back.data).map(|(&a, &b)| (a as i32 - b as i32).abs()).max().unwrap();
        assert!(worst <= 6, "worst difference {worst}");
    }

    #[test]
    fn jpeg_refuses_huge_images() {
        let img = Rgb { width: 70_000, height: 1, data: vec![0u8; 210_000] };
        assert!(write_jpeg(&img, &temp_path("huge.jpg"), 90).unwrap_err().contains("cannot hold"));
    }

    #[test]
    fn tiff_round_trip_is_exact() {
        let (w, h) = (37, 11);
        let img = Rgb { width: w, height: h, data: (0..w * h * 3).map(|i| (i * 977 % 65536) as u16).collect() };
        let path = temp_path("out.tif");
        write_tiff16(&img, &path, 6).unwrap();
        let mut decoder = Decoder::new(File::open(&path).unwrap()).unwrap();
        assert_eq!(decoder.dimensions().unwrap(), (w as u32, h as u32));
        assert_eq!(decoder.get_tag_u32(Tag::Orientation).unwrap(), 6);
        let data = match decoder.read_image().unwrap() {
            DecodingResult::U16(d) => d,
            _ => panic!("not 16-bit"),
        };
        std::fs::remove_file(&path).unwrap();
        assert_eq!(data, img.data);
    }
}
