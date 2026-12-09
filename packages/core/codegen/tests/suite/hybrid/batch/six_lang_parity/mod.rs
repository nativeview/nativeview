//! 6-Language Identical-Byte Golden Vector Parity & Live Cross-Boundary Benchmarks
//! (`N = 1, 16, 64, 256`) for Direct-First Phase 5 (`#[batchable]` command-buffer codegen):
//! - `six_language_golden_byte_parity_across_rust_cpp_swift_kotlin_ts_and_dart`:
//!   Encodes the exact same `DesktopMenuBatch`, `NoteVaultBatch`, and `BatchKvBatch` command buffers
//!   AND executes `NoteVault` to produce the trailer-indexed reply buffer in Rust, C++20, Swift 6,
//!   Kotlin and Dart (TypeScript encodes only the `impl = "rust"` `BatchKvBatch`), asserting
//!   byte-for-byte identical hex output.
//! - `six_language_live_boundary_benchmarks` (`#[ignore]`; run with `-- --ignored --nocapture`):
//!   Builds with release optimization (`-O` / `-O2` / `-C opt-level=3` + JIT warmup) and measures
//!   individual `N` boundary calls vs single `submitBatch` crossing across Swift 6, Kotlin/JVM JNI,
//!   TypeScript/WASM32 on Node, and Dart FFI (`N = 1, 16, 64, 256`).

use crate::common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::rustc::Rustc;
use crate::common::swift::{SWIFT_STRICT, build_host_swift};
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const BATCH_SERVICES_SPEC: &str = include_str!("../../../../fixtures/batch_services.rs");

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_batch_six_lang_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn walk_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            out.extend(walk_ext(&p, ext));
        } else if p.extension().and_then(|e| e.to_str()) == Some(ext) {
            out.push(p);
        }
    }
    out.sort();
    out
}

fn parse_kv_lines(stdout: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in stdout.lines() {
        if let Some((k, v)) = line.trim().split_once('=')
            && matches!(k, "MENU_REQ" | "VAULT_REQ" | "KV_REQ" | "VAULT_REP")
        {
            let lower: String = v.chars().map(|c| c.to_ascii_lowercase()).collect();
            map.insert(k.to_owned(), lower);
        }
    }
    map
}

fn find_jdk_include_dirs() -> Option<(PathBuf, PathBuf)> {
    let out = Command::new("java")
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let home = combined
        .lines()
        .find_map(|line| line.trim().strip_prefix("java.home = ").map(PathBuf::from))?;
    let inc = home.join("include");
    if !inc.join("jni.h").is_file() {
        return None;
    }
    let plat = if cfg!(target_os = "macos") {
        inc.join("darwin")
    } else if cfg!(target_os = "linux") {
        inc.join("linux")
    } else if cfg!(target_os = "windows") {
        inc.join("win32")
    } else {
        return None;
    };
    plat.is_dir().then_some((inc, plat))
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

const RUST_PARITY_RS: &str = include_str!("../../../../fixtures/batch_parity/driver.rs");
const CPP_PARITY_CPP: &str = include_str!("../../../../fixtures/batch_parity/driver.cpp");
const SWIFT_PARITY_SWIFT: &str = include_str!("../../../../fixtures/batch_parity/driver.swift");
const KOTLIN_PARITY_KT: &str = include_str!("../../../../fixtures/batch_parity/driver.kt");
const TS_PARITY_TS: &str = include_str!("../../../../fixtures/batch_parity/driver.ts");
const DART_PARITY_DART: &str = include_str!("../../../../fixtures/batch_parity/driver.dart");
const BENCH_RUST_PROVIDER_RS: &str = include_str!("../../../../fixtures/batch_parity/bench_provider.rs");

mod bench;
mod golden;
