//! iTerm2 inline graphics (`OSC 1337`) encoder with minimal zero-extra-dep PNG encoding over
//! `flate2` and reusable scratch buffers.

use std::io::Write;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use super::blocks::PixelBuffer;
use super::kitty::write_with_tmux_wrap;
use super::MAX_DIRECT_PIXEL_DIM;

/// Reusable scratch buffers for iTerm2 PNG + base64 encoding.
#[derive(Debug, Default)]
pub struct Iterm2Scratch {
    png: Vec<u8>,
    idat: Vec<u8>,
    b64: String,
    osc: Vec<u8>,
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
    if cols == 0 || rows == 0 || !encode_rgba_png_into(pixels, &mut scratch.idat, &mut scratch.png)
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
    true
}

/// Encodes straight-alpha RGBA8 `pixels` into a valid PNG byte stream inside `out`, reusing
/// `idat_scratch` and `out` capacity.
pub fn encode_rgba_png_into(
    pixels: &PixelBuffer<'_>,
    idat_scratch: &mut Vec<u8>,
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

    // IDAT: zlib-compressed scanlines with filter byte 0 (None) per row.
    let row_bytes = (pixels.width as usize).saturating_mul(4);
    {
        let mut enc = ZlibEncoder::new(&mut *idat_scratch, Compression::fast());
        for row in rgba.chunks_exact(row_bytes) {
            if enc.write_all(&[0u8]).is_err() || enc.write_all(row).is_err() {
                return false;
            }
        }
        if enc.finish().is_err() {
            return false;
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
    let crc = crc32_ieee(&tag, data);
    out.extend_from_slice(&crc.to_be_bytes());
    true
}

fn crc32_ieee(tag: &[u8; 4], data: &[u8]) -> u32 {
    const fn make_table() -> [u32; 256] {
        let mut table = [0u32; 256];
        let mut i = 0usize;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                if (c & 1) != 0 {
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
    static CRC_TABLE: [u32; 256] = make_table();

    let mut crc = 0xFFFF_FFFFu32;
    for &b in tag.iter().chain(data.iter()) {
        let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
        crc = CRC_TABLE[idx] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}
