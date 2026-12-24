//! `seed save|restore|sync`: seed a fresh worktree's cargo target dir from a saved one
//! (docs/iteration-speed.md, "Cold worktree builds").
//!
//! - `save` clones `<target>/debug/build` (cargo keeps every unit's outputs and fingerprint in
//!   `build/<package>/<hash>/`) and the uplifted top-level artifacts of a finished build of a clean
//!   worktree into the seed dir and records, per tracked or generated file, its git blob and mtime,
//!   per directory a digest of its subtree and its mtime.
//! - `restore` clones the seed into this worktree's target dir (APFS `cp -c`, no `incremental/`),
//!   points the recorded build-script outputs at the new target dir, and gives every tracked file
//!   whose blob equals the seed's the seed's mtime.
//! - `sync` repeats the mtime step for the gitignored `*.generated.*` files, after
//!   `cargo xtask codegen abi` regenerated them.
//!
//! Exact because cargo decides freshness by comparing source mtimes with the fingerprint's: a file
//! with identical bytes gets the mtime cargo saw, a differing (or later edited) file keeps a newer
//! one and rebuilds with everything downstream. Fingerprints also hash rustc version, flags,
//! features and profile, so another configuration rebuilds instead of reusing anything.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use nativeview_hash::sha256_hex;

use crate::util::{fail, git, io, read, write, Res};

const PROFILE: &str = "debug";
const UNITS: &str = "build";
/// What cargo records of a build script run, in `build/<package>/<hash>/run/`.
const RUN_OUTPUTS: [&str; 3] = ["stdout", "root-output", "stderr"];
static GENERATED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\.generated[./]|(^|/)generated/)").expect("generated regex"));

/// `$NV_TARGET_SEED_DIR`, else `~/.cache/native-view-engine/target-seed`.
pub fn seed_root() -> PathBuf {
    match std::env::var_os("NV_TARGET_SEED_DIR").filter(|v| !v.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache/native-view-engine/target-seed"),
    }
}

/// `$CARGO_TARGET_DIR`, else `<repo>/target` (absolute).
pub fn target_dir(repo: &Path) -> PathBuf {
    let t = std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()).map_or_else(|| repo.join("target"), PathBuf::from);
    fs::canonicalize(&t).unwrap_or(t)
}

fn z_split(out: &[u8]) -> impl Iterator<Item = &[u8]> {
    out.split(|b| *b == 0).filter(|s| !s.is_empty())
}

/// Tracked path -> blob id from the index (`<mode> <blob> <stage>\t<path>`).
fn tracked_blobs(repo: &Path) -> Res<BTreeMap<String, String>> {
    let out = git(repo, &["ls-files", "-s", "-z"])?;
    Ok(z_split(&out)
        .filter_map(|rec| {
            let tab = rec.iter().position(|b| *b == b'\t')?;
            let meta = String::from_utf8_lossy(&rec[..tab]);
            let blob = meta.split_whitespace().nth(1)?.to_string();
            Some((String::from_utf8_lossy(&rec[tab + 1..]).into_owned(), blob))
        })
        .collect())
}

