//! Atomic generation staging, pre-mutation plan validation, and recoverable cutover for
//! `nv release manifest` and `nv release ota`.
//!
//! Guarantees that:
//! 1. Candidate `release-plan.json` merges (app_id/channel/version compatibility, destination
//!    `object_key` uniqueness, and immutable SHA-256 stability) are validated completely in
//!    memory BEFORE touching a single file in `out_dir`.
//! 2. All newly generated feeds, PWA assets, and OTA deliverables are materialized into an
//!    isolated sibling staging directory and verified byte-for-byte against their planned
//!    SHA-256 digests and sizes before cutover.
//! 3. Cutover commits immutable blobs first, then mutable assets, then service worker, then
//!    secondary feeds, then `release-plan.json`, then the final feed (`latest.json` /
//!    `ota-manifest.json`), with backup-and-rollback restoring every replaced file on failure.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_hash::hex_lower;
use ring::rand::{SecureRandom, SystemRandom};

use super::crypto::sha256_file_hex;
use super::layout::{ReleasePublicationPlan, RELEASE_PLAN_FILENAME};

/// Deterministic cutover ordering tier for staged publication outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PublishTier {
    /// Immutable versioned binaries, WASM modules, `assets.nvmanifest`, OTA blobs, `.sig`,
    /// content-hashed Web assets.
    Immutable = 0,
    /// Unhashed mutable Web assets (`index.html`, `app.wasm`, `app.js`, etc.).
    MutableAsset = 1,
    /// Service Worker script (`sw.js`) — committed after Web dependencies and before manifests.
    ServiceWorker = 2,
    /// Companion mutable feeds (`appcast.xml`, `*.appinstaller`, `sw-manifest.json`).
    Feed = 3,
    /// Closed `release-plan.json` inventory.
    PublicationPlan = 4,
    /// Primary release feed (`latest.json` or `ota-manifest.json`) committed last.
    FinalFeed = 5,
}

/// Content source for a [`StagedPublicationFile`].
#[derive(Debug, Clone)]
pub(crate) enum StagedFileSource {
    /// Copy bytes from an existing file on disk (skips copy when source == canonical destination).
    CopyFrom(PathBuf),
    /// Write in-memory bytes directly.
    Bytes(Vec<u8>),
}

/// One planned deliverable to stage, digest-verify, and atomically commit.
#[derive(Debug, Clone)]
pub(crate) struct StagedPublicationFile {
    /// Final destination path on disk.
    pub dest_path: PathBuf,
    /// File bytes or source path.
    pub source: StagedFileSource,
    /// Expected lowercase 64-char SHA-256 hex digest.
    pub expected_sha: String,
    /// Expected exact byte size.
    pub expected_size: u64,
    /// Cutover ordering tier.
    pub tier: PublishTier,
}

/// Inputs to [`publish_staged_generation`].
pub(crate) struct StagedGeneration<'a> {
    /// Publication directory holding `release-plan.json` and relative outputs.
    pub plan_dir: &'a Path,
    /// Newly planned entries to merge with any existing `<plan_dir>/release-plan.json`.
    pub candidate_plan: &'a ReleasePublicationPlan,
    /// All files produced or staged by this invocation.
    pub files: Vec<StagedPublicationFile>,
    /// When `true` (e.g. `nv release ota`), verify that EVERY entry in `candidate_plan.files`
    /// is covered by `files` (or already matches in place) before cutover.
    pub verify_all_candidate_entries_staged: bool,
}

