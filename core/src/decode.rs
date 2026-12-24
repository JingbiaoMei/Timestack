//! Decoding JPEG and camera raw files from memory.
//!
//! - JPEG: `zune-jpeg`, pure Rust.
//! - Raw (feature `raw`): `rawler` (LGPL-2.1), pure Rust. It reads every Sony ARW compression, including the lossy
//!   wavelet "ARW 6.0" files that LibRaw does not read yet, and DNG from phones.
//! - HEIF is left to the platform (Android's own decoder).

#[cfg(feature = "raw")]
use rayon::prelude::*;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::image::Rgb;

/// What a file is, from its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    /// HEIF/HEIC/AVIF container: decoded by the platform, not here.
    Heif,
    Png,
    /// Anything else is tried as a camera raw file (ARW, DNG, NEF, CR3, RAF, ...).
    Raw,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Jpeg => "jpeg",
            Kind::Heif => "heif",
            Kind::Png => "png",
            Kind::Raw => "raw",
        }
    }
}

pub fn detect(bytes: &[u8]) -> Kind {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Kind::Jpeg
    } else if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(&bytes[8..12], b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"mif1" | b"msf1" | b"avif")
    {
        Kind::Heif
    } else if bytes.starts_with(b"\x89PNG") {
        Kind::Png
    } else {
        Kind::Raw
    }
}

/// Decodes a JPEG to 8-bit RGB. EXIF rotation is not applied.
pub fn decode_jpeg(bytes: &[u8]) -> Result<Rgb<u8>, String> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let data = decoder.decode().map_err(|e| format!("JPEG: {e:?}"))?;
    let (width, height) = decoder.dimensions().ok_or("JPEG: no image size")?;
    if data.len() != width * height * 3 {
        return Err(format!("JPEG: {} samples for {width}x{height} RGB", data.len()));
    }
    Ok(Rgb { width, height, data })
}

#[cfg(feature = "raw")]
/// A decoded raw frame: sensor values before demosaicing.
#[derive(Clone, Debug)]
pub struct RawFrame {
    pub make: String,
    pub model: String,
    pub width: usize,
    pub height: usize,
    /// Samples per pixel: 1 for a colour filter array (Bayer), 3 for linear DNG.
    pub cpp: usize,
    pub bits: usize,
    /// For a 2x2 Bayer pattern, the colour (0 red, 1 green, 2 blue) of each position in the 2x2 cell.
    pub bayer: Option<[[usize; 2]; 2]>,
    pub cfa_name: String,
    pub data: Vec<u16>,
}

#[cfg(feature = "raw")]
/// Prepares rawler's camera tables; the first decode does it otherwise.
pub fn init_raw() {
    rawler::force_initialization();
}

#[cfg(feature = "raw")]
/// Decodes a camera raw file held in memory.
pub fn decode_raw(bytes: &[u8]) -> Result<RawFrame, String> {
    let source = rawler::rawsource::RawSource::new_from_slice(bytes);
    decode_raw_source(&source)
}

#[cfg(feature = "raw")]
/// As [`decode_raw`], for a source made once (so timings leave out the copy into it).
pub fn decode_raw_source(source: &rawler::rawsource::RawSource) -> Result<RawFrame, String> {
    let image = rawler::decode(source, &rawler::decoders::RawDecodeParams::default()).map_err(|e| format!("raw: {e}"))?;
    let data = match image.data {
        rawler::RawImageData::Integer(v) => v,
        rawler::RawImageData::Float(_) => return Err("raw: floating-point raw data is not supported yet".into()),
    };
    let (bayer, cfa_name) = match &image.photometric {
        rawler::rawimage::RawPhotometricInterpretation::Cfa(config) => {
            let cfa = &config.cfa;
            let bayer = (cfa.width == 2 && cfa.height == 2 && image.cpp == 1).then(|| {
                [[cfa.color_at(0, 0), cfa.color_at(0, 1)], [cfa.color_at(1, 0), cfa.color_at(1, 1)]]
            });
            (bayer.filter(|b| b.iter().flatten().all(|&c| c < 3)), cfa.name.clone())
        }
        other => (None, format!("{other:?}")),
    };
    Ok(RawFrame {
        make: image.clean_make,
        model: image.clean_model,
        width: image.width,
        height: image.height,
        cpp: image.cpp,
        bits: image.bps,
        bayer,
        cfa_name,
        data,
    })
}

