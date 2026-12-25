//! Multi-file disk commit with sibling temp staging, permission preservation, concurrent-save
//! detection, non-clobbering creation, directory tracking, and best-effort reverse rollback.
//!
//! Note: individual file replacements use same-directory temp-file staging + `rename` (atomic per
//! file on POSIX), and a mid-batch failure triggers best-effort reverse rollback of already-applied
//! operations. Multi-file batches are not crash-atomic across power loss between renames.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_edit::DiskOp;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Structured error returned by [`commit_disk_ops`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommitError {
    /// Target file of a [`DiskOp::Create`] already exists on disk (not overwritten).
    FileExists(PathBuf),
    /// Target file's on-disk contents changed concurrently since the edit/undo was computed.
    ConcurrentModification(PathBuf),
    /// Target file is read-only and was not modified or deleted.
    ReadOnly(PathBuf),
    /// Any other I/O failure, optionally annotated with rollback errors.
    Io(String),
}

impl CommitError {
    fn with_rollback(self, rollback_errors: Vec<String>) -> Self {
        if rollback_errors.is_empty() { self } else { Self::Io(format!("{self}; rollback failures: {}", rollback_errors.join("; "))) }
    }
}

impl fmt::Display for CommitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FileExists(path) => write!(f, "`{}` already exists on disk", path.display()),
            Self::ConcurrentModification(path) => {
                write!(f, "`{}` changed on disk before commit", path.display())
            }
            Self::ReadOnly(path) => write!(f, "`{}` is read-only", path.display()),
            Self::Io(msg) => f.write_str(msg),
        }
    }
}

/// Directories newly created per created file during a successful [`commit_disk_ops`] call
/// (stored child-before-parent so undo can prune empty created directories).
#[derive(Debug, Default)]
pub(crate) struct CommitOutcome {
    pub(crate) created_dirs: Vec<(PathBuf, Vec<PathBuf>)>,
}

/// Applies every [`DiskOp`] to disk with sibling temp staging, permission preservation,
/// non-clobbering creation, concurrent-save checks, and best-effort reverse rollback on failure.
///
/// `prune_dirs` maps deleted file paths to parent directories that were created for them so
/// undoing a `Created` file in a new directory removes those now-empty directories.
pub(crate) fn commit_disk_ops(
    ops: &[DiskOp],
    prune_dirs: &HashMap<PathBuf, Vec<PathBuf>>,
) -> Result<CommitOutcome, CommitError> {
    commit_disk_ops_with(
        ops,
        prune_dirs,
        |from, to| fs::rename(from, to),
        |from, to| create_link_no_clobber(from, to),
        |path| fs::remove_file(path),
    )
}

enum PreparedOp {
    Create {
        path: PathBuf,
        tmp_path: PathBuf,
        created_dirs: Vec<PathBuf>,
    },
    Replace {
        path: PathBuf,
        tmp_path: PathBuf,
        backup: Vec<u8>,
        perms: Permissions,
    },
    Delete {
        path: PathBuf,
        backup: Vec<u8>,
        perms: Permissions,
        prune_dirs: Vec<PathBuf>,
    },
}

enum CommittedOp {
    Overwritten { path: PathBuf, backup: Vec<u8>, perms: Permissions },
    Created { path: PathBuf, created_dirs: Vec<PathBuf> },
    Deleted { path: PathBuf, backup: Vec<u8>, perms: Permissions },
}

