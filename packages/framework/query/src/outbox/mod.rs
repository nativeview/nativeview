//! Per-record FIFO persistent optimistic [`MutationQueue`] with durable client-scoped
//! idempotency keys, upfront durability size/depth validation, fenced cross-tab adoption and
//! settlement, token-checked conflict resolution, strict unresolved `tmp:` gating, authoritative
//! successor baseline rebasing, offline/backoff gating, and bounded mutation-backed Undo/Redo.

mod codec;
pub mod conflict;
pub mod driver;
mod history;
pub mod lock;
mod persist;
mod status;
mod types;

#[cfg(not(target_arch = "wasm32"))]
use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::{BTreeMap, BTreeSet};

use nativeview_hash::xxh64;

use crate::entity::types::{next_mutation_seq_u32, peek_mutation_seq_u32};
use crate::entity::{
    apply_field_patch, EntityCache, EntityId, EntityRow, OptimisticOverlay,
};
use crate::types::MutationId;

pub use self::codec::{MAX_OUTBOX_BYTES, NVMQ_MAGIC, NVMQ_VERSION};
pub use self::conflict::{ConflictPolicy, ConflictResolution, FieldConflict};
pub use self::driver::{
    run_outbox_flusher, DispatchResult, OutboxDispatcher, OutboxFlushConfig,
};
pub use self::lock::{MemoryOutboxLock, OutboxLock, OutboxLockLease};
pub use self::status::{OutboxSummary, TerminalFailurePolicy};
pub use self::types::{
    CommitOutcome, DispatchToken, MutationKind, MutationStatus, OutboxError, OutboxFailureKind,
    OutboxUndoEntry, QueuedMutation, DEFAULT_MAX_OUTBOX_LEN,
};

use self::codec::{encode_outbox, PersistedOutbox};
use self::types::compute_inverse;

#[cfg(not(target_arch = "wasm32"))]
static NEXT_CLIENT_ID_SEQ: AtomicU64 = AtomicU64::new(1);
const IDEMPOTENCY_SEED: u64 = 0x4E56_4F55_5442_4F58;

#[cfg(not(target_arch = "wasm32"))]
fn generate_client_id() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let seq = NEXT_CLIENT_ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut buf = [0u8; 24];
    buf[0..8].copy_from_slice(&seq.to_le_bytes());
    let pid = u64::from(std::process::id());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0u64, |d| d.as_nanos() as u64);
    let rand_mix = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    buf[8..16].copy_from_slice(&(pid ^ nanos).to_le_bytes());
    buf[16..24].copy_from_slice(&rand_mix.to_le_bytes());
    xxh64(&buf, IDEMPOTENCY_SEED).max(1)
}

/// On `wasm32`, returns `0` (ephemeral): durable persistence requires an explicit host-supplied
/// unique identity via [`MutationQueue::with_client_id`] (e.g. WebCrypto / `sessionStorage`) or
/// [`MutationQueue::adopt`] with a unique `owner_id`, preventing cross-tab idempotency collisions.
#[cfg(target_arch = "wasm32")]
fn generate_client_id() -> u64 {
    0
}

fn derive_idempotency_key(client_id: u64, seq: u64) -> u64 {
    let mut buf = [0u8; 16];
    buf[0..8].copy_from_slice(&client_id.to_le_bytes());
    buf[8..16].copy_from_slice(&seq.to_le_bytes());
    xxh64(&buf, IDEMPOTENCY_SEED).max(1)
}

pub(super) fn make_client_mutation_id(client_id: u64, seq: u32) -> MutationId {
    let low = u64::from(seq.max(1));
    if client_id == 0 {
        MutationId(low)
    } else {
        MutationId(((client_id & 0xFFFF_FFFF) << 32) | low)
    }
}

/// Checks whether at least one free collision-free [`MutationId`] exists for `client_id` without
/// advancing the allocator (returns `Err(OutboxError::IdSpaceExhausted)` if exhausted).
pub(super) fn check_free_mutation_id(
    client_id: u64,
    cache: &EntityCache,
    used_ids: &BTreeSet<MutationId>,
) -> Result<(), OutboxError> {
    let occupied = used_ids.len().saturating_add(cache.overlay_count());
    let start = peek_mutation_seq_u32();
    let max_probes = (occupied.saturating_add(1)).min(u32::MAX as usize);
    let mut seq = start;
    for _ in 0..max_probes {
        let cand = make_client_mutation_id(client_id, seq);
        if !cache.has_overlay_id(cand) && !used_ids.contains(&cand) {
            return Ok(());
        }
        seq = if seq == u32::MAX { 1 } else { seq + 1 };
        if seq == start {
            break;
        }
    }
    Err(OutboxError::IdSpaceExhausted)
}

