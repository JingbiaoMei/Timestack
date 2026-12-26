//! Timestack's engine: decoding, alignment, blending and stacking.
//!
//! It has no platform code. The Android app calls it through the `timestack-jni` crate, the web app through
//! `timestack-web`, and the desktop app through the program `timestack-engine`. [`stack`] makes star
//! trails, comet trails, means, darkest values, scenes without their passers-by and HDR pictures (the
//! private module `fusion`), [`output`] saves them and [`video`] turns the stack into video frames as it
//! grows; `cargo run --release --example stack` runs them on a desktop. [`register`] lines up handheld
//! photos and tells which cannot be (`--example lineup`). For nightscapes (v2), [`develop`] turns raw files
//! into linear RGB, [`stars`] finds stars, [`align`] matches them between frames, [`nightscape`] stacks the
//! sky and the ground in strips and [`color`] makes the result sRGB; `--example nightscape` runs them. The
//! [`bench`] module holds the timings the step 0 test app runs on a phone (`--example bench`).
//!
//! Raw files, and what needs them ([`develop`], [`nightscape`] and [`bench`]), are behind the feature
//! `raw`, on unless turned off: the web app (`web/engine`) stacks JPEGs only, for a small download.

pub mod align;
#[cfg(feature = "raw")]
pub mod bench;
pub mod blend;
pub mod color;
pub mod decode;
#[cfg(feature = "raw")]
pub mod develop;
mod framefile;
mod framestore;
mod fusion;
pub mod geometry;
pub mod image;
pub mod integrate;
pub mod metadata;
#[cfg(feature = "raw")]
pub mod nightscape;
pub mod output;
pub mod profile;
#[cfg(feature = "raw")]
pub mod raw_hdr;
pub mod register;
pub mod stack;
pub mod stars;
pub mod video;
pub mod warp;

/// The engine's version, from Cargo.toml.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Worker threads the engine uses (one per core by default).
pub fn threads() -> usize {
    rayon::current_num_threads()
}
