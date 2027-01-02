//! Atomic content-hashed directory publisher for web-shell bundles.
//!
//! Shared by both `nv dev` (`nativeview-cli`) and `hosts/web-shell/build.sh` (`nv-repo wasm pack
//! --publish-to`) so every bundle — JS glue, WASM binary, optional `assets.manifest.json`, and
//! bundle-local `assets/` — is built completely inside its own exclusively created staging
//! directory, moved into `<out_dir>/nv-bundles/<hash>/`, and exposed as the final step by
//! atomically replacing `<out_dir>/manifest.json`.
//!
//! Publication never deletes pre-existing files, foreign directories, or prior generations so
//! in-flight readers can finish fetching JS, WASM, lazy split chunks, and assets from the
//! generation named in the manifest they read. Reclaiming old generations is an explicit separate
//! operation ([`collect_old_bundles`]) that only touches verified owned generations inside
//! `<out_dir>/nv-bundles/` while holding the exclusive publish lock.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use nativeview_abi::xxh64;

use crate::fs_util::atomic_replace_file;

/// Dedicated owned subdirectory inside `out_dir` holding immutable published generations.
pub const BUNDLES_DIR: &str = "nv-bundles";

const HASH_SEED: u64 = 0x4E56_4557_4542_3031;
const UNIQUE_ALLOC_ATTEMPTS: usize = 10_000;
const OWNER_MARKER: &str = ".nv-bundles-owner";
const OWNER_MAGIC: &str = "nv-bundles-owner-v1\n";
const GEN_MARKER: &str = ".nv-bundle-gen";
const GEN_MAGIC: &str = "nv-bundle-gen-v1\n";
const PUBLISH_LOCK: &str = ".publish.lock";

static STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Removes an unpublished staging directory when dropped.
#[derive(Debug)]
pub struct StageDirGuard(Option<PathBuf>);

impl StageDirGuard {
    /// Exclusively creates a unique staging directory inside `parent` (`<parent>/.<prefix>-<pid>-<seq>`).
    ///
    /// Uses atomic `fs::create_dir` with retry on `AlreadyExists` so pre-existing colliding files
    /// or directories are never deleted or overwritten.
    pub fn create_in(parent: &Path, prefix: &str) -> Result<Self, String> {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        let pid = std::process::id();
        for _ in 0..UNIQUE_ALLOC_ATTEMPTS {
            let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!(".{prefix}-{pid}-{seq}"));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(Some(dir))),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(format!("failed to create '{}': {err}", dir.display())),
            }
        }
        Err(format!(
            "failed to allocate unique staging directory '.{prefix}-{pid}-*' inside '{}'",
            parent.display()
        ))
    }

    /// Wraps an already-existing staging directory so it is deleted if dropped unpublished.
    pub fn from_existing(dir: PathBuf) -> Self {
        Self(Some(dir))
    }

    /// Path to the guarded staging directory.
    pub fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new(""))
    }

    /// Releases ownership of the staging directory without removing it.
    pub fn disarm(mut self) -> Option<PathBuf> {
        self.0.take()
    }
}

impl Drop for StageDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Content-hashed staging directory ready for atomic publication into `<out_dir>/nv-bundles/<hash>/`.
///
/// Dropping an unpublished bundle automatically removes its temporary staging directory so build
/// or publish failures never leave orphaned staging directories or touch the live bundle.
#[derive(Debug)]
pub struct StagedWebBundle {
    stage_dir: Option<PathBuf>,
    hash: String,
}

impl StagedWebBundle {
    /// Hashes an existing staging directory and takes ownership of it for atomic publication.
    pub fn from_stage_dir(stage_dir: PathBuf) -> Result<Self, String> {
        let guard = StageDirGuard::from_existing(stage_dir);
        let hash = hash_staged_bundle_dir(guard.path())?;
        Ok(Self {
            stage_dir: guard.disarm(),
            hash,
        })
    }

    /// Hashes a guarded staging directory and takes ownership of it for atomic publication.
    pub fn from_guard(guard: StageDirGuard) -> Result<Self, String> {
        let hash = hash_staged_bundle_dir(guard.path())?;
        Ok(Self {
            stage_dir: guard.disarm(),
            hash,
        })
    }

    /// Deterministic 16-hex content hash of the staged bundle.
    pub fn hash(&self) -> &str {
        &self.hash
    }

    /// Consumes the staged bundle's directory path (for publication).
    fn take_stage_dir(&mut self) -> Result<PathBuf, String> {
        self.stage_dir
            .take()
            .ok_or_else(|| "staged web bundle already consumed".to_owned())
    }
}

