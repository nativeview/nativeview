//! Toolchain discovery, backend dylib building, and cached sysroot management for `js_codegen`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use nativeview_hash::xxh64;

use crate::PackError;

/// Environment override for the `librustc_codegen_js.{dylib,so}` path.
pub const ENV_DYLIB: &str = "NV_CODEGEN_JS_DYLIB";
/// Environment override for a prebuilt `rustc-codegen-js` sysroot directory.
pub const ENV_SYSROOT: &str = "NV_CODEGEN_JS_SYSROOT";
/// Environment override for the `rustc-codegen-js` `runtime/` directory.
pub const ENV_RUNTIME_DIR: &str = "NV_CODEGEN_JS_RUNTIME_DIR";
/// Optional override for the rustup nightly toolchain channel (defaults to `rust-toolchain.toml`).
pub const ENV_TOOLCHAIN: &str = "NV_CODEGEN_JS_TOOLCHAIN";
/// Standard library crates rebuilt under Cargo `-Zbuild-std` for size-optimized web builds
/// (matching `hosts/web-shell/build.sh`).
pub const BUILD_STD_CRATES: &str = "std,panic_abort";
/// Cargo `-Zbuild-std-features` / `library/std` feature enabling size-oriented `core`/`alloc`
/// algorithms (sort, fmt, etc.).
pub const BUILD_STD_OPTIMIZE_FOR_SIZE_FEATURE: &str = "optimize_for_size";

/// Fixed domain seed for `xxh64` sysroot cache keys (`"NVCGJS01"`).
const SYSROOT_HASH_SEED: u64 = 0x4E56_4347_4A53_3031;

/// Result of probing whether the active Rust toolchain can run `-Zbuild-std` with
/// `optimize_for_size` (requires a nightly/dev `rustc` plus the `rust-src` component).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildStdSupport {
    pub supported: bool,
    pub reason: Option<String>,
}

/// Returns the canonical Cargo flags for rebuilding `std` with `optimize_for_size` on `wasm32`.
#[must_use]
pub const fn wasm_build_std_cargo_args() -> [&'static str; 2] {
    [
        "-Zbuild-std=std,panic_abort",
        "-Zbuild-std-features=optimize_for_size",
    ]
}

/// Probes whether the active `rustc` in `working_dir` supports `-Zbuild-std=std,panic_abort`
/// with `-Zbuild-std-features=optimize_for_size`.
pub fn probe_build_std_support(working_dir: &Path) -> BuildStdSupport {
    let mut vv_cmd = Command::new("rustc");
    if working_dir.is_dir() {
        vv_cmd.current_dir(working_dir);
    }
    vv_cmd.arg("-vV");
    let Ok(vv_out) = vv_cmd.output() else {
        return BuildStdSupport {
            supported: false,
            reason: Some("could not execute `rustc -vV`".to_owned()),
        };
    };
    if !vv_out.status.success() {
        return BuildStdSupport {
            supported: false,
            reason: Some(format!("`rustc -vV` exited with {}", vv_out.status)),
        };
    }
    let vv = String::from_utf8_lossy(&vv_out.stdout);
    let is_nightly = vv
        .lines()
        .find_map(|line| line.strip_prefix("release:"))
        .is_some_and(|rel| rel.contains("nightly") || rel.contains("dev"));
    if !is_nightly {
        return BuildStdSupport {
            supported: false,
            reason: Some(
                "active rustc is not a nightly toolchain (required for `-Zbuild-std`)".to_owned(),
            ),
        };
    }

    let mut sys_cmd = Command::new("rustc");
    if working_dir.is_dir() {
        sys_cmd.current_dir(working_dir);
    }
    sys_cmd.args(["--print", "sysroot"]);
    let Ok(sys_out) = sys_cmd.output() else {
        return BuildStdSupport {
            supported: false,
            reason: Some("could not execute `rustc --print sysroot`".to_owned()),
        };
    };
    if !sys_out.status.success() {
        return BuildStdSupport {
            supported: false,
            reason: Some(format!("`rustc --print sysroot` exited with {}", sys_out.status)),
        };
    }
    let sysroot = PathBuf::from(String::from_utf8_lossy(&sys_out.stdout).trim());
    let std_manifest = sysroot.join("lib/rustlib/src/rust/library/std/Cargo.toml");
    if !std_manifest.is_file() {
        return BuildStdSupport {
            supported: false,
            reason: Some(
                "rust-src component is not installed (run `rustup component add rust-src`)"
                    .to_owned(),
            ),
        };
    }
    BuildStdSupport { supported: true, reason: None }
}

