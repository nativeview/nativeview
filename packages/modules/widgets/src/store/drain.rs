//! Crash-safe 4-step outbox drain, atomic snapshot publish, and iOS `CLASS_C` file protection.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use nativeview_codec::NvEncode;
use nativeview_engine::persistence::StateFile;

use crate::domain::WidgetDomain;

use super::{
    collect_outbox_control_sets, decode_exact, next_writer_nonce, OpId, OutboxError, OutboxOpKind,
    WidgetOutboxStore, WidgetStateSnapshot, WIDGET_STATE_SCHEMA_VERSION,
};

/// Apple XNU `fcntl` command `F_SETPROTECTIONCLASS` (`sys/fcntl.h`).
pub const IOS_F_SETPROTECTIONCLASS: core::ffi::c_int = 64;
/// Apple `NSFileProtectionCompleteUntilFirstUserAuthentication` (`CLASS_C = 3`).
pub const IOS_PROTECTION_CLASS_C: core::ffi::c_int = 3;

impl WidgetOutboxStore {
    /// Atomically publishes `snapshot` to `widget-state.nv` (`create_new` + iOS `CLASS_C`
    /// before write + `sync_all` + `rename` + dir `fsync`).
    pub fn publish_snapshot<D: WidgetDomain>(
        &self,
        snapshot: &WidgetStateSnapshot<D>,
    ) -> Result<(), OutboxError> {
        let payload = snapshot
            .encode_to_vec()
            .map_err(|e| OutboxError::Codec(e.to_string()))?;
        let framed = StateFile::encode_envelope(WIDGET_STATE_SCHEMA_VERSION, &payload)
            .map_err(|e| OutboxError::Persistence(e.to_string()))?;
        write_file_atomic_protected(&self.state_path(), &framed)
    }

    /// Step 1 + 2 of the crash-safe 4-step main-app drain: computes an updated snapshot and the
    /// exact list of drained outbox filenames ready to unlink AFTER `publish_snapshot`.
    ///
    /// Uncommitted, non-expired `PendingApply` ops are left in the outbox until they commit,
    /// roll back, or expire.
    pub fn prepare_drain<D: WidgetDomain>(
        &self,
        canonical: &WidgetStateSnapshot<D>,
        now_ns: u64,
    ) -> Result<(WidgetStateSnapshot<D>, Vec<String>), OutboxError> {
        let ops = self.scan_outbox()?;
        if ops.is_empty() {
            return Ok((canonical.clone(), Vec::new()));
        }
        let (committed, rolled_back, _) =
            collect_outbox_control_sets(&ops, canonical.high_water_hlc);

        let mut next = canonical.clone();
        let mut applied_set: BTreeSet<OpId> = next.applied_op_ids.iter().copied().collect();
        let mut unsettled_pending: BTreeSet<OpId> = BTreeSet::new();
        let mut drained_files = Vec::new();
        let mut changed = false;

        let is_already_applied = |floor: Option<OpId>, applied: &BTreeSet<OpId>, id: OpId| {
            floor.is_some_and(|f| id <= f) || applied.contains(&id)
        };

        // Pass 1: fold and settle `Apply` and `PendingApply` ops, recording any still-active
        // unsettled `PendingApply` ops so Pass 2 drains both settled and orphaned control ops.
        for item in &ops {
            let id = item.envelope.id;
            match &item.envelope.kind {
                OutboxOpKind::Apply { op_bytes } => {
                    if !is_already_applied(next.applied_floor_hlc, &applied_set, id) {
                        if let Ok(op) = decode_exact::<D::Op>(op_bytes) {
                            next.domain.apply(&op);
                        }
                        next.record_applied(id);
                        applied_set.insert(id);
                        changed = true;
                    }
                    drained_files.push(item.filename.clone());
                }
                OutboxOpKind::PendingApply {
                    expires_at_ns,
                    op_bytes,
                } => {
                    if is_already_applied(next.applied_floor_hlc, &applied_set, id) {
                        drained_files.push(item.filename.clone());
                    } else if rolled_back.contains(&id)
                        || (!committed.contains(&id) && now_ns > *expires_at_ns)
                    {
                        next.record_applied(id);
                        applied_set.insert(id);
                        drained_files.push(item.filename.clone());
                        changed = true;
                    } else if committed.contains(&id) {
                        if let Ok(op) = decode_exact::<D::Op>(op_bytes) {
                            next.domain.apply(&op);
                        }
                        next.record_applied(id);
                        applied_set.insert(id);
                        drained_files.push(item.filename.clone());
                        changed = true;
                    } else {
                        unsettled_pending.insert(id);
                    }
                }
                OutboxOpKind::CommitPending { .. } | OutboxOpKind::RollbackOp { .. } => {}
            }
        }

        // Pass 2: drain every `CommitPending`/`RollbackOp` whose target is NOT an unsettled,
        // non-expired `PendingApply` still present in `ops` (covers settled pending ops,
        // non-optimistic RPC completions, and targets already evicted from the 256-entry window).
        for item in &ops {
            if let OutboxOpKind::CommitPending { target_op_id }
                | OutboxOpKind::RollbackOp { target_op_id } = &item.envelope.kind
            {
                let id = item.envelope.id;
                if id > next.high_water_hlc {
                    next.high_water_hlc = id;
                }
                if !unsettled_pending.contains(target_op_id) {
                    drained_files.push(item.filename.clone());
                }
            }
        }

        if changed {
            next.snapshot_version = next.snapshot_version.saturating_add(1);
        }
        Ok((next, drained_files))
    }

