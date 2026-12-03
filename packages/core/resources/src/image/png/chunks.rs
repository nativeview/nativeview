//! Zero-copy RFC 2083 PNG chunk parser, CRC32 validator, header peek, `IDAT` `BufRead` stream,
//! and minimal 8-bit RGB / RGBA PNG encoders.

use std::io::{self, BufRead, Read, Write};

use flate2::write::ZlibEncoder;
use flate2::Compression;

use super::super::{ImageDecodeError, MAX_IMAGE_DIMENSION};

/// Maximum compressed IDAT payload accepted from a PNG stream (64 MiB).
const MAX_COMPRESSED_IDAT_BYTES: usize = 64 * 1024 * 1024;
const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

const fn make_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            if c & 1 != 0 {
                c = 0xEDB8_8320 ^ (c >> 1);
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

const CRC32_TABLE: [u32; 256] = make_crc32_table();

fn crc32_ieee(chunk_type: &[u8], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in chunk_type.iter().chain(data.iter()) {
        let idx = ((crc ^ b as u32) & 0xFF) as usize;
        crc = CRC32_TABLE[idx] ^ (crc >> 8);
    }
    !crc
}

/// Peeks `(width, height)` from a PNG header (`IHDR`) in O(1) with zero heap allocations.
pub fn peek_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || bytes[..8] != PNG_SIGNATURE {
        return None;
    }
    let ihdr_len = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if ihdr_len != 13 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return None;
    }
    Some((width, height))
}

/// Encodes a tight 24-bit RGB buffer (`width * height * 3` bytes) into a standard RFC 2083 PNG.
pub fn encode_rgb_png(width: u32, height: u32, rgb: &[u8]) -> io::Result<Vec<u8>> {
    encode_png(width, height, 3, 2, rgb)
}

/// Encodes a tight 32-bit straight-alpha RGBA buffer (`width * height * 4` bytes) into a standard
/// RFC 2083 PNG (color type 6, 8-bit truecolor + alpha).
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> io::Result<Vec<u8>> {
    encode_png(width, height, 4, 6, rgba)
}

fn encode_png(
    width: u32,
    height: u32,
    channels: usize,
    color_type: u8,
    raw: &[u8],
) -> io::Result<Vec<u8>> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(channels))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "PNG dimensions overflow"))?;
    if width == 0 || height == 0 || raw.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "invalid {channels}-channel buffer length {} for {}x{} PNG",
                raw.len(),
                width,
                height
            ),
        ));
    }
    let stride = (width as usize) * channels;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    for y in 0..height as usize {
        encoder.write_all(&[0u8])?;
        encoder.write_all(&raw[y * stride..(y + 1) * stride])?;
    }
    let idat = encoder.finish()?;

    let mut out = Vec::with_capacity(PNG_SIGNATURE.len() + 57 + idat.len());
    out.extend_from_slice(&PNG_SIGNATURE);

    let push_chunk = |dst: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]| {
        dst.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        dst.extend_from_slice(tag);
        dst.extend_from_slice(payload);
        let crc = crc32_ieee(tag, payload);
        dst.extend_from_slice(&crc.to_be_bytes());
    };

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = color_type;
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &idat);
    push_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PngHeader {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bit_depth: u8,
    pub(crate) color_type: u8,
    pub(crate) interlace: u8,
}

impl PngHeader {
    pub(crate) fn channels(self) -> usize {
        match self.color_type {
            0 => 1,
            2 => 3,
            3 => 1,
            4 => 2,
            6 => 4,
            _ => 0,
        }
    }

    pub(crate) fn bits_per_pixel(self) -> usize {
        self.channels() * (self.bit_depth as usize)
    }

    pub(crate) fn filter_bpp(self) -> usize {
        self.bits_per_pixel().div_ceil(8).max(1)
    }

    pub(crate) fn scanline_bytes(self, pass_width: u32) -> Result<usize, ImageDecodeError> {
        let bits = (pass_width as usize)
            .checked_mul(self.bits_per_pixel())
            .ok_or_else(|| ImageDecodeError::InvalidPng("scanline size overflow".to_string()))?;
        Ok(bits.div_ceil(8))
    }
}

pub(crate) struct ParsedPngMeta {
    pub(crate) hdr: PngHeader,
    palette: [[u8; 3]; 256],
    palette_len: u16,
    has_palette: bool,
    trns: [u8; 256],
    trns_len: u16,
    has_trns: bool,
    pub(crate) first_idat_chunk_offset: usize,
    pub(crate) idat_end_offset: usize,
}