/// Gitignored generated files (`*.generated.*`, `generated/` dirs) -> blob id of their bytes.
/// `--directory` keeps `target/` and `node_modules/` out; a collapsed `generated/` dir is walked.
fn generated_blobs(repo: &Path) -> Res<BTreeMap<String, String>> {
    let out = git(repo, &["ls-files", "-o", "-i", "--exclude-standard", "--directory", "-z"])?;
    let mut paths = Vec::new();
    for entry in z_split(&out).map(|e| String::from_utf8_lossy(e).into_owned()).filter(|e| GENERATED.is_match(e)) {
        if entry.ends_with('/') {
            for f in crate::util::walk_files(&repo.join(&entry))? {
                paths.push(crate::util::rel_posix(&f, repo));
            }
        } else {
            paths.push(entry);
        }
    }
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut child = io(
        Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["hash-object", "--stdin-paths"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn(),
        repo,
    )?;
    if let Some(mut stdin) = child.stdin.take() {
        io(stdin.write_all((paths.join("\n") + "\n").as_bytes()), repo)?;
    }
    let out = io(child.wait_with_output(), repo)?;
    if !out.status.success() {
        return fail("git hash-object --stdin-paths failed");
    }
    let ids: Vec<String> = String::from_utf8_lossy(&out.stdout).split_whitespace().map(str::to_string).collect();
    Ok(paths.into_iter().zip(ids).collect())
}

fn snapshot(repo: &Path) -> Res<BTreeMap<String, String>> {
    let mut all = tracked_blobs(repo)?;
    all.extend(generated_blobs(repo)?);
    Ok(all)
}

/// Directory -> digest of every (path, blob) beneath it. Cargo's `rerun-if-changed=<dir>` looks at
/// the newest mtime inside, so a directory gets the seed's mtime only when its whole subtree matches.
pub fn dir_signatures(files: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut beneath: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (path, blob) in files {
        let mut parent = Path::new(path).parent();
        while let Some(p) = parent.filter(|p| !p.as_os_str().is_empty()) {
            beneath.entry(p.to_string_lossy().into_owned()).or_default().push(format!("{path}\0{blob}"));
            parent = p.parent();
        }
    }
    beneath
        .into_iter()
        .map(|(d, mut items)| {
            items.sort();
            (d, sha256_hex(items.join("\n").as_bytes()))
        })
        .collect()
}

fn modified(repo: &Path) -> Res<BTreeSet<String>> {
    Ok(z_split(&git(repo, &["ls-files", "-m", "-d", "-z"])?).map(|p| String::from_utf8_lossy(p).into_owned()).collect())
}

fn mtime_ns(path: &Path) -> Option<i64> {
    fs::symlink_metadata(path).ok().map(|m| m.mtime() * 1_000_000_000 + m.mtime_nsec())
}

/// Sets atime and mtime (nanoseconds); `follow = false` touches a symlink itself.
fn set_times(path: &Path, atime: i64, mtime: i64, follow: bool) -> bool {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else { return false };
    let ts = |ns: i64| libc::timespec { tv_sec: ns.div_euclid(1_000_000_000) as _, tv_nsec: ns.rem_euclid(1_000_000_000) as _ };
    let times = [ts(atime), ts(mtime)];
    let flags = if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW };
    // SAFETY: `c` is a NUL-terminated path and `times` holds the two timespecs utimensat reads.
    unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), times.as_ptr(), flags) == 0 }
}

/// `cp -c -R -p` (an APFS clone where supported).
fn clone(src: &Path, dst: &Path) -> Res<()> {
    if let Some(parent) = dst.parent() {
        io(fs::create_dir_all(parent), parent)?;
    }
    let ok = io(Command::new("cp").args(["-c", "-R", "-p"]).arg(src).arg(dst).status(), src)?.success();
    if ok { Ok(()) } else { fail(format!("cp -c -R -p {} {} failed", src.display(), dst.display())) }
}

fn top_level_files(profile: &Path) -> Res<Vec<PathBuf>> {
    Ok(crate::util::sorted_dir(profile)?
        .into_iter()
        // Dotfiles are cargo's lock files and an accelerator's notes about that one target dir.
        .filter(|f| f.is_file() && f.file_name().is_some_and(|n| !n.as_bytes().starts_with(b".")))
        .collect())
}

