//! Optional external image encoder probing (`cwebp` for lossy WebP, `avifenc` for AVIF).
//!
//! Missing tools never fail a build: WebP falls back to the built-in pure-Rust VP8L encoder,
//! and AVIF is gracefully skipped unless `avifenc` or a custom encoder callback is supplied.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static TOOL_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn temp_file_path(prefix: &str, ext: &str) -> PathBuf {
    let seq = TOOL_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{seq}.{ext}", std::process::id()))
}

/// Probes whether `bin` is runnable on `PATH` and returns a fingerprint string for `BuildCache`.
pub(crate) fn probe_encoder_fingerprint(bin: &str) -> Option<String> {
    let out = Command::new(bin).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let first = stdout
        .lines()
        .next()
        .or_else(|| stderr.lines().next())
        .unwrap_or("")
        .trim()
        .to_owned();
    Some(if first.is_empty() {
        format!("present:{bin}")
    } else {
        first
    })
}

/// Attempts lossy WebP encoding via `cwebp` from an already-encoded PNG buffer.
pub(crate) fn encode_webp_via_cwebp(bin: &str, png_bytes: &[u8], quality: u8) -> Option<Vec<u8>> {
    let in_path = temp_file_path("nv-cwebp-in", "png");
    let out_path = temp_file_path("nv-cwebp-out", "webp");
    let _in_guard = TempFileGuard(in_path.clone());
    let _out_guard = TempFileGuard(out_path.clone());
    fs::write(&in_path, png_bytes).ok()?;
    let status = Command::new(bin)
        .arg("-quiet")
        .arg("-q")
        .arg(quality.clamp(1, 100).to_string())
        .arg(&in_path)
        .arg("-o")
        .arg(&out_path)
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }
    fs::read(&out_path).ok().filter(|b| b.len() >= 12 && &b[..4] == b"RIFF")
}

/// Attempts AVIF encoding via `avifenc` from an already-encoded PNG buffer.
pub(crate) fn encode_avif_via_avifenc(bin: &str, png_bytes: &[u8], quality: u8) -> Option<Vec<u8>> {
    let in_path = temp_file_path("nv-avif-in", "png");
    let out_path = temp_file_path("nv-avif-out", "avif");
    let _in_guard = TempFileGuard(in_path.clone());
    let _out_guard = TempFileGuard(out_path.clone());
    fs::write(&in_path, png_bytes).ok()?;
    // `avifenc -q <0..100>` is supported on libavif >= 1.0; `-s 6` keeps build times fast.
    let status = Command::new(bin)
        .arg("-q")
        .arg(quality.clamp(1, 100).to_string())
        .arg("-s")
        .arg("6")
        .arg(&in_path)
        .arg(&out_path)
        .output()
        .ok()?
        .status;
    if !status.success() {
        return None;
    }
    fs::read(&out_path)
        .ok()
        .filter(|b| b.len() >= 12 && &b[4..8] == b"ftyp")
}
