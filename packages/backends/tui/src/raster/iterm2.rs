//! iTerm2 inline graphics (`OSC 1337`) encoder with minimal zero-extra-dep PNG encoding over
//! cached `flate2::Compress` + `flate2::Crc` and reusable scratch buffers.

use std::io::Write;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use flate2::{Compress, Compression, Crc, FlushCompress, Status};

use super::blocks::PixelBuffer;
use super::kitty::{write_with_tmux_wrap, SOFT_SCRATCH_CAP};
use super::MAX_DIRECT_PIXEL_DIM;

/// Reusable scratch buffers and cached zlib compressor for iTerm2 PNG + base64 encoding.
#[derive(Default)]
pub struct Iterm2Scratch {
    png: Vec<u8>,
    scanlines: Vec<u8>,
    idat: Vec<u8>,
    b64: String,
    osc: Vec<u8>,
    compress: Option<Compress>,
}

impl Iterm2Scratch {
    fn trim_oversized(&mut self) {
        if self.png.capacity() > SOFT_SCRATCH_CAP {
            self.png.clear();
            self.png.shrink_to(SOFT_SCRATCH_CAP);
        }
        if self.scanlines.capacity() > SOFT_SCRATCH_CAP {
            self.scanlines.clear();
            self.scanlines.shrink_to(SOFT_SCRATCH_CAP);
        }
        if self.idat.capacity() > SOFT_SCRATCH_CAP {
            self.idat.clear();
            self.idat.shrink_to(SOFT_SCRATCH_CAP);
        }
        if self.b64.capacity() > SOFT_SCRATCH_CAP {
            self.b64.clear();
            self.b64.shrink_to(SOFT_SCRATCH_CAP);
        }
        if self.osc.capacity() > SOFT_SCRATCH_CAP {
            self.osc.clear();
            self.osc.shrink_to(SOFT_SCRATCH_CAP);
        }
    }
}

/// Encodes `pixels` as an iTerm2 `OSC 1337;File=inline=1` escape sequence into `out`.
///
/// Returns `true` when bytes were emitted.
pub fn encode_iterm2_sequence(
    pixels: &PixelBuffer<'_>,
    cols: u16,
    rows: u16,
    tmux_passthrough: bool,
    scratch: &mut Iterm2Scratch,
    out: &mut Vec<u8>,
) -> bool {
    if cols == 0
        || rows == 0
        || !encode_rgba_png_with_scratch(
            pixels,
            &mut scratch.scanlines,
            &mut scratch.idat,
            &mut scratch.compress,
            &mut scratch.png,
        )
    {
        return false;
    }
    scratch.b64.clear();
    BASE64.encode_string(&scratch.png, &mut scratch.b64);

    scratch.osc.clear();
    let _ = write!(
        &mut scratch.osc,
        "\x1b]1337;File=inline=1;width={cols};height={rows};preserveAspectRatio=0;size={}:{}\x07",
        scratch.png.len(),
        scratch.b64
    );
    write_with_tmux_wrap(out, &scratch.osc, tmux_passthrough);
    scratch.trim_oversized();
    true
}

/// Encodes straight-alpha RGBA8 `pixels` into a valid PNG byte stream inside `out`, reusing
/// `idat_scratch` and `out` capacity.
pub fn encode_rgba_png_into(
    pixels: &PixelBuffer<'_>,
    idat_scratch: &mut Vec<u8>,
    out: &mut Vec<u8>,
) -> bool {
    let mut scanlines = Vec::new();
    let mut compress = None;
    encode_rgba_png_with_scratch(pixels, &mut scanlines, idat_scratch, &mut compress, out)
}

fn encode_rgba_png_with_scratch(
    pixels: &PixelBuffer<'_>,
    scanlines: &mut Vec<u8>,
    idat_scratch: &mut Vec<u8>,
    compress: &mut Option<Compress>,
    out: &mut Vec<u8>,
) -> bool {
    if pixels.width > MAX_DIRECT_PIXEL_DIM || pixels.height > MAX_DIRECT_PIXEL_DIM {
        return false;
    }
    let Some(rgba) = pixels.tight_bytes() else {
        return false;
    };
    out.clear();
    idat_scratch.clear();
    scanlines.clear();

    // 8-byte PNG signature.
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    // IHDR: 13 bytes (width, height, bit_depth=8, color_type=6 RGBA, compression=0, filter=0, interlace=0).
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&pixels.width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&pixels.height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    if !write_png_chunk(out, *b"IHDR", &ihdr) {
        return false;
    }

    // IDAT: zlib-compressed scanlines with filter byte 0 (None) per row, reusing cached Compress.
    let row_bytes = (pixels.width as usize).saturating_mul(4);
    let raw_len = rgba.len().saturating_add(pixels.height as usize);
    if scanlines.capacity() < raw_len {
        scanlines.reserve(raw_len);
    }
    for row in rgba.chunks_exact(row_bytes) {
        scanlines.push(0u8);
        scanlines.extend_from_slice(row);
    }

    let comp = compress.get_or_insert_with(|| Compress::new(Compression::fast(), true));
    comp.reset();
    let min_cap = raw_len + raw_len / 16 + 64;
    if idat_scratch.capacity() < min_cap {
        idat_scratch.reserve(min_cap);
    }
    let mut pos = 0usize;
    loop {
        let before_in = comp.total_in() as usize;
        let status = match comp.compress_vec(&scanlines[pos..], idat_scratch, FlushCompress::Finish)
        {
            Ok(s) => s,
            Err(_) => return false,
        };
        pos = comp.total_in() as usize;
        match status {
            Status::StreamEnd => break,
            Status::Ok | Status::BufError => {
                if idat_scratch.len() == idat_scratch.capacity() {
                    idat_scratch.reserve(4096);
                } else if pos == before_in && status == Status::BufError {
                    return false;
                }
            }
        }
    }

    if !write_png_chunk(out, *b"IDAT", idat_scratch) || !write_png_chunk(out, *b"IEND", &[]) {
        return false;
    }
    true
}

fn write_png_chunk(out: &mut Vec<u8>, tag: [u8; 4], data: &[u8]) -> bool {
    let Ok(len) = u32::try_from(data.len()) else {
        return false;
    };
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&tag);
    out.extend_from_slice(data);
    let mut crc = Crc::new();
    crc.update(&tag);
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
    true
}
