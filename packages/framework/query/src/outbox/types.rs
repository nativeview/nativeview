//! Core types for [`super::MutationQueue`]: [`MutationKind`], [`MutationStatus`],
//! [`OutboxFailureKind`], [`OutboxError`], [`DispatchToken`], [`QueuedMutation`],
//! [`CommitOutcome`], and [`OutboxUndoEntry`].

use std::collections::{BTreeMap, BTreeSet};

use crate::entity::{EntityId, EntityRow, FieldMap, FieldOp, FieldPatch, OverlayKind, SnapshotStamp};
use crate::persist::PersistError;
use crate::types::MutationId;

/// Default upper bound on concurrently queued mutations inside one [`super::MutationQueue`].
pub const DEFAULT_MAX_OUTBOX_LEN: usize = 1024;

/// Operation performed by a queued outbox mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MutationKind {
    /// Creates a new row (typically with a `tmp:` ID before server commit).
    Insert {
        /// Complete initial field map.
        fields: FieldMap,
    },
    /// Applies a sparse field-level patch to an existing (or pending inserted) row.
    Patch {
        /// Sparse field operations.
        patch: FieldPatch,
    },
    /// Deletes an existing (or pending inserted) row.
    Delete,
}

impl MutationKind {
    /// Collects all temporary (`tmp:...`) foreign-key references inside this mutation's payload.
    pub fn collect_temp_refs(&self, out: &mut BTreeSet<EntityId>) {
        match self {
            Self::Insert { fields } => {
                for val in fields.values() {
                    val.collect_temp_refs(out);
                }
            }
            Self::Patch { patch } => {
                for op in patch.values() {
                    op.collect_temp_refs(out);
                }
            }
            Self::Delete => {}
        }
    }

    /// Rewrites matching temporary foreign-key references in place.
    pub fn rewrite_temp_id(&mut self, tmp_id: &EntityId, server_id: &EntityId) -> bool {
        match self {
            Self::Insert { fields } => {
                let mut changed = false;
                for v in fields.values_mut() {
                    if v.rewrite_temp_id(tmp_id, server_id) {
                        changed = true;
                    }
                }
                changed
            }
            Self::Patch { patch } => {
                let mut changed = false;
                for op in patch.values_mut() {
                    if op.rewrite_temp_id(tmp_id, server_id) {
                        changed = true;
                    }
                }
                changed
            }
            Self::Delete => false,
        }
    }

    pub(super) fn to_overlay_kind(&self) -> OverlayKind {
        match self {
            Self::Insert { fields } => OverlayKind::Insert(fields.clone()),
            Self::Patch { patch } => OverlayKind::Patch(patch.clone()),
            Self::Delete => OverlayKind::Delete,
        }
    }
}

/// Execution lifecycle status of a queued mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MutationStatus {
    /// Ready to dispatch once FIFO predecessors, `tmp:` dependencies, and backoff allow.
    Pending,
    /// Dispatched to transport with an active [`DispatchToken`] awaiting server acknowledgement.
    InFlight,
    /// Failed with a retryable transient error; eligible for [`super::MutationQueue::retry`] or backoff.
    Failed,
    /// Failed with a non-retryable terminal error (e.g. `403` / `422`); must be discarded/replaced.
    TerminalFailed,
    /// Rejected by the server with a version/field conflict awaiting resolution.
    Conflicted,
}

/// Failure classification passed to [`super::MutationQueue::mark_failed`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboxFailureKind {
    /// Transient network/timeout/`503` failure eligible for retry after `backoff_ms`.
    Retryable {
        /// Human-readable reason.
        reason: String,
        /// Minimum backoff delay in milliseconds before next automatic dispatch.
        backoff_ms: u64,
    },
    /// Non-retryable terminal error (`400`/`403`/`422`); never auto-retried.
    Terminal {
        /// Human-readable reason.
        reason: String,
    },
}

/// Errors returned by bounded queue enqueueing or fenced dispatch persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboxError {
    /// Queue has reached its configured maximum length.
    QueueFull {
        /// Configured cap.
        max_len: usize,
    },
    /// Active cross-tab [`super::OutboxLockLease`] expired or was fenced by another tab.
    LeaseLost,
    /// Persisting an outbox requires a non-zero host-unique durable `client_id` (e.g. via
    /// [`super::MutationQueue::with_client_id`] or [`super::MutationQueue::adopt`]).
    MissingClientId,
    /// All low-32 sequence slots for this client are currently occupied across active overlays,
    /// queued mutations, and retained undo/redo history.
    IdSpaceExhausted,
    /// Underlying persistence failure while saving transitions before dispatch.
    Persist(PersistError),
}

