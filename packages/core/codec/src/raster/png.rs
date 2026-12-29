//! Hardened pure-Rust RFC 2083 PNG decoder/encoder (using [`crate::crc32_ieee_update`] and bounded
//! [`super::inflate`]) and premultiplied BoxAverage downscaler.

use crate::crc32_ieee_update;

use super::inflate::{deflate_zlib_fixed_lz77, inflate_zlib_bounded};
use super::{ImageDecodeLimits, RgbaFrame, check_dimensions};

const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

const ADAM7_PASSES: [(usize, usize, usize, usize); 7] = [
    (0, 8, 0, 8),
    (4, 8, 0, 8),
    (0, 4, 4, 8),
    (2, 4, 0, 4),
    (0, 2, 2, 4),
    (1, 2, 0, 2),
    (0, 1, 1, 2),
];

/// Computes the RFC 2083 IEEE 802.3 CRC-32 over a PNG chunk type and payload without allocating.
#[must_use]
#[inline]
pub fn crc32_png_chunk(chunk_type: &[u8; 4], payload: &[u8]) -> u32 {
    crc32_ieee_update(crc32_ieee_update(0, chunk_type), payload)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn unfilter_row(filter: u8, cur: &mut [u8], prev: &[u8], bpp: usize) -> Result<(), String> {
    match filter {
        0 => Ok(()),
        1 => {
            for i in bpp..cur.len() {
                cur[i] = cur[i].wrapping_add(cur[i - bpp]);
            }
            Ok(())
        }
        2 => {
            for i in 0..cur.len() {
                cur[i] = cur[i].wrapping_add(prev[i]);
            }
            Ok(())
        }
        3 => {
            for i in 0..cur.len() {
                let a = if i >= bpp { u16::from(cur[i - bpp]) } else { 0 };
                cur[i] = cur[i].wrapping_add(((a + u16::from(prev[i])) / 2) as u8);
            }
            Ok(())
        }
        4 => {
            for i in 0..cur.len() {
                let a = if i >= bpp { cur[i - bpp] } else { 0 };
                let b = prev[i];
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                cur[i] = cur[i].wrapping_add(paeth(a, b, c));
            }
            Ok(())
        }
        _ => Err("invalid PNG scanline filter".to_owned()),
    }
}

#[inline]
fn extract_packed_sample(row: &[u8], bit_depth: u8, x: usize) -> u16 {
    match bit_depth {
        1 => u16::from((row[x >> 3] >> (7 - (x & 7))) & 0x01),
        2 => u16::from((row[x >> 2] >> (6 - ((x & 3) << 1))) & 0x03),
        4 => u16::from((row[x >> 1] >> (4 - ((x & 1) << 2))) & 0x0F),
        8 => u16::from(row[x]),
        16 => u16::from_be_bytes([row[x * 2], row[x * 2 + 1]]),
        _ => 0,
    }
}

#[inline]
fn scale_sample_to_u8(sample: u16, bit_depth: u8) -> u8 {
    match bit_depth {
        1 => if sample != 0 { 255 } else { 0 },
        2 => (sample as u8) * 85,
        4 => (sample as u8) * 17,
        8 => sample as u8,
        16 => (sample >> 8) as u8,
        _ => 0,
    }
}

fn png_pixel_rgba(
    row: &[u8],
    x: usize,
    color_type: u8,
    bit_depth: u8,
    palette: &[[u8; 3]],
    trns: &[u8],
) -> Result<[u8; 4], String> {
    match color_type {
        0 => {
            let s = extract_packed_sample(row, bit_depth, x);
            let g = scale_sample_to_u8(s, bit_depth);
            let a = if trns.len() == 2 && s == u16::from_be_bytes([trns[0], trns[1]]) {
                0
            } else {
                255
            };
            Ok([g, g, g, a])
        }
        2 => {
            if bit_depth == 8 {
                let (r, g, b) = (row[x * 3], row[x * 3 + 1], row[x * 3 + 2]);
                let a = if trns.len() == 6
                    && u16::from(r) == u16::from_be_bytes([trns[0], trns[1]])
                    && u16::from(g) == u16::from_be_bytes([trns[2], trns[3]])
                    && u16::from(b) == u16::from_be_bytes([trns[4], trns[5]])
                {
                    0
                } else {
                    255
                };
                Ok([r, g, b, a])
            } else {
                let off = x * 6;
                let r16 = u16::from_be_bytes([row[off], row[off + 1]]);
                let g16 = u16::from_be_bytes([row[off + 2], row[off + 3]]);
                let b16 = u16::from_be_bytes([row[off + 4], row[off + 5]]);
                let a = if trns.len() == 6
                    && r16 == u16::from_be_bytes([trns[0], trns[1]])
                    && g16 == u16::from_be_bytes([trns[2], trns[3]])
                    && b16 == u16::from_be_bytes([trns[4], trns[5]])
                {
                    0
                } else {
                    255
                };
                Ok([(r16 >> 8) as u8, (g16 >> 8) as u8, (b16 >> 8) as u8, a])
            }
        }
        3 => {
            let idx = usize::from(extract_packed_sample(row, bit_depth, x));
            let rgb = palette.get(idx).copied().ok_or_else(|| "PNG palette OOB".to_owned())?;
            let a = trns.get(idx).copied().unwrap_or(255);
            Ok([rgb[0], rgb[1], rgb[2], a])
        }
        4 => {
            if bit_depth == 8 {
                let g = row[x * 2];
                Ok([g, g, g, row[x * 2 + 1]])
            } else {
                let g = row[x * 4];
                Ok([g, g, g, row[x * 4 + 2]])
            }
        }
        6 => {
            if bit_depth == 8 {
                let o = x * 4;
                Ok([row[o], row[o + 1], row[o + 2], row[o + 3]])
            } else {
                let o = x * 8;
                Ok([row[o], row[o + 2], row[o + 4], row[o + 6]])
            }
        }
        _ => Err("unsupported PNG color type".to_owned()),
    }
}

fn png_valid_depth(color_type: u8, bit_depth: u8) -> bool {
    match color_type {
        0 => matches!(bit_depth, 1 | 2 | 4 | 8 | 16),
        2 | 4 | 6 => matches!(bit_depth, 8 | 16),
        3 => matches!(bit_depth, 1 | 2 | 4 | 8),
        _ => false,
    }
}

fn png_channels(color_type: u8) -> usize {
    match color_type {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 0,
    }
}

/// Decodes a standard or Adam7-interlaced PNG (1/2/4/8/16-bit, Gray/RGB/PLTE/GrayA/RGBA, full
/// `tRNS` transparency) into straight-alpha RGBA8888, enforcing `limits` before allocation.
pub fn decode_png(bytes: &[u8], limits: ImageDecodeLimits) -> Result<RgbaFrame, String> {
    if bytes.len() > limits.max_source_bytes {
        return Err(format!(
            "PNG source size {} exceeds limit {}",
            bytes.len(),
            limits.max_source_bytes
        ));
    }
    if bytes.len() < 33 || bytes[..8] != PNG_SIG {
        return Err("invalid PNG header".to_owned());
    }
    let mut pos = 8usize;
    let (mut width, mut height) = (0u32, 0u32);
    let (mut bit_depth, mut color_type, mut interlace) = (0u8, 0u8, 0u8);
    let (mut saw_ihdr, mut saw_iend) = (false, false);
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat = Vec::new();

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let ctype = [bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len).ok_or_else(|| "PNG chunk overflow".to_owned())?;
        let crc_end = data_end.checked_add(4).ok_or_else(|| "PNG CRC overflow".to_owned())?;
        if crc_end > bytes.len() {
            return Err("truncated PNG chunk".to_owned());
        }
        let payload = &bytes[data_start..data_end];
        let crc = u32::from_be_bytes([
            bytes[data_end],
            bytes[data_end + 1],
            bytes[data_end + 2],
            bytes[data_end + 3],
        ]);
        if crc32_png_chunk(&ctype, payload) != crc {
            return Err("PNG chunk CRC mismatch".to_owned());
        }
        pos = crc_end;

        match &ctype {
            b"IHDR" => {
                if saw_ihdr || payload.len() != 13 {
                    return Err("invalid PNG IHDR".to_owned());
                }
                width = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                height = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
                bit_depth = payload[8];
                color_type = payload[9];
                interlace = payload[12];
                if payload[10] != 0
                    || payload[11] != 0
                    || interlace > 1
                    || !png_valid_depth(color_type, bit_depth)
                {
                    return Err("unsupported PNG format parameters".to_owned());
                }
                check_dimensions(width, height, limits)?;
                saw_ihdr = true;
            }
            b"PLTE" => {
                if !payload.len().is_multiple_of(3) || payload.len() > 768 {
                    return Err("invalid PNG PLTE".to_owned());
                }
                palette = payload.as_chunks::<3>().0.to_vec();
            }
            b"tRNS" => trns = payload.to_vec(),
            b"IDAT" => {
                if !saw_ihdr {
                    return Err("PNG IDAT before IHDR".to_owned());
                }
                if idat.len().saturating_add(payload.len()) > limits.max_source_bytes {
                    return Err("PNG IDAT exceeds max_source_bytes".to_owned());
                }
                idat.extend_from_slice(payload);
            }
            b"IEND" => {
                saw_iend = true;
                break;
            }
            _ => {}
        }
    }

    if !saw_ihdr || !saw_iend || idat.is_empty() {
        return Err("incomplete PNG image".to_owned());
    }
    let channels = png_channels(color_type);
    let bits_per_px = channels * usize::from(bit_depth);
    let bpp = bits_per_px.div_ceil(8).max(1);
    let out_len = check_dimensions(width, height, limits)?;
    let (wu, hu) = (width as usize, height as usize);

    let passes: &[(usize, usize, usize, usize)] = if interlace == 1 {
        &ADAM7_PASSES
    } else {
        &[(0, 1, 0, 1)]
    };

    let mut expected_raw = 0usize;
    for &(x0, xstep, y0, ystep) in passes {
        if x0 >= wu || y0 >= hu {
            continue;
        }
        let pw = (wu - x0).div_ceil(xstep);
        let ph = (hu - y0).div_ceil(ystep);
        let row_bytes = (pw * bits_per_px).div_ceil(8);
        let pass_bytes = (row_bytes + 1)
            .checked_mul(ph)
            .ok_or_else(|| "PNG scanline overflow".to_owned())?;
        expected_raw = expected_raw
            .checked_add(pass_bytes)
            .ok_or_else(|| "PNG scanline overflow".to_owned())?;
    }

    let inflated = inflate_zlib_bounded(&idat, expected_raw)?;
    if inflated.len() != expected_raw {
        return Err("PNG inflated byte count mismatch".to_owned());
    }

    let mut rgba = vec![0u8; out_len];
    let mut offset = 0usize;
    for &(x0, xstep, y0, ystep) in passes {
        if x0 >= wu || y0 >= hu {
            continue;
        }
        let pw = (wu - x0).div_ceil(xstep);
        let ph = (hu - y0).div_ceil(ystep);
        let row_bytes = (pw * bits_per_px).div_ceil(8);
        let mut prev = vec![0u8; row_bytes];
        let mut cur = vec![0u8; row_bytes];
        for py in 0..ph {
            let filter = inflated[offset];
            cur.copy_from_slice(&inflated[offset + 1..offset + 1 + row_bytes]);
            offset += 1 + row_bytes;
            unfilter_row(filter, &mut cur, &prev, bpp)?;
            let dy = y0 + py * ystep;
            for px in 0..pw {
                let dx = x0 + px * xstep;
                let dst = (dy * wu + dx) * 4;
                let c = png_pixel_rgba(&cur, px, color_type, bit_depth, &palette, &trns)?;
                rgba[dst..dst + 4].copy_from_slice(&c);
            }
            std::mem::swap(&mut prev, &mut cur);
        }
    }
    Ok(RgbaFrame { width, height, rgba })
}

