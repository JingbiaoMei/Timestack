//! Per-sample blends: the work behind star trails (lighten), darken and mean "long exposure" stacks.

use rayon::prelude::*;

const CHUNK: usize = 1 << 16;

/// `acc = max(acc, frame)` per sample: lighten blend, as for star trails.
pub fn max_into<T: Copy + Ord + Send + Sync>(acc: &mut [T], frame: &[T]) {
    assert_eq!(acc.len(), frame.len(), "frame size differs");
    acc.par_chunks_mut(CHUNK).zip(frame.par_chunks(CHUNK)).for_each(|(a, f)| {
        for (a, &f) in a.iter_mut().zip(f) {
            *a = (*a).max(f);
        }
    });
}

/// `acc = min(acc, frame)` per sample: darken blend, which keeps the darkest.
pub fn min_into<T: Copy + Ord + Send + Sync>(acc: &mut [T], frame: &[T]) {
    assert_eq!(acc.len(), frame.len(), "frame size differs");
    acc.par_chunks_mut(CHUNK).zip(frame.par_chunks(CHUNK)).for_each(|(a, f)| {
        for (a, &f) in a.iter_mut().zip(f) {
            *a = (*a).min(f);
        }
    });
}

/// `acc += frame` per sample, for a mean.
pub fn add_into(acc: &mut [u32], frame: &[u8]) {
    assert_eq!(acc.len(), frame.len(), "frame size differs");
    acc.par_chunks_mut(CHUNK).zip(frame.par_chunks(CHUNK)).for_each(|(a, f)| {
        for (a, &f) in a.iter_mut().zip(f) {
            *a += f as u32;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_keeps_the_brightest() {
        let mut acc = vec![5u8, 200, 0, 7];
        max_into(&mut acc, &[9, 100, 0, 255]);
        assert_eq!(acc, [9, 200, 0, 255]);
    }

    #[test]
    fn max_works_across_chunks() {
        let n = CHUNK * 3 + 17;
        let mut acc: Vec<u16> = (0..n).map(|i| (i % 1000) as u16).collect();
        let frame: Vec<u16> = (0..n).map(|i| ((i * 7) % 1000) as u16).collect();
        let expected: Vec<u16> = acc.iter().zip(&frame).map(|(&a, &b)| a.max(b)).collect();
        max_into(&mut acc, &frame);
        assert_eq!(acc, expected);
    }

    #[test]
    fn min_keeps_the_darkest() {
        let mut acc = vec![5u8, 200, 0, 7];
        min_into(&mut acc, &[9, 100, 0, 255]);
        assert_eq!(acc, [5, 100, 0, 7]);
    }

    #[test]
    fn add_sums() {
        let mut acc = vec![0u32; 3];
        add_into(&mut acc, &[255, 1, 0]);
        add_into(&mut acc, &[255, 2, 0]);
        assert_eq!(acc, [510, 3, 0]);
    }
}