/// Token issued by [`super::MutationQueue::begin_dispatch`] and verified on settlement so stale
/// pre-reload, superseded, or ID-reused attempts can never commit, fail, or resolve a different
/// mutation or attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DispatchToken {
    /// Target queued mutation ID.
    pub mutation_id: MutationId,
    /// Monotonic attempt token incremented on each dispatch.
    pub attempt_token: u64,
    /// Stable idempotency key sent to the server (preserved identically across crash/reload).
    pub idempotency_key: u64,
}

impl DispatchToken {
    /// Returns `true` iff `self` matches `m`'s `id`, `attempt_token`, AND durable
    /// `idempotency_key` (preventing a stale settlement from settling a later mutation that reused
    /// the same wrapped [`MutationId`]).
    #[inline]
    pub const fn matches_mutation(&self, m: &QueuedMutation) -> bool {
        m.id.0 == self.mutation_id.0
            && m.attempt_token == self.attempt_token
            && m.idempotency_key == self.idempotency_key
    }
}

/// One queued optimistic mutation inside [`super::MutationQueue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedMutation {
    /// Globally unique local mutation identifier.
    pub id: MutationId,
    /// Stable client idempotency key preserved across persistence and crash recovery.
    pub idempotency_key: u64,
    /// Monotonic token for the active dispatch attempt.
    pub attempt_token: u64,
    /// Target relational table name.
    pub table: String,
    /// Target row ID (may start as `tmp:...` and be rewritten atomically on commit).
    pub record_id: EntityId,
    /// Mutation payload.
    pub kind: MutationKind,
    /// Current execution status.
    pub status: MutationStatus,
    /// Number of dispatch attempts started so far.
    pub attempts: u32,
    /// Client timestamp (ms) when enqueued.
    pub enqueued_at_ms: u64,
    /// Earliest timestamp (ms) at which this mutation may be dispatched again (`0` = immediate).
    pub retry_after_ms: u64,
    /// Server row version captured when the mutation was enqueued (rebased on predecessor commit).
    pub base_version: u64,
    /// Captured baseline fields at enqueue time (rebased on predecessor commit & `tmp:` rewrite).
    pub base_fields: Option<FieldMap>,
    /// Last failure reason, if any.
    pub last_error: Option<String>,
}

/// Result returned by the server when committing an outbox mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitOutcome {
    /// Permanent server-assigned ID when committing a `tmp:` `Insert` (triggers atomic rewrite).
    pub server_id: Option<EntityId>,
    /// Authoritative server row after commit (if `None`, synthesized from the committed mutation).
    pub server_row: Option<EntityRow>,
    /// Optional server snapshot stamp.
    pub stamp: Option<SnapshotStamp>,
}

/// Recorded forward/inverse mutation pair tied to its `source_mutation_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxUndoEntry {
    /// Mutation ID that created this history step (keeps history consistent on discard/merge).
    pub source_mutation_id: MutationId,
    /// Target table name.
    pub table: String,
    /// Target row ID (participates in atomic `tmp:` -> server ID rewriting).
    pub record_id: EntityId,
    /// Forward mutation applied by the user or `redo`.
    pub forward: MutationKind,
    /// Inverse mutation applied by `undo`.
    pub inverse: MutationKind,
}

pub(super) fn compute_inverse(kind: &MutationKind, prev: Option<&EntityRow>) -> Option<MutationKind> {
    match kind {
        MutationKind::Insert { .. } => Some(MutationKind::Delete),
        MutationKind::Delete => prev.map(|row| MutationKind::Insert {
            fields: row.fields.clone(),
        }),
        MutationKind::Patch { patch } => {
            let mut inv = BTreeMap::new();
            for field in patch.keys() {
                match prev.and_then(|r| r.fields.get(field)) {
                    Some(prev_val) => {
                        inv.insert(field.clone(), FieldOp::Set(prev_val.clone()));
                    }
                    None => {
                        inv.insert(field.clone(), FieldOp::Delete);
                    }
                }
            }
            Some(MutationKind::Patch { patch: inv })
        }
    }
}
