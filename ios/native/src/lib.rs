//! C interface for the Swift package. The app supplies HEIC pixels, the engine decodes JPEGs.

#[unsafe(no_mangle)]
pub extern "C" fn ts_max_median() -> usize {
    timestack_core::stack::MAX_FRAMES
}
