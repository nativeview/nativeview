//! Pure-Rust PNG decoder for PDF Image XObjects: 1/2/4/8/16-bit Grayscale, RGB, Indexed `PLTE`,
//! Gray+Alpha, RGBA, Gray/RGB/Indexed `tRNS` transparency color keys, all 5 PNG scanline filters,
//! Adam7 interlacing, and bounded zlib decompression guarding against zip bombs.

use std::io::Read as _;

use flate2::read::ZlibDecoder;

use super::encode::flate_compress;
use super::image::{EncodedPdfImage, MAX_DECODED_PIXELS, MAX_IMAGE_DIM};

const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

const ADAM7_X_START: [usize; 7] = [0, 4, 0, 2, 0, 1, 0];
const ADAM7_Y_START: [usize; 7] = [0, 0, 4, 0, 2, 0, 1];
const ADAM7_X_STEP: [usize; 7] = [8, 8, 4, 4, 2, 2, 1];
const ADAM7_Y_STEP: [usize; 7] = [8, 8, 8, 4, 4, 2, 2];

#[derive(Clone, Copy)]
pub(crate) struct PngHeader {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bit_depth: u8,
    pub(crate) color_type: u8,
    pub(crate) interlace: u8,
}

fn valid_color_and_depth(color_type: u8, bit_depth: u8) -> bool {
    matches!(
        (color_type, bit_depth),
        (0, 1 | 2 | 4 | 8 | 16) | (2, 8 | 16) | (3, 1 | 2 | 4 | 8) | (4, 8 | 16) | (6, 8 | 16)
    )
}

fn channels_for(color_type: u8) -> Option<usize> {
    match color_type {
        0 | 3 => Some(1),
        2 => Some(3),
        4 => Some(2),
        6 => Some(4),
        _ => None,
    }
}

/// Validates PNG signature and full `IHDR` header (same rules as [`encode_png`]).
pub(crate) fn parse_png_header(data: &[u8]) -> Option<PngHeader> {
    if data.len() < 33 || data[..8] != PNG_SIG || &data[12..16] != b"IHDR" {
        return None;
    }
    let len = u32::from_be_bytes([data[8], data[9], data[10], data[11]]);
    if len != 13 {
        return None;
    }
    let width = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
    let height = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
    let bit_depth = data[24];
    let color_type = data[25];
    let compression = data[26];
    let filter_method = data[27];
    let interlace = data[28];
    if compression != 0 || filter_method != 0 || interlace > 1 {
        return None;
    }
    if !valid_color_and_depth(color_type, bit_depth) {
        return None;
    }
    if width == 0 || height == 0 || width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
        return None;
    }
    if u64::from(width) * u64::from(height) > MAX_DECODED_PIXELS {
        return None;
    }
    Some(PngHeader {
        width,
        height,
        bit_depth,
        color_type,
        interlace,
    })
}

#[inline]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i32::from(a) + i32::from(b) - i32::from(c);
    let pa = (p - i32::from(a)).abs();
    let pb = (p - i32::from(b)).abs();
    let pc = (p - i32::from(c)).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn row_byte_len(width: usize, channels: usize, bit_depth: u8) -> Option<usize> {
    let bits = width
        .checked_mul(channels)?
        .checked_mul(usize::from(bit_depth))?;
    Some(bits.div_ceil(8))
}

fn expected_inflated_len(hdr: &PngHeader, channels: usize) -> Option<usize> {
    let w = hdr.width as usize;
    let h = hdr.height as usize;
    if hdr.interlace == 0 {
        let rb = row_byte_len(w, channels, hdr.bit_depth)?;
        h.checked_mul(rb.checked_add(1)?)
    } else {
        let mut total = 0usize;
        for pass in 0..7 {
            let pw = if w > ADAM7_X_START[pass] {
                (w - ADAM7_X_START[pass]).div_ceil(ADAM7_X_STEP[pass])
            } else {
                0
            };
            let ph = if h > ADAM7_Y_START[pass] {
                (h - ADAM7_Y_START[pass]).div_ceil(ADAM7_Y_STEP[pass])
            } else {
                0
            };
            if pw > 0 && ph > 0 {
                let rb = row_byte_len(pw, channels, hdr.bit_depth)?;
                total = total.checked_add(ph.checked_mul(rb.checked_add(1)?)?)?;
            }
        }
        Some(total)
    }
}

#[inline]
fn unpack_sample(row: &[u8], idx: usize, bit_depth: u8) -> u8 {
    match bit_depth {
        1 => (row[idx / 8] >> (7 - (idx % 8))) & 1,
        2 => (row[idx / 4] >> (6 - (idx % 4) * 2)) & 3,
        4 => (row[idx / 2] >> (4 - (idx % 2) * 4)) & 15,
        8 => row[idx],
        _ => 0,
    }
}