/// Single shared collision-aware mutation-ID allocator used by BOTH `adopt()` and ordinary
/// enqueueing: probes `1..=u32::MAX` (wrapping `u32::MAX -> 1`), skipping every ID occupied in
/// `cache` or `used_ids` (active queue + undo/redo history), returning
/// `Err(OutboxError::IdSpaceExhausted)` if the entire 32-bit sequence space is full.
pub(super) fn alloc_unique_mutation_id(
    client_id: u64,
    cache: &EntityCache,
    used_ids: &BTreeSet<MutationId>,
) -> Result<MutationId, OutboxError> {
    let start = next_mutation_seq_u32();
    let mut seq = start;
    loop {
        let cand = make_client_mutation_id(client_id, seq);
        if !cache.has_overlay_id(cand) && !used_ids.contains(&cand) {
            return Ok(cand);
        }
        seq = next_mutation_seq_u32();
        if seq == start {
            return Err(OutboxError::IdSpaceExhausted);
        }
    }
}

/// Per-record FIFO persistent optimistic mutation outbox.
#[derive(Debug, Clone)]
pub struct MutationQueue {
    pub(super) client_id: u64,
    pub(super) next_idempotency_seq: u64,
    pub(super) queue: Vec<QueuedMutation>,
    pub(super) id_rewrites: BTreeMap<EntityId, EntityId>,
    pub(super) undo_stack: Vec<OutboxUndoEntry>,
    pub(super) redo_stack: Vec<OutboxUndoEntry>,
    max_queue_len: usize,
    max_undo_depth: usize,
    max_attempts: u32,
    offline: bool,
}

impl Default for MutationQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl MutationQueue {
    /// Creates an empty persistent mutation queue with a unique durable client identity.
    pub fn new() -> Self {
        Self::with_client_id(generate_client_id())
    }

    /// Drops every queued mutation, temporary ID rewrite, and undo/redo history entry, removing
    /// all corresponding optimistic overlays from `cache` (for account sign-out / user switch).
    pub fn clear(&mut self, cache: &mut EntityCache) {
        for m in self.queue.drain(..) {
            cache.remove_overlay(m.id);
        }
        self.id_rewrites.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Creates an empty persistent mutation queue with an explicit durable `client_id`
    /// (`0` marks an ephemeral queue that cannot be durably persisted without a unique ID).
    pub fn with_client_id(client_id: u64) -> Self {
        Self {
            client_id,
            next_idempotency_seq: 1,
            queue: Vec::new(),
            id_rewrites: BTreeMap::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_queue_len: DEFAULT_MAX_OUTBOX_LEN,
            max_undo_depth: 128,
            max_attempts: 5,
            offline: false,
        }
    }

    /// Returns `true` when this queue holds a non-zero durable client identity safe to persist.
    #[inline]
    pub const fn has_durable_client_id(&self) -> bool {
        self.client_id != 0
    }

    /// Returns this queue's durable client identity used to scope idempotency keys.
    #[inline]
    pub const fn client_id(&self) -> u64 {
        self.client_id
    }

    /// Configures maximum queued mutation count (`>= 1`).
    pub fn with_max_queue_len(mut self, max_len: usize) -> Self {
        self.max_queue_len = max_len.max(1);
        self
    }

    /// Configures maximum mutation-backed undo depth (`>= 1`).
    pub fn with_max_undo_depth(mut self, depth: usize) -> Self {
        self.max_undo_depth = depth.max(1);
        self
    }

    /// Configures maximum retry attempts before transitioning to [`MutationStatus::TerminalFailed`].
    pub fn with_max_attempts(mut self, max_attempts: u32) -> Self {
        self.max_attempts = max_attempts.max(1);
        self
    }

    /// Toggles offline gating: while `offline == true`, [`Self::next_dispatchable`] yields empty.
    pub fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    /// Returns `true` when offline dispatch gating is enabled.
    #[inline]
    pub const fn is_offline(&self) -> bool {
        self.offline
    }

    /// Returns all currently queued mutations in global enqueue order.
    #[inline]
    pub fn mutations(&self) -> &[QueuedMutation] {
        &self.queue
    }

    /// Returns the number of queued mutations (all statuses).
    #[inline]
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// Returns `true` when the outbox has no queued mutations.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Resolves a `tmp:` ID to its committed server ID, if already rewritten.
    pub fn resolve_id<'a>(&'a self, id: &'a EntityId) -> &'a EntityId {
        let mut cur = id;
        for _ in 0..16 {
            match self.id_rewrites.get(cur) {
                Some(next) if next != cur => cur = next,
                _ => break,
            }
        }
        cur
    }

    /// Returns `true` when at least one mutation can be undone.
    #[inline]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns `true` when at least one undone mutation can be redone.
    #[inline]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub(super) fn collect_used_mutation_ids(&self) -> BTreeSet<MutationId> {
        let mut used = BTreeSet::new();
        for m in &self.queue {
            used.insert(m.id);
        }
        for e in self.undo_stack.iter().chain(self.redo_stack.iter()) {
            used.insert(e.source_mutation_id);
        }
        used
    }