impl ParsedPngMeta {
    #[inline]
    pub(crate) fn palette(&self) -> Option<&[[u8; 3]]> {
        self.has_palette
            .then_some(&self.palette[..self.palette_len as usize])
    }

    #[inline]
    pub(crate) fn trns(&self) -> Option<&[u8]> {
        self.has_trns
            .then_some(&self.trns[..self.trns_len as usize])
    }
}

pub(crate) fn parse_png_chunks(bytes: &[u8]) -> Result<ParsedPngMeta, ImageDecodeError> {
    if bytes.len() < PNG_SIGNATURE.len() || bytes[..8] != PNG_SIGNATURE {
        return Err(ImageDecodeError::InvalidPng(
            "bad PNG signature".to_string(),
        ));
    }

    let mut pos = 8usize;
    let mut header: Option<PngHeader> = None;
    let mut palette = [[0u8; 3]; 256];
    let mut palette_len = 0u16;
    let mut has_palette = false;
    let mut trns = [0u8; 256];
    let mut trns_len = 0u16;
    let mut has_trns = false;
    let mut first_idat_chunk_offset: Option<usize> = None;
    let mut idat_end_offset = 0usize;
    let mut total_idat_len = 0usize;
    let mut saw_iend = false;

    while pos < bytes.len() {
        let chunk_start = pos;
        if bytes.len() - pos < 12 {
            return Err(ImageDecodeError::InvalidPng(
                "truncated PNG chunk header".to_string(),
            ));
        }
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let chunk_type = &bytes[pos + 4..pos + 8];
        pos += 8;

        let chunk_total = len
            .checked_add(4)
            .ok_or_else(|| ImageDecodeError::InvalidPng("PNG chunk length overflow".to_string()))?;
        if bytes.len() - pos < chunk_total {
            return Err(ImageDecodeError::InvalidPng(
                "truncated PNG chunk payload".to_string(),
            ));
        }
        let data_end = pos + len;
        let crc_end = pos + chunk_total;
        let data = &bytes[pos..data_end];
        let crc_bytes = &bytes[data_end..crc_end];
        let expected_crc =
            u32::from_be_bytes([crc_bytes[0], crc_bytes[1], crc_bytes[2], crc_bytes[3]]);
        pos = crc_end;

        if crc32_ieee(chunk_type, data) != expected_crc {
            return Err(ImageDecodeError::InvalidPng(format!(
                "CRC mismatch in chunk {:?}",
                std::str::from_utf8(chunk_type).unwrap_or("????")
            )));
        }

        match chunk_type {
            b"IHDR" => {
                if header.is_some() || data.len() != 13 {
                    return Err(ImageDecodeError::InvalidPng(
                        "invalid IHDR chunk".to_string(),
                    ));
                }
                let width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                let height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                if width == 0
                    || height == 0
                    || width > MAX_IMAGE_DIMENSION
                    || height > MAX_IMAGE_DIMENSION
                {
                    return Err(ImageDecodeError::DimensionsOutOfBounds { width, height });
                }
                let bit_depth = data[8];
                let color_type = data[9];
                let compression = data[10];
                let filter = data[11];
                let interlace = data[12];
                if compression != 0 || filter != 0 || interlace > 1 {
                    return Err(ImageDecodeError::InvalidPng(
                        "unsupported PNG compression/filter/interlace method".to_string(),
                    ));
                }
                let valid_depth = match color_type {
                    0 => matches!(bit_depth, 1 | 2 | 4 | 8 | 16),
                    2 | 4 | 6 => matches!(bit_depth, 8 | 16),
                    3 => matches!(bit_depth, 1 | 2 | 4 | 8),
                    _ => false,
                };
                if !valid_depth {
                    return Err(ImageDecodeError::InvalidPng(format!(
                        "invalid PNG color_type={color_type} bit_depth={bit_depth}"
                    )));
                }
                header = Some(PngHeader {
                    width,
                    height,
                    bit_depth,
                    color_type,
                    interlace,
                });
            }
            b"PLTE" => {
                if header.is_none()
                    || data.is_empty()
                    || !data.len().is_multiple_of(3)
                    || data.len() > 256 * 3
                {
                    return Err(ImageDecodeError::InvalidPng(
                        "invalid PLTE chunk".to_string(),
                    ));
                }
                let count = data.len() / 3;
                for (i, &rgb) in data.as_chunks::<3>().0.iter().enumerate() {
                    palette[i] = rgb;
                }
                palette_len = count as u16;
                has_palette = true;
            }
            b"tRNS" => {
                if header.is_none() || data.len() > 256 {
                    return Err(ImageDecodeError::InvalidPng(
                        "invalid tRNS chunk".to_string(),
                    ));
                }
                trns[..data.len()].copy_from_slice(data);
                trns_len = data.len() as u16;
                has_trns = true;
            }
            b"IDAT" => {
                if header.is_none() {
                    return Err(ImageDecodeError::InvalidPng(
                        "IDAT chunk before IHDR".to_string(),
                    ));
                }
                if total_idat_len.saturating_add(data.len()) > MAX_COMPRESSED_IDAT_BYTES {
                    return Err(ImageDecodeError::InvalidPng(
                        "IDAT payload exceeds safety limit".to_string(),
                    ));
                }
                if first_idat_chunk_offset.is_none() {
                    first_idat_chunk_offset = Some(chunk_start);
                }
                idat_end_offset = crc_end;
                total_idat_len += data.len();
            }
            b"IEND" => {
                saw_iend = true;
                break;
            }
            _ => {
                if header.is_none() {
                    return Err(ImageDecodeError::InvalidPng(
                        "missing IHDR as first chunk".to_string(),
                    ));
                }
            }
        }
    }

    let hdr = header.ok_or_else(|| ImageDecodeError::InvalidPng("missing IHDR".to_string()))?;
    let Some(first_idat_chunk_offset) = first_idat_chunk_offset else {
        return Err(ImageDecodeError::InvalidPng(
            "missing IDAT chunk".to_string(),
        ));
    };
    if !saw_iend || total_idat_len == 0 {
        return Err(ImageDecodeError::InvalidPng(
            "missing IDAT or IEND chunk".to_string(),
        ));
    }
    if hdr.color_type == 3 && !has_palette {
        return Err(ImageDecodeError::InvalidPng(
            "indexed PNG missing PLTE chunk".to_string(),
        ));
    }

    Ok(ParsedPngMeta {
        hdr,
        palette,
        palette_len,
        has_palette,
        trns,
        trns_len,
        has_trns,
        first_idat_chunk_offset,
        idat_end_offset,
    })
}

