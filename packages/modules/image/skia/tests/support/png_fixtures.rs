//! Shared streaming PNG fixtures for image-decode integration tests.

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;

/// Left half red `(240, 20, 20)`, right half blue `(20, 40, 240)`.
pub const SPLIT_RED: [u8; 3] = [240, 20, 20];
pub const SPLIT_BLUE: [u8; 3] = [20, 40, 240];

const ADAM7_PASSES: [(u32, u32, u32, u32); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

fn crc32_ieee(tag: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in tag.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Builds a valid RFC 2083 24-bit RGB red/blue split PNG (optionally Adam7-interlaced), streaming
/// scanlines straight into zlib so even `> 4096²` fixtures never materialize a raw RGB frame.
pub fn make_split_png(width: u32, height: u32, adam7: bool) -> Vec<u8> {
    let passes: &[(u32, u32, u32, u32)] = if adam7 {
        &ADAM7_PASSES
    } else {
        &[(0, 0, 1, 1)]
    };
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    for &(xs, ys, xstep, ystep) in passes {
        if xs >= width || ys >= height {
            continue;
        }
        let pw = (width - xs).div_ceil(xstep);
        let ph = (height - ys).div_ceil(ystep);
        let mut row = vec![0u8; 1 + (pw as usize) * 3];
        for px in 0..pw {
            let color = if xs + px * xstep < width / 2 {
                SPLIT_RED
            } else {
                SPLIT_BLUE
            };
            row[1 + (px as usize) * 3..][..3].copy_from_slice(&color);
        }
        for _ in 0..ph {
            encoder.write_all(&row).expect("write PNG scanline");
        }
    }
    let idat = encoder.finish().expect("finish zlib stream");

    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut push_chunk = |tag: &[u8; 4], payload: &[u8]| {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        out.extend_from_slice(&crc32_ieee(tag, payload).to_be_bytes());
    };
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // RGB
    ihdr[12] = u8::from(adam7);
    push_chunk(b"IHDR", &ihdr);
    push_chunk(b"IDAT", &idat);
    push_chunk(b"IEND", &[]);
    out
}
