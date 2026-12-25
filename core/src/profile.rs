//! Colour profiles (ICC): from the photos' own colours, such as Display P3 or Adobe RGB, to sRGB, for
//! what carries no profile of its own: a video, or pixels on a web page.

use crate::color::{Matrix, invert, mul, srgb_curve};

/// sRGB's red, green and blue (columns) as profiles give them: CIE XYZ, adapted to D50.
const SRGB_TO_XYZ_D50: Matrix = [[0.43607, 0.38515, 0.14307], [0.22249, 0.71687, 0.06061], [0.01392, 0.09708, 0.71410]];

/// Entries of a curve's table for each level from 0 to 255: whole levels are exact.
const PER_LEVEL: usize = 16;

/// A profile that describes RGB by three curves and a matrix, as those of cameras and phones do.
struct Profile<'a> {
    data: &'a [u8],
}

impl<'a> Profile<'a> {
    fn of(data: &'a [u8]) -> Option<Profile<'a>> {
        (data.get(16..24)? == b"RGB XYZ ").then_some(Profile { data })
    }

    fn u32(&self, at: usize) -> Option<usize> {
        Some(u32::from_be_bytes(self.data.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
    }

    fn tag(&self, name: &[u8; 4]) -> Option<&'a [u8]> {
        let entry = (0..self.u32(128)?.min(200)).map(|i| 132 + i * 12).find(|&at| self.data.get(at..at + 4) == Some(name))?;
        let (from, size) = (self.u32(entry + 4)?, self.u32(entry + 8)?);
        self.data.get(from..from.checked_add(size)?)
    }

    fn xyz(&self, name: &[u8; 4]) -> Option<[f32; 3]> {
        let tag = self.tag(name)?;
        (tag.get(..4)? == b"XYZ ").then_some([fixed(tag, 8)?, fixed(tag, 12)?, fixed(tag, 16)?])
    }
}

/// The number at `at`: 16 bits before the point and 16 after.
fn fixed(tag: &[u8], at: usize) -> Option<f32> {
    Some(i32::from_be_bytes(tag.get(at..at + 4)?.try_into().ok()?) as f32 / 65536.0)
}

/// From a colour's number to its light, both 0 to 1.
enum Curve {
    Table(Vec<f32>),
    /// `(a x + b)^g + e` from `d` up, and `c x + f` below: every kind of formula a profile can hold.
    Formula { g: f32, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32 },
}

impl Curve {
    fn of(tag: &[u8]) -> Option<Curve> {
        let gamma = |g| Curve::Formula { g, a: 1.0, b: 0.0, c: 0.0, d: 0.0, e: 0.0, f: 0.0 };
        let u16_at = |at: usize| Some(u16::from_be_bytes(tag.get(at..at + 2)?.try_into().ok()?));
        match tag.get(..4)? {
            b"curv" => match u32::from_be_bytes(tag.get(8..12)?.try_into().ok()?) as usize {
                0 => Some(gamma(1.0)),
                1 => Some(gamma(u16_at(12)? as f32 / 256.0)),
                n => {
                    let table = tag.get(12..12usize.checked_add(n.checked_mul(2)?)?)?;
                    Some(Curve::Table(table.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]]) as f32 / 65535.0).collect()))
                }
            },
            b"para" => {
                let kind = u16_at(8)?;
                let p = |i: usize| fixed(tag, 12 + i * 4);
                let g = p(0)?;
                if kind == 0 {
                    return Some(gamma(g));
                }
                let (a, b) = (p(1)?, p(2)?);
                let zero_at = if a != 0.0 { -b / a } else { 0.0 };
                match kind {
                    1 => Some(Curve::Formula { g, a, b, c: 0.0, d: zero_at, e: 0.0, f: 0.0 }),
                    2 => Some(Curve::Formula { g, a, b, c: 0.0, d: zero_at, e: p(3)?, f: p(3)? }),
                    3 => Some(Curve::Formula { g, a, b, c: p(3)?, d: p(4)?, e: 0.0, f: 0.0 }),
                    4 => Some(Curve::Formula { g, a, b, c: p(3)?, d: p(4)?, e: p(5)?, f: p(6)? }),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn at(&self, x: f32) -> f32 {
        let y = match self {
            Curve::Table(table) => {
                let at = x * (table.len() - 1) as f32;
                let i = (at as usize).min(table.len() - 2);
                table[i] + (table[i + 1] - table[i]) * (at - i as f32)
            }
            &Curve::Formula { g, a, b, c, d, e, f } => {
                if x >= d { (a * x + b).max(0.0).powf(g) + e } else { c * x + f }
            }
        };
        if y.is_finite() { y.clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// Turns the colours of a profile into sRGB. Colours sRGB does not have become the nearest it has.
pub struct ToSrgb {
    /// Light for each sixteenth of a level, for red, green and blue.
    light: [Vec<f32>; 3],
    matrix: Matrix,
    /// sRGB levels, 0 to 255, for light in 65536 steps.
    level: Vec<f32>,
}

impl ToSrgb {
    /// `None` if there is nothing to do: the profile is sRGB, or as good as. Also for one that is
    /// damaged or built from tables of colours (rare in photos): those photos are taken as sRGB.
    pub fn new(profile: &[u8]) -> Option<ToSrgb> {
        let p = Profile::of(profile)?;
        let (r, g, b) = (p.xyz(b"rXYZ")?, p.xyz(b"gXYZ")?, p.xyz(b"bXYZ")?);
        let to_xyz = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
        let mut matrix = mul(&invert(&SRGB_TO_XYZ_D50)?, &to_xyz);
        // White stays white exactly, and so grey stays grey, whatever the profile was rounded to.
        for row in &mut matrix {
            let sum: f32 = row.iter().sum();
            if !(0.5..2.0).contains(&sum) {
                return None;
            }
            row.iter_mut().for_each(|v| *v /= sum);
        }
        let light = |name| {
            let curve = Curve::of(p.tag(name)?)?;
            Some((0..=255 * PER_LEVEL).map(|i| curve.at(i as f32 / (255 * PER_LEVEL) as f32)).collect::<Vec<f32>>())
        };
        let light = [light(b"rTRC")?, light(b"gTRC")?, light(b"bTRC")?];
        let level = (0..=65535).map(|i| srgb_curve(i as f32 / 65535.0) * 255.0).collect();
        let made = ToSrgb { light, matrix, level };
        made.changes_colours().then_some(made)
    }

    /// Whether any colour moves by a level or more.
    fn changes_colours(&self) -> bool {
        let steps = || (0..=8).map(|i| i as f32 * 255.0 / 8.0);
        let colours: Vec<f32> = steps().flat_map(|r| steps().flat_map(move |g| steps().flat_map(move |b| [r, g, b]))).collect();
        let mut turned = colours.clone();
        self.apply(&mut turned);
        turned.iter().zip(&colours).any(|(a, b)| (a - b).abs() >= 1.0)
    }

    /// Converts RGB levels (0 to 255, with fractions), in place.
    pub fn apply(&self, rgb: &mut [f32]) {
        let [r, g, b] = &self.light;
        let light = |table: &[f32], v: f32| table[((v * PER_LEVEL as f32 + 0.5) as usize).min(table.len() - 1)];
        let m = &self.matrix;
        for p in rgb.chunks_exact_mut(3) {
            let (r, g, b) = (light(r, p[0]), light(g, p[1]), light(b, p[2]));
            for (v, m) in p.iter_mut().zip(m) {
                let light = (m[0] * r + m[1] * g + m[2] * b).clamp(0.0, 1.0);
                *v = self.level[((light * 65535.0 + 0.5) as usize).min(65535)];
            }
        }
    }

    /// [`ToSrgb::apply`] for a picture.
    pub fn apply_to_u8(&self, rgb: &mut [u8]) {
        let mut some = [0f32; 3 * 256];
        for pixels in rgb.chunks_mut(some.len()) {
            let levels = &mut some[..pixels.len()];
            levels.iter_mut().zip(pixels.iter()).for_each(|(l, &p)| *l = p as f32);
            self.apply(levels);
            pixels.iter_mut().zip(levels.iter()).for_each(|(p, &l)| *p = (l + 0.5) as u8);
        }
    }
}

/// A profile for photos in Adobe RGB (1998) that say so in their details only, as many cameras' do.
pub fn adobe_rgb() -> Vec<u8> {
    // Red, green and blue in CIE XYZ, adapted to D50, and the curve: a gamma of 563/256.
    profile(
        "Compatible with Adobe RGB (1998)",
        [[0.60974, 0.31111, 0.01947], [0.20528, 0.62567, 0.06087], [0.14919, 0.06322, 0.74457]],
        &[b"curv\0\0\0\0\0\0\0\x01".as_slice(), &563u16.to_be_bytes()].concat(),
    )
}

/// An ICC profile (version 2) of three colours, in CIE XYZ adapted to D50, that share a curve.
fn profile(name: &str, colours: [[f32; 3]; 3], curve: &[u8]) -> Vec<u8> {
    let long = |v: usize| (v as u32).to_be_bytes();
    let xyz = |v: [f32; 3]| [b"XYZ \0\0\0\0".to_vec(), v.iter().flat_map(|v| ((v * 65536.0).round() as i32).to_be_bytes()).collect()].concat();
    // Its name as ASCII, with none in Unicode or for old Macs.
    let name = [b"desc\0\0\0\0".as_slice(), &long(name.len() + 1), name.as_bytes(), &[0; 1 + 4 + 4 + 2 + 1 + 67]].concat();
    let tags: [(&[u8; 4], Vec<u8>); 7] = [
        (b"desc", name),
        (b"cprt", b"text\0\0\0\0Public domain\0".to_vec()),
        (b"wtpt", xyz([0.95045, 1.0, 1.08905])),
        (b"rXYZ", xyz(colours[0])),
        (b"gXYZ", xyz(colours[1])),
        (b"bXYZ", xyz(colours[2])),
        (b"rTRC", curve.to_vec()),
    ];
    let body_at = 128 + 4 + (tags.len() + 2) * 12;
    let (mut table, mut body) = (Vec::new(), Vec::new());
    for (tag, data) in tags {
        let entry = [long(body_at + body.len()), long(data.len())].concat();
        body.extend_from_slice(&data);
        body.resize(body.len().next_multiple_of(4), 0);
        // One curve for all three.
        let names: &[&[u8; 4]] = if tag == b"rTRC" { &[b"rTRC", b"gTRC", b"bTRC"] } else { &[tag] };
        names.iter().for_each(|n| table.extend([n.as_slice(), &entry].concat()));
    }
    let mut out = Vec::with_capacity(body_at + body.len());
    out.extend(long(body_at + body.len()));
    out.extend([0; 4]);
    out.extend(0x0210_0000u32.to_be_bytes());
    out.extend(b"mntrRGB XYZ ");
    out.extend([2026u16, 12, 25, 0, 0, 0].iter().flat_map(|v| v.to_be_bytes()));
    out.extend(b"acsp");
    out.resize(68, 0);
    out.extend_from_slice(&xyz([0.9642, 1.0, 0.8249])[8..]);
    out.resize(128, 0);
    out.extend(long(table.len() / 12));
    out.extend(table);
    out.extend(body);
    out
}

/// Display P3, as on many phones: a profile for tests.
#[cfg(test)]
pub(crate) fn display_p3() -> Vec<u8> {
    let number = |v: f32| ((v * 65536.0).round() as i32).to_be_bytes();
    let curve = [b"para\0\0\0\0\0\x03\0\0".to_vec(), [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045].into_iter().flat_map(number).collect()].concat();
    profile("Display P3", [[0.51512, 0.2412, -0.00105], [0.29198, 0.69225, 0.04189], [0.1571, 0.06657, 0.78407]], &curve)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned(profile: &[u8], colour: [f32; 3]) -> [f32; 3] {
        let mut c = colour;
        ToSrgb::new(profile).unwrap().apply(&mut c);
        c
    }

    fn close(a: [f32; 3], b: [f32; 3], within: f32) {
        assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() <= within), "{a:?}, not {b:?}");
    }

    /// What LittleCMS 2 makes of colours in these profiles (relative colorimetric, 8-bit).
    const LITTLECMS_P3: [([f32; 3], [f32; 3]); 9] = [
        ([120.0, 200.0, 100.0], [89.0, 203.0, 85.0]),
        ([200.0, 100.0, 50.0], [215.0, 93.0, 31.0]),
        ([255.0, 0.0, 0.0], [255.0, 0.0, 0.0]),
        ([0.0, 255.0, 0.0], [0.0, 255.0, 0.0]),
        ([0.0, 0.0, 255.0], [0.0, 0.0, 255.0]),
        ([128.0, 128.0, 128.0], [128.0, 128.0, 128.0]),
        ([30.0, 60.0, 90.0], [17.0, 61.0, 93.0]),
        ([250.0, 240.0, 200.0], [252.0, 240.0, 195.0]),
        ([10.0, 5.0, 2.0], [11.0, 5.0, 2.0]),
    ];
    const LITTLECMS_ADOBE: [([f32; 3], [f32; 3]); 9] = [
        ([120.0, 200.0, 100.0], [51.0, 201.0, 92.0]),
        ([200.0, 100.0, 50.0], [227.0, 100.0, 42.0]),
        ([255.0, 0.0, 0.0], [255.0, 0.0, 0.0]),
        ([0.0, 255.0, 0.0], [0.0, 255.0, 0.0]),
        ([0.0, 0.0, 255.0], [0.0, 0.0, 255.0]),
        ([128.0, 128.0, 128.0], [129.0, 129.0, 129.0]),
        ([30.0, 60.0, 90.0], [0.0, 57.0, 91.0]),
        ([250.0, 240.0, 200.0], [254.0, 240.0, 199.0]),
        ([10.0, 5.0, 2.0], [3.0, 1.0, 0.0]),
    ];

    #[test]
    fn colours_match_littlecms() {
        let p3 = display_p3();
        for (from, to) in LITTLECMS_P3 {
            close(turned(&p3, from), to, 1.0);
        }
        let adobe = adobe_rgb();
        for (from, to) in LITTLECMS_ADOBE {
            close(turned(&adobe, from), to, 1.0);
        }
    }

    #[test]
    fn greys_stay_grey() {
        for v in [0.0, 1.0, 17.0, 100.25, 128.0, 254.0, 255.0] {
            // P3 has sRGB's own curve, so its greys stay as they are.
            close(turned(&display_p3(), [v; 3]), [v; 3], 0.05);
            let [r, g, b] = turned(&adobe_rgb(), [v; 3]);
            assert!((r - g).abs() < 0.05 && (g - b).abs() < 0.05, "{r} {g} {b}");
        }
        close(turned(&adobe_rgb(), [255.0; 3]), [255.0; 3], 0.001);
    }

    #[test]
    fn srgb_is_left_alone() {
        let curve = [b"para\0\0\0\0\0\x03\0\0".to_vec(), [2.4f32, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045].iter().flat_map(|v| ((v * 65536.0).round() as i32).to_be_bytes()).collect()].concat();
        let colours = [[0.43607, 0.22249, 0.01392], [0.38515, 0.71687, 0.09708], [0.14307, 0.06061, 0.71410]];
        assert!(ToSrgb::new(&profile("sRGB", colours, &curve)).is_none());
        // The same curve as a table of 1024, as in the most common sRGB profile.
        let table = (0..1024).map(|i| i as f32 / 1023.0).map(|x| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) });
        let table: Vec<u8> = table.flat_map(|y| ((y * 65535.0).round() as u16).to_be_bytes()).collect();
        let curve = [b"curv\0\0\0\0\0\0\x04\0".to_vec(), table].concat();
        assert!(ToSrgb::new(&profile("sRGB", colours, &curve)).is_none());
        // And with that table, P3 comes out as with the formula.
        let p3 = profile("P3", [[0.51512, 0.2412, -0.00105], [0.29198, 0.69225, 0.04189], [0.1571, 0.06657, 0.78407]], &curve);
        close(turned(&p3, [200.0, 100.0, 50.0]), turned(&display_p3(), [200.0, 100.0, 50.0]), 0.1);
    }

    #[test]
    fn pictures_and_levels_agree() {
        let to_srgb = ToSrgb::new(&display_p3()).unwrap();
        let mut picture: Vec<u8> = (0..3000).map(|i| (i * 37 % 256) as u8).collect();
        let mut levels: Vec<f32> = picture.iter().map(|&v| v as f32).collect();
        to_srgb.apply_to_u8(&mut picture);
        to_srgb.apply(&mut levels);
        assert!(picture.iter().zip(&levels).all(|(&p, &l)| (p as f32 - l).abs() <= 0.5));
    }

    #[test]
    fn other_and_broken_profiles_change_nothing() {
        let whole = display_p3();
        assert!(ToSrgb::new(b"not a profile").is_none());
        for cut in 0..whole.len() - 4 {
            assert!(ToSrgb::new(&whole[..cut]).is_none());
        }
        let mut grey = whole.clone();
        grey[16..20].copy_from_slice(b"GRAY");
        assert!(ToSrgb::new(&grey).is_none());
        for i in 0..whole.len() {
            let mut wild = whole.clone();
            wild[i] = 0xFF;
            if let Some(made) = ToSrgb::new(&wild) {
                let mut colours = [0.0, 128.0, 255.0, 255.0, 1.0, 77.7];
                made.apply(&mut colours);
                assert!(colours.iter().all(|v| (0.0..=255.0).contains(v)), "byte {i}: {colours:?}");
            }
        }
    }
}
