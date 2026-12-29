//! Single-source pure-Rust Baseline DCT JFIF JPEG encoder (4:4:4 YCbCr, safe 16-bit Huffman
//! bit-writer, configurable alpha matte background) shared by `nativeview-web-pack` and
//! `nativeview-image`.

use std::f32::consts::PI;

use super::RgbaFrame;

#[rustfmt::skip]
pub(super) const ZIGZAG: [usize; 64] = [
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

pub(super) fn dct_cos_table() -> [[f32; 8]; 8] {
    let mut t = [[0.0f32; 8]; 8];
    for (u, row) in t.iter_mut().enumerate() {
        let cu = if u == 0 { 1.0 / 2.0f32.sqrt() } else { 1.0 };
        for (x, cell) in row.iter_mut().enumerate() {
            *cell = cu * ((2.0 * x as f32 + 1.0) * u as f32 * PI / 16.0).cos();
        }
    }
    t
}

/// Transposed DCT cosine basis (`t[x][u] = cos[u][x]`) so IDCT reads basis rows contiguously.
pub(super) fn dct_cos_table_transposed() -> [[f32; 8]; 8] {
    let cos = dct_cos_table();
    let mut t = [[0.0f32; 8]; 8];
    for u in 0..8 {
        for x in 0..8 {
            t[x][u] = cos[u][x];
        }
    }
    t
}

/// Separable 2D 8×8 orthogonal transform `0.5 * M * (0.5 * B * M^T)` (plus `+128.0` level shift
/// when `LEVEL_SHIFT` is true). `M = cos` gives FDCT; `M = cos^T` with `LEVEL_SHIFT = true` gives IDCT.
pub(super) fn separable_dct_8x8<const LEVEL_SHIFT: bool>(
    input: &[f32; 64],
    basis: &[[f32; 8]; 8],
) -> [f32; 64] {
    let mut tmp = [0.0f32; 64];
    for r in 0..8 {
        for c in 0..8 {
            let mut sum = 0.0f32;
            for k in 0..8 {
                sum += input[r * 8 + k] * basis[c][k];
            }
            tmp[r * 8 + c] = sum * 0.5;
        }
    }
    let mut out = [0.0f32; 64];
    for r in 0..8 {
        for c in 0..8 {
            let mut sum = 0.0f32;
            for k in 0..8 {
                sum += tmp[k * 8 + c] * basis[r][k];
            }
            out[r * 8 + c] = if LEVEL_SHIFT { sum * 0.5 + 128.0 } else { sum * 0.5 };
        }
    }
    out
}

struct EncHuffTable {
    codes: [(u16, u8); 256],
}

impl EncHuffTable {
    fn build(bits: &[u8; 16], vals: &[u8]) -> Self {
        let mut codes = [(0u16, 0u8); 256];
        let mut code = 0u16;
        let mut idx = 0usize;
        for (lm1, &cnt) in bits.iter().enumerate() {
            let bl = (lm1 + 1) as u8;
            for _ in 0..cnt {
                if let Some(&sym) = vals.get(idx) {
                    codes[sym as usize] = (code, bl);
                }
                code = code.wrapping_add(1);
                idx += 1;
            }
            code <<= 1;
        }
        Self { codes }
    }
}

struct MsbBitWriter<'a> {
    out: &'a mut Vec<u8>,
    acc: u32,
    bits: u8,
}

