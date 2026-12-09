//! `release sdk-stage`: stages the unified SDK tree for `scripts/package-sdk.sh`, writes
//! `generated-files.sha256` and `sdk-manifest.json` (artifact URLs + digests).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use nativeview_progress_schema::{Level, PROGRESS_JSON_PATH, ProgressDisposition, parse_progress_json};
use regex::Regex;
use serde_json::{json, Value};

use crate::util::{copy_tree, fail, parse_checksums, read, rel_posix, sha256_file, sorted_dir, walk_files, write, Res};

const EXCLUDED_NAMES: &[&str] = &[
    "e2e", "target", "build", "node_modules", ".git", ".dart_tool", ".gradle", ".build", ".swiftpm", ".nv-cache", "dist",
    ".DS_Store",
];
const HOST_SHELLS: &[&str] = &["android-shell", "gtk-shell", "ios-shell", "macos-shell", "qt-shell", "windows-shell"];
const BACKENDS: &[&str] = &["apple", "android", "compose", "gtk", "qt", "windows"];
const ABI_SOURCES: &[&str] =
    &["packages/core/abi/src/runtime/mod.rs", "packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h"];

/// `NV_RUNTIME_ABI_VERSION: u32 = 16` (Rust) or `#define NV_RUNTIME_ABI_VERSION 16u` (C). The type
/// annotation is skipped explicitly: the former `[^0-9]*` pattern read `u32` as ABI version 32.
static ABI_VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"RUNTIME_ABI_VERSION(?:\s*:\s*\w+)?\s*=?\s*([0-9]+)").expect("abi regex"));

/// `NV_RUNTIME_ABI_VERSION` from the ABI crate (or the generated header).
pub fn detect_abi_version(repo: &Path) -> Res<u64> {
    for rel in ABI_SOURCES {
        if let Some(c) = read(&repo.join(rel)).ok().and_then(|t| ABI_VERSION.captures(&t).map(|c| c[1].to_string())) {
            return c.parse().or_else(|_| fail(format!("{rel}: RUNTIME_ABI_VERSION {c} is not a number")));
        }
    }
    fail(format!("RUNTIME_ABI_VERSION not found in {} (pass --abi-version)", ABI_SOURCES.join(" or ")))
}

pub struct Args<'a> {
    pub repo: &'a Path,
    pub stage: &'a Path,
    pub version: &'a str,
    pub abi_version: Option<u64>,
    pub git_sha: &'a str,
    pub base_url: &'a str,
    pub checksums: Option<&'a Path>,
    pub artifacts_dir: Option<&'a Path>,
}

fn copy_rel(repo: &Path, stage: &Path, rel: &str, required: bool) -> Res<()> {
    let src = repo.join(rel);
    if !src.exists() {
        return if required { fail(format!("required SDK path missing: {rel}")) } else { Ok(()) };
    }
    copy_tree(&src, &stage.join(rel), &|_, name, _| EXCLUDED_NAMES.contains(&name))
}

struct ModulePartition {
    /// Modules explicitly allowed to ship (`level >= L2 && disposition != defer`).
    shipped: BTreeSet<String>,
    /// All module ids tracked in `docs/progress.json` (`areas.modules` union `deferred_modules`).
    known: BTreeSet<String>,
}

/// Derives the explicit SDK module allowlist and known-module set from `docs/progress.json`.
fn module_partition(repo: &Path) -> Res<ModulePartition> {
    let path = repo.join(PROGRESS_JSON_PATH);
    let raw = read(&path).map_err(|_| crate::util::Fail {
        code: 1,
        msg: format!("missing or unreadable {PROGRESS_JSON_PATH} (expected at {})", path.display()),
    })?;
    let doc = parse_progress_json(&raw).map_err(|e| crate::util::Fail {
        code: 1,
        msg: format!("failed to parse {PROGRESS_JSON_PATH}: {e}"),
    })?;
    let mut shipped = BTreeSet::new();
    let mut known = BTreeSet::new();
    for m in &doc.areas.modules {
        known.insert(m.id.clone());
        if m.level >= Level::L2 && m.disposition != ProgressDisposition::Defer {
            shipped.insert(m.id.clone());
        }
    }
    for d in &doc.deferred_modules {
        known.insert(d.id.clone());
    }
    Ok(ModulePartition { shipped, known })
}

fn stage_tree(repo: &Path, stage: &Path) -> Res<()> {
    let partition = module_partition(repo)?;
    for f in ["CMakeLists.txt", "LICENSE", "LICENSE.md", "README.md"] {
        copy_rel(repo, stage, f, false)?;
    }
    for shell in HOST_SHELLS {
        copy_rel(repo, stage, &format!("hosts/{shell}"), false)?;
    }
    copy_rel(repo, stage, "cxx", true)?;
    copy_rel(repo, stage, "packages/core/host-cxx", true)?;
    copy_rel(repo, stage, "packages/core/host-java", false)?;
    for b in BACKENDS {
        copy_rel(repo, stage, &format!("packages/backends/{b}"), false)?;
    }
    let modules = repo.join("packages/modules");
    if modules.is_dir() {
        let mut unlisted = Vec::new();
        let mut to_stage = Vec::new();
        for entry in sorted_dir(&modules)? {
            let name = entry.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !entry.is_dir() || name.starts_with('.') {
                continue;
            }
            if !partition.known.contains(&name) {
                unlisted.push(name);
            } else if partition.shipped.contains(&name) {
                to_stage.push(name);
            }
        }
        if !unlisted.is_empty() {
            return fail(format!(
                "packages/modules contains unlisted directory(s) absent from {PROGRESS_JSON_PATH} (`areas.modules` and `deferred_modules`): {}",
                unlisted.join(", ")
            ));
        }
        for name in to_stage {
            copy_rel(repo, stage, &format!("packages/modules/{name}"), false)?;
        }
    }
    Ok(())
}