    pub(super) fn validate_prospective_enqueue(
        &self,
        cache: &EntityCache,
        table: &str,
        record_id: &EntityId,
        kind: &MutationKind,
        inverse: Option<&MutationKind>,
    ) -> Result<(), OutboxError> {
        if self.queue.len() >= self.max_queue_len {
            return Err(OutboxError::QueueFull {
                max_len: self.max_queue_len,
            });
        }
        let used_ids = self.collect_used_mutation_ids();
        check_free_mutation_id(self.client_id, cache, &used_ids)?;
        // Encode the EXACT prospective PersistedOutbox (including real baseline fields, IDs, and
        // undo inverse entry) BEFORE publishing any optimistic overlay!
        let server_row = cache.server_row(table, record_id);
        let mut queue = self.queue.clone();
        queue.push(QueuedMutation {
            id: MutationId(u64::MAX),
            idempotency_key: u64::MAX,
            attempt_token: 0,
            table: table.to_owned(),
            record_id: record_id.clone(),
            kind: kind.clone(),
            status: MutationStatus::Pending,
            attempts: 0,
            enqueued_at_ms: 0,
            retry_after_ms: 0,
            base_version: server_row.map_or(0, |r| r.version),
            base_fields: server_row.map(|r| r.fields.clone()),
            last_error: None,
        });
        let mut undo_stack = self.undo_stack.clone();
        if let Some(inv) = inverse {
            undo_stack.push(OutboxUndoEntry {
                source_mutation_id: MutationId(u64::MAX),
                table: table.to_owned(),
                record_id: record_id.clone(),
                forward: kind.clone(),
                inverse: inv.clone(),
            });
            if undo_stack.len() > self.max_undo_depth {
                undo_stack.remove(0);
            }
        }
        let prospective = PersistedOutbox {
            client_id: self.client_id,
            next_idempotency_seq: self.next_idempotency_seq.wrapping_add(1).max(1),
            queue,
            id_rewrites: self.id_rewrites.clone(),
            undo_stack,
            redo_stack: if inverse.is_some() {
                Vec::new()
            } else {
                self.redo_stack.clone()
            },
        };
        let _ = encode_outbox(&prospective).map_err(|e| {
            OutboxError::Persist(crate::persist::PersistError::Storage(e.to_string()))
        })?;
        Ok(())
    }

    /// Enqueues a new optimistic mutation (validating queue length and exact durable encoded
    /// bounds upfront), applies its overlay onto `cache`, and pushes its tied inverse entry onto
    /// the undo stack.
    pub fn try_enqueue(
        &mut self,
        cache: &mut EntityCache,
        table: impl Into<String>,
        record_id: impl Into<EntityId>,
        kind: MutationKind,
        now_ms: u64,
    ) -> Result<MutationId, OutboxError> {
        let table = table.into();
        let record_id = self.resolve_id(&record_id.into()).clone();
        let mut rewritten_kind = kind;
        for (tmp_id, srv_id) in &self.id_rewrites {
            rewritten_kind.rewrite_temp_id(tmp_id, srv_id);
        }
        let prev_effective = cache.effective_row(&table, &record_id);
        let inverse = compute_inverse(&rewritten_kind, prev_effective.as_ref());
        self.validate_prospective_enqueue(
            cache,
            &table,
            &record_id,
            &rewritten_kind,
            inverse.as_ref(),
        )?;
        let used_ids = self.collect_used_mutation_ids();
        let id = alloc_unique_mutation_id(self.client_id, cache, &used_ids)?;

        self.enqueue_internal_with_id(
            cache,
            id,
            table.clone(),
            record_id.clone(),
            rewritten_kind.clone(),
            now_ms,
        );
        if let Some(inv) = inverse {
            self.redo_stack.clear();
            self.undo_stack.push(OutboxUndoEntry {
                source_mutation_id: id,
                table,
                record_id,
                forward: rewritten_kind,
                inverse: inv,
            });
            if self.undo_stack.len() > self.max_undo_depth {
                self.undo_stack.remove(0);
            }
        }
        Ok(id)
    }

