//! Linear DNG keeps the camera colours and the shortest exposure's headroom. The baseline
//! exposure tells an editor how far to lift it to open at the middle exposure.

use std::fs::File;
use std::io::{BufWriter, Cursor, Write};

use rawler::decoders::RawMetadata;
use rawler::dng::{DNG_VERSION_V1_4, writer::DngWriter};
use rawler::exif::Exif;
use rawler::formats::tiff::{GenericTiffReader, Rational, SRational, reader::TiffReader};
use rawler::imgop::xyz::Illuminant;
use rawler::tags::{DngTag, ExifTag, TiffCommonTag as Tag};

use super::*;
use crate::output;

/// Rows per strip of a DNG.
const DNG_ROWS: usize = 128;

impl RawHdr {
    /// Write to a temporary path. The caller publishes the file only on success.
    pub fn write(&self, path: &Path, format: &str, quality: u8, software: &str) -> Result<(), String> {
        let save = |e| format!("saving the picture: {e}");
        let mut out = BufWriter::with_capacity(1 << 20, File::create(path).map_err(save)?);
        match format {
            "dng" => self.dng(&mut out, software)?,
            "tiff" => output::tiff_with_details(&mut out, &self.result_u16()?, self.orientation(), None, &self.exif(software))?,
            "jpeg" => out.write_all(&output::encode_jpeg(&self.result_u8()?, quality, None, Some(&self.exif(software)))?).map_err(save)?,
            _ => return Err(format!("unknown picture format: {format}")),
        }
        out.flush().map_err(save)
    }

    /// The directory goes before the picture, as in output::tiff16_to: Android's gallery reads a
    /// file up to its directory.
    fn dng(&self, out: &mut impl Write, software: &str) -> Result<(), String> {
        let (w, h) = (self.linear.width, self.linear.height);
        let gain = self.gain();
        let rows = h.clamp(1, DNG_ROWS);
        let sizes: Vec<u32> = self.linear.data.chunks((w * rows * 3).max(1)).map(|s| (s.len() * 2) as u32).collect();
        // The directory is as long whatever the offsets are.
        let start = self.dng_directory(software, &vec![0; sizes.len()], &sizes)?.len().next_multiple_of(4);
        let offsets: Vec<u32> = sizes.iter().scan(start as u32, |at, size| Some(std::mem::replace(at, *at + size))).collect();
        let mut head = self.dng_directory(software, &offsets, &sizes)?;
        head.resize(start, 0);
        let save = |e| format!("saving the DNG: {e}");
        out.write_all(&head).map_err(save)?;
        let mut bytes = Vec::with_capacity(w * rows * 6);
        for strip in self.linear.data.chunks(w * rows * 3) {
            bytes.clear();
            bytes.extend(strip.iter().flat_map(|&v| ((v * gain + 0.5) as u16).to_le_bytes()));
            out.write_all(&bytes).map_err(save)?;
        }
        Ok(())
    }

    /// The shortest exposure's share of the middle one.
    fn gain(&self) -> f32 {
        self.frames.iter().map(|f| f.exposure).fold(1.0, f32::min)
    }