/// Validates PNG encode dimensions (`width > 0`, `height > 0`, `<= i32::MAX`) and returns the
/// exact RGBA8888 byte length (`4 * width * height`) when the filtered scanline buffer
/// `(4 * width + 1) * height` fits within `i32::MAX` (RFC 2083 §3.2 chunk limit, guaranteed
/// `<= isize::MAX` on 32-bit and 64-bit targets and safe for 32-bit LZ77 offsets).
#[must_use]
pub fn checked_png_rgba_len(width: u32, height: u32) -> Option<usize> {
    let (_, expected, _) = checked_png_encode_layout(width, height)?;
    Some(expected)
}

fn checked_png_encode_layout(width: u32, height: u32) -> Option<(usize, usize, usize)> {
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return None;
    }
    let wu = u64::from(width);
    let hu = u64::from(height);
    let row_bytes = wu.checked_mul(4)?;
    let raw_len = row_bytes.checked_add(1)?.checked_mul(hu)?;
    let raw_len = usize::try_from(i32::try_from(raw_len).ok()?).ok()?;
    let expected = usize::try_from(row_bytes.checked_mul(hu)?).ok()?;
    let row_bytes = usize::try_from(row_bytes).ok()?;
    Some((row_bytes, expected, raw_len))
}

/// Encodes a borrowed straight-alpha RGBA8888 buffer (`4 * width * height` bytes) as a
/// genuinely compressed RFC 2083 PNG using PNG `Sub` scanline filtering and pure-Rust RFC 1951
/// fixed-Huffman LZ77 deflate compression.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let Some((row_bytes, expected, raw_len)) = checked_png_encode_layout(width, height) else {
        return Err(format!("invalid or overflowing PNG dimensions {width}x{height}"));
    };
    if rgba.len() != expected {
        return Err("RGBA buffer length mismatch".to_owned());
    }
    let hu = height as usize;
    let mut raw = Vec::with_capacity(raw_len);
    for y in 0..hu {
        let row = &rgba[y * row_bytes..(y + 1) * row_bytes];
        raw.push(1); // PNG Sub filter (bpp = 4)
        for i in 0..row_bytes {
            let left = if i >= 4 { row[i - 4] } else { 0 };
            raw.push(row[i].wrapping_sub(left));
        }
    }

    let zlib = deflate_zlib_fixed_lz77(&raw);
    let mut out = Vec::with_capacity(64 + zlib.len());
    out.extend_from_slice(&PNG_SIG);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    push_png_chunk(&mut out, b"IHDR", &ihdr)?;
    push_png_chunk(&mut out, b"IDAT", &zlib)?;
    push_png_chunk(&mut out, b"IEND", &[])?;
    Ok(out)
}

