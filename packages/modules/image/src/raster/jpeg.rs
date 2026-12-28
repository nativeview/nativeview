//! Zero-dependency pure-Rust Baseline DCT JPEG encoder (JFIF APP0, 4:4:4 YCbCr, ISO/IEC 10918-1
//! Annex K quantization & Huffman tables, quality `1..=100`).

use crate::raster::ImageRasterError;

#[rustfmt::skip]
const ZIGZAG: [usize; 64] = [
     0,  1,  8, 16,  9,  2,  3, 10,
    17, 24, 32, 25, 18, 11,  4,  5,
    12, 19, 26, 33, 40, 48, 41, 34,
    27, 20, 13,  6,  7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36,
    29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46,
    53, 60, 61, 54, 47, 55, 62, 63,
];

#[rustfmt::skip]
const BASE_LUMA_QUANT: [u8; 64] = [
    16, 11, 10, 16, 24,  40,  51,  61,
    12, 12, 14, 19, 26,  58,  60,  55,
    14, 13, 16, 24, 40,  57,  69,  56,
    14, 17, 22, 29, 51,  87,  80,  62,
    18, 22, 37, 56, 68, 109, 103,  77,
    24, 35, 55, 64, 81, 104, 113,  92,
    49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103,  99,
];

#[rustfmt::skip]
const BASE_CHROMA_QUANT: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99,
    18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
];

// Standard ISO/IEC 10918-1 Annex K Huffman tables.
const DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_LUMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_CHROMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125];
#[rustfmt::skip]
const AC_LUMA_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

const AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119];
#[rustfmt::skip]
const AC_CHROMA_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

struct HuffTable {
    codes: [(u16, u8); 256],
}

impl HuffTable {
    fn build(bits: &[u8; 16], vals: &[u8]) -> Self {
        let mut codes = [(0u16, 0u8); 256];
        let mut code = 0u16;
        let mut idx = 0usize;
        for (len_minus_1, &count) in bits.iter().enumerate() {
            let bit_len = (len_minus_1 + 1) as u8;
            for _ in 0..count {
                if let Some(&sym) = vals.get(idx) {
                    codes[sym as usize] = (code, bit_len);
                }
                code = code.wrapping_add(1);
                idx += 1;
            }
            code <<= 1;
        }
        Self { codes }
    }
}

struct BitWriter<'a> {
    out: &'a mut Vec<u8>,
    acc: u32,
    bits: u8,
}

impl<'a> BitWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self {
            out,
            acc: 0,
            bits: 0,
        }
    }

    #[inline]
    fn write_bits(&mut self, value: u16, count: u8) {
        if count == 0 {
            return;
        }
        self.acc = (self.acc << count) | u32::from(value & ((1u32 << count) - 1) as u16);
        self.bits += count;
        while self.bits >= 8 {
            self.bits -= 8;
            let byte = ((self.acc >> self.bits) & 0xFF) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0x00);
            }
        }
    }

    fn flush(mut self) {
        if self.bits > 0 {
            let pad = 8 - self.bits;
            self.write_bits((1u16 << pad) - 1, pad);
        }
    }
}

fn scale_quant_table(base: &[u8; 64], quality: u8) -> [u8; 64] {
    let q = u32::from(quality.clamp(1, 100));
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    let mut out = [1u8; 64];
    for i in 0..64 {
        let v = ((u32::from(base[i]) * scale + 50) / 100).clamp(1, 255);
        out[i] = v as u8;
    }
    out
}

fn dct_cos_table() -> [[f32; 8]; 8] {
    let mut c = [[0.0f32; 8]; 8];
    for (u, row) in c.iter_mut().enumerate() {
        let cu = if u == 0 {
            core::f32::consts::FRAC_1_SQRT_2
        } else {
            1.0
        };
        for (x, cell) in row.iter_mut().enumerate() {
            let angle = ((2 * x + 1) as f32) * (u as f32) * core::f32::consts::PI / 16.0;
            *cell = 0.5 * cu * angle.cos();
        }
    }
    c
}

