//! Checked-in text snapshots (`<crate>/tests/golden/*`; `tests/goldens/` holds only PNG references
//! [INV:golden-artifacts-out-of-tree]): compare, or bless with `NV_UPDATE_GOLDENS=1` (refused under
//! `CI`, like the PNG goldens of `nativeview-golden`).

use std::path::Path;

/// L1 channel distance (`|dr| + |dg| + |db|`) between two 8-bit RGB pixels.
#[inline]
pub const fn rgb_l1(a: (u8, u8, u8), b: (u8, u8, u8)) -> i32 {
    (a.0 as i32 - b.0 as i32).abs()
        + (a.1 as i32 - b.1 as i32).abs()
        + (a.2 as i32 - b.2 as i32).abs()
}

/// Encodes an 8-bit RGBA pixel buffer into a valid uncompressed-deflate PNG (zero extra deps,
/// intended for dev tools, tests, and example contact-sheet generators).
#[must_use]
pub fn encode_rgba_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let row_bytes = (w as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (h as usize));
    for row in 0..h as usize {
        raw.push(0); // filter = None
        let start = row * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }
    let zlib = zlib_store_uncompressed(&raw);
    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &zlib);
    write_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn zlib_store_uncompressed(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 16);
    out.extend_from_slice(&[0x78, 0x01]);
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    let mut chunks = data.chunks(65535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(chunk) = chunks.next() {
        let last = u8::from(chunks.peek().is_none());
        let len = chunk.len() as u16;
        out.push(last);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());
    out
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    let mut crc = 0xFFFF_FFFFu32;
    for &b in kind.iter().chain(payload.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

/// Upper bound of one checked-in golden reference.
pub const MAX_GOLDEN_BYTES: usize = 16 * 1024;

/// Asserts `actual` equals the reference at `path` (line endings normalized). With
/// `NV_UPDATE_GOLDENS=1` outside CI it (re)writes the reference instead.
pub fn assert_text_golden(path: &Path, actual: &str) {
    assert!(
        actual.len() <= MAX_GOLDEN_BYTES,
        "golden {} is {} bytes (> {MAX_GOLDEN_BYTES}): shrink the fixture",
        path.display(),
        actual.len()
    );
    if std::env::var_os("NV_UPDATE_GOLDENS").is_some_and(|v| v == "1") {
        let in_ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "0" && v != "false");
        assert!(!in_ci, "NV_UPDATE_GOLDENS=1 is refused under CI; bless goldens locally");
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).expect("create goldens dir");
        }
        std::fs::write(path, actual).expect("write golden");
    }
    let golden = std::fs::read_to_string(path)
        .map_err(|e| format!("read golden {} ({e}); bless it with NV_UPDATE_GOLDENS=1", path.display()))
        .expect("golden reference");
    assert!(
        actual == golden.replace("\r\n", "\n"),
        "output drifted from {} (bless with NV_UPDATE_GOLDENS=1 after a deliberate change)\n--- actual ---\n{actual}",
        path.display()
    );
}