impl Drop for StagedWebBundle {
    fn drop(&mut self) {
        if let Some(dir) = self.stage_dir.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Relative paths inside `<out_dir>/nv-bundles/<hash>/` recorded into `<out_dir>/manifest.json`.
#[derive(Debug, Clone, Copy)]
pub struct ShellBundleEntries<'a> {
    /// Entry JS path relative to `<out_dir>/nv-bundles/<hash>/`.
    pub js_rel: &'a str,
    /// Entry WASM path relative to `<out_dir>/nv-bundles/<hash>/` (may be empty for JS-only bundles).
    pub wasm_rel: &'a str,
    /// Optional bundle-local assets directory relative to `<out_dir>/nv-bundles/<hash>/` (e.g. `Some("assets")`).
    pub assets_rel: Option<&'a str>,
}

/// Retention policy for [`collect_old_bundles`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollectPolicy {
    /// Number of prior owned generations to retain in addition to the live generation in `manifest.json`.
    pub keep_previous: usize,
    /// Minimum elapsed time since a generation was stamped before it may be collected.
    pub min_age: Duration,
}

impl Default for CollectPolicy {
    fn default() -> Self {
        Self {
            keep_previous: 2,
            min_age: Duration::from_secs(30 * 60),
        }
    }
}

/// Summary of space reclaimed by [`collect_old_bundles`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CollectReport {
    /// Number of expired owned generation directories removed from `<out_dir>/nv-bundles/`.
    pub removed_dirs: usize,
    /// Total regular-file bytes freed across the removed generation directories.
    pub freed_bytes: u64,
}

/// Copies only regular files from `src_dir` into `dst_dir`, preserving relative paths and skipping
/// symlinks so assets never escape the source directory. Returns the number of regular files copied.
pub fn copy_regular_tree(src_dir: &Path, dst_dir: &Path) -> Result<usize, String> {
    if !src_dir.is_dir() {
        return Ok(0);
    }
    copy_regular_tree_walk(src_dir, src_dir, dst_dir)
}

fn copy_regular_tree_walk(root: &Path, dir: &Path, dst_root: &Path) -> Result<usize, String> {
    let mut copied = 0usize;
    let entries =
        fs::read_dir(dir).map_err(|e| format!("failed to read '{}': {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate '{}': {e}", dir.display()))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("failed to stat '{}': {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copied += copy_regular_tree_walk(root, &path, dst_root)?;
        } else if meta.is_file() {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            let target = dst_root.join(rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
            }
            fs::copy(&path, &target).map_err(|e| {
                format!("failed to copy '{}' -> '{}': {e}", path.display(), target.display())
            })?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// Computes a deterministic 16-hex content hash over every non-precompressed regular file under `stage_dir`.
pub fn hash_staged_bundle_dir(stage_dir: &Path) -> Result<String, String> {
    let mut rel_files = Vec::new();
    collect_files_sorted(stage_dir, stage_dir, &mut rel_files)?;
    rel_files.sort();

    let mut summary = Vec::with_capacity(rel_files.len() * 48);
    for (rel, full_path) in rel_files {
        let bytes = fs::read(&full_path)
            .map_err(|e| format!("failed to read staged file '{}': {e}", full_path.display()))?;
        let file_hash = xxh64(&bytes, HASH_SEED);
        summary.extend_from_slice(&(rel.len() as u64).to_le_bytes());
        summary.extend_from_slice(rel.as_bytes());
        summary.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        summary.extend_from_slice(&file_hash.to_le_bytes());
    }
    let digest = xxh64(&summary, HASH_SEED);
    Ok(format!("{digest:016x}"))
}

fn collect_files_sorted(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("failed to read '{}': {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate '{}': {e}", dir.display()))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("failed to stat '{}': {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_files_sorted(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if rel == GEN_MARKER {
                continue;
            }
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("br") || ext.eq_ignore_ascii_case("gz") {
                continue;
            }
            out.push((rel, path));
        }
    }
    Ok(())
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn format_shell_manifest(gen_dir: &str, hash: &str, entries: ShellBundleEntries<'_>) -> String {
    let prefix = |rel: &str| {
        let trimmed = rel.trim_start_matches('/');
        if trimmed.is_empty() {
            String::new()
        } else {
            format!("{BUNDLES_DIR}/{gen_dir}/{trimmed}")
        }
    };
    let js = prefix(entries.js_rel);
    let wasm = prefix(entries.wasm_rel);
    match entries.assets_rel.filter(|a| !a.is_empty()) {
        Some(assets) => format!(
            "{{\"js\":{},\"wasm\":{},\"hash\":{},\"assets\":{}}}\n",
            json_escape(&js),
            json_escape(&wasm),
            json_escape(hash),
            json_escape(&prefix(assets)),
        ),
        None => format!(
            "{{\"js\":{},\"wasm\":{},\"hash\":{}}}\n",
            json_escape(&js),
            json_escape(&wasm),
            json_escape(hash),
        ),
    }
}