/// Core commit implementation with injectable `rename` / `create_link` / `remove` hooks for
/// deterministic mid-commit failure and rollback testing.
pub(crate) fn commit_disk_ops_with<FRename, FCreate, FRemove>(
    ops: &[DiskOp],
    prune_dirs: &HashMap<PathBuf, Vec<PathBuf>>,
    mut rename_fn: FRename,
    mut create_fn: FCreate,
    mut remove_fn: FRemove,
) -> Result<CommitOutcome, CommitError>
where
    FRename: FnMut(&Path, &Path) -> std::io::Result<()>,
    FCreate: FnMut(&Path, &Path) -> std::io::Result<()>,
    FRemove: FnMut(&Path) -> std::io::Result<()>,
{
    if ops.is_empty() {
        return Ok(CommitOutcome::default());
    }

    // Phase 1: validate preconditions, create missing parent dirs for Create, stage sibling temp
    // files, and preserve existing permissions before mutating any target file.
    let mut prepared: Vec<PreparedOp> = Vec::with_capacity(ops.len());
    for op in ops {
        match op {
            DiskOp::Create { path, text } => {
                match path.try_exists() {
                    Ok(true) => {
                        let rb = cleanup_prepared(&prepared);
                        return Err(CommitError::FileExists(path.clone()).with_rollback(rb));
                    }
                    Ok(false) => {}
                    Err(err) => {
                        let rb = cleanup_prepared(&prepared);
                        return Err(
                            CommitError::Io(format!("cannot stat {}: {err}", path.display()))
                                .with_rollback(rb),
                        );
                    }
                }
                let created_dirs = match ensure_parent_dirs(path) {
                    Ok(dirs) => dirs,
                    Err(err) => {
                        let rb = cleanup_prepared(&prepared);
                        return Err(CommitError::Io(err).with_rollback(rb));
                    }
                };
                match write_temp_sibling(path, text.as_bytes(), None) {
                    Ok(tmp_path) => {
                        prepared.push(PreparedOp::Create {
                            path: path.clone(),
                            tmp_path,
                            created_dirs,
                        });
                    }
                    Err(err) => {
                        let mut rb = cleanup_dirs(&created_dirs);
                        rb.extend(cleanup_prepared(&prepared));
                        return Err(CommitError::Io(err).with_rollback(rb));
                    }
                }
            }
            DiskOp::Replace { path, expected, text } => {
                let perms = match check_writable_metadata(path) {
                    Ok(p) => p,
                    Err(err) => {
                        let rb = cleanup_prepared(&prepared);
                        return Err(err.with_rollback(rb));
                    }
                };
                let backup = match verify_expected_bytes(path, expected) {
                    Ok(bytes) => bytes,
                    Err(err) => {
                        let rb = cleanup_prepared(&prepared);
                        return Err(err.with_rollback(rb));
                    }
                };
                match write_temp_sibling(path, text.as_bytes(), Some(&perms)) {
                    Ok(tmp_path) => {
                        prepared.push(PreparedOp::Replace {
                            path: path.clone(),
                            tmp_path,
                            backup,
                            perms,
                        });
                    }
                    Err(err) => {
                        let rb = cleanup_prepared(&prepared);
                        return Err(CommitError::Io(err).with_rollback(rb));
                    }
                }
            }
            DiskOp::Delete { path, expected } => {
                let perms = match check_writable_metadata(path) {
                    Ok(p) => p,
                    Err(err) => {
                        let rb = cleanup_prepared(&prepared);
                        return Err(err.with_rollback(rb));
                    }
                };
                let backup = match verify_expected_bytes(path, expected) {
                    Ok(bytes) => bytes,
                    Err(err) => {
                        let rb = cleanup_prepared(&prepared);
                        return Err(err.with_rollback(rb));
                    }
                };
                prepared.push(PreparedOp::Delete {
                    path: path.clone(),
                    backup,
                    perms,
                    prune_dirs: prune_dirs.get(path).cloned().unwrap_or_default(),
                });
            }
        }
    }

    // Phase 2: commit every create/rename/delete; roll back in reverse order on any error.
    let mut committed: Vec<CommittedOp> = Vec::with_capacity(prepared.len());
    let mut all_prune_dirs: Vec<PathBuf> = Vec::new();
    let mut outcome = CommitOutcome::default();
    let mut iter = prepared.into_iter();
    while let Some(op) = iter.next() {
        match op {
            PreparedOp::Create { path, tmp_path, created_dirs } => {
                match create_fn(&tmp_path, &path) {
                    Ok(()) => {
                        let _ = fs::remove_file(&tmp_path);
                        if !created_dirs.is_empty() {
                            outcome.created_dirs.push((path.clone(), created_dirs.clone()));
                        }
                        committed.push(CommittedOp::Created { path, created_dirs });
                    }
                    Err(err) => {
                        let _ = fs::remove_file(&tmp_path);
                        let primary = if err.kind() == ErrorKind::AlreadyExists {
                            CommitError::FileExists(path)
                        } else {
                            CommitError::Io(format!("cannot create {}: {err}", path.display()))
                        };
                        return Err(abort_phase2(iter, committed, &created_dirs, primary));
                    }
                }
            }
            PreparedOp::Replace { path, tmp_path, backup, perms } => {
                if let Err(primary) = recheck_unchanged(&path, &backup) {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(abort_phase2(iter, committed, &[], primary));
                }
                match rename_fn(&tmp_path, &path) {
                    Ok(()) => {
                        committed.push(CommittedOp::Overwritten { path, backup, perms });
                    }
                    Err(err) => {
                        let _ = fs::remove_file(&tmp_path);
                        let primary = CommitError::Io(format!("cannot commit {}: {err}", path.display()));
                        return Err(abort_phase2(iter, committed, &[], primary));
                    }
                }
            }
            PreparedOp::Delete { path, backup, perms, prune_dirs } => {
                if let Err(primary) = recheck_unchanged(&path, &backup) {
                    return Err(abort_phase2(iter, committed, &[], primary));
                }
                match remove_fn(&path) {
                    Ok(()) => {
                        all_prune_dirs.extend(prune_dirs);
                        committed.push(CommittedOp::Deleted { path, backup, perms });
                    }
                    Err(err) => {
                        let primary = CommitError::Io(format!("cannot delete {}: {err}", path.display()));
                        return Err(abort_phase2(iter, committed, &[], primary));
                    }
                }
            }
        }
    }
    // Prune empty created directories only after ALL deletes in the batch have completed,
    // sorted deepest-first so multi-file directory creation undoes cleanly.
    if !all_prune_dirs.is_empty() {
        let mut unique: Vec<PathBuf> = all_prune_dirs.into_iter().collect::<HashSet<_>>().into_iter().collect();
        unique.sort_by(|a, b| b.components().count().cmp(&a.components().count()).then_with(|| b.cmp(a)));
        for dir in unique {
            let _ = fs::remove_dir(&dir);
        }
    }
    Ok(outcome)
}