fn fdct_8x8(block: &[f32; 64], cos: &[[f32; 8]; 8]) -> [f32; 64] {
    let mut tmp = [0.0f32; 64];
    for y in 0..8 {
        let row = y * 8;
        for u in 0..8 {
            let mut sum = 0.0f32;
            for x in 0..8 {
                sum += block[row + x] * cos[u][x];
            }
            tmp[row + u] = sum;
        }
    }
    let mut out = [0.0f32; 64];
    for u in 0..8 {
        for v in 0..8 {
            let mut sum = 0.0f32;
            for y in 0..8 {
                sum += tmp[y * 8 + u] * cos[v][y];
            }
            out[v * 8 + u] = sum;
        }
    }
    out
}

#[inline]
fn encode_magnitude(val: i32) -> (u8, u16) {
    if val == 0 {
        return (0, 0);
    }
    let abs = val.unsigned_abs();
    let bits = (32 - abs.leading_zeros()) as u8;
    let code = if val > 0 {
        abs as u16
    } else {
        ((1u32 << bits) - 1 - abs) as u16
    };
    (bits, code)
}

fn encode_block(
    bw: &mut BitWriter<'_>,
    coeffs: &[f32; 64],
    quant: &[u8; 64],
    dc_table: &HuffTable,
    ac_table: &HuffTable,
    prev_dc: &mut i32,
) {
    let mut zz = [0i32; 64];
    for i in 0..64 {
        let src_idx = ZIGZAG[i];
        zz[i] = (coeffs[src_idx] / f32::from(quant[src_idx])).round() as i32;
    }

    // DC differential.
    let diff = zz[0] - *prev_dc;
    *prev_dc = zz[0];
    let (dc_cat, dc_bits) = encode_magnitude(diff);
    let (hcode, hlen) = dc_table.codes[dc_cat as usize];
    bw.write_bits(hcode, hlen);
    bw.write_bits(dc_bits, dc_cat);

    // AC run-length encoding.
    let mut zero_run = 0u8;
    for &ac in &zz[1..] {
        if ac == 0 {
            zero_run += 1;
            continue;
        }
        while zero_run >= 16 {
            let (zrl_code, zrl_len) = ac_table.codes[0xF0];
            bw.write_bits(zrl_code, zrl_len);
            zero_run -= 16;
        }
        let (cat, bits) = encode_magnitude(ac);
        let sym = ((zero_run << 4) | cat) as usize;
        let (ac_code, ac_len) = ac_table.codes[sym];
        bw.write_bits(ac_code, ac_len);
        bw.write_bits(bits, cat);
        zero_run = 0;
    }
    if zero_run > 0 {
        let (eob_code, eob_len) = ac_table.codes[0x00];
        bw.write_bits(eob_code, eob_len);
    }
}

fn write_dqt(out: &mut Vec<u8>, id: u8, table: &[u8; 64]) {
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 67, id]);
    for &idx in &ZIGZAG {
        out.push(table[idx]);
    }
}

fn write_dht(out: &mut Vec<u8>, class_and_id: u8, bits: &[u8; 16], vals: &[u8]) {
    let len = (3 + 16 + vals.len()) as u16;
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&len.to_be_bytes());
    out.push(class_and_id);
    out.extend_from_slice(bits);
    out.extend_from_slice(vals);
}

