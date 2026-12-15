//! Crash-safe settled-prefix outbox drain, atomic snapshot publish, Dekker concurrent-write
//! protection, and iOS `CLASS_C` file protection.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;

use nativeview_codec::{ByteReader, NvDecode, NvEncode};
use nativeview_engine::persistence::StateFile;

use crate::domain::WidgetDomain;

use super::fs_io::{ensure_dir_protected, sync_dir, write_file_atomic_protected};
use super::{
    decode_exact, decode_op_envelope, encode_op_envelope, next_writer_nonce, OpId, OutboxError,
    OutboxOpEnvelope, OutboxOpKind, ScannedOutboxOp, WidgetOutboxStore, WidgetStateSnapshot,
    MAX_PENDING_OPS, MAX_PENDING_SUFFIX_OPS, WIDGET_OP_EXTENSION, WIDGET_STATE_SCHEMA_VERSION,
};

const WIDGET_CLAIMED_EXTENSION: &str = ".nv-claimed";

#[inline]
fn claimed_filename(op_filename: &str) -> String {
    let stem = op_filename
        .strip_suffix(WIDGET_OP_EXTENSION)
        .unwrap_or(op_filename);
    format!("{stem}{WIDGET_CLAIMED_EXTENSION}")
}

#[inline]
pub(crate) fn sealed_hlc_of(
    applied_floor_hlc: Option<OpId>,
    applied_op_ids: &[OpId],
) -> Option<OpId> {
    let max_recent = applied_op_ids.iter().copied().max();
    match (applied_floor_hlc, max_recent) {
        (Some(f), Some(a)) => Some(if f >= a { f } else { a }),
        (Some(f), None) => Some(f),
        (None, Some(a)) => Some(a),
        (None, None) => None,
    }
}

pub(crate) struct SnapshotHeader {
    pub(crate) high_water_hlc: OpId,
    pub(crate) applied_floor_hlc: Option<OpId>,
    pub(crate) applied_op_ids: Vec<OpId>,
    pub(crate) pending_suffix: Vec<OutboxOpEnvelope>,
}

impl SnapshotHeader {
    #[inline]
    pub(crate) fn sealed_hlc(&self) -> Option<OpId> {
        sealed_hlc_of(self.applied_floor_hlc, &self.applied_op_ids)
    }

    #[inline]
    pub(crate) fn contains_applied_or_suffix(&self, id: OpId) -> bool {
        self.applied_op_ids.contains(&id) || self.pending_suffix.iter().any(|e| e.id == id)
    }

    #[inline]
    pub(crate) fn has_pending_op(&self, target_op_id: OpId) -> bool {
        self.pending_suffix.iter().any(|e| {
            e.id == target_op_id && matches!(e.kind, OutboxOpKind::PendingApply { .. })
        })
    }
}

/// Merges `snapshot.pending_suffix` with scanned outbox ops in ascending `OpId` order.
/// When an `OpId` exists in both, `pending_suffix` wins (preserving in-place `Apply` upgrades
/// across a crash before unlinking the superseded `PendingApply` file).
pub(crate) fn merge_suffix_and_outbox(
    suffix: &[OutboxOpEnvelope],
    outbox_ops: &[ScannedOutboxOp],
) -> (Vec<OutboxOpEnvelope>, BTreeSet<OpId>) {
    let mut by_id: BTreeMap<OpId, OutboxOpEnvelope> = BTreeMap::new();
    let mut claimed_ids = BTreeSet::new();
    for env in suffix {
        by_id.insert(env.id, env.clone());
    }
    for item in outbox_ops {
        if item.filename.ends_with(WIDGET_CLAIMED_EXTENSION) {
            claimed_ids.insert(item.envelope.id);
        }
        by_id
            .entry(item.envelope.id)
            .or_insert_with(|| item.envelope.clone());
    }
    (by_id.into_values().collect(), claimed_ids)
}

pub(crate) fn collect_control_sets(
    ops: &[OutboxOpEnvelope],
    initial_high_water: OpId,
) -> (BTreeSet<OpId>, BTreeSet<OpId>, OpId) {
    let mut committed = BTreeSet::new();
    let mut rolled_back = BTreeSet::new();
    let mut high_water = initial_high_water;
    for env in ops {
        if env.id > high_water {
            high_water = env.id;
        }
        match &env.kind {
            OutboxOpKind::CommitPending { target_op_id } => {
                committed.insert(*target_op_id);
            }
            OutboxOpKind::RollbackOp { target_op_id } => {
                rolled_back.insert(*target_op_id);
            }
            OutboxOpKind::Apply { .. } | OutboxOpKind::PendingApply { .. } => {}
        }
    }
    (committed, rolled_back, high_water)
}

