//! What a JPEG says about itself besides its pixels: its colour profile, and the photo's details
//! (EXIF), to carry over from the first photo of a stack to the result.

use crate::profile::adobe_rgb;

/// The payloads of a JPEG's segments before the picture data: (marker, payload).
fn segments(jpeg: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut at = if jpeg.starts_with(&[0xFF, 0xD8]) { 2 } else { usize::MAX };
    std::iter::from_fn(move || {
        loop {
            let marker = *jpeg.get(at.checked_add(1)?)?;
            if jpeg[at] != 0xFF {
                return None;
            }
            match marker {
                0xFF => at += 1,                       // padding
                0x01 | 0xD0..=0xD7 => at += 2,         // no payload
                0xDA | 0xD9 => return None,            // the picture data, or the end
                _ => {
                    let length = u16::from_be_bytes([*jpeg.get(at + 2)?, *jpeg.get(at + 3)?]) as usize;
                    let payload = jpeg.get(at + 4..at + 2 + length)?;
                    at += 2 + length;
                    return Some((marker, payload));
                }
            }
        }
    })
}

/// A JPEG's colour profile (ICC). `None` if it has none, or not all of it: the picture is then sRGB,
/// as far as anyone can tell.
pub fn icc_profile(jpeg: &[u8]) -> Option<Vec<u8>> {
    let mut parts: Vec<(u8, u8, &[u8])> = segments(jpeg)
        .filter(|&(marker, _)| marker == 0xE2)
        .filter_map(|(_, p)| p.strip_prefix(b"ICC_PROFILE\0"))
        .filter(|p| p.len() > 2)
        .map(|p| (p[0], p[1], &p[2..]))
        .collect();
    parts.sort_by_key(|p| p.0);
    let whole = !parts.is_empty() && parts.iter().enumerate().all(|(i, p)| p.0 as usize == i + 1 && p.1 as usize == parts.len());
    whole.then(|| parts.iter().flat_map(|p| p.2).copied().collect())
}

/// The profile of a photo's colours (ICC), as far as the photo tells; `None` is sRGB. Many cameras give
/// photos in Adobe RGB no profile, only a mark in their details ("R03", from the DCF standard). A
/// profile that is not for RGB, as black and white photos may have, does not fit the decoded pixels.
pub fn photo_profile(jpeg: &[u8]) -> Option<Vec<u8>> {
    match icc_profile(jpeg) {
        Some(profile) => (profile.get(16..20) == Some(b"RGB ")).then_some(profile),
        None => marked_adobe_rgb(jpeg).then(adobe_rgb),
    }
}

fn marked_adobe_rgb(jpeg: &[u8]) -> bool {
    Exif::of(jpeg).is_some_and(|exif| {
        let photo = exif.sub(&exif.main(), 0x8769);
        exif.sub(&photo, 0xA005).iter().any(|e| e.tag == 1 && e.value.starts_with(b"R03"))
    })
}

/// An EXIF block: a small TIFF file in either byte order.
struct Exif<'a> {
    data: &'a [u8],
    big: bool,
}

/// One entry of a directory: its tag, type, count and the value's bytes, in the block's byte order.
struct Entry<'a> {
    tag: u16,
    kind: u16,
    count: u32,
    value: &'a [u8],
}

impl<'a> Exif<'a> {
    fn of(jpeg: &'a [u8]) -> Option<Exif<'a>> {
        let data = segments(jpeg).filter(|&(marker, _)| marker == 0xE1).find_map(|(_, p)| p.strip_prefix(b"Exif\0\0"))?;
        let big = match data.get(..4)? {
            b"MM\0\x2a" => true,
            b"II\x2a\0" => false,
            _ => return None,
        };
        Some(Exif { data, big })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) })
    }

    /// The entries of the directory at `at` whose values can be read.
    fn directory(&self, at: usize) -> Vec<Entry<'a>> {
        if at >= self.data.len() {
            return Vec::new();
        }
        let count = self.u16(at).unwrap_or(0) as usize;
        (0..count)
            .filter_map(|i| {
                let e = at + 2 + i * 12;
                let (tag, kind, count) = (self.u16(e)?, self.u16(e + 2)?, self.u32(e + 4)?);
                let each: usize = match kind {
                    1 | 2 | 6 | 7 => 1,
                    3 | 8 => 2,
                    4 | 9 | 11 => 4,
                    5 | 10 | 12 => 8,
                    _ => return None,
                };
                let size = each.checked_mul(count as usize)?;
                let from = if size <= 4 { e + 8 } else { self.u32(e + 8)? as usize };
                Some(Entry { tag, kind, count, value: self.data.get(from..from.checked_add(size)?)? })
            })
            .collect()
    }

    /// The entries of the directory that entry `tag` of the main directory points to.
    fn sub(&self, main: &[Entry], tag: u16) -> Vec<Entry<'a>> {
        let at = main.iter().find(|e| e.tag == tag && e.value.len() == 4).map(|e| {
            let b: [u8; 4] = e.value.try_into().unwrap();
            if self.big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }
        });
        at.map(|at| self.directory(at as usize)).unwrap_or_default()
    }

    fn main(&self) -> Vec<Entry<'a>> {
        self.u32(4).map(|at| self.directory(at as usize)).unwrap_or_default()
    }
}

