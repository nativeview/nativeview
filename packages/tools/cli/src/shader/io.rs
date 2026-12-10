//! Atomic filesystem write helpers for `nv shader compile` outputs.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static ATOMIC_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Ensures the parent directory of `path` exists before creating an output file.
pub(super) fn ensure_parent_dir(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directory `{}`: {e}", parent.display()))?;
    }
    Ok(())
}

/// Atomically writes `bytes` to `dest` via a unique sibling temp file in `dest.parent()` followed
/// by `fs::rename`, removing the temporary file if writing or renaming fails.
pub(super) fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let file_name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("shader_out");
    let pid = std::process::id();

    let mut tmp_path = PathBuf::new();
    let mut file = None;
    for _ in 0..64 {
        let seq = ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        tmp_path = parent.join(format!(".{file_name}.nvtmp.{pid}.{seq}"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(f) => {
                file = Some(f);
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(format!(
                    "failed to create temp file `{}` for `{}`: {err}",
                    tmp_path.display(),
                    dest.display()
                ));
            }
        }
    }

    let mut file = file.ok_or_else(|| {
        format!(
            "failed to allocate unique temp file for `{}` after retries",
            dest.display()
        )
    })?;

    if let Err(err) = file.write_all(bytes) {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("failed to write `{}`: {err}", dest.display()));
    }
    drop(file);

    if let Err(err) = fs::rename(&tmp_path, dest) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("failed to replace `{}`: {err}", dest.display()));
    }
    Ok(())
}
