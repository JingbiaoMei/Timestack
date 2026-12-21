//! Image buffers.

/// An interleaved RGB image: `data` holds `width * height * 3` samples, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Rgb<T> {
    pub width: usize,
    pub height: usize,
    pub data: Vec<T>,
}

impl<T: Copy + Default> Rgb<T> {
    /// A black image.
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, data: vec![T::default(); width * height * 3] }
    }
}

impl<T> Rgb<T> {
    pub fn megapixels(&self) -> f64 {
        (self.width * self.height) as f64 / 1e6
    }

    /// One row: `width * 3` samples.
    pub fn row(&self, y: usize) -> &[T] {
        &self.data[y * self.width * 3..(y + 1) * self.width * 3]
    }
}

/// One channel: `data` holds `width * height` samples, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane<T> {
    pub width: usize,
    pub height: usize,
    pub data: Vec<T>,
}

impl<T: Copy + Default> Plane<T> {
    /// A plane of zeros.
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, data: vec![T::default(); width * height] }
    }
}

impl<T: Copy> Plane<T> {
    pub fn at(&self, x: usize, y: usize) -> T {
        self.data[y * self.width + x]
    }
}