/// How the photo is turned: the EXIF orientation, 1 (upright) to 8. 1 if the JPEG does not say.
pub fn orientation(jpeg: &[u8]) -> u16 {
    let Some(exif) = Exif::of(jpeg) else { return 1 };
    let main = exif.main();
    let turned = main.iter().find(|e| e.tag == 0x0112 && e.kind == 3 && e.count == 1).map(|e| {
        let b = [e.value[0], e.value[1]];
        if exif.big { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) }
    });
    turned.filter(|o| (1..=8).contains(o)).unwrap_or(1)
}

/// Camera and lens makers and models.
const MAIN_TAGS: [u16; 2] = [0x010F, 0x0110];
/// Exposure time, aperture, ISO, when it was taken and that time's zone, focal length, colour space,
/// focal length in 35 mm terms, lens maker and model.
const PHOTO_TAGS: [u16; 10] = [0x829A, 0x829D, 0x8827, 0x9003, 0x9011, 0x920A, 0xA001, 0xA405, 0xA433, 0xA434];
/// Version, latitude, longitude and altitude, with their references.
const GPS_TAGS: [u16; 7] = [0, 1, 2, 3, 4, 5, 6];

/// The EXIF block for a picture made from photos of which `jpeg` is the first: that photo's camera,
/// lens, settings, time, place and orientation, with `description` and `software` (ASCII). Nothing else
/// is carried over, such as the thumbnail, which no longer fits, or the maker's own notes.
pub fn stack_exif(jpeg: &[u8], description: &str, software: &str) -> Vec<u8> {
    let source = Exif::of(jpeg);
    let big = source.as_ref().is_some_and(|s| s.big);
    let short = |v: u16| if big { v.to_be_bytes() } else { v.to_le_bytes() };
    let long = |v: u32| if big { v.to_be_bytes() } else { v.to_le_bytes() };
    let text = |tag: u16, s: &str| {
        let bytes: Vec<u8> = s.bytes().map(|b| if b.is_ascii() && b != 0 { b } else { b'?' }).chain([0]).collect();
        (tag, 2u16, bytes.len() as u32, bytes)
    };
    type Owned = (u16, u16, u32, Vec<u8>);
    let pick = |entries: Vec<Entry>, tags: &[u16]| -> Vec<Owned> {
        entries.iter().filter(|e| tags.contains(&e.tag)).map(|e| (e.tag, e.kind, e.count, e.value.to_vec())).collect()
    };
    let (mut main, mut photo, mut gps) = (Vec::new(), Vec::new(), Vec::new());
    if let Some(s) = &source {
        let entries = s.main();
        photo = pick(s.sub(&entries, 0x8769), &PHOTO_TAGS);
        gps = pick(s.sub(&entries, 0x8825), &GPS_TAGS);
        main = pick(entries, &MAIN_TAGS);
    }
    main.push(text(0x010E, description));
    main.push(text(0x0131, software));
    main.push((0x0112, 3, 1, short(orientation(jpeg)).to_vec()));
    photo.push((0x9000, 7, 4, b"0232".to_vec()));
    // The directories' places are filled in below.
    main.push((0x8769, 4, 1, vec![0; 4]));
    // Only a place: a version alone says nothing.
    let placed = gps.iter().any(|e| e.0 == 2);
    if placed {
        main.push((0x8825, 4, 1, vec![0; 4]));
    }

    // Each directory is its entries, then the values that do not fit in them.
    let size = |d: &[Owned]| 2 + d.len() * 12 + 4 + d.iter().map(|e| if e.3.len() > 4 { e.3.len().next_multiple_of(2) } else { 0 }).sum::<usize>();
    let photo_at = 8 + size(&main);
    let gps_at = photo_at + size(&photo);
    for e in main.iter_mut() {
        match e.0 {
            0x8769 => e.3 = long(photo_at as u32).to_vec(),
            0x8825 => e.3 = long(gps_at as u32).to_vec(),
            _ => {}
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(if big { b"MM" } else { b"II" });
    out.extend_from_slice(&short(42));
    out.extend_from_slice(&long(8));
    let mut write = |mut entries: Vec<Owned>| {
        entries.sort_by_key(|e| e.0);
        let mut values_at = out.len() + 2 + entries.len() * 12 + 4;
        let mut values = Vec::new();
        out.extend_from_slice(&short(entries.len() as u16));
        for (tag, kind, count, value) in entries {
            out.extend_from_slice(&short(tag));
            out.extend_from_slice(&short(kind));
            out.extend_from_slice(&long(count));
            if value.len() <= 4 {
                let mut v = value;
                v.resize(4, 0);
                out.extend_from_slice(&v);
            } else {
                out.extend_from_slice(&long(values_at as u32));
                let padded = value.len().next_multiple_of(2);
                values_at += padded;
                values.extend_from_slice(&value);
                values.resize(values.len() + padded - value.len(), 0);
            }
        }
        out.extend_from_slice(&[0; 4]); // no further directory
        out.extend_from_slice(&values);
    };
    write(main);
    write(photo);
    if placed {
        write(gps);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JPEG's start with these segments, then the picture data's marker.
    fn jpeg(segments: &[(u8, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8];
        for (marker, payload) in segments {
            out.extend_from_slice(&[0xFF, *marker]);
            out.extend_from_slice(&(payload.len() as u16 + 2).to_be_bytes());
            out.extend_from_slice(payload);
        }
        out.extend_from_slice(&[0xFF, 0xDA, 0, 2]);
        out
    }

    fn icc_part(n: u8, of: u8, data: &[u8]) -> (u8, Vec<u8>) {
        (0xE2, [b"ICC_PROFILE\0".as_slice(), &[n, of], data].concat())
    }

    fn with_exif(block: &[u8]) -> Vec<u8> {
        jpeg(&[(0xE0, b"JFIF\0".to_vec()), (0xE1, b"http://ns.adobe.com/xap/1.0/\0<x/>".to_vec()), (0xE1, [b"Exif\0\0", block].concat())])
    }

    #[test]
    fn profile_parts_are_joined_in_order() {
        assert_eq!(icc_profile(&jpeg(&[icc_part(2, 2, b"world"), icc_part(1, 2, b"hello ")])).unwrap(), b"hello world");
        assert_eq!(icc_profile(&jpeg(&[icc_part(1, 2, b"half")])), None);
        assert_eq!(icc_profile(&jpeg(&[])), None);
        assert_eq!(icc_profile(b"not a jpeg"), None);
    }

    /// A block that says which of the DCF standard's colours the photo is in: "R98" (sRGB) or "R03".
    fn colours_block(big: bool, mark: &[u8; 4]) -> Vec<u8> {
        let s = |v: u16| if big { v.to_be_bytes() } else { v.to_le_bytes() }.to_vec();
        let l = |v: u32| if big { v.to_be_bytes() } else { v.to_le_bytes() }.to_vec();
        // Each directory has one entry: 18 bytes, from 8.
        let directory = |t: u16, k: u16, c: u32, v: Vec<u8>| [s(1), s(t), s(k), l(c), v, l(0)].concat();
        let start = [if big { b"MM".to_vec() } else { b"II".to_vec() }, s(42), l(8)].concat();
        [start, directory(0x8769, 4, 1, l(26)), directory(0xA005, 4, 1, l(44)), directory(1, 2, 4, mark.to_vec())].concat()
    }

    #[test]
    fn the_photos_own_colours() {
        let p3 = crate::profile::display_p3();
        assert_eq!(photo_profile(&jpeg(&[icc_part(1, 1, &p3)])).unwrap(), p3);
        for big in [false, true] {
            // Adobe RGB without a profile, as cameras write it.
            assert_eq!(photo_profile(&with_exif(&colours_block(big, b"R03\0"))).unwrap(), adobe_rgb());
            assert_eq!(photo_profile(&with_exif(&colours_block(big, b"R98\0"))), None);
            // A profile counts for more than the mark.
            let both = jpeg(&[(0xE1, [b"Exif\0\0".to_vec(), colours_block(big, b"R03\0")].concat()), icc_part(1, 1, &p3)]);
            assert_eq!(photo_profile(&both).unwrap(), p3);
        }
        assert_eq!(photo_profile(&with_exif(&photo_block(true))), None);
        assert_eq!(photo_profile(&jpeg(&[])), None);
        // Black and white, with a profile for grey: the pixels are RGB once decoded.
        let mut grey = p3.clone();
        grey[16..20].copy_from_slice(b"GRAY");
        assert_eq!(photo_profile(&jpeg(&[icc_part(1, 1, &grey)])), None);
    }

    /// A photo's block in one byte order: a camera, orientation 6, a thumbnail directory, exposure
    /// time, a maker's note, and a place.
    fn photo_block(big: bool) -> Vec<u8> {
        let s = |v: u16| if big { v.to_be_bytes() } else { v.to_le_bytes() }.to_vec();
        let l = |v: u32| if big { v.to_be_bytes() } else { v.to_le_bytes() }.to_vec();
        let entry = |t: u16, k: u16, c: u32, v: Vec<u8>| [s(t), s(k), l(c), v].concat();
        let mut b = [if big { b"MM".to_vec() } else { b"II".to_vec() }, s(42), l(8)].concat();
        // Main at 8: 4 entries, 54 bytes, so 62; the maker's name at 62 (6 bytes); photo at 68.
        b.extend([s(4), entry(0x010F, 2, 6, l(62)), entry(0x0112, 3, 1, [s(6), s(0)].concat()), entry(0x8769, 4, 1, l(68)), entry(0x8825, 4, 1, l(116)), l(500)].concat());
        b.extend(b"SONY!\0");
        // Photo at 68: 2 entries, 30 bytes, so 98; exposure at 98 (8); note at 106 (10); place at 116.
        b.extend([s(2), entry(0x829A, 5, 1, l(98)), entry(0x927C, 7, 10, l(106)), l(0)].concat());
        b.extend([l(1), l(250)].concat());
        b.extend(b"maker note");
        // Place at 116: 2 entries, 30 bytes, so the latitude at 146 (24).
        b.extend([s(2), entry(1, 2, 2, b"N\0\0\0".to_vec()), entry(2, 5, 3, l(146)), l(0)].concat());
        b.extend([l(52), l(1), l(12), l(1), l(3), l(1)].concat());
        b
    }

    #[test]
    fn details_are_carried_over() {
        for big in [false, true] {
            let photo = with_exif(&photo_block(big));
            assert_eq!(orientation(&photo), 6);
            let block = stack_exif(&photo, "Trails: a stack of 3 photos", "Timestack 9");
            let made = with_exif(&block);
            assert_eq!(orientation(&made), 6);
            let exif = Exif::of(&made).unwrap();
            assert_eq!(exif.big, big);
            let main = exif.main();
            let value = |entries: &[Entry], tag: u16| entries.iter().find(|e| e.tag == tag).map(|e| e.value.to_vec());
            assert_eq!(value(&main, 0x010F).unwrap(), b"SONY!\0");
            assert_eq!(value(&main, 0x010E).unwrap(), b"Trails: a stack of 3 photos\0");
            assert_eq!(value(&main, 0x0131).unwrap(), b"Timestack 9\0");
            assert!(main.windows(2).all(|w| w[0].tag < w[1].tag), "tags must be in order");
            let photo_dir = exif.sub(&main, 0x8769);
            let long = |v: u32| if big { v.to_be_bytes() } else { v.to_le_bytes() };
            assert_eq!(value(&photo_dir, 0x829A).unwrap(), [long(1), long(250)].concat());
            assert_eq!(value(&photo_dir, 0x927C), None, "the maker's note stays behind");
            let gps = exif.sub(&main, 0x8825);
            assert_eq!(value(&gps, 1).unwrap(), b"N\0");
            assert_eq!(value(&gps, 2).unwrap().len(), 24);
            // No thumbnail directory after the main one.
            let entries = exif.u16(8).unwrap() as usize;
            assert_eq!(exif.u32(8 + 2 + entries * 12), Some(0));
        }
    }

    #[test]
    fn a_photo_without_details_still_gets_a_block() {
        let made = with_exif(&stack_exif(&jpeg(&[]), "Average: a stack of 2 photos \u{e9}", "Timestack"));
        let exif = Exif::of(&made).unwrap();
        let main = exif.main();
        assert_eq!(main.iter().map(|e| e.tag).collect::<Vec<_>>(), [0x010E, 0x0112, 0x0131, 0x8769]);
        assert!(main[0].value.is_ascii());
        assert_eq!(orientation(&made), 1);
    }

    #[test]
    fn broken_blocks_do_no_harm() {
        let whole = with_exif(&photo_block(true));
        for cut in 0..whole.len() {
            let _ = stack_exif(&whole[..cut], "x", "y");
            let _ = photo_profile(&whole[..cut]);
        }
        let marked = with_exif(&colours_block(true, b"R03\0"));
        for cut in 0..marked.len() - 4 {
            assert_eq!(photo_profile(&marked[..cut]), None);
        }
        let mut wild = photo_block(false);
        for i in 8..wild.len() {
            let was = std::mem::replace(&mut wild[i], 0xFF);
            let _ = stack_exif(&with_exif(&wild), "x", "y");
            wild[i] = was;
        }
    }
}