/// Exclusively creates and writes a unique temporary file inside `parent` (`<parent>/<prefix>-<pid>-<seq>`),
/// retrying on `AlreadyExists` so pre-existing files are never clobbered.
fn write_unique_temp_file(parent: &Path, prefix: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let pid = std::process::id();
    for _ in 0..UNIQUE_ALLOC_ATTEMPTS {
        let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("{prefix}-{pid}-{seq}"));
        match File::options().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(format!("failed to write '{}': {err}", path.display()));
                }
                return Ok(path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("failed to create '{}': {err}", path.display())),
        }
    }
    Err(format!(
        "failed to allocate unique temp file '{prefix}-{pid}-*' inside '{}'",
        parent.display()
    ))
}

fn write_marker_if_absent(path: &Path, magic: &str) -> Result<(), String> {
    match File::options().write(true).create_new(true).open(path) {
        Ok(mut f) => f
            .write_all(magic.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", path.display())),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(format!("failed to create '{}': {err}", path.display())),
    }
}

fn has_verified_marker(dir: &Path, filename: &str, expected: &str) -> bool {
    let path = dir.join(filename);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return false;
    };
    if !meta.file_type().is_file() {
        return false;
    }
    fs::read(&path).is_ok_and(|bytes| bytes == expected.as_bytes())
}

/// Ensures `<out_dir>/nv-bundles/` exists as a real directory and stamps `.nv-bundles-owner` only
/// if this call created it (or it was empty), so an unrelated pre-existing directory with user
/// files is never claimed by [`collect_old_bundles`].
fn ensure_bundles_dir(out_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
    let bundles_dir = out_dir.join(BUNDLES_DIR);
    match fs::create_dir(&bundles_dir) {
        Ok(()) => {
            write_marker_if_absent(&bundles_dir.join(OWNER_MARKER), OWNER_MAGIC)?;
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(&bundles_dir)
                .map_err(|e| format!("failed to stat '{}': {e}", bundles_dir.display()))?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(format!(
                    "'{}' exists and is not a regular directory",
                    bundles_dir.display()
                ));
            }
            if !bundles_dir.join(OWNER_MARKER).exists()
                && fs::read_dir(&bundles_dir).is_ok_and(|mut it| it.next().is_none())
            {
                write_marker_if_absent(&bundles_dir.join(OWNER_MARKER), OWNER_MAGIC)?;
            }
        }
        Err(err) => {
            return Err(format!("failed to create '{}': {err}", bundles_dir.display()));
        }
    }
    Ok(bundles_dir)
}

fn lock_bundles_dir(bundles_dir: &Path) -> Result<File, String> {
    let lock_path = bundles_dir.join(PUBLISH_LOCK);
    let lock_file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("failed to open '{}': {e}", lock_path.display()))?;
    lock_file
        .lock()
        .map_err(|e| format!("failed to lock '{}': {e}", lock_path.display()))?;
    Ok(lock_file)
}

/// Atomically publishes a completely staged bundle (including any assets inside `staged`) into
/// `<out_dir>/nv-bundles/<hash>/`:
///
/// 1. Initializes `<out_dir>/nv-bundles/` and acquires its exclusive `.publish.lock` so concurrent
///    publishers and [`collect_old_bundles`] serialize cleanly while readers remain lock-free.
/// 2. Stamps `.nv-bundle-gen` inside `<stage_dir>` and moves it into `<out_dir>/nv-bundles/<hash>/`
///    without removing any existing directory.
/// 3. Atomically replaces `<out_dir>/manifest.json` via an exclusively created temp file + rename
///    so readers observe either the complete previous bundle or the complete new bundle, never a
///    partial state.
///
/// Never deletes pre-existing files, foreign directories, or prior generations.
pub fn publish_staged_bundle(
    mut staged: StagedWebBundle,
    out_dir: &Path,
    entries: ShellBundleEntries<'_>,
) -> Result<PathBuf, String> {
    let stage_dir = staged.take_stage_dir()?;
    let stage_guard = StageDirGuard::from_existing(stage_dir);

    let bundles_dir = ensure_bundles_dir(out_dir)?;
    let _lock = lock_bundles_dir(&bundles_dir)?;

    let dest = bundles_dir.join(&staged.hash);
    if !dest.exists() {
        write_marker_if_absent(&stage_guard.path().join(GEN_MARKER), GEN_MAGIC)?;
        let src = stage_guard.path();
        match fs::rename(src, &dest) {
            Ok(()) => {
                let _ = stage_guard.disarm();
            }
            Err(err) if dest.is_dir() => {
                drop(stage_guard);
                let _ = err;
            }
            Err(err) => {
                return Err(format!(
                    "failed to publish staged bundle '{}' -> '{}': {err}",
                    src.display(),
                    dest.display()
                ));
            }
        }
    } else {
        drop(stage_guard);
    }

    let manifest = format_shell_manifest(&staged.hash, &staged.hash, entries);
    let manifest_tmp = write_unique_temp_file(out_dir, ".manifest.json.tmp", manifest.as_bytes())?;
    let manifest_path = out_dir.join("manifest.json");
    atomic_replace_file(&manifest_tmp, &manifest_path)?;

    Ok(dest)
}