/// Encodes straight-alpha RGBA8888 pixels into a standard Baseline JFIF JPEG (`quality` in
/// `1..=100`, compositing translucent pixels over `bg_rgb`).
pub fn encode_rgba_jpeg(
    width: u32,
    height: u32,
    rgba: &[u8],
    quality: u8,
    bg_rgb: [u8; 3],
) -> Result<Vec<u8>, ImageRasterError> {
    if width == 0 || height == 0 || width > u32::from(u16::MAX) || height > u32::from(u16::MAX) {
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

    let q_luma = scale_quant_table(&BASE_LUMA_QUANT, quality);
    let q_chroma = scale_quant_table(&BASE_CHROMA_QUANT, quality);
    let dc_luma = HuffTable::build(&DC_LUMA_BITS, &DC_LUMA_VALS);
    let dc_chroma = HuffTable::build(&DC_CHROMA_BITS, &DC_CHROMA_VALS);
    let ac_luma = HuffTable::build(&AC_LUMA_BITS, &AC_LUMA_VALS);
    let ac_chroma = HuffTable::build(&AC_CHROMA_BITS, &AC_CHROMA_VALS);
    let cos = dct_cos_table();

    let mut out = Vec::with_capacity(((width as usize) * (height as usize) / 2).max(1024));
    // SOI + JFIF APP0.
    out.extend_from_slice(&[
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 16, b'J', b'F', b'I', b'F', 0x00, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ]);
    write_dqt(&mut out, 0, &q_luma);
    write_dqt(&mut out, 1, &q_chroma);

    // SOF0 (Baseline DCT, 3 components, 4:4:4 sampling).
    let w16 = (width as u16).to_be_bytes();
    let h16 = (height as u16).to_be_bytes();
    out.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 17, 8, h16[0], h16[1], w16[0], w16[1], 3,
        1, 0x11, 0,
        2, 0x11, 1,
        3, 0x11, 1,
    ]);

    write_dht(&mut out, 0x00, &DC_LUMA_BITS, &DC_LUMA_VALS);
    write_dht(&mut out, 0x10, &AC_LUMA_BITS, &AC_LUMA_VALS);
    write_dht(&mut out, 0x01, &DC_CHROMA_BITS, &DC_CHROMA_VALS);
    write_dht(&mut out, 0x11, &AC_CHROMA_BITS, &AC_CHROMA_VALS);

    // SOS header.
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);

    let mut bw = BitWriter::new(&mut out);
    let mut prev_y = 0i32;
    let mut prev_cb = 0i32;
    let mut prev_cr = 0i32;
    let wu = width as usize;
    let hu = height as usize;

    let mut by = 0usize;
    while by < hu {
        let mut bx = 0usize;
        while bx < wu {
            let mut y_blk = [0.0f32; 64];
            let mut cb_blk = [0.0f32; 64];
            let mut cr_blk = [0.0f32; 64];
            for dy in 0..8 {
                let sy = (by + dy).min(hu - 1);
                for dx in 0..8 {
                    let sx = (bx + dx).min(wu - 1);
                    let off = (sy * wu + sx) * 4;
                    let a = f32::from(rgba[off + 3]) / 255.0;
                    let r = f32::from(rgba[off]) * a + f32::from(bg_rgb[0]) * (1.0 - a);
                    let g = f32::from(rgba[off + 1]) * a + f32::from(bg_rgb[1]) * (1.0 - a);
                    let b = f32::from(rgba[off + 2]) * a + f32::from(bg_rgb[2]) * (1.0 - a);
                    let idx = dy * 8 + dx;
                    y_blk[idx] = (0.299 * r + 0.587 * g + 0.114 * b) - 128.0;
                    cb_blk[idx] = -0.168_736 * r - 0.331_264 * g + 0.5 * b;
                    cr_blk[idx] = 0.5 * r - 0.418_688 * g - 0.081_312 * b;
                }
            }
            let yd = fdct_8x8(&y_blk, &cos);
            let cbd = fdct_8x8(&cb_blk, &cos);
            let crd = fdct_8x8(&cr_blk, &cos);
            encode_block(&mut bw, &yd, &q_luma, &dc_luma, &ac_luma, &mut prev_y);
            encode_block(&mut bw, &cbd, &q_chroma, &dc_chroma, &ac_chroma, &mut prev_cb);
            encode_block(&mut bw, &crd, &q_chroma, &dc_chroma, &ac_chroma, &mut prev_cr);
            bx += 8;
        }
        by += 8;
    }
    bw.flush();
    // EOI.
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}