fn check_writable_metadata(path: &Path) -> Result<Permissions, CommitError> {
    let meta = fs::metadata(path)
        .map_err(|err| CommitError::Io(format!("cannot stat {}: {err}", path.display())))?;
    let perms = meta.permissions();
    if perms.readonly() {
        return Err(CommitError::ReadOnly(path.to_path_buf()));
    }
    Ok(perms)
}

fn verify_expected_bytes(path: &Path, expected: &str) -> Result<Vec<u8>, CommitError> {
    let bytes = fs::read(path)
        .map_err(|err| CommitError::Io(format!("cannot read {}: {err}", path.display())))?;
    if bytes != expected.as_bytes() {
        return Err(CommitError::ConcurrentModification(path.to_path_buf()));
    }
    Ok(bytes)
}

fn recheck_unchanged(path: &Path, expected: &[u8]) -> Result<(), CommitError> {
    let bytes = fs::read(path)
        .map_err(|err| CommitError::Io(format!("cannot read {}: {err}", path.display())))?;
    if bytes != expected {
        return Err(CommitError::ConcurrentModification(path.to_path_buf()));
    }
    Ok(())
}

/// Atomically links staged `tmp_path` to `target` without clobbering any existing file.
/// Falls back to `O_CREAT | O_EXCL` copy when hard links are rejected by the filesystem (e.g.
/// `Unsupported` or `EPERM` on FAT/FUSE), removing any partial target if the fallback write fails.
fn create_link_no_clobber(tmp_path: &Path, target: &Path) -> std::io::Result<()> {
    match fs::hard_link(tmp_path, target) {
        Ok(()) => Ok(()),
        Err(err) if matches!(err.kind(), ErrorKind::AlreadyExists | ErrorKind::NotFound) => Err(err),
        Err(_) => {
            let bytes = fs::read(tmp_path)?;
            let mut file = OpenOptions::new().write(true).create_new(true).open(target)?;
            if let Err(write_err) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = fs::remove_file(target);
                return Err(write_err);
            }
            Ok(())
        }
    }
}

