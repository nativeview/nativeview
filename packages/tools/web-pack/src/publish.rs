//! Atomic content-hashed directory publisher for web-shell bundles.
//!
//! Shared by both `nv dev` (`nativeview-cli`) and `hosts/web-shell/build.sh` (`nv-repo wasm pack
//! --publish-to`) so every bundle — JS glue, WASM binary, optional `assets.manifest.json`, and
//! bundle-local `assets/` — is built completely inside its own temporary staging directory, moved
//! into `<out_dir>/<hash>/` without removing any live directory, and exposed as the final step by
//! atomically replacing `<out_dir>/manifest.json`. Stale hash directories are pruned strictly after
//! `manifest.json` is live.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::xxh64;

use crate::fs_util::atomic_replace_file;

const HASH_SEED: u64 = 0x4E56_4557_4542_3031;
static STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Removes an unpublished staging directory when dropped.
#[derive(Debug)]
pub struct StageDirGuard(Option<PathBuf>);

impl StageDirGuard {
    /// Creates a unique staging directory inside `parent` (`<parent>/.<prefix>-<pid>-<seq>`).
    pub fn create_in(parent: &Path, prefix: &str) -> Result<Self, String> {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = parent.join(format!(".{prefix}-{}-{seq}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir)
                .map_err(|e| format!("failed to clean '{}': {e}", dir.display()))?;
        }
        fs::create_dir_all(&dir)
            .map_err(|e| format!("failed to create '{}': {e}", dir.display()))?;
        Ok(Self(Some(dir)))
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

/// Content-hashed staging directory ready for atomic publication into `<out_dir>/<hash>/`.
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

/// Relative paths inside `<out_dir>/<hash>/` recorded into `<out_dir>/manifest.json`.
#[derive(Debug, Clone, Copy)]
pub struct ShellBundleEntries<'a> {
    /// Entry JS path relative to `<out_dir>/<hash>/` (e.g. `"nativeview_web_shell.js"` or `"dist/nativeview_web_shell.<h>.js"`).
    pub js_rel: &'a str,
    /// Entry WASM path relative to `<out_dir>/<hash>/` (may be empty for JS-only bundles).
    pub wasm_rel: &'a str,
    /// Optional bundle-local assets directory relative to `<out_dir>/<hash>/` (e.g. `Some("assets")`).
    pub assets_rel: Option<&'a str>,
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
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("br") || ext.eq_ignore_ascii_case("gz") {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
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

fn format_shell_manifest(hash: &str, entries: ShellBundleEntries<'_>) -> String {
    let prefix = |rel: &str| {
        let trimmed = rel.trim_start_matches('/');
        if trimmed.is_empty() {
            String::new()
        } else {
            format!("{hash}/{trimmed}")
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

/// Atomically publishes a completely staged bundle (including any assets inside `staged`) into
/// `out_dir`:
///
/// 1. Acquires `<out_dir>/.publish.lock` so concurrent publishers serialize swap + prune while
///    readers remain lock-free.
/// 2. Moves `<stage_dir>` into `<out_dir>/<hash>/` without removing any existing live directory
///    (if an identical content-hash directory already exists, discards the duplicate stage dir).
/// 3. Atomically replaces `<out_dir>/manifest.json` via temp file + rename so readers observe
///    either the complete previous bundle or the complete new bundle, never a partial state.
/// 4. Prunes stale non-dot entries (old hash directories and any legacy flat files) strictly AFTER
///    `manifest.json` is live.
pub fn publish_staged_bundle(
    mut staged: StagedWebBundle,
    out_dir: &Path,
    entries: ShellBundleEntries<'_>,
) -> Result<PathBuf, String> {
    let stage_dir = staged.take_stage_dir()?;
    let stage_guard = StageDirGuard::from_existing(stage_dir);

    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;

    let lock_path = out_dir.join(".publish.lock");
    let lock_file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("failed to open '{}': {e}", lock_path.display()))?;
    lock_file
        .lock()
        .map_err(|e| format!("failed to lock '{}': {e}", lock_path.display()))?;

    let dest = out_dir.join(&staged.hash);
    if !dest.exists() {
        let src = stage_guard.path();
        match fs::rename(src, &dest) {
            Ok(()) => {
                let _ = stage_guard.disarm();
            }
            Err(err) if dest.is_dir() => {
                // Another publisher materialized the identical content hash concurrently.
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
        // Identical content hash already exists live; drop `stage_guard` to clean up staging dir.
        drop(stage_guard);
    }

    let manifest = format_shell_manifest(&staged.hash, entries);
    let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let manifest_tmp = out_dir.join(format!(".manifest.json.tmp-{}-{seq}", std::process::id()));
    fs::write(&manifest_tmp, manifest)
        .map_err(|e| format!("failed to write '{}': {e}", manifest_tmp.display()))?;
    let manifest_path = out_dir.join("manifest.json");
    atomic_replace_file(&manifest_tmp, &manifest_path)?;

    // Prune stale sibling directories and legacy flat files strictly AFTER `manifest.json` is live.
    if let Ok(read_dir) = fs::read_dir(out_dir) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if name_str == staged.hash || name_str == "manifest.json" || name_str.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
    }

    Ok(dest)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::thread;

    use super::*;

    fn write_bundle(stage: &Path, version: &str) {
        fs::create_dir_all(stage.join("dist")).unwrap();
        fs::create_dir_all(stage.join("assets/icons")).unwrap();
        fs::write(stage.join("dist/app.js"), format!("export const v = {version:?};\n")).unwrap();
        fs::write(stage.join("dist/app.wasm"), format!("\0asm\x01\0\0\0{version}")).unwrap();
        fs::write(stage.join("assets/icons/house.svg"), format!("<svg>{version}</svg>")).unwrap();
    }

    #[test]
    fn published_manifest_never_precedes_assets_and_prunes_stale_only_after_swap() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let out_dir = tmp.path().join("pkg/app");

        // Seed a legacy flat layout to ensure migration prunes it strictly after swap.
        fs::create_dir_all(out_dir.join("dist")).unwrap();
        fs::write(out_dir.join("assets.manifest.json"), "{}").unwrap();

        // Publish v1 with assets inside the staged dir.
        let s1 = StageDirGuard::create_in(&out_dir, "stage").unwrap();
        write_bundle(s1.path(), "v1");
        let b1 = StagedWebBundle::from_guard(s1).unwrap();
        let h1 = b1.hash().to_owned();
        let d1 = publish_staged_bundle(
            b1,
            &out_dir,
            ShellBundleEntries {
                js_rel: "dist/app.js",
                wasm_rel: "dist/app.wasm",
                assets_rel: Some("assets"),
            },
        )
        .unwrap();
        assert_eq!(d1, out_dir.join(&h1));
        assert!(d1.join("assets/icons/house.svg").is_file());
        assert!(!out_dir.join("dist").exists(), "legacy flat dist/ pruned after swap");
        assert!(!out_dir.join("assets.manifest.json").exists(), "legacy flat manifest pruned");

        let m1 = fs::read_to_string(out_dir.join("manifest.json")).unwrap();
        assert!(m1.contains(&format!("\"js\":\"{h1}/dist/app.js\"")), "{m1}");
        assert!(m1.contains(&format!("\"wasm\":\"{h1}/dist/app.wasm\"")), "{m1}");
        assert!(m1.contains(&format!("\"hash\":\"{h1}\"")), "{m1}");
        assert!(m1.contains(&format!("\"assets\":\"{h1}/assets\"")), "{m1}");

        // Publish v2: live v1 must remain intact while v2 is staged, then pruned after swap.
        let s2 = StageDirGuard::create_in(&out_dir, "stage").unwrap();
        write_bundle(s2.path(), "v2");
        assert!(out_dir.join(&h1).join("assets/icons/house.svg").is_file());
        let b2 = StagedWebBundle::from_guard(s2).unwrap();
        let h2 = b2.hash().to_owned();
        assert_ne!(h1, h2);

        let d2 = publish_staged_bundle(
            b2,
            &out_dir,
            ShellBundleEntries {
                js_rel: "dist/app.js",
                wasm_rel: "dist/app.wasm",
                assets_rel: Some("assets"),
            },
        )
        .unwrap();
        assert_eq!(d2, out_dir.join(&h2));
        assert_eq!(fs::read_to_string(d2.join("assets/icons/house.svg")).unwrap(), "<svg>v2</svg>");
        assert!(!out_dir.join(&h1).exists(), "stale hash dir pruned after manifest swap");
    }

    #[test]
    fn concurrent_publishers_and_reader_always_observe_complete_consistent_bundles() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let out_dir = Arc::new(tmp.path().join("pkg/app"));

        // Seed initial bundle so manifest.json is live before the reader starts.
        let seed = StageDirGuard::create_in(&out_dir, "seed").unwrap();
        write_bundle(seed.path(), "seed");
        publish_staged_bundle(
            StagedWebBundle::from_guard(seed).unwrap(),
            &out_dir,
            ShellBundleEntries {
                js_rel: "dist/app.js",
                wasm_rel: "dist/app.wasm",
                assets_rel: Some("assets"),
            },
        )
        .unwrap();

        let done = Arc::new(AtomicBool::new(false));
        let reader_out = Arc::clone(&out_dir);
        let reader_done = Arc::clone(&done);
        let reader = thread::spawn(move || {
            let mut reads = 0usize;
            while !reader_done.load(Ordering::Relaxed) || reads < 50 {
                // manifest.json itself must ALWAYS exist and parse cleanly.
                let raw = fs::read_to_string(reader_out.join("manifest.json"))
                    .expect("manifest.json must never vanish during concurrent publishes");
                assert!(raw.starts_with('{') && raw.ends_with("}\n"), "partial manifest: {raw:?}");
                reads += 1;
            }
            reads
        });

        let mut writers = Vec::new();
        for worker in 0..3 {
            let out = Arc::clone(&out_dir);
            writers.push(thread::spawn(move || {
                for iter in 0..10 {
                    let tag = format!("w{worker}-i{iter}");
                    let stage = StageDirGuard::create_in(&out, &format!("w{worker}")).unwrap();
                    write_bundle(stage.path(), &tag);
                    let staged = StagedWebBundle::from_guard(stage).unwrap();
                    publish_staged_bundle(
                        staged,
                        &out,
                        ShellBundleEntries {
                            js_rel: "dist/app.js",
                            wasm_rel: "dist/app.wasm",
                            assets_rel: Some("assets"),
                        },
                    )
                    .expect("concurrent publish must succeed");
                }
            }));
        }
        for w in writers {
            w.join().expect("writer thread panicked");
        }
        done.store(true, Ordering::Relaxed);
        let reads = reader.join().expect("reader thread panicked");
        assert!(reads >= 50);

        // Final manifest points to a complete, self-consistent bundle with matching JS and SVG asset.
        let raw = fs::read_to_string(out_dir.join("manifest.json")).unwrap();
        let js_rel = raw.split("\"js\":\"").nth(1).unwrap().split('"').next().unwrap();
        let assets_rel = raw.split("\"assets\":\"").nth(1).unwrap().split('"').next().unwrap();
        let js = fs::read_to_string(out_dir.join(js_rel)).unwrap();
        let svg = fs::read_to_string(out_dir.join(assets_rel).join("icons/house.svg")).unwrap();
        let js_tag = js.split('"').nth(1).unwrap();
        assert_eq!(svg, format!("<svg>{js_tag}</svg>"), "js and asset must belong to the same version");

        // No orphaned staging dirs remain; only manifest.json, one live hash dir, and dot lock.
        let visible: Vec<String> = fs::read_dir(&*out_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .collect();
        assert_eq!(visible.len(), 2, "expected manifest.json + 1 hash dir, got {visible:?}");
    }

    #[test]
    fn copy_regular_tree_skips_symlinks_and_preserves_nested_files() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        let outside = tmp.path().join("secret.txt");
        fs::create_dir_all(src.join("icons")).unwrap();
        fs::write(src.join("icons/house.svg"), "<svg/>").unwrap();
        fs::write(&outside, "secret").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, src.join("icons/escape.txt")).unwrap();

        let count = copy_regular_tree(&src, &dst).unwrap();
        assert_eq!(count, 1);
        assert_eq!(fs::read_to_string(dst.join("icons/house.svg")).unwrap(), "<svg/>");
        assert!(!dst.join("icons/escape.txt").exists(), "symlinks must not be copied");
    }
}