/// Computes the local relative path under `plan_dir` for `source_path`: if `source_path` is
/// already located inside `plan_dir`, preserves its existing relative path so no redundant copy
/// is created; otherwise uses `fallback_rel`.
pub(crate) fn resolve_staged_local_rel(
    plan_dir: &Path,
    source_path: &Path,
    fallback_rel: &str,
) -> String {
    if let (Ok(canon_dir), Ok(canon_src)) = (fs::canonicalize(plan_dir), fs::canonicalize(source_path))
        && let Ok(rel) = canon_src.strip_prefix(&canon_dir)
    {
        let joined = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if !joined.is_empty() {
            return joined;
        }
    } else if let Ok(rel) = source_path.strip_prefix(plan_dir) {
        let joined = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if !joined.is_empty() {
            return joined;
        }
    }
    fallback_rel.to_owned()
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn create_sibling(base_dir: &Path, tag: &str) -> Result<Self, String> {
        let (parent, prefix) = match (base_dir.parent(), base_dir.file_name().and_then(|n| n.to_str())) {
            (Some(p), Some(name)) if !p.as_os_str().is_empty() && !name.is_empty() => {
                fs::create_dir_all(p)
                    .map_err(|e| format!("failed to create '{}': {e}", p.display()))?;
                (p.to_path_buf(), format!(".{name}.{tag}"))
            }
            _ => {
                fs::create_dir_all(base_dir)
                    .map_err(|e| format!("failed to create '{}': {e}", base_dir.display()))?;
                (base_dir.to_path_buf(), format!(".{tag}"))
            }
        };
        let rng = SystemRandom::new();
        for _ in 0..32 {
            let mut nonce = [0u8; 8];
            rng.fill(&mut nonce)
                .map_err(|_| format!("failed generating random nonce for {tag} directory"))?;
            let candidate =
                parent.join(format!("{prefix}-{}-{}", std::process::id(), hex_lower(&nonce)));
            match fs::create_dir(&candidate) {
                Ok(()) => return Ok(Self(candidate)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(format!(
                        "failed to create staging directory '{}': {e}",
                        candidate.display()
                    ));
                }
            }
        }
        Err(format!("exhausted attempts creating unique {tag} directory near '{}'", base_dir.display()))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn normalized_key(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn same_canonical_file(a: &Path, b: &Path) -> bool {
    matches!(
        (fs::canonicalize(a), fs::canonicalize(b)),
        (Ok(ca), Ok(cb)) if ca == cb
    )
}

fn verify_file_digest(
    path: &Path,
    expected_sha: &str,
    expected_size: u64,
    label: &str,
) -> Result<(), String> {
    let (actual_sha, actual_size) = sha256_file_hex(path)
        .map_err(|e| format!("failed verifying staged {label} '{}': {e}", path.display()))?;
    if actual_sha != expected_sha || actual_size != expected_size {
        return Err(format!(
            "staged {label} '{}' verification failed (expected size={expected_size} sha256={expected_sha}, actual size={actual_size} sha256={actual_sha})",
            path.display()
        ));
    }
    Ok(())
}

struct PreparedCutoverOp {
    dest_path: PathBuf,
    staged_path: PathBuf,
    tier: PublishTier,
}

struct CommittedOp {
    dest_path: PathBuf,
    backup_path: Option<PathBuf>,
}

fn create_external_temp_file(dest_path: &Path, idx: usize) -> Result<PathBuf, String> {
    let parent = dest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    let name = dest_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("artifact");
    let rng = SystemRandom::new();
    let mut nonce = [0u8; 6];
    rng.fill(&mut nonce)
        .map_err(|_| "failed generating staging temp nonce".to_owned())?;
    Ok(parent.join(format!(
        ".{name}.nvstage-{}-{idx}-{}",
        std::process::id(),
        hex_lower(&nonce)
    )))
}

fn path_is_inside_dir(path: &Path, dir: &Path) -> bool {
    let norm_path = normalized_key(path);
    let norm_dir = normalized_key(dir);
    norm_path.starts_with(&norm_dir)
}

fn move_file_with_fallback(src: &Path, dst: &Path) -> Result<(), String> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(src, dst).map_err(|e| {
                format!("failed moving '{}' -> '{}': {e}", src.display(), dst.display())
            })?;
            let _ = fs::remove_file(src);
            Ok(())
        }
    }
}

