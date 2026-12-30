//! JPEG markers of a `DCTDecode` passthrough: size, color space, EXIF orientation and the Adobe
//! marker. The samples are never decoded, so a photo costs neither time nor memory here.

use super::image::{LIMITS, Orientation};

pub(super) struct Jpeg {
    pub width: u32,
    pub height: u32,
    pub space: &'static str,
    pub orientation: Orientation,
    /// Adobe's encoders store CMYK as inks missing instead of inks printed.
    pub inverted: bool,
    /// Bytes up to and including the end marker. What a camera appends (gain map, video) is not
    /// part of the picture.
    pub len: usize,
}

// Find the next marker without confusing byte stuffing or restart markers with EOI.
fn scan_end(data: &[u8]) -> Option<&[u8]> {
    let mut pos = 0;
    loop {
        let marker = pos + data.get(pos..)?.iter().position(|&b| b == 0xff)?;
        pos = marker + 1;
        while data.get(pos) == Some(&0xff) {
            pos += 1;
        }
        if !matches!(*data.get(pos)?, 0 | 0xd0..=0xd7) {
            return (marker != 0).then_some(&data[marker..]);
        }
        pos += 1;
    }
}

/// The orientation tag in the first directory of a TIFF header.
fn exif_orientation(tiff: &[u8]) -> Option<Orientation> {
    let little = match tiff.get(..4)? {
        b"II\x2a\0" => true,
        b"MM\0\x2a" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let bytes = *tiff.get(at..)?.first_chunk::<2>()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let long = |at: usize| {
        let bytes = *tiff.get(at..)?.first_chunk::<4>()?;
        Some(if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let directory = usize::try_from(long(4)?).ok()?;
    let entries = directory.checked_add(2)?;
    (0..usize::from(short(directory)?))
        .map(|index| entries.saturating_add(index * 12))
        // Tag 0x112 holds one value of type SHORT.
        .find(|&entry| {
            short(entry) == Some(0x112) && short(entry + 2) == Some(3) && long(entry + 4) == Some(1)
        })
        .and_then(|entry| Orientation::new(short(entry + 8)?))
}

pub(super) fn parse(data: &[u8]) -> Option<Jpeg> {
    if data.len() > LIMITS.max_source_bytes {
        return None;
    }
    let mut rest = data.strip_prefix(&[0xff, 0xd8])?;
    let mut frame = None;
    let mut seen = 0u8;
    let mut orientation = Orientation::UPRIGHT;
    let mut adobe = false;
    let mut quant = false;
    let mut huffman = false;
    let mut ids = [0; 4];
    let mut count = 0usize;
    let len = loop {
        rest = rest.strip_prefix(&[0xff])?;
        while rest.first() == Some(&0xff) {
            rest = &rest[1..];
        }
        let (&kind, next) = rest.split_first()?;
        if kind == 0xd9 {
            break data.len() - next.len();
        }
        let (size, _) = next.split_first_chunk::<2>()?;
        let len = usize::from(u16::from_be_bytes(*size));
        let seg = next.get(2..len)?;
        rest = next.get(len..)?;
        match kind {
            0xc0..=0xc2 => {
                if frame.is_some() || seg.len() < 6 || seg[0] != 8 {
                    return None;
                }
                let h = u32::from(u16::from_be_bytes([seg[1], seg[2]]));
                let w = u32::from(u16::from_be_bytes([seg[3], seg[4]]));
                count = usize::from(seg[5]);
                let space = match count {
                    1 => "/DeviceGray",
                    3 => "/DeviceRGB",
                    4 => "/DeviceCMYK",
                    _ => return None,
                };
                let side = 1..=LIMITS.max_dimension;
                if !side.contains(&w) || !side.contains(&h) || seg.len() != 6 + 3 * count {
                    return None;
                }
                for (i, &[id, sample, table]) in seg[6..].as_chunks::<3>().0.iter().enumerate() {
                    if ids[..i].contains(&id)
                        || !(1..=4).contains(&(sample >> 4))
                        || !(1..=4).contains(&(sample & 15))
                        || table > 3
                    {
                        return None;
                    }
                    ids[i] = id;
                }
                frame = Some((w, h, space));
            }
            0xda => {
                let n = usize::from(*seg.first()?);
                if n == 0 || n > count || seg.len() != 4 + 2 * n || !quant || !huffman {
                    return None;
                }
                let mut scan = 0u8;
                for &[id, selector] in seg[1..1 + 2 * n].as_chunks::<2>().0 {
                    let index = ids[..count].iter().position(|&c| c == id)?;
                    if scan & (1 << index) != 0 || selector & 0xcc != 0 {
                        return None;
                    }
                    scan |= 1 << index;
                }
                seen |= scan;
                rest = scan_end(rest)?;
            }
            0xe1 if orientation == Orientation::UPRIGHT => {
                if let Some(tiff) = seg.strip_prefix(b"Exif\0\0") {
                    orientation = exif_orientation(tiff).unwrap_or(Orientation::UPRIGHT);
                }
            }
            0xee => adobe |= seg.len() >= 12 && seg.starts_with(b"Adobe"),
            0xdb if seg.len() >= 65 => quant = true,
            0xc4 if seg.len() >= 18 => huffman = true,
            0xdd if seg.len() == 2 => {}
            0xe0..=0xef | 0xfe => {}
            _ => return None,
        }
    };
    let (width, height, space) = frame?;
    (seen == (1 << count) - 1).then_some(Jpeg {
        width,
        height,
        space,
        orientation,
        inverted: adobe && count == 4,
        len,
    })
}