    pub(super) fn enqueue_internal_with_id(
        &mut self,
        cache: &mut EntityCache,
        id: MutationId,
        table: String,
        record_id: EntityId,
        kind: MutationKind,
        now_ms: u64,
    ) -> MutationId {
        let seq = self.next_idempotency_seq;
        self.next_idempotency_seq = self.next_idempotency_seq.wrapping_add(1).max(1);
        let idempotency_key = derive_idempotency_key(self.client_id, seq);

        let server_row = cache.server_row(&table, &record_id);
        let base_version = server_row.map_or(0, |r| r.version);
        let base_fields = server_row.map(|r| r.fields.clone());

        cache.push_overlay(OptimisticOverlay {
            mutation_id: id,
            owner_tag: idempotency_key,
            table: table.clone(),
            id: record_id.clone(),
            kind: kind.to_overlay_kind(),
        });
        self.queue.push(QueuedMutation {
            id,
            idempotency_key,
            attempt_token: 0,
            table,
            record_id,
            kind,
            status: MutationStatus::Pending,
            attempts: 0,
            enqueued_at_ms: now_ms,
            retry_after_ms: 0,
            base_version,
            base_fields,
            last_error: None,
        });
        id
    }

    /// Returns all currently dispatchable mutations at `now_ms`, honoring offline gating,
    /// per-record FIFO ordering, strict unresolved `tmp:` dependency blocking (even if a creating
    /// insert is absent!), and retry backoff deadlines.
    pub fn next_dispatchable(&self, now_ms: u64) -> Vec<&QueuedMutation> {
        if self.offline {
            return Vec::new();
        }
        let mut seen_records: BTreeSet<(&str, &EntityId)> = BTreeSet::new();
        let mut ready = Vec::new();
        let mut tmp_refs = BTreeSet::new();

        for m in &self.queue {
            if !seen_records.insert((m.table.as_str(), &m.record_id)) {
                continue;
            }
            let eligible = m.status == MutationStatus::Pending
                || (m.status == MutationStatus::Failed && now_ms >= m.retry_after_ms);
            if !eligible || now_ms < m.retry_after_ms {
                continue;
            }
            // Non-Insert targeting ANY unresolved `tmp:` ID is never dispatchable!
            if !matches!(m.kind, MutationKind::Insert { .. }) && m.record_id.is_temp() {
                continue;
            }
            // Any payload referencing ANY unresolved `tmp:` ID is never dispatchable!
            tmp_refs.clear();
            m.kind.collect_temp_refs(&mut tmp_refs);
            if !tmp_refs.is_empty() {
                continue;
            }
            ready.push(m);
        }
        ready
    }

    /// Begins a dispatch attempt for `id` ONLY if it is currently dispatchable at `now_ms`.
    pub fn begin_dispatch(&mut self, id: MutationId, now_ms: u64) -> Option<DispatchToken> {
        if !self.next_dispatchable(now_ms).iter().any(|m| m.id == id) {
            return None;
        }
        let m = self.queue.iter_mut().find(|m| m.id == id)?;
        m.status = MutationStatus::InFlight;
        m.attempts = m.attempts.saturating_add(1);
        m.attempt_token = m.attempt_token.wrapping_add(1).max(1);
        m.last_error = None;
        Some(DispatchToken {
            mutation_id: m.id,
            attempt_token: m.attempt_token,
            idempotency_key: m.idempotency_key,
        })
    }