#[inline]
fn scale_sub_byte(val: u8, bit_depth: u8) -> u8 {
    match bit_depth {
        1 => {
            if val != 0 {
                255
            } else {
                0
            }
        }
        2 => val * 85,
        4 => val * 17,
        _ => val,
    }
}

struct DecodeCtx<'a> {
    hdr: PngHeader,
    palette: &'a [u8],
    trns: &'a [u8],
    is_gray: bool,
    color_out: Vec<u8>,
    alpha_out: Vec<u8>,
    has_alpha: bool,
}

impl<'a> DecodeCtx<'a> {
    fn decode_pixel_into(&mut self, dst_idx: usize, cur_row: &[u8], x: usize) -> Option<()> {
        let bd = self.hdr.bit_depth;
        let bps = usize::from(bd.max(8) / 8);
        match self.hdr.color_type {
            0 => {
                let (raw16, g8) = if bd == 16 {
                    let b = x * 2;
                    let v = u16::from_be_bytes([cur_row[b], cur_row[b + 1]]);
                    (v, cur_row[b])
                } else {
                    let s = unpack_sample(cur_row, x, bd);
                    (u16::from(s), scale_sub_byte(s, bd))
                };
                self.color_out[dst_idx] = g8;
                let a = if self.trns.len() >= 2
                    && u16::from_be_bytes([self.trns[0], self.trns[1]]) == raw16
                {
                    self.has_alpha = true;
                    0
                } else {
                    255
                };
                self.alpha_out[dst_idx] = a;
            }
            2 => {
                let b = x * 3 * bps;
                let (r16, g16, b16) = if bd == 16 {
                    (
                        u16::from_be_bytes([cur_row[b], cur_row[b + 1]]),
                        u16::from_be_bytes([cur_row[b + 2], cur_row[b + 3]]),
                        u16::from_be_bytes([cur_row[b + 4], cur_row[b + 5]]),
                    )
                } else {
                    (
                        u16::from(cur_row[b]),
                        u16::from(cur_row[b + 1]),
                        u16::from(cur_row[b + 2]),
                    )
                };
                let o = dst_idx * 3;
                self.color_out[o] = cur_row[b];
                self.color_out[o + 1] = cur_row[b + bps];
                self.color_out[o + 2] = cur_row[b + bps * 2];
                let a = if self.trns.len() >= 6
                    && u16::from_be_bytes([self.trns[0], self.trns[1]]) == r16
                    && u16::from_be_bytes([self.trns[2], self.trns[3]]) == g16
                    && u16::from_be_bytes([self.trns[4], self.trns[5]]) == b16
                {
                    self.has_alpha = true;
                    0
                } else {
                    255
                };
                self.alpha_out[dst_idx] = a;
            }
            3 => {
                let idx = usize::from(unpack_sample(cur_row, x, bd));
                let po = idx * 3;
                if po + 3 > self.palette.len() {
                    return None;
                }
                let o = dst_idx * 3;
                self.color_out[o..o + 3].copy_from_slice(&self.palette[po..po + 3]);
                let a = self.trns.get(idx).copied().unwrap_or(255);
                if a < 255 {
                    self.has_alpha = true;
                }
                self.alpha_out[dst_idx] = a;
            }
            4 => {
                let b = x * 2 * bps;
                self.color_out[dst_idx] = cur_row[b];
                let a = cur_row[b + bps];
                if a < 255 {
                    self.has_alpha = true;
                }
                self.alpha_out[dst_idx] = a;
            }
            6 => {
                let b = x * 4 * bps;
                let o = dst_idx * 3;
                self.color_out[o] = cur_row[b];
                self.color_out[o + 1] = cur_row[b + bps];
                self.color_out[o + 2] = cur_row[b + bps * 2];
                let a = cur_row[b + bps * 3];
                if a < 255 {
                    self.has_alpha = true;
                }
                self.alpha_out[dst_idx] = a;
            }
            _ => return None,
        }
        Some(())
    }

