//! Developing a camera raw file to linear RGB for stacking.
//!
//! rawler scales the sensor values between the black and white levels, demosaics them (PPG) and
//! crops to the camera's default area. White balance and the camera's colour matrix are not
//! applied here but kept for the stacked result, so a bright star does not clip in one channel
//! before the frames are combined.

use rawler::imgop::develop::{Intermediate, ProcessingStep, RawDevelop};
use rawler::imgop::xyz::Illuminant;
use rawler::rawsource::RawSource;
use rayon::prelude::*;

use crate::image::Rgb;

/// A developed raw frame.
#[derive(Clone, Debug)]
pub struct Developed {
    /// Linear camera RGB: black is 0 and the sensor's white 65535.
    pub image: Rgb<u16>,
    /// The white balance the camera chose, as multipliers for R, G and B with G = 1.
    pub white_balance: [f32; 3],
    /// From CIE XYZ (D65) to camera RGB, when the camera is known.
    pub xyz_to_camera: Option<[[f32; 3]; 3]>,
    /// EXIF orientation (1 is upright).
    pub orientation: u16,
    pub make: String,
    pub model: String,
}

/// Develops a raw file held in memory.
pub fn develop(bytes: &[u8]) -> Result<Developed, String> {
    let source = RawSource::new_from_slice(bytes);
    let raw = rawler::decode(&source, &rawler::decoders::RawDecodeParams::default()).map_err(|e| format!("raw: {e}"))?;
    let steps = [ProcessingStep::Rescale, ProcessingStep::Demosaic, ProcessingStep::CropActiveArea, ProcessingStep::CropDefault];
    let developed = RawDevelop::new_with(&steps).develop_intermediate(&raw).map_err(|e| format!("raw: {e}"))?;
    let Intermediate::ThreeColor(rgb) = developed else {
        return Err("raw: only colour (RGB) cameras are supported".into());
    };
    let mut image = Rgb::<u16>::new(rgb.width, rgb.height);
    image.data.par_chunks_mut(3).zip(rgb.data.par_iter()).for_each(|(out, px)| {
        for c in 0..3 {
            out[c] = (px[c].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
        }
    });
    let wb = raw.wb_coeffs;
    let white_balance = if wb[0].is_finite() && wb[1] > 0.0 && wb[2].is_finite() { [wb[0] / wb[1], 1.0, wb[2] / wb[1]] } else { [1.0; 3] };
    let xyz_to_camera = raw.color_matrix.get(&Illuminant::D65).filter(|m| m.len() >= 9).map(|m| [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]]);
    Ok(Developed {
        image,
        white_balance,
        xyz_to_camera,
        orientation: raw.orientation.to_u16(),
        make: raw.clean_make,
        model: raw.clean_model,
    })
}
