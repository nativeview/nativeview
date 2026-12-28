//! Zero-dependency pure-Rust RIFF VP8L lossless WebP encoder (RFC 9649).
//!
//! Emits a strictly spec-compliant `RIFF....WEBPVP8L` bitstream decodable by Skia (`libwebp`),
//! Chrome, Safari, Firefox, ImageIO, and Android without requiring any external encoder crate.

use crate::raster::ImageRasterError;

/// Maximum single-axis dimension supported by the 14-bit VP8L header (`16384`).
pub const MAX_VP8L_DIMENSION: u32 = 16_384;

struct LsbBitWriter {
    out: Vec<u8>,
    acc: u64,
    bits: u32,
}

impl LsbBitWriter {
    fn with_capacity(cap: usize) -> Self {
        Self {
            out: Vec::with_capacity(cap),
            acc: 0,
            bits: 0,
        }
    }

    #[inline]
    fn write_bits(&mut self, value: u64, count: u32) {
        self.acc |= (value & ((1u64 << count) - 1)) << self.bits;
        self.bits += count;
        while self.bits >= 8 {
            self.out.push((self.acc & 0xFF) as u8);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push((self.acc & 0xFF) as u8);
        }
        self.out
    }
}

/// Writes a normal VP8L canonical prefix code giving all 256 literal symbols `0..=255` an exact
/// 8-bit codeword (so symbol `s` encodes as `s.reverse_bits()`).
///
/// Per RFC 9649 §3.7.2.1.2, `kCodeLengthCodeOrder` is:
/// `[17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]`.
/// Symbol `0` sits at index `2` and symbol `8` sits at index `11`, requiring 12 code-length
/// entries (`12 - 4 = 8` in the 4-bit header).
fn write_uniform_8bit_prefix_code(bw: &mut LsbBitWriter, has_extra_symbols: bool) {
    // Normal prefix code (`is_simple_code = 0`).
    bw.write_bits(0, 1);

    // `num_code_lengths = 12` -> encode `12 - 4 = 8` in 4 bits.
    // Assign length 1 to symbol `0` (index 2 -> bit `0`) and symbol `8` (index 11 -> bit `1`).
    bw.write_bits(8, 4);
    for idx in 0..12 {
        let len = if idx == 2 || idx == 11 { 1 } else { 0 };
        bw.write_bits(len, 3);
    }

    if has_extra_symbols {
        // Limit decoded code lengths to `max_symbol = 256` (`2 + 254` with `length_nbits = 8`).
        bw.write_bits(1, 1); // use_max_symbol = true
        bw.write_bits(3, 3); // (8 - 2) / 2 = 3 -> 8 bits follow
        bw.write_bits(254, 8); // max_symbol = 2 + 254 = 256
    } else {
        bw.write_bits(0, 1); // use_max_symbol = false (alphabet size is already 256)
    }

    // Write 256 ones -> every literal `0..=255` receives code length 8.
    for _ in 0..256 {
        bw.write_bits(1, 1);
    }
}

/// Writes a trivial 1-symbol simple VP8L prefix code (used for the unused distance alphabet).
fn write_single_symbol_prefix_code(bw: &mut LsbBitWriter, symbol: u8) {
    bw.write_bits(1, 1); // is_simple_code = 1
    bw.write_bits(0, 1); // num_symbols - 1 = 0 (1 symbol)
    bw.write_bits(0, 1); // is_first_8bits = 0 (1-bit symbol `0` or `1`)
    bw.write_bits(u64::from(symbol & 1), 1);
}

/// Encodes straight-alpha RGBA8888 pixels into a lossless RIFF VP8L WebP container.
pub fn encode_rgba_webp(
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Vec<u8>, ImageRasterError> {
    if width == 0 || height == 0 || width > MAX_VP8L_DIMENSION || height > MAX_VP8L_DIMENSION {
        return Err(ImageRasterError::InvalidDimensions { width, height });
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(ImageRasterError::InvalidDimensions { width, height })?;
    if rgba.len() != expected {
        return Err(ImageRasterError::InvalidBufferLength {
            expected,
            actual: rgba.len(),
        });
    }

    let has_alpha = rgba.as_chunks::<4>().0.iter().any(|px| px[3] < 255);
    let mut bw = LsbBitWriter::with_capacity(expected + 256);

    // VP8L signature byte `0x2F` + 28-bit image size / alpha / version header.
    bw.write_bits(0x2F, 8);
    bw.write_bits(u64::from(width - 1), 14);
    bw.write_bits(u64::from(height - 1), 14);
    bw.write_bits(u64::from(has_alpha), 1);
    bw.write_bits(0, 3); // version = 0

    // No transforms (`0`), no color cache (`0`), no meta-prefix codes (`0`).
    bw.write_bits(0, 1);
    bw.write_bits(0, 1);
    bw.write_bits(0, 1);

    // 5 prefix code groups: Green (280 symbols), Red (256), Blue (256), Alpha (256), Distance (40).
    write_uniform_8bit_prefix_code(&mut bw, true);
    write_uniform_8bit_prefix_code(&mut bw, false);
    write_uniform_8bit_prefix_code(&mut bw, false);
    write_uniform_8bit_prefix_code(&mut bw, false);
    write_single_symbol_prefix_code(&mut bw, 0);

    // Pixel stream in VP8L channel order: Green, Red, Blue, Alpha (each bit-reversed for canonical LSB).
    for px in rgba.as_chunks::<4>().0 {
        bw.write_bits(u64::from(px[1].reverse_bits()), 8);
        bw.write_bits(u64::from(px[0].reverse_bits()), 8);
        bw.write_bits(u64::from(px[2].reverse_bits()), 8);
        bw.write_bits(u64::from(px[3].reverse_bits()), 8);
    }

    let vp8l = bw.finish();
    let padded_vp8l_len = vp8l.len() + (vp8l.len() & 1);
    let riff_payload_len = 4 + 8 + padded_vp8l_len;
    let riff_size = u32::try_from(riff_payload_len)
        .map_err(|_| ImageRasterError::InvalidDimensions { width, height })?;
    let vp8l_size = u32::try_from(vp8l.len())
        .map_err(|_| ImageRasterError::InvalidDimensions { width, height })?;

    let mut out = Vec::with_capacity(12 + 8 + padded_vp8l_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(b"VP8L");
    out.extend_from_slice(&vp8l_size.to_le_bytes());
    out.extend_from_slice(&vp8l);
    if vp8l.len() & 1 == 1 {
        out.push(0);
    }
    Ok(out)
}