/// Zero-copy `BufRead` over validated PNG `IDAT` chunk payloads (zero `idat: Vec<u8>` copy,
/// zero internal `BufReader` allocation).
pub(crate) struct IdatChunkReader<'a> {
    bytes: &'a [u8],
    next_chunk_pos: usize,
    end_pos: usize,
    cur_data_pos: usize,
    cur_data_end: usize,
}

impl<'a> IdatChunkReader<'a> {
    pub(crate) fn new(
        bytes: &'a [u8],
        first_idat_chunk_offset: usize,
        idat_end_offset: usize,
    ) -> Self {
        let mut r = Self {
            bytes,
            next_chunk_pos: first_idat_chunk_offset,
            end_pos: idat_end_offset.min(bytes.len()),
            cur_data_pos: 0,
            cur_data_end: 0,
        };
        r.advance_to_next_idat();
        r
    }

    fn advance_to_next_idat(&mut self) {
        while self.next_chunk_pos + 12 <= self.end_pos {
            let p = self.next_chunk_pos;
            let len = u32::from_be_bytes([
                self.bytes[p],
                self.bytes[p + 1],
                self.bytes[p + 2],
                self.bytes[p + 3],
            ]) as usize;
            let tag = &self.bytes[p + 4..p + 8];
            let data_start = p + 8;
            let Some(data_end) = data_start.checked_add(len) else {
                break;
            };
            let Some(crc_end) = data_end.checked_add(4) else {
                break;
            };
            if crc_end > self.end_pos {
                break;
            }
            self.next_chunk_pos = crc_end;
            if tag == b"IDAT" && len > 0 {
                self.cur_data_pos = data_start;
                self.cur_data_end = data_end;
                return;
            }
        }
        self.cur_data_pos = self.end_pos;
        self.cur_data_end = self.end_pos;
    }
}

impl Read for IdatChunkReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let avail = self.fill_buf()?;
        let n = avail.len().min(buf.len());
        buf[..n].copy_from_slice(&avail[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for IdatChunkReader<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.cur_data_pos >= self.cur_data_end {
            self.advance_to_next_idat();
        }
        Ok(&self.bytes[self.cur_data_pos..self.cur_data_end])
    }

    fn consume(&mut self, amt: usize) {
        self.cur_data_pos = (self.cur_data_pos + amt).min(self.cur_data_end);
    }
}