    /// Everything in the DNG but the picture, which is in strips of the given `offsets` and `sizes`.
    fn dng_directory(&self, software: &str, offsets: &[u32], sizes: &[u32]) -> Result<Vec<u8>, String> {
        let first = self.first.as_ref().filter(|p| self.rows == p.height && !self.linear.data.is_empty())
            .ok_or("finish the linear merge first")?;
        let matrix = first.xyz_to_camera.ok_or("this camera has no daylight colour matrix for a DNG")?;
        let gain = self.gain();
        let (w, h) = (self.linear.width, self.linear.height);
        if w as u64 * h as u64 * 6 + (1 << 20) > u32::MAX as u64 {
            return Err("the picture is too big for a DNG".into());
        }
        let err = |e| format!("saving the DNG: {e}");
        let mut out = Cursor::new(Vec::new());
        let mut dng = DngWriter::new(&mut out, DNG_VERSION_V1_4).map_err(err)?;
        let source = GenericTiffReader::new_with_buffer(&self.exif, 0, 0, None).map_err(err)?;
        let mut exif = Exif::new(source.root_ifd()).map_err(|e| e.to_string())?;
        exif.color_space = None;
        dng.load_metadata(&RawMetadata { exif, ..Default::default() }).map_err(err)?;
        dng.as_shot_neutral(first.white_balance.map(|v| Rational::new_f32(v.recip(), 1_000_000)));
        let signed = |v: f32| SRational::new((v * 1_000_000.0).round() as i32, 1_000_000);
        dng.color_matrix(1, Illuminant::D65, matrix.into_iter().flatten().map(signed).collect::<Vec<_>>());

        let root = dng.root_ifd_mut();
        root.add_tag(Tag::Make, first.make.as_str());
        root.add_tag(Tag::Model, first.model.as_str());
        root.add_tag(DngTag::UniqueCameraModel, format!("{} {}", first.make, first.model).trim());
        root.add_tag(Tag::Orientation, first.orientation);
        root.add_tag(Tag::Software, software);
        root.add_tag(DngTag::BaselineExposure, signed(-gain.log2()));
        root.add_tag(Tag::NewSubFileType, 0u32);
        root.add_tag(Tag::ImageWidth, w as u32);
        root.add_tag(Tag::ImageLength, h as u32);
        root.add_tag(Tag::BitsPerSample, [16u16; 3]);
        root.add_tag(Tag::Compression, 1u16);
        root.add_tag(Tag::PhotometricInt, 34892u16); // LinearRaw
        root.add_tag(Tag::SamplesPerPixel, 3u16);
        root.add_tag(ExifTag::PlanarConfiguration, 1u16);
        root.add_tag(Tag::StripOffsets, offsets);
        root.add_tag(Tag::StripByteCounts, sizes);
        root.add_tag(Tag::RowsPerStrip, h.min(DNG_ROWS) as u32);
        root.add_tag(DngTag::BlackLevel, [0u16; 3]);
        root.add_tag(DngTag::WhiteLevel, [65535u16; 3]);
        dng.close().map_err(err)?;
        Ok(out.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rawler::rawsource::RawSource;
    use rawler::rawimage::RawPhotometricInterpretation;

    #[test]
    fn linear_dng_round_trip() {
        let matrix = [[0.7662, -0.3686, -0.0473], [-0.4459, 1.2263, 0.2423], [-0.0647, 0.1491, 0.6340]];
        let balance = [2.12, 1.0, 1.56];
        let mut hdr = RawHdr::new(&std::env::temp_dir(), false).unwrap();
        let data: Vec<u16> = (0..96 * 139 * 3).map(|i| ((i * 13) % 65536) as u16).collect();
        hdr.add_frame(Developed {
            image: Rgb { width: 96, height: 139, data: data.clone() },
            white_balance: balance, xyz_to_camera: Some(matrix), orientation: 6,
            make: "Camera".into(), model: "Test".into(),
        }, None).unwrap();
        hdr.exif = metadata::stack_exif(&[], "", "");
        hdr.finish_step(true).unwrap();
        let mut bytes = Cursor::new(Vec::new());
        hdr.dng(&mut bytes, "Test").unwrap();
        assert!(u32::from_le_bytes(bytes.get_ref()[4..8].try_into().unwrap()) < 4000);
        let source = RawSource::new_from_slice(bytes.get_ref());
        let back = rawler::decode(&source, &Default::default()).unwrap();
        assert_eq!((back.width, back.height, back.cpp, back.orientation.to_u16()), (96, 139, 3, 6));
        assert!(matches!(back.photometric, RawPhotometricInterpretation::LinearRaw));
        let rawler::RawImageData::Integer(pixels) = back.data else { panic!("expected integers") };
        assert_eq!(pixels.len(), data.len());
        assert!(pixels.iter().zip(&data).all(|(a, b)| a == b));
        assert!(back.wb_coeffs[..3].iter().zip(balance).all(|(a, b)| (a - b).abs() < 1e-5));
        assert!(back.color_matrix[&Illuminant::D65].iter().zip(matrix.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-6));
        let mut again = RawHdr::new(&std::env::temp_dir(), false).unwrap();
        again.add(bytes.get_ref()).unwrap();
        assert_eq!(again.size(), Some((96, 139)));
    }
}