/// Resolved locations of the `rustc-codegen-js` backend, runtime shim fragments, and sysroot tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsCodegenPaths {
    pub workspace_root: Option<PathBuf>,
    pub codegen_js_root: Option<PathBuf>,
    pub runtime_dir: PathBuf,
    pub build_sysroot_script: Option<PathBuf>,
    pub dylib_override: Option<PathBuf>,
    pub sysroot_override: Option<PathBuf>,
    pub toolchain_channel: Option<String>,
}

/// Locates `packages/tools/rustc-codegen-js`, runtime fragments, and optional environment
/// overrides (`NV_CODEGEN_JS_DYLIB`, `NV_CODEGEN_JS_SYSROOT`, `NV_CODEGEN_JS_RUNTIME_DIR`).
pub fn resolve_toolchain_paths(search_from: &Path) -> Result<JsCodegenPaths, PackError> {
    let dylib_override = env_path(ENV_DYLIB);
    let sysroot_override = env_path(ENV_SYSROOT);
    let runtime_override = env_path(ENV_RUNTIME_DIR);

    let workspace_root = find_workspace_root(search_from).or_else(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .filter(|root| root.join("packages/tools/rustc-codegen-js/runtime/core.js").is_file())
            .map(Path::to_path_buf)
    });

    let codegen_js_root = workspace_root
        .as_ref()
        .map(|w| w.join("packages/tools/rustc-codegen-js"))
        .filter(|p| p.is_dir());

    let runtime_dir = if let Some(dir) = runtime_override {
        dir
    } else if let Some(ref cg_root) = codegen_js_root {
        cg_root.join("runtime")
    } else {
        return Err(PackError::Message(format!(
            "cannot locate rustc-codegen-js runtime directory; set {ENV_RUNTIME_DIR} or run inside \
             the Native View workspace"
        )));
    };
    if !runtime_dir.join("core.js").is_file() {
        return Err(PackError::Message(format!(
            "rustc-codegen-js runtime directory {} is missing core.js",
            runtime_dir.display()
        )));
    }

    let build_sysroot_script = codegen_js_root
        .as_ref()
        .map(|r| r.join("scripts/build_sysroot.sh"))
        .filter(|p| p.is_file());

    let toolchain_channel = std::env::var(ENV_TOOLCHAIN)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            workspace_root
                .as_ref()
                .and_then(|w| read_toolchain_channel(&w.join("rust-toolchain.toml")))
        });

    Ok(JsCodegenPaths {
        workspace_root,
        codegen_js_root,
        runtime_dir,
        build_sysroot_script,
        dylib_override,
        sysroot_override,
        toolchain_channel,
    })
}

/// Ensures `librustc_codegen_js.{dylib,so}` exists and is up to date with backend sources.
pub fn ensure_backend_dylib(paths: &JsCodegenPaths) -> Result<PathBuf, PackError> {
    if let Some(ref explicit) = paths.dylib_override {
        if !explicit.is_file() {
            return Err(PackError::Message(format!(
                "{ENV_DYLIB} points to missing file {}",
                explicit.display()
            )));
        }
        return Ok(explicit.clone());
    }

    let workspace_root = paths.workspace_root.as_ref().ok_or_else(|| {
        PackError::Message(format!(
            "cannot build librustc_codegen_js automatically outside the workspace; set {ENV_DYLIB}"
        ))
    })?;
    let target_root = env_path("CARGO_TARGET_DIR").unwrap_or_else(|| workspace_root.join("target"));
    let dylib = target_root
        .join("codegen-js")
        .join(backend_dylib_filename());

    let needs_build = !dylib.is_file() || is_backend_stale(&dylib, paths.codegen_js_root.as_deref());
    if needs_build {
        let mut cmd = cargo_command(paths.toolchain_channel.as_deref());
        cmd.current_dir(workspace_root)
            .args([
                "build",
                "--locked",
                "--profile",
                "codegen-js",
                "-p",
                "nativeview-rustc-codegen-js",
            ])
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS");
        run_checked_command(&mut cmd, "building nativeview-rustc-codegen-js backend dylib")?;
        if !dylib.is_file() {
            return Err(PackError::Message(format!(
                "cargo succeeded but {} was not produced",
                dylib.display()
            )));
        }
    }
    Ok(dylib)
}

