//! Atomic multi-file disk commit with full rollback and temp-file cleanup.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_edit::DiskOp;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Atomically applies every [`DiskOp`] to disk:
///
/// 1. Stages every [`DiskOp::Write`] into a unique temp file in the same directory as its target
///    file (so `rename` stays on the same filesystem and `.tmp` dotfiles are ignored by `notify`).
/// 2. Captures original file bytes for every overwritten or deleted target.
/// 3. Executes every rename/remove; if ANY step fails, cleans up remaining temp files and rolls
///    back every already-applied target in reverse order so no file is left half-written.
pub(crate) fn commit_disk_ops(ops: &[DiskOp]) -> Result<(), String> {
    commit_disk_ops_with(ops, |from, to| fs::rename(from, to), |path| fs::remove_file(path))
}

enum PreparedOp {
    Write {
        path: PathBuf,
        tmp_path: PathBuf,
        backup: Option<Vec<u8>>,
    },
    Delete {
        path: PathBuf,
        backup: Vec<u8>,
    },
}

enum CommittedOp {
    /// Overwrote an existing file (`backup` holds its prior bytes).
    Overwritten { path: PathBuf, backup: Vec<u8> },
    /// Created a file that did not previously exist.
    Created { path: PathBuf },
    /// Deleted an existing file (`backup` holds its prior bytes).
    Deleted { path: PathBuf, backup: Vec<u8> },
}

/// Core atomic commit implementation with injectable `rename` / `remove` hooks for deterministic
/// mid-commit failure and rollback testing.
pub(crate) fn commit_disk_ops_with<FRename, FRemove>(
    ops: &[DiskOp],
    mut rename_fn: FRename,
    mut remove_fn: FRemove,
) -> Result<(), String>
where
    FRename: FnMut(&Path, &Path) -> std::io::Result<()>,
    FRemove: FnMut(&Path) -> std::io::Result<()>,
{
    if ops.is_empty() {
        return Ok(());
    }

    // Phase 1: prepare temp files (in each target's own directory) and read backups before
    // mutating any target path.
    let mut prepared: Vec<PreparedOp> = Vec::with_capacity(ops.len());
    for op in ops {
        match op {
            DiskOp::Write { path, text } => {
                let backup = match fs::read(path) {
                    Ok(bytes) => Some(bytes),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                    Err(err) => {
                        cleanup_prepared(&prepared);
                        return Err(format!("cannot read {}: {err}", path.display()));
                    }
                };
                match write_temp_sibling(path, text.as_bytes()) {
                    Ok(tmp_path) => {
                        prepared.push(PreparedOp::Write { path: path.clone(), tmp_path, backup });
                    }
                    Err(err) => {
                        cleanup_prepared(&prepared);
                        return Err(err);
                    }
                }
            }
            DiskOp::Delete { path } => match fs::read(path) {
                Ok(backup) => prepared.push(PreparedOp::Delete { path: path.clone(), backup }),
                Err(err) => {
                    cleanup_prepared(&prepared);
                    return Err(format!("cannot read {} before delete: {err}", path.display()));
                }
            },
        }
    }

    // Phase 2: commit all renames and deletes; roll back every committed target on the first error.
    let mut committed: Vec<CommittedOp> = Vec::with_capacity(prepared.len());
    let mut iter = prepared.into_iter();
    while let Some(op) = iter.next() {
        match op {
            PreparedOp::Write { path, tmp_path, backup } => match rename_fn(&tmp_path, &path) {
                Ok(()) => match backup {
                    Some(bytes) => committed.push(CommittedOp::Overwritten { path, backup: bytes }),
                    None => committed.push(CommittedOp::Created { path }),
                },
                Err(err) => {
                    let _ = fs::remove_file(&tmp_path);
                    for remaining in iter {
                        cleanup_one(&remaining);
                    }
                    rollback(committed);
                    return Err(format!("cannot commit {}: {err}", path.display()));
                }
            },
            PreparedOp::Delete { path, backup } => match remove_fn(&path) {
                Ok(()) => committed.push(CommittedOp::Deleted { path, backup }),
                Err(err) => {
                    for remaining in iter {
                        cleanup_one(&remaining);
                    }
                    rollback(committed);
                    return Err(format!("cannot delete {}: {err}", path.display()));
                }
            },
        }
    }
    Ok(())
}

fn write_temp_sibling(target: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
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
                return Ok(tmp_path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!("cannot stage temp file for {}: {err}", target.display()));
            }
        }
    }
    Err(format!("cannot allocate unique temp file for {}", target.display()))
}

fn cleanup_one(op: &PreparedOp) {
    if let PreparedOp::Write { tmp_path, .. } = op {
        let _ = fs::remove_file(tmp_path);
    }
}

fn cleanup_prepared(prepared: &[PreparedOp]) {
    for op in prepared {
        cleanup_one(op);
    }
}

fn rollback(committed: Vec<CommittedOp>) {
    for op in committed.into_iter().rev() {
        match op {
            CommittedOp::Overwritten { path, backup } | CommittedOp::Deleted { path, backup } => {
                if let Ok(tmp) = write_temp_sibling(&path, &backup) {
                    if fs::rename(&tmp, &path).is_err() {
                        let _ = fs::remove_file(&tmp);
                        let _ = fs::write(&path, &backup);
                    }
                } else {
                    let _ = fs::write(&path, &backup);
                }
            }
            CommittedOp::Created { path } => {
                let _ = fs::remove_file(&path);
            }
        }
    }
}
