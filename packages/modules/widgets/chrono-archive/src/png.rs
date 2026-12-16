//! Zero-dependency uncompressed RGBA PNG encoder for `VariableBlurStyle` alpha masks
//! and embedded raster image attachments inside `.chrono-timeline` archives.

/// Encodes an `RGBA8` (`4 * width * height` bytes) image into a valid PNG byte stream
/// using stored zlib/DEFLATE blocks (zero external dependencies).
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let w = width.max(1) as usize;
    let h = height.max(1) as usize;
    let row_bytes = w * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * h);
    for y in 0..h {
        raw.push(0u8); // Filter type 0 (None)
        let start = y * row_bytes;
        let end = (start + row_bytes).min(rgba.len());
        if start < rgba.len() {
            raw.extend_from_slice(&rgba[start..end]);
            let pad = row_bytes.saturating_sub(end - start);
            if pad > 0 {
                raw.resize(raw.len() + pad, 0);
            }
        } else {
            raw.resize(raw.len() + row_bytes, 0);
        }
    }

    let zlib = wrap_stored_zlib(&raw);
    let mut png = Vec::with_capacity(64 + zlib.len());
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.max(1).to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.max(1).to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    ihdr[10] = 0; // deflate
    ihdr[11] = 0; // filter
    ihdr[12] = 0; // non-interlaced
    write_chunk(&mut png, b"IHDR", &ihdr);
    write_chunk(&mut png, b"IDAT", &zlib);
    write_chunk(&mut png, b"IEND", &[]);
    png
}

/// Generates a vertical alpha-gradient RGBA PNG mask for `VariableBlurStyle` (Filter tag 18).
///
/// Alpha ramps smoothly from `top_alpha` (`0.0..=1.0`) at `y = 0` to `bottom_alpha` at `y = height-1`.
pub fn generate_vertical_alpha_mask_png(
    width: u32,
    height: u32,
    top_alpha: f32,
    bottom_alpha: f32,
) -> Vec<u8> {
    let w = width.max(1);
    let h = height.max(2);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let denom = (h - 1) as f32;
    for y in 0..h {
        let t = (y as f32) / denom;
        let smooth = t * t * (3.0 - 2.0 * t);
        let a = (top_alpha + (bottom_alpha - top_alpha) * smooth).clamp(0.0, 1.0);
        let a_byte = (a * 255.0).round() as u8;
        for _ in 0..w {
            rgba.extend_from_slice(&[255, 255, 255, a_byte]);
        }
    }
    encode_rgba_png(w, h, &rgba)
}

fn wrap_stored_zlib(data: &[u8]) -> Vec<u8> {
    let max_block = 65_535usize;
    let block_count = data.len().div_ceil(max_block).max(1);
    let mut out = Vec::with_capacity(2 + data.len() + block_count * 5 + 4);
    out.push(0x78); // CMF: DEFLATE, 32K window
    out.push(0x01); // FLG: no dict, check bits

    let mut offset = 0usize;
    if data.is_empty() {
        out.push(0x01);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    } else {
        while offset < data.len() {
            let chunk_len = (data.len() - offset).min(max_block);
            let is_final = offset + chunk_len == data.len();
            out.push(u8::from(is_final));
            let len16 = chunk_len as u16;
            out.extend_from_slice(&len16.to_le_bytes());
            out.extend_from_slice(&(!len16).to_le_bytes());
            out.extend_from_slice(&data[offset..offset + chunk_len]);
            offset += chunk_len;
        }
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn write_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(payload);
    let crc = crc32_two(chunk_type, payload);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn crc32_two(a: &[u8], b: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in a.iter().chain(b.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_png_header_and_iend() {
        let png = generate_vertical_alpha_mask_png(4, 16, 0.0, 1.0);
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }
}
