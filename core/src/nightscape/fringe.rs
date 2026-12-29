//! Where the ridge hides a star, the middle exposure may be the only
//! sample at a sky pixel. A colour spike there can survive the stack.

use super::*;

/// Limit isolated changes in colour along the join. Keep the brightness
/// and never take colour from the ground, which can be lit very differently.
pub(super) fn clean(sky: &mut Rgb<u16>, mask: &Plane<u8>) {
    let (w, h) = (mask.width, mask.height);
    let mut previous: Vec<(usize, [u16; 3])> = Vec::new();
    let mut current = Vec::new();
    for y in 1..h {
        if y + 1 < h {
            for i in y * w + 1..(y + 1) * w - 1 {
                if mask.data[i] == 0 || [i - 1, i + 1, i - w, i + w].iter().all(|&j| mask.data[j] != 0) { continue; }
                if let Some(rgb) = corrected(sky, mask, i) { current.push((i, rgb)); }
            }
        }
        // Delay writes by one row so all comparisons see the same image.
        for (i, rgb) in previous.drain(..) { sky.data[i * 3..i * 3 + 3].copy_from_slice(&rgb); }
        std::mem::swap(&mut previous, &mut current);
    }
}

fn corrected(sky: &Rgb<u16>, mask: &Plane<u8>, i: usize) -> Option<[u16; 3]> {
    let w = mask.width;
    let pixel = |j: usize| std::array::from_fn(|c| sky.data[j * 3 + c] as i32);
    let light = |[r, g, b]: [i32; 3]| (r + 2 * g + b) / 4;
    let colour = |[r, g, b]: [i32; 3]| [r - g, g - b, b - r];
    let centre = pixel(i);
    if centre.iter().any(|&v| v >= 245 * 257) { return None; }
    let mut low = [i32::MAX; 3];
    let mut high = [i32::MIN; 3];
    let mut sum = [0; 3];
    let mut n = 0;
    for j in [i - w - 1, i - w, i - w + 1, i - 1, i + 1, i + w - 1, i + w, i + w + 1] {
        if mask.data[j] == 0 { continue; }
        let p = pixel(j);
        let tint = colour(p);
        for c in 0..3 {
            low[c] = low[c].min(tint[c]);
            high[c] = high[c].max(tint[c]);
            sum[c] += p[c];
        }
        n += 1;
    }
    // Leave genuine colour edges, very narrow gaps and stellar peaks alone.
    if n < 3 || (0..3).any(|c| high[c] - low[c] >= 32 * 257) { return None; }
    let tint = colour(centre);
    if (0..3).all(|c| (low[c] - 4 * 257..=high[c] + 4 * 257).contains(&tint[c])) { return None; }
    let mean = sum.map(|v| v / n);
    let delta = light(centre) - light(mean);
    if delta > light(mean) / 8 + 3 * 257 { return None; }
    Some(std::array::from_fn(|c| ((centre[c] + 2 * (mean[c] + delta)) / 3).clamp(0, 65535) as u16))
}

#[test]
fn keep_stars_and_brightness_and_only_correct_the_sky_edge() {
    let mut sky = Rgb::new(16, 16);
    let mut mask = Plane::new(16, 16);
    mask.data[..128].fill(255);
    sky.data.fill(22000);
    let dot = [26800, 22000, 17200];
    let star = [34500, 27000, 20000];
    for index in [50, 115, 148] { sky.data[index * 3..index * 3 + 3].copy_from_slice(&dot); }
    sky.data[120 * 3..121 * 3].copy_from_slice(&star);
    let mut expected = sky.clone();
    expected.data[115 * 3..116 * 3].copy_from_slice(&[23600, 22000, 20400]);
    clean(&mut sky, &mask);
    assert_eq!(sky, expected);
}
