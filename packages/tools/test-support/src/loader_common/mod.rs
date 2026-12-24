//! Shared test-only `cdylib` compilation, temp-directory guard, and C-ABI definition helpers for
//! `nativeview-engine`, `nativeview-runtime`, backend, and shell loader tests.

use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
mod parity_tests;

static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

/// RAII temporary directory guard that deletes its directory tree on drop.
pub struct TempDirGuard(PathBuf);

impl TempDirGuard {
    /// Creates a unique temporary directory under `std::env::temp_dir()` labeled with `tag`.
    pub fn new(tag: &str) -> Self {
        Self::new_in(&std::env::temp_dir(), tag)
    }

    /// Creates a unique temporary directory under `parent` labeled with `tag`.
    pub fn new_in(parent: &Path, tag: &str) -> Self {
        let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = parent.join(format!(
            "nv-engine-loader-test-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    /// Returns the path of the managed temporary directory.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Returns the platform dynamic library filename extension (`dylib`, `dll`, or `so`).
pub fn dylib_ext() -> &'static str {
    if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(target_os = "windows") {
        "dll"
    } else {
        "so"
    }
}

/// Compiles `rust_source` into a standalone `--crate-type=cdylib` under `dir` using `rustc`.
///
/// Builds in a directory of its own and renames the library into place, because test processes may
/// compile the same `name` into one shared `dir` at once and `rustc` keeps its objects beside `-o`.
pub fn compile_test_cdylib(dir: &Path, name: &str, rust_source: &str) -> PathBuf {
    let build = TempDirGuard::new_in(dir, name);
    let file_name = format!("lib{name}.{}", dylib_ext());
    let src_path = build.path().join(format!("{name}.rs"));
    let built_path = build.path().join(&file_name);
    let out_path = dir.join(file_name);
    std::fs::write(&src_path, rust_source).expect("write test cdylib source");
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let output = ProcessCommand::new(rustc)
        .args([
            "--crate-type=cdylib",
            "--edition=2024",
            "-C",
            "opt-level=0",
            "-o",
        ])
        .arg(&built_path)
        .arg(&src_path)
        .output()
        .expect("invoke rustc for test cdylib");
    assert!(
        output.status.success(),
        "rustc failed for {name}:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::rename(&built_path, &out_path).expect("move test cdylib into place");
    out_path
}

/// Complete, zero-dependency Rust source defining every `#[repr(C)]` C-ABI vtable, POD record,
/// callback type alias, and `NV_IFACE_*` / `NV_TICK_DEMAND_*` / `NV_OVERRIDE_*` constant needed by
/// standalone test `cdylib`s.
///
/// Layout, alignment, field offsets, and constant values are mechanically locked against
/// `nativeview-abi` by `loader_common::parity_tests`.
pub const SHARED_ABI_DEFS: &str = include_str!("abi_defs.rs");