#[cfg(feature = "raw")]
/// Bilinear demosaic of a 2x2 Bayer frame to RGB, without white balance or colour conversion.
/// The one-pixel border is left black. It stands in for the cost of demosaicing; the real app will
/// use a better method.
pub fn demosaic_bilinear(raw: &RawFrame) -> Result<Rgb<u16>, String> {
    let bayer = raw.bayer.ok_or_else(|| format!("not a 2x2 Bayer raw ({})", raw.cfa_name))?;
    let (w, h) = (raw.width, raw.height);
    if w < 3 || h < 3 || raw.data.len() < w * h {
        return Err("raw frame too small".into());
    }
    let mut out = Rgb::<u16>::new(w, h);
    let src = &raw.data;
    out.data.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        if y == 0 || y + 1 >= h {
            return;
        }
        for x in 1..w - 1 {
            let mut sum = [0u32; 3];
            let mut n = [0u32; 3];
            for yy in y - 1..=y + 1 {
                for xx in x - 1..=x + 1 {
                    let c = bayer[yy & 1][xx & 1];
                    sum[c] += src[yy * w + xx] as u32;
                    n[c] += 1;
                }
            }
            let own = bayer[y & 1][x & 1];
            for c in 0..3 {
                row[x * 3 + c] = if c == own { src[y * w + x] } else { (sum[c] / n[c].max(1)) as u16 };
            }
        }
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_kinds() {
        assert_eq!(detect(&[0xFF, 0xD8, 0xFF, 0xE1]), Kind::Jpeg);
        assert_eq!(detect(b"\0\0\0\x18ftypheic\0\0\0\0"), Kind::Heif);
        assert_eq!(detect(b"\x89PNG\r\n\x1a\n"), Kind::Png);
        assert_eq!(detect(b"II*\0\x08\0\0\0"), Kind::Raw);
    }

    #[test]
    fn decodes_jpeg_like_pillow() {
        // gradient.jpg is 32x24, written by Pillow; gradient.rgb is Pillow's decoding of it.
        let jpg = include_bytes!("../tests/data/gradient.jpg");
        let reference = include_bytes!("../tests/data/gradient.rgb");
        let img = decode_jpeg(jpg).unwrap();
        assert_eq!((img.width, img.height), (32, 24));
        let worst = img.data.iter().zip(reference.iter()).map(|(&a, &b)| (a as i32 - b as i32).abs()).max().unwrap();
        assert!(worst <= 3, "differs from Pillow by up to {worst} levels");
    }

    #[test]
    fn rejects_broken_jpeg() {
        assert!(decode_jpeg(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 4]).is_err());
    }

    fn bayer_frame(w: usize, h: usize, value: impl Fn(usize, usize, usize) -> u16) -> RawFrame {
        let bayer = [[0, 1], [1, 2]]; // RGGB
        let data = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| value(x, y, bayer[y & 1][x & 1])).collect();
        RawFrame {
            make: "Test".into(),
            model: "RGGB".into(),
            width: w,
            height: h,
            cpp: 1,
            bits: 14,
            bayer: Some(bayer),
            cfa_name: "RGGB".into(),
            data,
        }
    }

    #[test]
    fn demosaic_restores_flat_colour() {
        let raw = bayer_frame(8, 6, |_, _, c| [1000, 2000, 3000][c]);
        let rgb = demosaic_bilinear(&raw).unwrap();
        for y in 1..5 {
            for x in 1..7 {
                let i = (y * 8 + x) * 3;
                assert_eq!(&rgb.data[i..i + 3], &[1000, 2000, 3000], "at {x},{y}");
            }
        }
    }

    #[test]
    fn demosaic_interpolates_linearly() {
        // A horizontal ramp in every channel is reproduced exactly inside the border.
        let raw = bayer_frame(10, 6, |x, _, _| (x * 100) as u16);
        let rgb = demosaic_bilinear(&raw).unwrap();
        for y in 1..5 {
            for x in 1..9 {
                let i = (y * 10 + x) * 3;
                assert_eq!(&rgb.data[i..i + 3], &[(x * 100) as u16; 3], "at {x},{y}");
            }
        }
    }
}