    /// Step 4 of the crash-safe drain: unlinks ONLY the specific drained filenames AFTER
    /// `publish_snapshot` has synced & renamed `widget-state.nv`.
    pub fn unlink_drained_files(&self, filenames: &[String]) -> Result<(), OutboxError> {
        if filenames.is_empty() {
            return Ok(());
        }
        let dir = self.outbox_dir();
        for name in filenames {
            let path = dir.join(name);
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(OutboxError::Io(e)),
            }
        }
        sync_dir(&dir)?;
        Ok(())
    }

    /// Executes the full 4-step crash-safe drain: scan -> apply -> publish -> unlink specific files.
    ///
    /// Short-circuits with zero snapshot rewrite or `fsync` when the outbox has nothing to drain
    /// and nothing in the snapshot changed.
    pub fn drain_into_snapshot<D: WidgetDomain>(
        &self,
        canonical: &mut WidgetStateSnapshot<D>,
        now_ns: u64,
    ) -> Result<usize, OutboxError> {
        let (next, drained_files) = self.prepare_drain(canonical, now_ns)?;
        let snapshot_changed = next.snapshot_version != canonical.snapshot_version
            || next.high_water_hlc != canonical.high_water_hlc
            || next.applied_floor_hlc != canonical.applied_floor_hlc
            || next.applied_op_ids != canonical.applied_op_ids;
        if !snapshot_changed && drained_files.is_empty() {
            return Ok(0);
        }
        if snapshot_changed || !self.state_path().exists() {
            self.publish_snapshot(&next)?;
        }
        if !drained_files.is_empty() {
            self.unlink_drained_files(&drained_files)?;
        }
        *canonical = next;
        Ok(drained_files.len())
    }
}

pub(crate) fn ensure_dir_protected(dir: &Path) -> Result<(), OutboxError> {
    fs::create_dir_all(dir)?;
    #[cfg(target_os = "ios")]
    {
        use std::os::fd::AsRawFd as _;
        let d = File::open(dir)?;
        set_ios_protection_class_c(d.as_raw_fd())?;
    }
    Ok(())
}

pub(crate) fn write_file_atomic_protected(path: &Path, bytes: &[u8]) -> Result<(), OutboxError> {
    let Some(file_name) = path.file_name() else {
        return Err(OutboxError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path must include a filename",
        )));
    };
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        ensure_dir_protected(parent)?;
    }

    let mut created: Option<(PathBuf, File)> = None;
    for _ in 0..32 {
        let nonce = next_writer_nonce();
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(file_name);
        tmp_name.push(format!(".{nonce:08x}.tmp"));
        let tmp = path.with_file_name(tmp_name);
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => {
                created = Some((tmp, f));
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(OutboxError::Io(e)),
        }
    }
    let Some((tmp, file)) = created else {
        return Err(OutboxError::Io(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "failed to allocate unique temp file",
        )));
    };

    let write_res = {
        let mut file = file;
        // On iOS, set `CLASS_C` (`UntilFirstUserAuthentication`) BEFORE writing bytes.
        (|| -> io::Result<()> {
            #[cfg(target_os = "ios")]
            {
                use std::os::fd::AsRawFd as _;
                set_ios_protection_class_c(file.as_raw_fd())?;
            }
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(())
        })()
    };

    if let Err(e) = write_res.and_then(|()| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(OutboxError::Io(e));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        sync_dir(parent)?;
    }
    Ok(())
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        // Universal POSIX errno codes for filesystems that disallow directory `fsync`.
        const EPERM: i32 = 1;
        const EBADF: i32 = 9;
        const EINVAL: i32 = 22;

        let d = File::open(dir)?;
        match d.sync_all() {
            Ok(()) => Ok(()),
            Err(e) if matches!(e.raw_os_error(), Some(EPERM | EBADF | EINVAL)) => Ok(()),
            Err(e) => Err(e),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

#[cfg(target_os = "ios")]
fn set_ios_protection_class_c(fd: core::ffi::c_int) -> io::Result<()> {
    unsafe extern "C" {
        fn fcntl(fd: core::ffi::c_int, cmd: core::ffi::c_int, ...) -> core::ffi::c_int;
    }
    // SAFETY: `fd` is a valid open file descriptor owned by the caller; `F_SETPROTECTIONCLASS`
    // takes a single `c_int` protection class argument on Apple XNU kernels.
    let rc = unsafe { fcntl(fd, IOS_F_SETPROTECTIONCLASS, IOS_PROTECTION_CLASS_C) };
    if rc == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