/// Ensures a cached `wasm32-unknown-unknown` sysroot matching `(rustc -vV, dylib, patches,
/// emit_args, optimize_std)` exists under `<target_dir>/nv-codegen-js/sysroot-<hash16>/`.
pub fn ensure_cached_sysroot(
    paths: &JsCodegenPaths,
    dylib: &Path,
    target_dir: &Path,
    release: bool,
    optimize_std: bool,
) -> Result<PathBuf, PackError> {
    if let Some(ref explicit) = paths.sysroot_override {
        let libdir = explicit.join("lib/rustlib/wasm32-unknown-unknown/lib");
        if !libdir.is_dir() {
            return Err(PackError::Message(format!(
                "{ENV_SYSROOT} is missing wasm32-unknown-unknown libs at {}",
                libdir.display()
            )));
        }
        return Ok(explicit.clone());
    }

    let script = paths.build_sysroot_script.as_ref().ok_or_else(|| {
        PackError::Message(format!(
            "cannot locate scripts/build_sysroot.sh; set {ENV_SYSROOT} to a prebuilt sysroot"
        ))
    })?;
    let cg_root = paths.codegen_js_root.as_ref().ok_or_else(|| {
        PackError::Message(format!(
            "cannot locate packages/tools/rustc-codegen-js; set {ENV_SYSROOT}"
        ))
    })?;

    let emit_args = emit_affecting_js_args(release);
    let rustc_vv = capture_rustc_version(paths.toolchain_channel.as_deref())?;
    let key = compute_sysroot_cache_key(
        &rustc_vv,
        dylib,
        &cg_root.join("patches"),
        emit_args,
        optimize_std,
    )?;

    let cache_root = target_dir.join("nv-codegen-js");
    let sysroot_dir = cache_root.join(format!("sysroot-{key}"));
    let stdlib_dir = cache_root.join(format!("stdlib-{key}"));
    let ready_marker = sysroot_dir.join(".nv-sysroot-ready");
    let libdir = sysroot_dir.join("lib/rustlib/wasm32-unknown-unknown/lib");

    if libdir.is_dir()
        && fs::read_to_string(&ready_marker)
            .ok()
            .is_some_and(|s| s.trim() == key)
    {
        return Ok(sysroot_dir);
    }

    fs::create_dir_all(&cache_root).map_err(|e| {
        PackError::Message(format!("failed to create {}: {e}", cache_root.display()))
    })?;
    let _ = fs::remove_file(&ready_marker);

    let mut cmd = Command::new("bash");
    cmd.arg(script)
        .env("SKIP_BUILD", "1")
        .env("JS_EXTRA_ARGS", emit_args)
        .env("JS_OPTIMIZE_FOR_SIZE", if optimize_std { "1" } else { "0" })
        .env("NV_CODEGEN_JS_DYLIB", dylib)
        .env("NV_CODEGEN_JS_SYSROOT_OUT", &sysroot_dir)
        .env("NV_CODEGEN_JS_STDLIB_OUT", &stdlib_dir)
        .env_remove("RUSTFLAGS");
    run_checked_command(&mut cmd, "building cached rustc-codegen-js sysroot")?;

    if !libdir.is_dir() {
        return Err(PackError::Message(format!(
            "build_sysroot.sh finished without populating {}",
            libdir.display()
        )));
    }
    fs::write(&ready_marker, &key).map_err(|e| {
        PackError::Message(format!("failed to write {}: {e}", ready_marker.display()))
    })?;
    Ok(sysroot_dir)
}

pub(super) fn cargo_command(toolchain: Option<&str>) -> Command {
    if let Some(ch) = toolchain {
        let mut cmd = Command::new("rustup");
        cmd.args(["run", ch, "cargo"]);
        cmd
    } else {
        Command::new("cargo")
    }
}

fn emit_affecting_js_args(release: bool) -> &'static str {
    if release {
        "js-minify=on js-comments=off js-strip-locations=on"
    } else {
        ""
    }
}

fn compute_sysroot_cache_key(
    rustc_vv: &str,
    dylib: &Path,
    patches_dir: &Path,
    emit_args: &str,
    optimize_std: bool,
) -> Result<String, PackError> {
    let dylib_bytes = fs::read(dylib).map_err(|e| {
        PackError::Message(format!(
            "failed to read backend dylib {} for cache key: {e}",
            dylib.display()
        ))
    })?;
    let dylib_hash = xxh64(&dylib_bytes, SYSROOT_HASH_SEED);

    let mut key_buf = Vec::with_capacity(512);
    key_buf.extend_from_slice(rustc_vv.as_bytes());
    key_buf.push(0);
    key_buf.extend_from_slice(&dylib_hash.to_le_bytes());
    key_buf.push(0);

    if patches_dir.is_dir() {
        let mut patch_files = Vec::new();
        collect_files_recursive(patches_dir, &mut patch_files)?;
        patch_files.sort();
        for file in patch_files {
            let rel = file.strip_prefix(patches_dir).unwrap_or(&file);
            let bytes = fs::read(&file).map_err(|e| {
                PackError::Message(format!("failed to read patch {}: {e}", file.display()))
            })?;
            let file_hash = xxh64(&bytes, SYSROOT_HASH_SEED);
            key_buf.extend_from_slice(rel.to_string_lossy().as_bytes());
            key_buf.push(0);
            key_buf.extend_from_slice(&file_hash.to_le_bytes());
        }
    }

    key_buf.push(0);
    key_buf.extend_from_slice(emit_args.as_bytes());
    key_buf.push(0);
    key_buf.push(u8::from(optimize_std));

    let digest = xxh64(&key_buf, SYSROOT_HASH_SEED);
    Ok(format!("{digest:016x}"))
}

