//! Atomic fenced persist-before-dispatch, single-computation staged durable settlement, and
//! cross-tab reload adoption for [`super::MutationQueue`].
//!
//! Every `*_persisted` transition computes the EXACT post-transition queue state and cache delta
//! once on a staged clone, writes through [`OutboxLock::write_fenced`] /
//! [`OutboxLock::renew_and_write_fenced`], and publishes `*self = staged` plus the exact cache
//! delta ONLY after durable storage succeeds.

use nativeview_hash::xxh64;

use crate::entity::{
    advance_mutation_id_floor, EntityCache, EntityRow, OptimisticOverlay, SnapshotStamp,
};
use crate::persist::{PersistError, QueryPersister};
use crate::types::MutationId;

use super::codec::{decode_outbox, encode_outbox, PersistedOutbox};
use super::conflict::{ConflictCacheDelta, ConflictPolicy, ConflictResolution};
use super::lock::{OutboxLock, OutboxLockLease};
use super::{
    alloc_unique_mutation_id, CommitOutcome, DispatchToken, MutationQueue, MutationStatus,
    OutboxError, OutboxFailureKind,
};

const ADOPT_CLIENT_SEED: u64 = 0x4E56_4144_4F50_5431;

fn derive_adopted_client_id(
    owner_id: &str,
    storage_key: &str,
    fencing_token: u64,
    now_ms: u64,
) -> u64 {
    let mut buf = Vec::with_capacity(owner_id.len() + storage_key.len() + 24);
    buf.extend_from_slice(&(owner_id.len() as u32).to_le_bytes());
    buf.extend_from_slice(owner_id.as_bytes());
    buf.extend_from_slice(&(storage_key.len() as u32).to_le_bytes());
    buf.extend_from_slice(storage_key.as_bytes());
    buf.extend_from_slice(&fencing_token.to_le_bytes());
    buf.extend_from_slice(&now_ms.to_le_bytes());
    xxh64(&buf, ADOPT_CLIENT_SEED).max(1)
}

impl MutationQueue {
    /// Serializes this outbox into `NVMQ` v2 bytes and writes atomically through
    /// [`OutboxLock::write_fenced`] bound to `storage_key` and `lease.fencing_token`.
    pub fn persist_fenced<P: QueryPersister, L: OutboxLock>(
        &self,
        persister: &P,
        storage_key: &str,
        lock: &L,
        lease: &OutboxLockLease,
        now_ms: u64,
    ) -> Result<usize, OutboxError> {
        if !self.has_durable_client_id() {
            return Err(OutboxError::MissingClientId);
        }
        let bytes = self.encode_snapshot_bytes().map_err(|e| {
            OutboxError::Persist(PersistError::Storage(format!("encode outbox failed: {e}")))
        })?;
        lock.write_fenced(persister, storage_key, lease, now_ms, &bytes)?;
        Ok(bytes.len())
    }

    /// Atomically persists an empty outbox through [`OutboxLock::write_fenced`] and, only after
    /// durable storage succeeds, drops all queued mutations, ID rewrites, undo/redo entries, and
    /// their optimistic overlays from `cache` (safe for account sign-out / user switch).
    pub fn clear_persisted<P: QueryPersister, L: OutboxLock>(
        &mut self,
        cache: &mut EntityCache,
        persister: &P,
        storage_key: &str,
        lock: &L,
        lease: &OutboxLockLease,
        now_ms: u64,
    ) -> Result<(), OutboxError> {
        if !self.has_durable_client_id() {
            return Err(OutboxError::MissingClientId);
        }
        let mut staged = self.clone();
        staged.queue.clear();
        staged.id_rewrites.clear();
        staged.undo_stack.clear();
        staged.redo_stack.clear();
        let bytes = staged.encode_snapshot_bytes().map_err(|e| {
            OutboxError::Persist(PersistError::Storage(format!("encode outbox failed: {e}")))
        })?;
        lock.write_fenced(persister, storage_key, lease, now_ms, &bytes)?;
        self.clear(cache);
        Ok(())
    }

    pub(super) fn encode_snapshot_bytes(&self) -> Result<Vec<u8>, nativeview_codec::CodecError> {
        let snap = PersistedOutbox {
            client_id: self.client_id,
            next_idempotency_seq: self.next_idempotency_seq,
            queue: self.queue.clone(),
            id_rewrites: self.id_rewrites.clone(),
            undo_stack: self.undo_stack.clone(),
            redo_stack: self.redo_stack.clone(),
        };
        encode_outbox(&snap)
    }