/// Creates any missing parent directories of `target`, returning the newly created directories in
/// child-before-parent order so they can be cleanly removed if empty.
fn ensure_parent_dirs(target: &Path) -> Result<Vec<PathBuf>, String> {
    let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(Vec::new());
    };
    let mut missing = Vec::new();
    let mut cur = Some(parent);
    while let Some(dir) = cur {
        if dir.exists() {
            break;
        }
        missing.push(dir.to_path_buf());
        cur = dir.parent().filter(|p| !p.as_os_str().is_empty());
    }
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    // Create parent-before-child; return child-before-parent for removal.
    let mut created = Vec::with_capacity(missing.len());
    for dir in missing.into_iter().rev() {
        if let Err(err) = fs::create_dir(&dir) {
            if err.kind() != ErrorKind::AlreadyExists {
                for prev in created.into_iter().rev() {
                    let _ = fs::remove_dir(&prev);
                }
                return Err(format!("cannot create directory {}: {err}", dir.display()));
            }
        } else {
            created.push(dir);
        }
    }
    created.reverse();
    Ok(created)
}

fn write_temp_sibling(
    target: &Path,
    bytes: &[u8],
    perms: Option<&Permissions>,
) -> Result<PathBuf, String> {
    let dir = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = dir.join(format!(".nv-edit-{pid}-{seq}.tmp"));
        match OpenOptions::new().write(true).create_new(true).open(&tmp_path) {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(format!("cannot write temp file for {}: {err}", target.display()));
                }
                drop(file);
                if let Some(p) = perms
                    && let Err(err) = fs::set_permissions(&tmp_path, p.clone())
                {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(format!(
                        "cannot preserve permissions for {}: {err}",
                        target.display()
                    ));
                }
                return Ok(tmp_path);
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!("cannot stage temp file for {}: {err}", target.display()));
            }
        }
    }
    Err(format!("cannot allocate unique temp file for {}", target.display()))
}

fn cleanup_dirs(dirs: &[PathBuf]) -> Vec<String> {
    let mut errs = Vec::new();
    for dir in dirs {
        if let Err(err) = fs::remove_dir(dir)
            && err.kind() != ErrorKind::NotFound
            && err.kind() != ErrorKind::DirectoryNotEmpty
        {
            errs.push(format!("remove_dir {}: {err}", dir.display()));
        }
    }
    errs
}

fn cleanup_one(op: &PreparedOp) -> Vec<String> {
    match op {
        PreparedOp::Create { tmp_path, created_dirs, .. } => {
            let _ = fs::remove_file(tmp_path);
            cleanup_dirs(created_dirs)
        }
        PreparedOp::Replace { tmp_path, .. } => {
            let _ = fs::remove_file(tmp_path);
            Vec::new()
        }
        PreparedOp::Delete { .. } => Vec::new(),
    }
}

fn cleanup_prepared(prepared: &[PreparedOp]) -> Vec<String> {
    let mut errs = Vec::new();
    for op in prepared.iter().rev() {
        errs.extend(cleanup_one(op));
    }
    errs
}