/// `<sha256>  <path>` for every staged `*.generated.*` file, sorted by path.
fn generated_manifest(stage: &Path) -> Res<String> {
    let mut lines = Vec::new();
    for path in walk_files(stage)? {
        if path.file_name().is_some_and(|n| n.to_string_lossy().contains(".generated.")) {
            lines.push(format!("{}  {}\n", sha256_file(&path)?, rel_posix(&path, stage)));
        }
    }
    Ok(lines.concat())
}

fn artifact_digests(a: &Args) -> Res<BTreeMap<String, String>> {
    let mut sums = BTreeMap::new();
    if let Some(dir) = a.artifacts_dir {
        for path in walk_files(dir)? {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !name.ends_with(".sha256") && name != "SHA256SUMS.txt" {
                sums.insert(name, sha256_file(&path)?);
            }
        }
    }
    if let Some(file) = a.checksums {
        sums.extend(parse_checksums(&read(file)?, &file.display().to_string(), false)?);
    }
    Ok(sums)
}

fn manifest(a: &Args, abi_version: u64, sums: &BTreeMap<String, String>) -> Res<Value> {
    let required = a.checksums.is_some() || a.artifacts_dir.is_some();
    let base = a.base_url.trim_end_matches('/');
    let v = a.version;
    let mut missing = Vec::new();
    let mut artifact = |file: String| {
        let sha = sums.get(&file).cloned().unwrap_or_default();
        if required && sha.is_empty() {
            missing.push(file.clone());
        }
        json!({ "url": format!("{base}/v{v}/{file}"), "sha256": sha })
    };
    let runtime = |t: &str, ext: &str| format!("libnv_runtime-v{v}-{t}{ext}");
    let skia = |t: &str, ext: &str| format!("nv-skia-shell-v{v}-{t}{ext}");
    let m = json!({
        "schema_version": 1,
        "version": v,
        "abi_version": abi_version,
        "git_sha": a.git_sha,
        "prebuilt_codegen": true,
        "generated_files_manifest": "generated-files.sha256",
        "generated_sha256_file": "generated-files.sha256",
        "cmake_config": "CMakeLists.txt",
        "artifacts": {
            "xcframework": artifact("NvRuntime.xcframework.zip".into()),
            "runtime": {
                "aarch64-apple-darwin": artifact(runtime("aarch64-apple-darwin", ".tar.zst")),
                "x86_64-apple-darwin": artifact(runtime("x86_64-apple-darwin", ".tar.zst")),
                "x86_64-unknown-linux-gnu": artifact(runtime("x86_64-unknown-linux-gnu", ".tar.zst")),
                "aarch64-unknown-linux-gnu": artifact(runtime("aarch64-unknown-linux-gnu", ".tar.zst")),
                "x86_64-pc-windows-msvc": artifact(runtime("x86_64-pc-windows-msvc", ".zip")),
                "android-all": artifact(runtime("android-all", ".tar.zst")),
            },
            "win_a11y": {
                "x86_64-pc-windows-msvc": artifact(format!("nv_accessibility_windows-v{v}-x86_64-pc-windows-msvc.zip")),
            },
            "skia_shell": {
                "aarch64-apple-darwin": artifact(skia("aarch64-apple-darwin", ".tar.zst")),
                "x86_64-apple-darwin": artifact(skia("x86_64-apple-darwin", ".tar.zst")),
                "x86_64-unknown-linux-gnu": artifact(skia("x86_64-unknown-linux-gnu", ".tar.zst")),
                "aarch64-unknown-linux-gnu": artifact(skia("aarch64-unknown-linux-gnu", ".tar.zst")),
                "x86_64-pc-windows-msvc": artifact(skia("x86_64-pc-windows-msvc", ".zip")),
            },
        },
    });
    if !missing.is_empty() {
        return fail(format!("missing required prebuilt artifact checksum(s): {}", missing.join(", ")));
    }
    Ok(m)
}

/// `release sdk-stage`.
pub fn run(a: &Args) -> Res<()> {
    let abi_version = match a.abi_version {
        Some(v) => v,
        None => detect_abi_version(a.repo)?,
    };
    stage_tree(a.repo, a.stage)?;
    write(&a.stage.join("generated-files.sha256"), generated_manifest(a.stage)?)?;
    let m = manifest(a, abi_version, &artifact_digests(a)?)?;
    let text = serde_json::to_string_pretty(&m).map_err(|e| crate::util::Fail { code: 1, msg: e.to_string() })?;
    write(&a.stage.join("sdk-manifest.json"), text + "\n")
}