    #[allow(clippy::too_many_arguments)]
    fn unfilter_pass(
        &mut self,
        inflated: &[u8],
        cursor: &mut usize,
        pw: usize,
        ph: usize,
        x_start: usize,
        y_start: usize,
        x_step: usize,
        y_step: usize,
        channels: usize,
    ) -> Option<()> {
        let rb = row_byte_len(pw, channels, self.hdr.bit_depth)?;
        let filter_bpp = ((channels * usize::from(self.hdr.bit_depth)).div_ceil(8)).max(1);
        let mut prev_row = vec![0u8; rb];
        let mut cur_row = vec![0u8; rb];
        let full_w = self.hdr.width as usize;

        for py in 0..ph {
            let filter = *inflated.get(*cursor)?;
            *cursor += 1;
            let src = inflated.get(*cursor..*cursor + rb)?;
            *cursor += rb;
            for i in 0..rb {
                let left = if i >= filter_bpp {
                    cur_row[i - filter_bpp]
                } else {
                    0
                };
                let up = prev_row[i];
                let up_left = if i >= filter_bpp {
                    prev_row[i - filter_bpp]
                } else {
                    0
                };
                cur_row[i] = match filter {
                    0 => src[i],
                    1 => src[i].wrapping_add(left),
                    2 => src[i].wrapping_add(up),
                    3 => src[i].wrapping_add(((u16::from(left) + u16::from(up)) / 2) as u8),
                    4 => src[i].wrapping_add(paeth(left, up, up_left)),
                    _ => return None,
                };
            }
            let dy = y_start + py * y_step;
            for px in 0..pw {
                let dx = x_start + px * x_step;
                self.decode_pixel_into(dy * full_w + dx, &cur_row, px)?;
            }
            std::mem::swap(&mut prev_row, &mut cur_row);
        }
        Some(())
    }
}

/// Decodes a PNG bitstream into `/Filter /FlateDecode` RGB/Gray + optional `/SMask` alpha.
pub(crate) fn encode_png(data: &[u8]) -> Option<EncodedPdfImage> {
    let hdr = parse_png_header(data)?;
    let channels = channels_for(hdr.color_type)?;
    let mut pos = 8usize;
    let mut saw_ihdr = false;
    let mut palette: Vec<u8> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();

    while pos + 12 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let kind = &data[pos + 4..pos + 8];
        let payload_start = pos + 8;
        let payload_end = payload_start.checked_add(len)?;
        let next_pos = payload_end.checked_add(4)?;
        if next_pos > data.len() {
            return None;
        }
        let payload = &data[payload_start..payload_end];
        match kind {
            b"IHDR" => {
                if saw_ihdr {
                    return None;
                }
                saw_ihdr = true;
            }
            b"PLTE" => palette.extend_from_slice(payload),
            b"tRNS" => trns.extend_from_slice(payload),
            b"IDAT" => idat.extend_from_slice(payload),
            b"IEND" => break,
            _ => {}
        }
        pos = next_pos;
    }

    if !saw_ihdr || idat.is_empty() || (hdr.color_type == 3 && palette.is_empty()) {
        return None;
    }

    let expected_raw = expected_inflated_len(&hdr, channels)?;
    // Bounded zlib inflate to guard against decompression bombs.
    let mut inflated = Vec::with_capacity(expected_raw.min(1_048_576));
    let mut decoder = ZlibDecoder::new(idat.as_slice()).take((expected_raw as u64) + 1);
    decoder.read_to_end(&mut inflated).ok()?;
    if inflated.len() != expected_raw {
        return None;
    }

    let px_count = (hdr.width as usize).checked_mul(hdr.height as usize)?;
    let is_gray = matches!(hdr.color_type, 0 | 4);
    let mut ctx = DecodeCtx {
        hdr,
        palette: &palette,
        trns: &trns,
        is_gray,
        color_out: vec![0u8; px_count * if is_gray { 1 } else { 3 }],
        alpha_out: vec![255u8; px_count],
        has_alpha: false,
    };

    let mut cursor = 0usize;
    if hdr.interlace == 0 {
        ctx.unfilter_pass(
            &inflated,
            &mut cursor,
            hdr.width as usize,
            hdr.height as usize,
            0,
            0,
            1,
            1,
            channels,
        )?;
    } else {
        let w = hdr.width as usize;
        let h = hdr.height as usize;
        for pass in 0..7 {
            let pw = if w > ADAM7_X_START[pass] {
                (w - ADAM7_X_START[pass]).div_ceil(ADAM7_X_STEP[pass])
            } else {
                0
            };
            let ph = if h > ADAM7_Y_START[pass] {
                (h - ADAM7_Y_START[pass]).div_ceil(ADAM7_Y_STEP[pass])
            } else {
                0
            };
            if pw > 0 && ph > 0 {
                ctx.unfilter_pass(
                    &inflated,
                    &mut cursor,
                    pw,
                    ph,
                    ADAM7_X_START[pass],
                    ADAM7_Y_START[pass],
                    ADAM7_X_STEP[pass],
                    ADAM7_Y_STEP[pass],
                    channels,
                )?;
            }
        }
    }

    let smask_stream = if ctx.has_alpha {
        Some(flate_compress(&ctx.alpha_out)?)
    } else {
        None
    };
    Some(EncodedPdfImage {
        width: hdr.width,
        height: hdr.height,
        bits_per_component: 8,
        color_space: if ctx.is_gray {
            "/DeviceGray"
        } else {
            "/DeviceRGB"
        },
        filter: "/FlateDecode",
        stream: flate_compress(&ctx.color_out)?,
        smask_stream,
    })
}