fn backend_dylib_filename() -> &'static str {
    if cfg!(target_os = "macos") {
        "librustc_codegen_js.dylib"
    } else if cfg!(target_os = "windows") {
        "rustc_codegen_js.dll"
    } else {
        "librustc_codegen_js.so"
    }
}

fn is_backend_stale(dylib: &Path, codegen_js_root: Option<&Path>) -> bool {
    let Ok(dylib_mtime) = fs::metadata(dylib).and_then(|m| m.modified()) else {
        return true;
    };
    let Some(cg_root) = codegen_js_root else {
        return false;
    };
    for sub in ["backend", "structurizer"] {
        let dir = cg_root.join(sub);
        if dir.is_dir() && any_file_newer(&dir, dylib_mtime) {
            return true;
        }
    }
    false
}

fn any_file_newer(dir: &Path, threshold: SystemTime) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            if entry.file_name() == "target" {
                continue;
            }
            if any_file_newer(&path, threshold) {
                return true;
            }
        } else if meta.modified().is_ok_and(|m| m > threshold) {
            return true;
        }
    }
    false
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), PackError> {
    let entries = fs::read_dir(dir)
        .map_err(|e| PackError::Message(format!("failed to read dir {}: {e}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| {
            PackError::Message(format!("failed to read entry in {}: {e}", dir.display()))
        })?;
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let start_abs = if start.is_absolute() {
        start.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(start)
    };
    for ancestor in start_abs.ancestors() {
        if ancestor
            .join("packages/tools/rustc-codegen-js/runtime/core.js")
            .is_file()
        {
            return Some(ancestor.to_path_buf());
        }
    }
    None
}

fn read_toolchain_channel(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("channel")
            && let Some((_, rhs)) = rest.split_once('=')
        {
            let val = rhs.trim().trim_matches('"');
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    None
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn capture_rustc_version(toolchain: Option<&str>) -> Result<String, PackError> {
    let mut cmd = if let Some(ch) = toolchain {
        let mut c = Command::new("rustup");
        c.args(["run", ch, "rustc"]);
        c
    } else {
        Command::new("rustc")
    };
    cmd.arg("-vV");
    let out = cmd
        .output()
        .map_err(|e| PackError::Message(format!("failed to execute rustc -vV: {e}")))?;
    if !out.status.success() {
        return Err(PackError::Message(format!(
            "rustc -vV exited with {}",
            out.status
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_checked_command(cmd: &mut Command, context: &str) -> Result<(), PackError> {
    let status = cmd
        .status()
        .map_err(|e| PackError::Message(format!("failed while {context}: {e}")))?;
    if !status.success() {
        return Err(PackError::Message(format!(
            "command failed while {context} (exit status {status})"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysroot_cache_key_differs_between_debug_and_release() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dylib = dir.path().join("fake.dylib");
        fs::write(&dylib, b"fake-dylib-bytes").expect("write dylib");
        let patches = dir.path().join("patches");
        fs::create_dir_all(&patches).expect("mkdir patches");
        fs::write(patches.join("0001.patch"), b"diff a b").expect("write patch");

        let k_dbg =
            compute_sysroot_cache_key("rustc 1.90", &dylib, &patches, "", false).expect("dbg");
        let k_rel = compute_sysroot_cache_key(
            "rustc 1.90",
            &dylib,
            &patches,
            "js-minify=on js-comments=off js-strip-locations=on",
            false,
        )
        .expect("rel");
        let k_rel_opt = compute_sysroot_cache_key(
            "rustc 1.90",
            &dylib,
            &patches,
            "js-minify=on js-comments=off js-strip-locations=on",
            true,
        )
        .expect("rel_opt");
        assert_ne!(k_dbg, k_rel);
        assert_ne!(k_rel, k_rel_opt);
        assert_eq!(k_dbg.len(), 16);
        assert_eq!(
            wasm_build_std_cargo_args(),
            [
                "-Zbuild-std=std,panic_abort",
                "-Zbuild-std-features=optimize_for_size",
            ]
        );
    }
}