    fn build_candidate_row(
        cache: &EntityCache,
        committed: &QueuedMutation,
        final_id: &EntityId,
        outcome: &CommitOutcome,
    ) -> EntityRow {
        let seq = outcome.stamp.map_or(committed.base_version + 1, |s| s.sequence);
        if let Some(mut row) = outcome.server_row.clone() {
            row.id = final_id.clone();
            return row;
        }
        match &committed.kind {
            MutationKind::Insert { fields } => {
                let mut fields = fields.clone();
                if committed.record_id.is_temp() && *final_id != committed.record_id {
                    for v in fields.values_mut() {
                        v.rewrite_temp_id(&committed.record_id, final_id);
                    }
                }
                EntityRow::new(final_id.clone(), fields, seq)
            }
            MutationKind::Patch { patch } => {
                let mut fields = cache
                    .server_row(&committed.table, final_id)
                    .map(|r| r.fields.clone())
                    .unwrap_or_default();
                apply_field_patch(&mut fields, patch);
                EntityRow::new(final_id.clone(), fields, seq)
            }
            MutationKind::Delete => EntityRow::tombstone(final_id.clone(), seq),
        }
    }

    pub(super) fn prepare_commit_transition(
        &mut self,
        cache: &EntityCache,
        token: DispatchToken,
        outcome: &CommitOutcome,
    ) -> Option<(MutationId, String, EntityId, EntityId, EntityRow)> {
        let pos = self
            .queue
            .iter()
            .position(|m| token.matches_mutation(m) && m.status == MutationStatus::InFlight)?;
        let committed = self.queue.remove(pos);
        let final_id = outcome
            .server_id
            .clone()
            .unwrap_or_else(|| committed.record_id.clone());
        if committed.record_id.is_temp() && final_id != committed.record_id {
            self.rewrite_temp_id_in_queue_only(&committed.table, &committed.record_id, &final_id);
        }
        let candidate = Self::build_candidate_row(cache, &committed, &final_id, outcome);
        let auth = cache.preview_commit_server_row(&committed.table, &candidate);
        for succ in &mut self.queue {
            if succ.table == committed.table && succ.record_id == final_id {
                succ.base_version = auth.version;
                succ.base_fields = (!auth.deleted).then(|| auth.fields.clone());
            }
        }
        Some((
            committed.id,
            committed.table,
            committed.record_id,
            final_id,
            candidate,
        ))
    }

    /// Commits `token` ONLY if it matches the mutation's active `InFlight` attempt token,
    /// computing the exact authoritative transition once, batching overlay removal + `tmp:`
    /// rewrite + server commit into ONE notification per subscriber, and rebasing successors.
    pub fn commit_mutation(
        &mut self,
        cache: &mut EntityCache,
        token: DispatchToken,
        outcome: CommitOutcome,
    ) -> bool {
        let Some((id, table, old_id, final_id, candidate_row)) =
            self.prepare_commit_transition(cache, token, &outcome)
        else {
            return false;
        };
        let _ = cache.commit_mutation_batch(
            id,
            &table,
            &old_id,
            &final_id,
            candidate_row,
            outcome.stamp,
        );
        true
    }

    /// Marks `token` as failed (`Failed` with backoff deadline, or `TerminalFailed`).
    pub fn mark_failed(
        &mut self,
        token: DispatchToken,
        failure: OutboxFailureKind,
        now_ms: u64,
    ) -> bool {
        let Some(m) = self
            .queue
            .iter_mut()
            .find(|m| token.matches_mutation(m) && m.status == MutationStatus::InFlight)
        else {
            return false;
        };
        match failure {
            OutboxFailureKind::Retryable { reason, backoff_ms }
                if m.attempts < self.max_attempts =>
            {
                m.status = MutationStatus::Failed;
                m.retry_after_ms = now_ms.saturating_add(backoff_ms);
                m.last_error = Some(reason);
            }
            OutboxFailureKind::Retryable { reason, .. } | OutboxFailureKind::Terminal { reason } => {
                m.status = MutationStatus::TerminalFailed;
                m.retry_after_ms = u64::MAX;
                m.last_error = Some(reason);
            }
        }
        true
    }

    /// Manually transitions a `Failed` or `Conflicted` mutation back to immediate `Pending`.
    pub fn retry(&mut self, id: MutationId) -> bool {
        let Some(m) = self.queue.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        if matches!(m.status, MutationStatus::Failed | MutationStatus::Conflicted) {
            m.status = MutationStatus::Pending;
            m.retry_after_ms = 0;
            m.last_error = None;
            true
        } else {
            false
        }
    }
}