fn rollback_committed(committed: &[CommittedOp]) -> Vec<String> {
    let mut errs = Vec::new();
    for op in committed.iter().rev() {
        if let Some(ref bak) = op.backup_path {
            if let Err(e) = move_file_with_fallback(bak, &op.dest_path) {
                errs.push(format!(
                    "rollback failed restoring '{}' from backup '{}': {e}",
                    op.dest_path.display(),
                    bak.display()
                ));
            }
        } else if op.dest_path.exists()
            && let Err(e) = fs::remove_file(&op.dest_path)
        {
            errs.push(format!(
                "rollback failed removing newly published '{}': {e}",
                op.dest_path.display()
            ));
        }
    }
    errs
}

/// Validates the candidate publication plan merge BEFORE touching `plan_dir`, materializes all
/// staged files and `release-plan.json` in a sibling staging directory, verifies every SHA-256
/// and byte size, and performs an ordered recoverable atomic cutover.
pub(crate) fn publish_staged_generation(
    stage: StagedGeneration<'_>,
) -> Result<ReleasePublicationPlan, String> {
    // 1. Pre-mutation validation IN MEMORY against any existing `<plan_dir>/release-plan.json`.
    let merged_plan = stage.candidate_plan.merge_for_dir(stage.plan_dir)?;

    // 2. Deduplicate staged destinations and reject contradictory digests for the same path.
    let mut deduped: BTreeMap<PathBuf, StagedPublicationFile> = BTreeMap::new();
    for item in stage.files {
        let key = normalized_key(&item.dest_path);
        if let Some(prev) = deduped.get(&key) {
            if prev.expected_sha != item.expected_sha || prev.expected_size != item.expected_size {
                return Err(format!(
                    "conflicting staged publication outputs for '{}' (sha256 {} vs {})",
                    item.dest_path.display(),
                    prev.expected_sha,
                    item.expected_sha
                ));
            }
            continue;
        }
        deduped.insert(key, item);
    }

    // 3. Closed candidate inventory check BEFORE creating or touching `plan_dir`.
    if stage.verify_all_candidate_entries_staged {
        for entry in &stage.candidate_plan.files {
            let expected_dest = normalized_key(&stage.plan_dir.join(entry.resolved_local_path()));
            let Some(staged) = deduped.get(&expected_dest) else {
                return Err(format!(
                    "closed publication check failed: planned artifact '{}' (local_path='{}') was not staged into '{}'",
                    entry.relative_path,
                    entry.resolved_local_path(),
                    stage.plan_dir.display()
                ));
            };
            if staged.expected_sha != entry.sha256 || staged.expected_size != entry.size_bytes {
                return Err(format!(
                    "closed publication check failed: staged artifact '{}' digest/size disagrees with release plan",
                    entry.relative_path
                ));
            }
        }
    }

    // 4. Create `plan_dir` and sibling staging/backup dirs only after all validation passes.
    fs::create_dir_all(stage.plan_dir)
        .map_err(|e| format!("failed to create '{}': {e}", stage.plan_dir.display()))?;
    let staging_guard = TempDirGuard::create_sibling(stage.plan_dir, "nvstage")?;
    let mut external_temps: Vec<PathBuf> = Vec::new();
    let mut ops: Vec<PreparedCutoverOp> = Vec::with_capacity(deduped.len() + 1);

    let stage_result: Result<(), String> = (|| {
        for (idx, item) in deduped.into_values().enumerate() {
            if let StagedFileSource::CopyFrom(ref src) = item.source
                && same_canonical_file(src, &item.dest_path)
            {
                verify_file_digest(
                    &item.dest_path,
                    &item.expected_sha,
                    item.expected_size,
                    "in-place artifact",
                )?;
                continue;
            }
            let stage_path = if path_is_inside_dir(&item.dest_path, stage.plan_dir) {
                staging_guard.path().join(format!("slot-{idx:04}"))
            } else {
                let ext_tmp = create_external_temp_file(&item.dest_path, idx)?;
                external_temps.push(ext_tmp.clone());
                ext_tmp
            };
            match &item.source {
                StagedFileSource::CopyFrom(src) => {
                    fs::copy(src, &stage_path).map_err(|e| {
                        format!(
                            "failed to stage '{}' -> '{}': {e}",
                            src.display(),
                            item.dest_path.display()
                        )
                    })?;
                }
                StagedFileSource::Bytes(bytes) => {
                    fs::write(&stage_path, bytes).map_err(|e| {
                        format!(
                            "failed to write staged '{}': {e}",
                            item.dest_path.display()
                        )
                    })?;
                }
            }
            verify_file_digest(&stage_path, &item.expected_sha, item.expected_size, "artifact")?;
            ops.push(PreparedCutoverOp {
                dest_path: item.dest_path,
                staged_path: stage_path,
                tier: item.tier,
            });
        }

        // Materialize and verify merged `release-plan.json` in staging dir.
        let mut plan_json = serde_json::to_string_pretty(&merged_plan)
            .map_err(|e| format!("failed to serialize {RELEASE_PLAN_FILENAME}: {e}"))?;
        plan_json.push('\n');
        let plan_stage = staging_guard.path().join(RELEASE_PLAN_FILENAME);
        fs::write(&plan_stage, plan_json.as_bytes())
            .map_err(|e| format!("failed to write staged {RELEASE_PLAN_FILENAME}: {e}"))?;
        let _ = ReleasePublicationPlan::read_file(&plan_stage)?;
        ops.push(PreparedCutoverOp {
            dest_path: stage.plan_dir.join(RELEASE_PLAN_FILENAME),
            staged_path: plan_stage,
            tier: PublishTier::PublicationPlan,
        });
        Ok(())
    })();

    if let Err(err) = stage_result {
        for tmp in &external_temps {
            let _ = fs::remove_file(tmp);
        }
        return Err(err);
    }

    // 5. Sort cutover operations by tier (immutable -> mutable -> sw.js -> feeds -> plan -> final feed).
    ops.sort_by(|a, b| a.tier.cmp(&b.tier).then_with(|| a.dest_path.cmp(&b.dest_path)));

    let backup_guard = TempDirGuard::create_sibling(stage.plan_dir, "nvbackup")?;
    let mut committed: Vec<CommittedOp> = Vec::with_capacity(ops.len());

    for (idx, op) in ops.into_iter().enumerate() {
        let step_res: Result<(), String> = (|| {
            if let Some(parent) = op.dest_path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
            }
            let backup_path = if op.dest_path.exists() {
                let bak = if path_is_inside_dir(&op.dest_path, stage.plan_dir) {
                    backup_guard.path().join(format!("bak-{idx:04}"))
                } else {
                    create_external_temp_file(&op.dest_path, idx + 10_000)?
                };
                move_file_with_fallback(&op.dest_path, &bak)?;
                Some(bak)
            } else {
                None
            };
            if let Err(e) = move_file_with_fallback(&op.staged_path, &op.dest_path) {
                if let Some(ref bak) = backup_path {
                    let _ = move_file_with_fallback(bak, &op.dest_path);
                }
                return Err(format!(
                    "failed atomic cutover for '{}': {e}",
                    op.dest_path.display()
                ));
            }
            committed.push(CommittedOp { dest_path: op.dest_path, backup_path });
            Ok(())
        })();

        if let Err(err) = step_res {
            for tmp in &external_temps {
                let _ = fs::remove_file(tmp);
            }
            let rb_errs = rollback_committed(&committed);
            if !rb_errs.is_empty() {
                // Keep backup_dir intact if restoration had errors so no user data is lost.
                let leaked_backup = backup_guard.path().to_path_buf();
                std::mem::forget(backup_guard);
                return Err(format!(
                    "{err}; rollback also encountered errors (backups preserved at '{}'): {}",
                    leaked_backup.display(),
                    rb_errs.join("; ")
                ));
            }
            return Err(err);
        }
    }

    for op in &committed {
        if let Some(ref bak) = op.backup_path {
            let _ = fs::remove_file(bak);
        }
    }
    for tmp in &external_temps {
        let _ = fs::remove_file(tmp);
    }

    Ok(merged_plan)
}