/// Encodes straight-alpha RGBA8888 as a genuinely compressed RFC 2083 PNG using PNG `Sub`
/// scanline filtering and pure-Rust RFC 1951 fixed-Huffman LZ77 deflate compression.
pub fn encode_png(frame: &RgbaFrame) -> Result<Vec<u8>, String> {
    encode_png_rgba(frame.width, frame.height, &frame.rgba)
}

fn push_png_chunk(out: &mut Vec<u8>, ctype: &[u8; 4], payload: &[u8]) -> Result<(), String> {
    let len = u32::try_from(payload.len()).map_err(|_| "PNG chunk overflow".to_owned())?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(ctype);
    out.extend_from_slice(payload);
    out.extend_from_slice(&crc32_png_chunk(ctype, payload).to_be_bytes());
    Ok(())
}

/// Premultiplied BoxAverage downscaler preserving aspect ratio and alpha edges, strictly
/// validating `src.rgba.len() == src.width * src.height * 4` before indexing.
pub fn resize_rgba(src: &RgbaFrame, target_w: u32, target_h: u32) -> Result<RgbaFrame, String> {
    if src.width == 0 || src.height == 0 || target_w == 0 || target_h == 0 {
        return Err("invalid zero resize dimension".to_owned());
    }
    let expected_src = check_dimensions(src.width, src.height, ImageDecodeLimits::default())?;
    if src.rgba.len() != expected_src {
        return Err(format!(
            "source RGBA length {} does not match {}x{} ({} bytes)",
            src.rgba.len(),
            src.width,
            src.height,
            expected_src
        ));
    }
    if src.width == target_w && src.height == target_h {
        return Ok(src.clone());
    }
    let out_len = check_dimensions(target_w, target_h, ImageDecodeLimits::default())?;
    let mut out = vec![0u8; out_len];
    let (swu, shu) = (src.width as usize, src.height as usize);
    let (dwu, dhu) = (target_w as usize, target_h as usize);
    let rx = (src.width as f32) / (target_w as f32);
    let ry = (src.height as f32) / (target_h as f32);

    for dy in 0..dhu {
        let y_lo = (dy as f32) * ry;
        let y_hi = ((dy + 1) as f32) * ry;
        let sy0 = (y_lo.floor() as usize).min(shu - 1);
        let sy1 = (y_hi.ceil() as usize).max(sy0 + 1).min(shu);
        for dx in 0..dwu {
            let x_lo = (dx as f32) * rx;
            let x_hi = ((dx + 1) as f32) * rx;
            let sx0 = (x_lo.floor() as usize).min(swu - 1);
            let sx1 = (x_hi.ceil() as usize).max(sx0 + 1).min(swu);
            let (mut pr, mut pg, mut pb, mut pa, mut total_w) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in sy0..sy1 {
                let wy = ((sy + 1) as f32).min(y_hi) - (sy as f32).max(y_lo);
                if wy <= 0.0 {
                    continue;
                }
                for sx in sx0..sx1 {
                    let wx = ((sx + 1) as f32).min(x_hi) - (sx as f32).max(x_lo);
                    if wx <= 0.0 {
                        continue;
                    }
                    let w = wx * wy;
                    let off = (sy * swu + sx) * 4;
                    let a = f32::from(src.rgba[off + 3]) / 255.0;
                    pr += f32::from(src.rgba[off]) * a * w;
                    pg += f32::from(src.rgba[off + 1]) * a * w;
                    pb += f32::from(src.rgba[off + 2]) * a * w;
                    pa += a * w;
                    total_w += w;
                }
            }
            let d_off = (dy * dwu + dx) * 4;
            if total_w > 0.0 {
                let avg_a = pa / total_w;
                if avg_a > 1e-6 && pa > 0.0 {
                    out[d_off] = (pr / pa).round().clamp(0.0, 255.0) as u8;
                    out[d_off + 1] = (pg / pa).round().clamp(0.0, 255.0) as u8;
                    out[d_off + 2] = (pb / pa).round().clamp(0.0, 255.0) as u8;
                    out[d_off + 3] = (avg_a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    Ok(RgbaFrame { width: target_w, height: target_h, rgba: out })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_png_rgba_len_enforces_rfc2083_scanline_bounds() {
        assert_eq!(checked_png_rgba_len(20_000, 1), Some(80_000));
        assert_eq!(checked_png_rgba_len(536_870_911, 1), Some(2_147_483_644));
        for (w, h) in [
            (0, 4),
            (4, 0),
            (536_870_912, 1),
            (1_073_741_824, 1),
            (i32::MAX as u32, 1),
            (i32::MAX as u32, i32::MAX as u32),
            (u32::MAX, 1),
            (u32::MAX, u32::MAX),
        ] {
            assert_eq!(checked_png_rgba_len(w, h), None, "must reject {w}x{h}");
            assert!(encode_png_rgba(w, h, &[]).is_err(), "encode must reject {w}x{h}");
        }
    }
}