pub fn save(repo: &Path, target: &Path, seed: &Path) -> Res<()> {
    if !git(repo, &["status", "--porcelain", "--untracked-files=no"])?.trim_ascii().is_empty() {
        return fail("worktree-seed: refusing to save from a dirty worktree");
    }
    let src = target.join(PROFILE);
    if !src.join(UNITS).is_dir() {
        return fail(format!("worktree-seed: no build in {}", src.display()));
    }
    let blobs = snapshot(repo)?;
    let files: BTreeMap<&String, Value> =
        blobs.iter().filter_map(|(p, b)| Some((p, json!([b, mtime_ns(&repo.join(p))?])))).collect();
    let dir_mtime = |d: &str| mtime_ns(&repo.join(d)).unwrap_or(0);
    let dirs: BTreeMap<String, Value> =
        dir_signatures(&blobs).into_iter().map(|(d, sig)| (d.clone(), json!([sig, dir_mtime(&d)]))).collect();
    let tracked_dirs: BTreeMap<String, Value> =
        dir_signatures(&tracked_blobs(repo)?).into_iter().map(|(d, sig)| (d.clone(), json!([sig, dir_mtime(&d)]))).collect();
    let name = seed.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = seed.with_file_name(format!("{name}.tmp{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    clone(&src.join(UNITS), &tmp.join(PROFILE).join(UNITS))?;
    for top in top_level_files(&src)? {
        clone(&top, &tmp.join(PROFILE).join(top.file_name().unwrap_or_default()))?;
    }
    let manifest = json!({ "target": target.to_string_lossy(), "files": files, "dirs": dirs, "tracked_dirs": tracked_dirs });
    write(&tmp.join("manifest.json"), manifest.to_string())?;
    let old = seed.with_file_name(format!("{name}.old{}", std::process::id()));
    if seed.exists() {
        io(fs::rename(seed, &old), seed)?;
    }
    io(fs::rename(&tmp, seed), seed)?;
    let _ = fs::remove_dir_all(&old);
    println!("worktree-seed: saved {} files + {PROFILE} artifacts of {} to {}", files.len(), target.display(), seed.display());
    Ok(())
}

/// Replaces `old` by `new` in build-script outputs, keeping their timestamps (a newer output
/// would dirty every dependent).
fn retarget_build_outputs(build: &Path, old: &[u8], new: &[u8]) -> Res<usize> {
    let mut n = 0;
    let mut units = Vec::new();
    for package in crate::util::sorted_dir(build)?.into_iter().filter(|p| p.is_dir()) {
        units.extend(crate::util::sorted_dir(&package)?);
    }
    for unit in units {
        for name in RUN_OUTPUTS {
            let f = unit.join("run").join(name);
            let Ok(data) = fs::read(&f) else { continue };
            if old.is_empty() || !data.windows(old.len()).any(|w| w == old) {
                continue;
            }
            let meta = io(fs::metadata(&f), &f)?;
            let mut out = Vec::with_capacity(data.len());
            let mut i = 0;
            while i < data.len() {
                if data[i..].starts_with(old) {
                    out.extend_from_slice(new);
                    i += old.len();
                } else {
                    out.push(data[i]);
                    i += 1;
                }
            }
            io(fs::write(&f, out), &f)?;
            set_times(&f, meta.atime() * 1_000_000_000 + meta.atime_nsec(), meta.mtime() * 1_000_000_000 + meta.mtime_nsec(), true);
            n += 1;
        }
    }
    Ok(n)
}

fn seeded_pair(v: Option<&Value>) -> Option<(&str, i64)> {
    let a = v?.as_array()?;
    Some((a.first()?.as_str()?, a.get(1)?.as_i64()?))
}

/// `generated = false` (before codegen: those files do not exist yet) matches directories on
/// tracked files only.
fn sync_mtimes(repo: &Path, manifest: &Value, generated: bool) -> Res<usize> {
    let dirty = modified(repo)?;
    let blobs = if generated { snapshot(repo)? } else { tracked_blobs(repo)? };
    let mut synced = 0;
    for (path, blob) in &blobs {
        let Some((seed_blob, ns)) = seeded_pair(manifest["files"].get(path)) else { continue };
        if seed_blob == blob && !dirty.contains(path) && set_times(&repo.join(path), ns, ns, false) {
            synced += 1;
        }
    }
    let clean: BTreeMap<String, String> = blobs.into_iter().filter(|(p, _)| !dirty.contains(p)).collect();
    let seeded_dirs = &manifest[if generated { "dirs" } else { "tracked_dirs" }];
    for (d, sig) in dir_signatures(&clean) {
        if let Some((seed_sig, ns)) = seeded_pair(seeded_dirs.get(&d))
            && seed_sig == sig
        {
            set_times(&repo.join(&d), ns, ns, true);
        }
    }
    Ok(synced)
}

fn load_manifest(seed: &Path) -> Res<Option<Value>> {
    let p = seed.join("manifest.json");
    if !p.is_file() {
        return Ok(None);
    }
    serde_json::from_str(&read(&p)?).map(Some).or_else(|e| fail(format!("{}: {e}", p.display())))
}

pub fn restore(repo: &Path, target: &Path, seed: &Path, force: bool) -> Res<()> {
    let Some(manifest) = load_manifest(seed)? else {
        println!("worktree-seed: no seed at {} (run `scripts/worktree-setup.sh save` after a full build); building cold", seed.display());
        return Ok(());
    };
    let dst = target.join(PROFILE);
    if dst.join(UNITS).exists() && !force {
        println!("worktree-seed: {} already has a build; leaving it (--force to replace)", dst.display());
        return Ok(());
    }
    let _ = fs::remove_dir_all(dst.join(UNITS));
    clone(&seed.join(PROFILE).join(UNITS), &dst.join(UNITS))?;
    for top in top_level_files(&seed.join(PROFILE))? {
        clone(&top, &dst.join(top.file_name().unwrap_or_default()))?;
    }
    let old = manifest["target"].as_str().unwrap_or_default();
    let patched = retarget_build_outputs(&dst.join(UNITS), old.as_bytes(), target.to_string_lossy().as_bytes())?;
    let synced = sync_mtimes(repo, &manifest, false)?;
    println!(
        "worktree-seed: seeded {} ({patched} build outputs retargeted); {synced} tracked files share the seed's bytes and mtime",
        dst.display()
    );
    Ok(())
}

pub fn sync(repo: &Path, seed: &Path) -> Res<()> {
    if let Some(manifest) = load_manifest(seed)? {
        println!("worktree-seed: {} files share the seed's bytes and mtime", sync_mtimes(repo, &manifest, true)?);
    }
    Ok(())
}

fn is_module_crate_input(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("packages/modules/") else {
        return false;
    };
    let Some((_, sub)) = rest.split_once('/') else {
        return false;
    };
    sub == "Cargo.toml" || sub == "build.rs" || sub.starts_with("src/")
}

/// Paths whose tracked bytes determine whether a seeded `nativeview-xtask` binary can run
/// `codegen abi` directly without invoking Cargo (saving ~2-3 min and preventing Cargo from
/// churning the fingerprints of `nativeview-abi` before `seed sync`).
///
/// Covers all compile-time workspace inputs of `nativeview-xtask` (core, backends, capability
/// module crates, `nativeview-cli`, `host-conformance`, `scaffold`, `bench-schema`,
/// `progress-schema`, and `packages/framework/mdx` via `nativeview-cli`).
fn is_xtask_codegen_input(path: &str) -> bool {
    matches!(path, "Cargo.toml" | "Cargo.lock" | "rust-toolchain.toml" | ".cargo/config.toml")
        || path.starts_with("packages/core/")
        || path.starts_with("packages/backends/")
        || path.starts_with("packages/framework/mdx/")
        || is_module_crate_input(path)
        || path.starts_with("packages/tools/abi-codegen/")
        || path.starts_with("packages/tools/xtask/")
        || path.starts_with("packages/tools/cli/")
        || path.starts_with("packages/tools/host-conformance/")
        || path.starts_with("packages/tools/scaffold/")
        || path.starts_with("packages/tools/bench-schema/")
        || path.starts_with("packages/tools/progress-schema/")
}

/// Returns `true` when `<target>/debug/nativeview-xtask` exists and every tracked codegen-input
/// file matches the seed manifest's blob (no edits, additions, or removals).
pub fn xtask_is_fresh(repo: &Path, target: &Path, seed: &Path) -> Res<bool> {
    let bin = target.join(PROFILE).join("nativeview-xtask");
    if !bin.is_file() {
        return Ok(false);
    }
    let Some(manifest) = load_manifest(seed)? else {
        return Ok(false);
    };
    let Some(seed_files) = manifest["files"].as_object() else {
        return Ok(false);
    };
    if !modified(repo)?.into_iter().all(|p| !is_xtask_codegen_input(&p)) {
        return Ok(false);
    }
    let current = tracked_blobs(repo)?;
    let mut seed_inputs: BTreeMap<&str, &str> = BTreeMap::new();
    for (p, v) in seed_files {
        if is_xtask_codegen_input(p) {
            let Some((blob, _)) = seeded_pair(Some(v)) else {
                return Ok(false);
            };
            seed_inputs.insert(p.as_str(), blob);
        }
    }
    let mut cur_inputs: BTreeMap<&str, &str> = BTreeMap::new();
    for (p, blob) in &current {
        if is_xtask_codegen_input(p) {
            cur_inputs.insert(p.as_str(), blob.as_str());
        }
    }
    Ok(!cur_inputs.is_empty() && cur_inputs == seed_inputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xtask_codegen_input_filter_matches_expected_paths() {
        assert!(is_xtask_codegen_input("Cargo.toml"));
        assert!(is_xtask_codegen_input("Cargo.lock"));
        assert!(is_xtask_codegen_input("rust-toolchain.toml"));
        assert!(is_xtask_codegen_input(".cargo/config.toml"));
        assert!(is_xtask_codegen_input("packages/core/abi/src/lib.rs"));
        assert!(is_xtask_codegen_input("packages/core/runtime/src/lib.rs"));
        assert!(is_xtask_codegen_input("packages/core/codegen/templates/c/header.h"));
        assert!(is_xtask_codegen_input("packages/backends/skia/src/lib.rs"));
        assert!(is_xtask_codegen_input("packages/backends/web/src/lib.rs"));
        assert!(is_xtask_codegen_input("packages/framework/mdx/src/lib.rs"));
        assert!(is_xtask_codegen_input("packages/modules/camera/Cargo.toml"));
        assert!(is_xtask_codegen_input("packages/modules/camera/build.rs"));
        assert!(is_xtask_codegen_input("packages/modules/camera/src/spec.rs"));
        assert!(is_xtask_codegen_input("packages/modules/camera/src/lib.rs"));
        assert!(is_xtask_codegen_input("packages/tools/xtask/build.rs"));
        assert!(is_xtask_codegen_input("packages/tools/cli/src/main.rs"));
        assert!(is_xtask_codegen_input("packages/tools/host-conformance/src/lib.rs"));
        assert!(is_xtask_codegen_input("packages/tools/scaffold/src/lib.rs"));
        assert!(is_xtask_codegen_input("packages/tools/bench-schema/src/lib.rs"));
        assert!(is_xtask_codegen_input("packages/tools/progress-schema/src/lib.rs"));
        assert!(!is_xtask_codegen_input("packages/modules/camera/apple/camera.m"));
        assert!(!is_xtask_codegen_input("packages/modules/camera/web/src/lib.rs"));
        assert!(!is_xtask_codegen_input("packages/framework/ui/src/lib.rs"));
        assert!(!is_xtask_codegen_input("packages/tools/repo-tools/src/dev/seed.rs"));
        assert!(!is_xtask_codegen_input("docs/iteration-speed.md"));
    }
}
