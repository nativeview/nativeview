//! JPEG marker validation for DCT passthrough, including multi-scan and progressive frames.
use nativeview_codec::raster::{RgbaFrame, decode_jpeg};

use super::image::{LIMITS, valid_size};

pub(super) struct Jpeg {
    pub width: u32,
    pub height: u32,
    pub space: &'static str,
    pub upright: Option<RgbaFrame>,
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

pub(super) fn parse(data: &[u8]) -> Option<Jpeg> {
    if data.len() > LIMITS.max_source_bytes {
        return None;
    }
    let mut rest = data.strip_prefix(&[0xff, 0xd8])?;
    let mut frame = None;
    let mut seen = 0u8;
    let mut exif = false;
    let mut quant = false;
    let mut huffman = false;
    let mut baseline = false;
    let mut ids = [0; 4];
    let mut count = 0usize;
    loop {
        rest = rest.strip_prefix(&[0xff])?;
        while rest.first() == Some(&0xff) {
            rest = &rest[1..];
        }
        let (&kind, next) = rest.split_first()?;
        if kind == 0xd9 {
            break;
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
                if !valid_size(w, h) || seg.len() != 6 + 3 * count {
                    return None;
                }
                baseline = kind == 0xc0 && count != 4;
                for (i, &[id, sample, table]) in seg[6..].as_chunks::<3>().0.iter().enumerate() {
                    let (x, y) = (sample >> 4, sample & 15);
                    if ids[..i].contains(&id)
                        || !(1..=4).contains(&x)
                        || !(1..=4).contains(&y)
                        || table > 3
                    {
                        return None;
                    }
                    ids[i] = id;
                    baseline &= x <= 2 && y <= 2;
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
                baseline &= n == count;
                rest = scan_end(rest)?;
            }
            0xe1 => exif |= seg.starts_with(b"Exif\0\0"),
            0xdb if seg.len() >= 65 => quant = true,
            0xc4 if seg.len() >= 18 => huffman = true,
            0xdd if seg.len() == 2 => {}
            0xe0..=0xef | 0xfe => {}
            _ => return None,
        }
    }
    let (mut width, mut height, space) = frame?;
    if seen != (1 << count) - 1 {
        return None;
    }
    // SOF0 is the shared decoder's supported subset. Validate entropy as well as markers.
    // PDF DCTDecode ignores EXIF transforms, so embed the decoder's upright pixels there.
    let mut upright = None;
    if baseline {
        let pixels = decode_jpeg(data, LIMITS).ok()?;
        if exif {
            width = pixels.width;
            height = pixels.height;
            upright = Some(pixels);
        }
    }
    Some(Jpeg {
        width,
        height,
        space,
        upright,
    })
}
