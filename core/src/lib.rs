//! NightStack's engine: decoding, alignment, blending and stacking.
//!
//! It has no platform code. The Android app calls it through the `nightstack-jni` crate, and desktop
//! tools can use it directly. [`stack`] makes star trails, comet trails and means, [`output`] saves
//! them and [`video`] turns the stack into video frames as it grows; `cargo run --release --example
//! stack` runs them on a desktop. The [`bench`] module
//! holds the timings the step 0 test app runs on a phone (`--example bench` on a desktop).

pub mod bench;
pub mod blend;
pub mod decode;
pub mod image;
pub mod integrate;
pub mod output;
pub mod stack;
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