fn abort_phase2(
    remaining: impl Iterator<Item = PreparedOp>,
    committed: Vec<CommittedOp>,
    trailing_dirs: &[PathBuf],
    primary: CommitError,
) -> CommitError {
    // Strict reverse order: clean remaining staged ops deepest-first, then the failing op's own
    // created dirs, then roll back already-committed ops in reverse order so nested parent dirs
    // are always empty when pruned.
    let remaining: Vec<PreparedOp> = remaining.collect();
    let mut rb = cleanup_prepared(&remaining);
    rb.extend(cleanup_dirs(trailing_dirs));
    rb.extend(rollback(committed));
    primary.with_rollback(rb)
}

fn rollback(committed: Vec<CommittedOp>) -> Vec<String> {
    let mut errs = Vec::new();
    for op in committed.into_iter().rev() {
        match op {
            CommittedOp::Overwritten { path, backup, perms }
            | CommittedOp::Deleted { path, backup, perms } => {
                restore_file(&path, &backup, &perms, &mut errs);
            }
            CommittedOp::Created { path, created_dirs } => {
                if let Err(err) = fs::remove_file(&path)
                    && err.kind() != ErrorKind::NotFound
                {
                    errs.push(format!("remove created {}: {err}", path.display()));
                }
                errs.extend(cleanup_dirs(&created_dirs));
            }
        }
    }
    errs
}