impl WidgetOutboxStore {
    pub(crate) fn read_snapshot_header(&self) -> Option<SnapshotHeader> {
        let bytes = fs::read(self.state_path()).ok()?;
        let payload = StateFile::decode_envelope(&bytes, WIDGET_STATE_SCHEMA_VERSION).ok()?;
        let mut r = ByteReader::new(payload);
        let _snapshot_version = u64::decode(&mut r).ok()?;
        let high_water_hlc = OpId::decode(&mut r).ok()?;
        let applied_floor_hlc = Option::<OpId>::decode(&mut r).ok()?;
        let applied_op_ids = Vec::<OpId>::decode(&mut r).ok()?;
        let pending_suffix = Vec::<OutboxOpEnvelope>::decode(&mut r).ok()?;
        Some(SnapshotHeader {
            high_water_hlc,
            applied_floor_hlc,
            applied_op_ids,
            pending_suffix,
        })
    }

    pub(crate) fn scan_outbox_entries(
        &self,
        include_claimed: bool,
    ) -> Result<Vec<ScannedOutboxOp>, OutboxError> {
        let dir = self.outbox_dir();
        let entries = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(OutboxError::Io(e)),
        };

        let mut out = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else { continue };
            let name_os = entry.file_name();
            let Some(name) = name_os.to_str() else {
                continue;
            };
            let ext_ok = name.ends_with(WIDGET_OP_EXTENSION)
                || (include_claimed && name.ends_with(WIDGET_CLAIMED_EXTENSION));
            if name.starts_with('.') || !ext_ok {
                continue;
            }
            let Ok(bytes) = fs::read(entry.path()) else {
                continue;
            };
            let Ok(payload) = decode_op_envelope(&bytes) else {
                continue;
            };
            let mut r = ByteReader::new(payload);
            let Ok(envelope) = OutboxOpEnvelope::decode(&mut r) else {
                continue;
            };
            if r.remaining() != 0 {
                continue;
            }
            out.push(ScannedOutboxOp {
                filename: name.to_owned(),
                envelope,
            });
        }
        out.sort_unstable_by_key(|o| o.envelope.id);
        Ok(out)
    }

    pub(crate) fn append_op_guarded(
        &self,
        kind: OutboxOpKind,
        wall_ns: u64,
    ) -> Result<OpId, OutboxError> {
        const MAX_CONCURRENT_RETRIES: usize = 16;
        let is_control = matches!(
            kind,
            OutboxOpKind::CommitPending { .. } | OutboxOpKind::RollbackOp { .. }
        );

        for attempt in 0..MAX_CONCURRENT_RETRIES {
            let existing = self.scan_outbox()?;
            let header = self.read_snapshot_header();
            if !is_control {
                if existing.len() >= MAX_PENDING_OPS {
                    return Err(OutboxError::QueueFull {
                        current: existing.len(),
                        max: MAX_PENDING_OPS,
                    });
                }
                let suffix_len = header.as_ref().map_or(0, |h| h.pending_suffix.len());
                let total_pending = suffix_len.saturating_add(existing.len());
                if total_pending >= MAX_PENDING_SUFFIX_OPS {
                    return Err(OutboxError::QueueFull {
                        current: total_pending,
                        max: MAX_PENDING_SUFFIX_OPS,
                    });
                }
            }

            let mut high = header.as_ref().map_or(OpId::ZERO, |h| h.high_water_hlc);
            for op in &existing {
                if op.envelope.id > high {
                    high = op.envelope.id;
                }
            }
            let id = OpId::try_advance(high, wall_ns, next_writer_nonce())
                .ok_or(OutboxError::ClockOverflow)?;
            let env = OutboxOpEnvelope {
                id,
                kind: kind.clone(),
            };
            let payload = env
                .encode_to_vec()
                .map_err(|e| OutboxError::Codec(e.to_string()))?;
            let framed = encode_op_envelope(&payload)?;

            ensure_dir_protected(&self.outbox_dir())?;
            let target = self.outbox_dir().join(id.filename());

            // Pre-rename guard: avoid publishing a file below an already-sealed prefix.
            if !is_control
                && self
                    .read_snapshot_header()
                    .and_then(|h| h.sealed_hlc())
                    .is_some_and(|sealed| id <= sealed)
                && attempt + 1 < MAX_CONCURRENT_RETRIES
            {
                continue;
            }

            write_file_atomic_protected(&target, &framed)?;
            if is_control {
                return Ok(id);
            }

            // Post-rename Dekker guard: verify `id` did not land at or below a concurrently
            // sealed snapshot prefix; if so, reclaim via `remove_file` and retry above `high_water`.
            let Some(post) = self.read_snapshot_header() else {
                return Ok(id);
            };
            let Some(post_sealed) = post.sealed_hlc() else {
                return Ok(id);
            };
            if id > post_sealed || post.contains_applied_or_suffix(id) {
                return Ok(id);
            }
            match fs::remove_file(&target) {
                Ok(()) => {
                    if attempt + 1 < MAX_CONCURRENT_RETRIES {
                        continue;
                    }
                    return Err(OutboxError::Io(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "concurrent drain repeatedly sealed past outbox append",
                    )));
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(id),
                Err(e) => return Err(OutboxError::Io(e)),
            }
        }
        Err(OutboxError::Io(io::Error::new(
            io::ErrorKind::WouldBlock,
            "concurrent drain repeatedly sealed past outbox append",
        )))
    }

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

    /// Step 1 + 2 of the crash-safe 4-step main-app drain: compacts ONLY the contiguous settled
    /// prefix into `domain`/`applied_op_ids`, persists any unsettled suffix starting at the
    /// earliest active `PendingApply` into `pending_suffix`, and returns the exact list of
    /// outbox filenames ready to unlink AFTER `publish_snapshot`.
    pub fn prepare_drain<D: WidgetDomain>(
        &self,
        canonical: &WidgetStateSnapshot<D>,
        now_ns: u64,
    ) -> Result<(WidgetStateSnapshot<D>, Vec<String>), OutboxError> {
        let outbox_ops = self.scan_outbox_entries(true)?;
        if outbox_ops.is_empty() && canonical.pending_suffix.is_empty() {
            return Ok((canonical.clone(), Vec::new()));
        }
        let (merged, claimed_ids) =
            merge_suffix_and_outbox(&canonical.pending_suffix, &outbox_ops);
        let (committed, rolled_back, high_water) =
            collect_control_sets(&merged, canonical.high_water_hlc);

        let mut next = canonical.clone();
        next.pending_suffix.clear();
        if high_water > next.high_water_hlc {
            next.high_water_hlc = high_water;
        }
        let pre_sealed = canonical.sealed_hlc();
        let mut applied_set: BTreeSet<OpId> = next.applied_op_ids.iter().copied().collect();
        let mut deferred_late_ids: BTreeSet<OpId> = BTreeSet::new();
        let mut rolled_back_in_suffix: BTreeSet<OpId> = BTreeSet::new();
        let mut kept_suffix: Vec<OutboxOpEnvelope> = Vec::new();
        let mut prefix_blocked = false;
        let mut domain_or_applied_changed = false;

        let is_already_applied = |floor: Option<OpId>, applied: &BTreeSet<OpId>, id: OpId| {
            floor.is_some_and(|f| id <= f) || applied.contains(&id)
        };

        for env in &merged {
            let id = env.id;
            if is_already_applied(next.applied_floor_hlc, &applied_set, id) {
                continue;
            }
            match &env.kind {
                OutboxOpKind::Apply { op_bytes } => {
                    if !prefix_blocked {
                        if pre_sealed.is_some_and(|s| id <= s) && !claimed_ids.contains(&id) {
                            deferred_late_ids.insert(id);
                            continue;
                        }
                        if let Ok(op) = decode_exact::<D::Op>(op_bytes) {
                            next.domain.apply(&op);
                        }
                        next.record_applied(id);
                        applied_set.insert(id);
                        domain_or_applied_changed = true;
                    } else if decode_exact::<D::Op>(op_bytes).is_ok() {
                        kept_suffix.push(env.clone());
                    }
                }
                OutboxOpKind::PendingApply {
                    expires_at_ns,
                    op_bytes,
                } => {
                    if !prefix_blocked
                        && pre_sealed.is_some_and(|s| id <= s)
                        && !claimed_ids.contains(&id)
                    {
                        deferred_late_ids.insert(id);
                        continue;
                    }
                    let is_rb = rolled_back.contains(&id);
                    let is_comm = !is_rb && committed.contains(&id);
                    let is_exp = !is_rb && !is_comm && now_ns > *expires_at_ns;

                    if !prefix_blocked {
                        if is_rb || is_exp {
                            next.record_applied(id);
                            applied_set.insert(id);
                            domain_or_applied_changed = true;
                        } else if is_comm {
                            if let Ok(op) = decode_exact::<D::Op>(op_bytes) {
                                next.domain.apply(&op);
                            }
                            next.record_applied(id);
                            applied_set.insert(id);
                            domain_or_applied_changed = true;
                        } else if decode_exact::<D::Op>(op_bytes).is_ok() {
                            prefix_blocked = true;
                            kept_suffix.push(env.clone());
                        } else {
                            // Undecodable poison-pill PendingApply cannot affect domain.
                            next.record_applied(id);
                            applied_set.insert(id);
                            domain_or_applied_changed = true;
                        }
                    } else if is_rb {
                        rolled_back_in_suffix.insert(id);
                    } else if is_exp {
                        // Expired behind unsettled head: drop without applying.
                    } else if is_comm {
                        if decode_exact::<D::Op>(op_bytes).is_ok() {
                            kept_suffix.push(OutboxOpEnvelope {
                                id,
                                kind: OutboxOpKind::Apply {
                                    op_bytes: op_bytes.clone(),
                                },
                            });
                        }
                    } else if decode_exact::<D::Op>(op_bytes).is_ok() {
                        kept_suffix.push(env.clone());
                    }
                }
                OutboxOpKind::CommitPending { .. } => {}
                OutboxOpKind::RollbackOp { target_op_id } => {
                    if rolled_back_in_suffix.remove(target_op_id) {
                        kept_suffix.push(env.clone());
                    }
                }
            }
        }

        next.pending_suffix = kept_suffix;
        let drained_files: Vec<String> = outbox_ops
            .into_iter()
            .filter(|item| !deferred_late_ids.contains(&item.envelope.id))
            .map(|item| item.filename)
            .collect();

        if domain_or_applied_changed || next.pending_suffix != canonical.pending_suffix {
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

    /// Executes the full 4-step crash-safe drain: scan -> settled-prefix compact -> publish ->
    /// post-publish late-writer Dekker check -> unlink specific files.
    ///
    /// Short-circuits with zero snapshot rewrite or `fsync` when nothing changed and no files
    /// need unlinking.
    pub fn drain_into_snapshot<D: WidgetDomain>(
        &self,
        canonical: &mut WidgetStateSnapshot<D>,
        now_ns: u64,
    ) -> Result<usize, OutboxError> {
        let base_canonical = canonical.clone();
        let mut min_version = canonical.snapshot_version;
        let mut extra_claimed: Vec<String> = Vec::new();

        for _attempt in 0..8 {
            let (mut next, mut drained_files) = self.prepare_drain(&base_canonical, now_ns)?;
            let snapshot_changed = next.snapshot_version != base_canonical.snapshot_version
                || next.high_water_hlc != base_canonical.high_water_hlc
                || next.applied_floor_hlc != base_canonical.applied_floor_hlc
                || next.applied_op_ids != base_canonical.applied_op_ids
                || next.pending_suffix != base_canonical.pending_suffix;
            if !snapshot_changed && drained_files.is_empty() && extra_claimed.is_empty() {
                return Ok(0);
            }
            if next.snapshot_version <= min_version
                && (snapshot_changed || !extra_claimed.is_empty())
            {
                next.snapshot_version = min_version.saturating_add(1);
            }
            if snapshot_changed || !extra_claimed.is_empty() || !self.state_path().exists() {
                self.publish_snapshot(&next)?;
                min_version = next.snapshot_version;
            }

            // Post-publish Dekker check: claim any late concurrent writer that landed at or below
            // `next.sealed_hlc()` between `prepare_drain` and `publish_snapshot`, then re-fold
            // from `base_canonical` in exact `OpId` order before unlinking anything.
            if let Some(next_sealed) = next.sealed_hlc() {
                let drained_set: BTreeSet<&str> =
                    drained_files.iter().map(String::as_str).collect();
                let mut claimed_any = false;
                for item in self.scan_outbox()? {
                    if drained_set.contains(item.filename.as_str())
                        || item.envelope.id > next_sealed
                        || next.is_applied(item.envelope.id)
                        || next.pending_suffix.iter().any(|e| e.id == item.envelope.id)
                        || matches!(
                            item.envelope.kind,
                            OutboxOpKind::CommitPending { .. } | OutboxOpKind::RollbackOp { .. }
                        )
                    {
                        continue;
                    }
                    let src = self.outbox_dir().join(&item.filename);
                    let claimed = claimed_filename(&item.filename);
                    let dst = self.outbox_dir().join(&claimed);
                    match fs::rename(&src, &dst) {
                        Ok(()) => {
                            extra_claimed.push(claimed);
                            claimed_any = true;
                        }
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => return Err(OutboxError::Io(e)),
                    }
                }
                if claimed_any {
                    continue;
                }
            }

            drained_files.extend(extra_claimed);
            drained_files.sort_unstable();
            drained_files.dedup();
            if !drained_files.is_empty() {
                self.unlink_drained_files(&drained_files)?;
            }
            *canonical = next;
            return Ok(drained_files.len());
        }

        let (mut next, mut drained_files) = self.prepare_drain(&base_canonical, now_ns)?;
        if next.snapshot_version <= min_version {
            next.snapshot_version = min_version.saturating_add(1);
        }
        self.publish_snapshot(&next)?;
        drained_files.extend(extra_claimed);
        drained_files.sort_unstable();
        drained_files.dedup();
        if !drained_files.is_empty() {
            self.unlink_drained_files(&drained_files)?;
        }
        *canonical = next;
        Ok(drained_files.len())
    }
}