fn is_safe_single_segment(seg: &str) -> bool {
    !seg.is_empty()
        && !seg.starts_with('.')
        && !seg.contains('/')
        && !seg.contains('\\')
        && !seg.contains('\0')
}

fn extract_json_string_field(json: &str, quoted_key: &str) -> Option<String> {
    let key_pos = json.find(quoted_key)?;
    let mut rest = json[key_pos + quoted_key.len()..].trim_start();
    rest = rest.strip_prefix(':')?.trim_start();
    rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => {
                let esc = chars.next()?;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    _ => return None,
                }
            }
            other => out.push(other),
        }
    }
    None
}

fn parse_manifest_live_gen_dir(manifest_json: &str) -> Option<String> {
    let prefix = format!("{BUNDLES_DIR}/");
    for key in ["\"js\"", "\"wasm\""] {
        if let Some(val) = extract_json_string_field(manifest_json, key)
            && let Some(rest) = val.strip_prefix(&prefix)
            && let Some(gen_dir) = rest.split('/').next()
            && is_safe_single_segment(gen_dir)
        {
            return Some(gen_dir.to_owned());
        }
    }
    None
}

fn dir_regular_bytes(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            total = total.saturating_add(dir_regular_bytes(&path));
        } else if meta.is_file() {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

/// Explicitly reclaims expired owned generations strictly inside `<out_dir>/nv-bundles/` under
/// the exclusive publish lock.
///
/// Guarantees:
/// - Never inspects or deletes anything outside `<out_dir>/nv-bundles/`.
/// - Refuses to delete anything unless `<out_dir>/nv-bundles/.nv-bundles-owner` matches our magic
///   marker and `<out_dir>/manifest.json` identifies the live generation.
/// - Never deletes the live generation, any generation within `policy.keep_previous`, any
///   generation younger than `policy.min_age`, or any directory lacking a verified `.nv-bundle-gen`
///   ownership marker.
pub fn collect_old_bundles(out_dir: &Path, policy: CollectPolicy) -> Result<CollectReport, String> {
    collect_old_bundles_at(out_dir, policy, SystemTime::now())
}

fn collect_old_bundles_at(
    out_dir: &Path,
    policy: CollectPolicy,
    now: SystemTime,
) -> Result<CollectReport, String> {
    let bundles_dir = out_dir.join(BUNDLES_DIR);
    let Ok(meta) = fs::symlink_metadata(&bundles_dir) else {
        return Ok(CollectReport::default());
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Ok(CollectReport::default());
    }

    let _lock = lock_bundles_dir(&bundles_dir)?;

    if !has_verified_marker(&bundles_dir, OWNER_MARKER, OWNER_MAGIC) {
        return Ok(CollectReport::default());
    }
    let Ok(manifest_raw) = fs::read_to_string(out_dir.join("manifest.json")) else {
        return Ok(CollectReport::default());
    };
    let Some(live_gen) = parse_manifest_live_gen_dir(&manifest_raw) else {
        return Ok(CollectReport::default());
    };

    let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
    let entries = fs::read_dir(&bundles_dir)
        .map_err(|e| format!("failed to read '{}': {e}", bundles_dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(entry_meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if entry_meta.file_type().is_symlink() || !entry_meta.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with('.') || name_str == live_gen {
            continue;
        }
        if !has_verified_marker(&path, GEN_MARKER, GEN_MAGIC) {
            continue;
        }
        let Ok(mtime) = fs::metadata(path.join(GEN_MARKER)).and_then(|m| m.modified()) else {
            continue;
        };
        candidates.push((mtime, path));
    }

    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut report = CollectReport::default();
    for (mtime, path) in candidates.into_iter().skip(policy.keep_previous) {
        if now.duration_since(mtime).unwrap_or(Duration::ZERO) < policy.min_age {
            continue;
        }
        let bytes = dir_regular_bytes(&path);
        fs::remove_dir_all(&path)
            .map_err(|e| format!("failed to remove '{}': {e}", path.display()))?;
        report.removed_dirs += 1;
        report.freed_bytes = report.freed_bytes.saturating_add(bytes);
    }

    Ok(report)
}

#[cfg(test)]
mod tests;