fn restore_file(path: &Path, backup: &[u8], perms: &Permissions, errs: &mut Vec<String>) {
    match write_temp_sibling(path, backup, Some(perms)) {
        Ok(tmp) => {
            if let Err(err) = fs::rename(&tmp, path) {
                let _ = fs::remove_file(&tmp);
                if let Err(werr) = fs::write(path, backup) {
                    errs.push(format!("restore {}: rename={err}, write={werr}", path.display()));
                } else if let Err(perr) = fs::set_permissions(path, perms.clone()) {
                    errs.push(format!("restore perms {}: {perr}", path.display()));
                }
            }
        }
        Err(terr) => {
            if let Err(werr) = fs::write(path, backup) {
                errs.push(format!("restore {}: stage={terr}, write={werr}", path.display()));
            } else if let Err(perr) = fs::set_permissions(path, perms.clone()) {
                errs.push(format!("restore perms {}: {perr}", path.display()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_over_existing_untracked_file_fails_without_clobbering_or_stray_temps() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("untracked.rs");
        fs::write(&existing, "// user's untracked file\n").unwrap();

        let err = commit_disk_ops(
            &[DiskOp::Create { path: existing.clone(), text: "// overwritten\n".into() }],
            &HashMap::new(),
        )
        .unwrap_err();
        assert_eq!(err, CommitError::FileExists(existing.clone()));
        assert_eq!(fs::read_to_string(&existing).unwrap(), "// user's untracked file\n");

        // Also verify race condition where the file appears between Phase 1 and Phase 2 (hard_link).
        let raced = dir.path().join("raced.rs");
        let err_race = commit_disk_ops_with(
            &[DiskOp::Create { path: raced.clone(), text: "new\n".into() }],
            &HashMap::new(),
            |from, to| fs::rename(from, to),
            |from, to| { fs::write(to, "// appeared mid-commit\n")?; create_link_no_clobber(from, to) },
            |path| fs::remove_file(path),
        ).unwrap_err();
        assert_eq!(err_race, CommitError::FileExists(raced.clone()));
        assert_eq!(fs::read_to_string(&raced).unwrap(), "// appeared mid-commit\n");
        let temps: Vec<_> = fs::read_dir(dir.path()).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
        assert!(temps.is_empty(), "stray temp files: {temps:?}");
    }

    #[cfg(unix)]
    #[test]
    fn commit_preserves_file_permissions_and_rejects_readonly_targets() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let exec = dir.path().join("script.rs");
        fs::write(&exec, "old").unwrap();
        fs::set_permissions(&exec, Permissions::from_mode(0o750)).unwrap();

        commit_disk_ops(
            &[DiskOp::Replace { path: exec.clone(), expected: "old".into(), text: "new".into() }],
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(fs::metadata(&exec).unwrap().permissions().mode() & 0o777, 0o750);

        let ro = dir.path().join("readonly.rs");
        fs::write(&ro, "locked").unwrap();
        fs::set_permissions(&ro, Permissions::from_mode(0o444)).unwrap();

        let err = commit_disk_ops(
            &[DiskOp::Replace { path: ro.clone(), expected: "locked".into(), text: "hacked".into() }],
            &HashMap::new(),
        )
        .unwrap_err();
        assert_eq!(err, CommitError::ReadOnly(ro.clone()));
        assert_eq!(fs::read_to_string(&ro).unwrap(), "locked");
        // Restore write bit so tempdir cleanup succeeds cleanly.
        fs::set_permissions(&ro, Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn create_in_new_directory_rolls_back_and_undo_prunes_empty_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("components/cards/badge.rs");
        let failing = dir.path().join("b.rs");
        fs::write(&failing, "b0").unwrap();

        let err = commit_disk_ops_with(
            &[
                DiskOp::Create { path: nested.clone(), text: "pub fn badge() {}\n".into() },
                DiskOp::Replace { path: failing.clone(), expected: "b0".into(), text: "b1".into() },
            ],
            &HashMap::new(),
            |_, _| Err(std::io::Error::new(ErrorKind::PermissionDenied, "boom")),
            |from, to| create_link_no_clobber(from, to),
            |p| fs::remove_file(p),
        ).unwrap_err();
        assert!(err.to_string().contains("boom"));
        assert!(!dir.path().join("components").exists(), "created parent dirs must roll back");

        let outcome = commit_disk_ops(
            &[DiskOp::Create { path: nested.clone(), text: "pub fn badge() {}\n".into() }],
            &HashMap::new(),
        ).unwrap();
        assert!(nested.exists());
        let prune: HashMap<PathBuf, Vec<PathBuf>> = outcome.created_dirs.into_iter().collect();
        assert_eq!(prune.get(&nested).map(Vec::len), Some(2));
        commit_disk_ops(
            &[DiskOp::Delete { path: nested.clone(), expected: "pub fn badge() {}\n".into() }],
            &prune,
        ).unwrap();
        assert!(!nested.exists() && !dir.path().join("components").exists());
    }

    #[test]
    fn concurrent_modification_is_rejected_and_rollback_failures_are_surfaced() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.rs");
        fs::write(&a, "edited-by-user").unwrap();
        let err = commit_disk_ops(
            &[DiskOp::Replace { path: a.clone(), expected: "stale".into(), text: "tool".into() }],
            &HashMap::new(),
        )
        .unwrap_err();
        assert_eq!(err, CommitError::ConcurrentModification(a.clone()));
        assert_eq!(fs::read_to_string(&a).unwrap(), "edited-by-user");

        // Verify rollback failures are surfaced in the compound error (L2).
        let b = dir.path().join("b.rs");
        let c = dir.path().join("c.rs");
        fs::write(&b, "b0").unwrap();
        fs::write(&c, "c0").unwrap();
        let err2 = commit_disk_ops_with(
            &[
                DiskOp::Replace { path: b.clone(), expected: "b0".into(), text: "b1".into() },
                DiskOp::Replace { path: c.clone(), expected: "c0".into(), text: "c1".into() },
            ],
            &HashMap::new(),
            |from, to| {
                if to == c {
                    // Replace `b` with a directory so rolling back `b` fails and gets reported.
                    let _ = fs::remove_file(&b);
                    let _ = fs::create_dir(&b);
                    return Err(std::io::Error::new(ErrorKind::Other, "fail c"));
                }
                fs::rename(from, to)
            },
            |from, to| create_link_no_clobber(from, to),
            |p| fs::remove_file(p),
        )
        .unwrap_err();
        let msg = err2.to_string();
        assert!(msg.contains("fail c") && msg.contains("rollback failures"), "{msg}");
        let _ = fs::remove_dir(&b);
    }
}