    /// Staged atomic fenced persist-before-dispatch: stages `InFlight` transition on a clone,
    /// atomically renews `lease` and persists via [`OutboxLock::renew_and_write_fenced`], and only
    /// publishes `*self = staged` once storage succeeds.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_dispatch_persisted<P: QueryPersister, L: OutboxLock>(
        &mut self,
        id: MutationId,
        persister: &P,
        storage_key: &str,
        lock: &L,
        lease: &OutboxLockLease,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<Option<(DispatchToken, OutboxLockLease)>, OutboxError> {
        if !self.has_durable_client_id() {
            return Err(OutboxError::MissingClientId);
        }
        let mut staged = self.clone();
        let Some(token) = staged.begin_dispatch(id, now_ms) else {
            return Ok(None);
        };
        let bytes = staged.encode_snapshot_bytes().map_err(|e| {
            OutboxError::Persist(PersistError::Storage(format!("encode outbox failed: {e}")))
        })?;
        let renewed =
            lock.renew_and_write_fenced(persister, storage_key, lease, ttl_ms, now_ms, &bytes)?;
        *self = staged;
        Ok(Some((token, renewed)))
    }

    /// Staged atomic fenced durable settlement: computes the exact transition once on a staged
    /// clone, writes it atomically under `lock.write_fenced`, and publishes that exact staged
    /// queue plus the batched `cache` commit ONLY after durable storage succeeds.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_mutation_persisted<P: QueryPersister, L: OutboxLock>(
        &mut self,
        cache: &mut EntityCache,
        token: DispatchToken,
        outcome: CommitOutcome,
        persister: &P,
        storage_key: &str,
        lock: &L,
        lease: &OutboxLockLease,
        now_ms: u64,
    ) -> Result<bool, OutboxError> {
        if !self.has_durable_client_id() {
            return Err(OutboxError::MissingClientId);
        }
        let mut staged = self.clone();
        let Some((id, table, old_id, final_id, candidate_row)) =
            staged.prepare_commit_transition(cache, token, &outcome)
        else {
            return Ok(false);
        };
        let bytes = staged.encode_snapshot_bytes().map_err(|e| {
            OutboxError::Persist(PersistError::Storage(format!("encode outbox failed: {e}")))
        })?;
        lock.write_fenced(persister, storage_key, lease, now_ms, &bytes)?;
        *self = staged;
        let _ = cache.commit_mutation_batch(
            id,
            &table,
            &old_id,
            &final_id,
            candidate_row,
            outcome.stamp,
        );
        Ok(true)
    }

    /// Staged atomic fenced durable failure transition: leaves `self` untouched if storage fails.
    #[allow(clippy::too_many_arguments)]
    pub fn mark_failed_persisted<P: QueryPersister, L: OutboxLock>(
        &mut self,
        token: DispatchToken,
        failure: OutboxFailureKind,
        persister: &P,
        storage_key: &str,
        lock: &L,
        lease: &OutboxLockLease,
        now_ms: u64,
    ) -> Result<bool, OutboxError> {
        if !self.has_durable_client_id() {
            return Err(OutboxError::MissingClientId);
        }
        let mut staged = self.clone();
        if !staged.mark_failed(token, failure, now_ms) {
            return Ok(false);
        }
        let bytes = staged.encode_snapshot_bytes().map_err(|e| {
            OutboxError::Persist(PersistError::Storage(format!("encode outbox failed: {e}")))
        })?;
        lock.write_fenced(persister, storage_key, lease, now_ms, &bytes)?;
        *self = staged;
        Ok(true)
    }

    /// Staged atomic fenced durable conflict resolution: computes the exact conflict resolution
    /// once on a staged clone, writes atomically under `lock.write_fenced`, and publishes that
    /// exact staged queue plus the matching `cache` update ONLY after durable storage succeeds.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_conflict_persisted<P: QueryPersister, L: OutboxLock>(
        &mut self,
        cache: &mut EntityCache,
        token: DispatchToken,
        server_row: EntityRow,
        server_stamp: SnapshotStamp,
        policy: ConflictPolicy,
        persister: &P,
        storage_key: &str,
        lock: &L,
        lease: &OutboxLockLease,
        now_ms: u64,
    ) -> Result<Option<ConflictResolution>, OutboxError> {
        if !self.has_durable_client_id() {
            return Err(OutboxError::MissingClientId);
        }
        let mut staged = self.clone();
        let Some((res, table, delta)) =
            staged.prepare_conflict_resolution(cache, token, &server_row, server_stamp, policy)
        else {
            return Ok(None);
        };
        let bytes = staged.encode_snapshot_bytes().map_err(|e| {
            OutboxError::Persist(PersistError::Storage(format!("encode outbox failed: {e}")))
        })?;
        lock.write_fenced(persister, storage_key, lease, now_ms, &bytes)?;
        *self = staged;
        let (discard_ids, replace_ov) = match delta {
            ConflictCacheDelta::None => (Vec::new(), None),
            ConflictCacheDelta::DiscardOverlays(ids) => (ids, None),
            ConflictCacheDelta::ReplaceOverlay(overlay) => (Vec::new(), Some(overlay)),
        };
        let _ = cache.apply_conflict_batch(
            &table,
            server_row,
            Some(server_stamp),
            &discard_ids,
            replace_ov,
        );
        Ok(Some(res))
    }

    /// Reload-adoption entry point for cross-tab recovery:
    /// requires a non-empty unique `owner_id`, acquires an exclusive [`OutboxLockLease`] bound to
    /// `storage_key`, loads & decodes the persisted `NVMQ` v2 outbox (releasing the lease on any
    /// load/decode/corrupt-client-id error), resets orphaned `InFlight` mutations back to
    /// `Pending`, derives a unique durable `client_id` when initializing fresh storage, advances
    /// the global mutation ID floor, and replays overlays onto `cache`.
    pub fn adopt<P: QueryPersister, L: OutboxLock>(
        persister: &P,
        storage_key: &str,
        lock: &L,
        owner_id: &str,
        lock_ttl_ms: u64,
        now_ms: u64,
        cache: &mut EntityCache,
    ) -> Result<Option<(Self, OutboxLockLease)>, PersistError> {
        if owner_id.trim().is_empty() {
            return Err(PersistError::Storage(
                "outbox adopt requires a non-empty unique owner_id".into(),
            ));
        }
        let Some(lease) = lock.try_acquire(storage_key, owner_id, lock_ttl_ms, now_ms) else {
            return Ok(None);
        };
        let loaded = match persister.load(storage_key) {
            Ok(opt) => opt,
            Err(err) => {
                let _ = lock.release(&lease);
                return Err(err);
            }
        };
        let mut outbox = match loaded {
            Some(bytes) => match decode_outbox(&bytes) {
                Ok(decoded) if decoded.client_id != 0 => Self {
                    client_id: decoded.client_id,
                    next_idempotency_seq: decoded.next_idempotency_seq.max(1),
                    queue: decoded.queue,
                    id_rewrites: decoded.id_rewrites,
                    undo_stack: decoded.undo_stack,
                    redo_stack: decoded.redo_stack,
                    ..Self::new()
                },
                Ok(_) => {
                    let _ = lock.release(&lease);
                    return Err(PersistError::Storage(
                        "persisted outbox missing durable client_id".into(),
                    ));
                }
                Err(err) => {
                    let _ = lock.release(&lease);
                    return Err(PersistError::Storage(format!("decode outbox failed: {err}")));
                }
            },
            None => Self::with_client_id(derive_adopted_client_id(
                owner_id,
                storage_key,
                lease.fencing_token,
                now_ms,
            )),
        };

        // Advance global 32-bit sequence floor past queue AND undo/redo history so empty-queue
        // restarts never allocate a new MutationId colliding with persisted undo/redo entries.
        let mut max_low = 0u64;
        let mut used_ids: std::collections::BTreeSet<MutationId> =
            std::collections::BTreeSet::new();
        for m in &outbox.queue {
            max_low = max_low.max(m.id.0 & 0xFFFF_FFFF);
            used_ids.insert(m.id);
        }
        for e in outbox.undo_stack.iter().chain(outbox.redo_stack.iter()) {
            max_low = max_low.max(e.source_mutation_id.0 & 0xFFFF_FFFF);
            used_ids.insert(e.source_mutation_id);
        }
        advance_mutation_id_floor(max_low.saturating_add(1));

        // Reattach idempotently across repeated `adopt()` calls (even before persistence):
        // first search existing overlays on `(table, record_id)` by durable `owner_tag ==
        // m.idempotency_key` so an already-remapped overlay is reattached instead of allocating a
        // second fresh ID and orphaning the first; only remap on genuine foreign collisions.
        let client_id = outbox.client_id;
        let mut remapped: std::collections::BTreeMap<MutationId, MutationId> =
            std::collections::BTreeMap::new();
        for m in &mut outbox.queue {
            let ov_kind = m.kind.to_overlay_kind();
            if let Some(existing_id) =
                cache.find_overlay_by_owner_tag(m.idempotency_key, &m.table, &m.record_id, &ov_kind)
            {
                if existing_id != m.id {
                    used_ids.insert(existing_id);
                    remapped.insert(m.id, existing_id);
                    m.id = existing_id;
                }
                continue;
            }
            if cache.has_overlay_id(m.id) {
                let fresh = match alloc_unique_mutation_id(client_id, cache, &used_ids) {
                    Ok(id) => id,
                    Err(_) => {
                        let _ = lock.release(&lease);
                        return Err(PersistError::Storage(
                            "outbox mutation ID space exhausted during adopt".into(),
                        ));
                    }
                };
                used_ids.insert(fresh);
                remapped.insert(m.id, fresh);
                m.id = fresh;
            }
        }
        if !remapped.is_empty() {
            for e in outbox.undo_stack.iter_mut().chain(outbox.redo_stack.iter_mut()) {
                if let Some(&fresh) = remapped.get(&e.source_mutation_id) {
                    e.source_mutation_id = fresh;
                }
            }
        }
        for m in &mut outbox.queue {
            if m.status == MutationStatus::InFlight {
                m.status = MutationStatus::Pending;
            }
            cache.push_overlay(OptimisticOverlay {
                mutation_id: m.id,
                owner_tag: m.idempotency_key,
                table: m.table.clone(),
                id: m.record_id.clone(),
                kind: m.kind.to_overlay_kind(),
            });
        }
        Ok(Some((outbox, lease)))
    }
}