impl<'a> MsbBitWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self { out, acc: 0, bits: 0 }
    }

    fn write_bits(&mut self, value: u16, count: u8) {
        if count == 0 {
            return;
        }
        let mask = (1u32 << count) - 1;
        self.acc = (self.acc << count) | (u32::from(value) & mask);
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

fn scale_quant(base: &[u8; 64], quality: u8) -> [u8; 64] {
    let q = i32::from(quality.clamp(1, 100));
    let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
    let mut out = [1u8; 64];
    for i in 0..64 {
        let v = (i32::from(base[i]) * scale + 50) / 100;
        out[i] = v.clamp(1, 255) as u8;
    }
    out
}

fn bit_category(val: i32) -> (u8, u16) {
    if val == 0 {
        return (0, 0);
    }
    let abs = val.unsigned_abs();
    let cat = (32 - abs.leading_zeros()) as u8;
    let bits = if val > 0 {
        val as u16
    } else {
        ((1i32 << cat) - 1 + val) as u16
    };
    (cat, bits)
}

fn encode_dct_unit(
    block: &[f32; 64],
    cos: &[[f32; 8]; 8],
    quant: &[u8; 64],
    prev_dc: &mut i32,
    dc_tbl: &EncHuffTable,
    ac_tbl: &EncHuffTable,
    bw: &mut MsbBitWriter<'_>,
) {
    let freq = separable_dct_8x8::<false>(block, cos);
    let mut zz = [0i32; 64];
    for i in 0..64 {
        let q = f32::from(quant[ZIGZAG[i]]);
        zz[i] = (freq[ZIGZAG[i]] / q).round() as i32;
    }
    let diff = zz[0] - *prev_dc;
    *prev_dc = zz[0];
    let (dc_cat, dc_bits) = bit_category(diff);
    let (hc, hl) = dc_tbl.codes[dc_cat as usize];
    bw.write_bits(hc, hl);
    bw.write_bits(dc_bits, dc_cat);

    let mut last_nz = 63usize;
    while last_nz > 0 && zz[last_nz] == 0 {
        last_nz -= 1;
    }
    let mut i = 1usize;
    while i <= last_nz {
        let mut zeros = 0u8;
        while i <= last_nz && zz[i] == 0 {
            zeros += 1;
            i += 1;
            if zeros == 16 {
                let (z_c, z_l) = ac_tbl.codes[0xF0];
                bw.write_bits(z_c, z_l);
                zeros = 0;
            }
        }
        let (ac_cat, ac_bits) = bit_category(zz[i]);
        let sym = (zeros << 4) | ac_cat;
        let (ac_c, ac_l) = ac_tbl.codes[sym as usize];
        bw.write_bits(ac_c, ac_l);
        bw.write_bits(ac_bits, ac_cat);
        i += 1;
    }
    if last_nz < 63 {
        let (eob_c, eob_l) = ac_tbl.codes[0x00];
        bw.write_bits(eob_c, eob_l);
    }
}

/// Encodes straight-alpha RGBA8888 pixels into a Baseline JFIF JPEG (`quality` in `1..=100`),
/// compositing translucent pixels over `bg_rgb`.
pub fn encode_jpeg_with_bg(
    width: u32,
    height: u32,
    rgba: &[u8],
    quality: u8,
    bg_rgb: [u8; 3],
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > 65_535 || height > 65_535 {
        return Err(format!("invalid JPEG dimensions {width}x{height}"));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "JPEG pixel buffer overflow".to_owned())?;
    if rgba.len() != expected {
        return Err("RGBA buffer length mismatch for JPEG encode".to_owned());
    }

    let luma_q = scale_quant(&BASE_LUMA_QUANT, quality);
    let chroma_q = scale_quant(&BASE_CHROMA_QUANT, quality);
    let dc_l = EncHuffTable::build(&DC_LUMA_BITS, &DC_LUMA_VALS);
    let dc_c = EncHuffTable::build(&DC_CHROMA_BITS, &DC_CHROMA_VALS);
    let ac_l = EncHuffTable::build(&AC_LUMA_BITS, &AC_LUMA_VALS);
    let ac_c = EncHuffTable::build(&AC_CHROMA_BITS, &AC_CHROMA_VALS);
    let cos = dct_cos_table();

    let mut out = Vec::with_capacity(expected / 4 + 1024);
    out.extend_from_slice(&[0xFF, 0xD8]); // SOI
    out.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00,
        0x01, 0x00, 0x00,
    ]);
    for (id, qt) in [(0u8, &luma_q), (1u8, &chroma_q)] {
        out.extend_from_slice(&[0xFF, 0xDB, 0x00, 67, id]);
        for &zi in &ZIGZAG {
            out.push(qt[zi]);
        }
    }
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 17, 8]);
    out.extend_from_slice(&(height as u16).to_be_bytes());
    out.extend_from_slice(&(width as u16).to_be_bytes());
    out.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);
    for (tc_th, bits, vals) in [
        (0x00u8, &DC_LUMA_BITS, &DC_LUMA_VALS[..]),
        (0x10u8, &AC_LUMA_BITS, &AC_LUMA_VALS[..]),
        (0x01u8, &DC_CHROMA_BITS, &DC_CHROMA_VALS[..]),
        (0x11u8, &AC_CHROMA_BITS, &AC_CHROMA_VALS[..]),
    ] {
        let seg_len = (19 + vals.len()) as u16;
        out.extend_from_slice(&[0xFF, 0xC4]);
        out.extend_from_slice(&seg_len.to_be_bytes());
        out.push(tc_th);
        out.extend_from_slice(bits);
        out.extend_from_slice(vals);
    }
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0x00, 0x3F, 0x00]);

    let (w, h) = (width as usize, height as usize);
    let (bg_r, bg_g, bg_b) = (f32::from(bg_rgb[0]), f32::from(bg_rgb[1]), f32::from(bg_rgb[2]));
    let mut bw = MsbBitWriter::new(&mut out);
    let (mut prev_y, mut prev_cb, mut prev_cr) = (0i32, 0i32, 0i32);
    let (mut by, mut bcb, mut bcr) = ([0.0f32; 64], [0.0f32; 64], [0.0f32; 64]);

    for mcu_y in (0..h).step_by(8) {
        for mcu_x in (0..w).step_by(8) {
            for dy in 0..8 {
                let sy = (mcu_y + dy).min(h - 1);
                for dx in 0..8 {
                    let sx = (mcu_x + dx).min(w - 1);
                    let off = (sy * w + sx) * 4;
                    let a = f32::from(rgba[off + 3]) / 255.0;
                    let r = f32::from(rgba[off]) * a + bg_r * (1.0 - a);
                    let g = f32::from(rgba[off + 1]) * a + bg_g * (1.0 - a);
                    let b = f32::from(rgba[off + 2]) * a + bg_b * (1.0 - a);
                    let idx = dy * 8 + dx;
                    by[idx] = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                    bcb[idx] = -0.168736 * r - 0.331264 * g + 0.5 * b;
                    bcr[idx] = 0.5 * r - 0.418688 * g - 0.081312 * b;
                }
            }
            encode_dct_unit(&by, &cos, &luma_q, &mut prev_y, &dc_l, &ac_l, &mut bw);
            encode_dct_unit(&bcb, &cos, &chroma_q, &mut prev_cb, &dc_c, &ac_c, &mut bw);
            encode_dct_unit(&bcr, &cos, &chroma_q, &mut prev_cr, &dc_c, &ac_c, &mut bw);
        }
    }
    bw.flush();
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}

/// Encodes an [`RgbaFrame`] into a Baseline JFIF JPEG (`quality` in `1..=100`, white matte).
pub fn encode_jpeg(frame: &RgbaFrame, quality: u8) -> Result<Vec<u8>, String> {
    encode_jpeg_with_bg(frame.width, frame.height, &frame.rgba, quality, [255, 255, 255])
}
