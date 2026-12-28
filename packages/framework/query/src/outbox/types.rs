//! Core types for [`super::MutationQueue`]: [`MutationKind`], [`MutationStatus`],
//! [`OutboxFailureKind`], [`OutboxError`], [`DispatchToken`], [`QueuedMutation`],
//! [`RecordMutation`], and [`CommitOutcome`].

use std::collections::BTreeSet;
use std::fmt;

use crate::entity::{
    apply_field_patch, EntityId, EntityRow, FieldMap, FieldOp, OptimisticOverlay, SnapshotStamp,
};
use crate::persist::PersistError;
use crate::types::MutationId;

pub use crate::entity::MutationKind;

/// Default upper bound on concurrently queued mutations inside one [`super::MutationQueue`].
pub const DEFAULT_MAX_OUTBOX_LEN: usize = 1024;

/// Execution lifecycle status of a queued mutation.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_abi::ReprEnum)]
pub enum MutationStatus {
    /// Ready to dispatch once FIFO predecessors, `tmp:` dependencies, and backoff allow.
    Pending = 0,
    /// Dispatched to transport with an active [`DispatchToken`] awaiting server acknowledgement.
    InFlight = 1,
    /// Failed with a retryable transient error; eligible for [`super::MutationQueue::retry`] or backoff.
    Failed = 2,
    /// Failed with a non-retryable terminal error (e.g. `403` / `422`); must be discarded/replaced.
    TerminalFailed = 3,
    /// Rejected by the server with a version/field conflict awaiting resolution.
    Conflicted = 4,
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

impl fmt::Display for OutboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QueueFull { max_len } => write!(f, "more than {max_len} changes would wait for the server"),
            Self::LeaseLost => f.write_str("another tab has taken over the outbox"),
            Self::MissingClientId => f.write_str("an outbox without a client id cannot be saved"),
            Self::IdSpaceExhausted => f.write_str("there are no free mutation ids left"),
            Self::Persist(error) => write!(f, "the outbox cannot be saved: {error}"),
        }
    }
}

impl std::error::Error for OutboxError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Persist(error) => Some(error),
            _ => None,
        }
    }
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

/// A change of one record, for [`super::MutationQueue::try_enqueue_step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordMutation {
    /// Target relational table name.
    pub table: String,
    /// Target row ID (may be a `tmp:` ID, also one that has a server ID by now).
    pub record_id: EntityId,
    /// Mutation payload.
    pub kind: MutationKind,
}

impl RecordMutation {
    /// Changes the record `record_id` of `table` by `kind`.
    pub fn new(table: impl Into<String>, record_id: impl Into<EntityId>, kind: MutationKind) -> Self {
        Self {
            table: table.into(),
            record_id: record_id.into(),
            kind,
        }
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

impl QueuedMutation {
    /// What shows this mutation until the server has it.
    pub(super) fn overlay(&self) -> OptimisticOverlay {
        OptimisticOverlay {
            mutation_id: self.id,
            owner_tag: self.idempotency_key,
            table: self.table.clone(),
            id: self.record_id.clone(),
            kind: self.kind.clone(),
        }
    }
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

/// Changes that are undone and redone together. There is at least one.
pub(super) type UndoStep = Vec<UndoEntry>;

/// Recorded forward/inverse mutation pair tied to its `source_mutation_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UndoEntry {
    /// Mutation ID that created this entry (keeps history consistent on discard/merge).
    pub source_mutation_id: MutationId,
    /// The mutation that did, undid or redid it last. If that one fails, so has the undo or the redo.
    pub last_mutation_id: MutationId,
    /// Target table name.
    pub table: String,
    /// Target row ID (participates in atomic `tmp:` -> server ID rewriting).
    pub record_id: EntityId,
    /// Forward mutation applied by the user or `redo`.
    pub forward: MutationKind,
    /// Inverse mutation applied by `undo`.
    pub inverse: MutationKind,
}

impl UndoEntry {
    pub(super) fn to_undo(&self) -> RecordMutation {
        RecordMutation::new(self.table.clone(), self.record_id.clone(), self.inverse.clone())
    }

    pub(super) fn to_redo(&self) -> RecordMutation {
        RecordMutation::new(self.table.clone(), self.record_id.clone(), self.forward.clone())
    }
}

/// What takes `kind` back, if the record was `prev` (or not there) before.
pub(super) fn compute_inverse(kind: &MutationKind, prev: Option<&EntityRow>) -> Option<MutationKind> {
    match kind {
        MutationKind::Insert { .. } => Some(prev.map_or(MutationKind::Delete, |row| MutationKind::Insert {
            fields: row.fields.clone(),
        })),
        MutationKind::Delete => prev.map(|row| MutationKind::Insert {
            fields: row.fields.clone(),
        }),
        // A patch of a record that is not there changes nothing.
        MutationKind::Patch { patch } => prev.map(|row| MutationKind::Patch {
            patch: patch.keys().map(|field| (field.clone(), op_of(&row.fields, field))).collect(),
        }),
    }
}

/// What gives a field the value it has in `fields`.
fn op_of(fields: &FieldMap, field: &str) -> FieldOp {
    fields.get(field).cloned().map_or(FieldOp::Delete, FieldOp::Set)
}

/// Hands down what the change `gone` had found to the `later` changes of the same record: they would bring back what
/// it did otherwise. Returns those that change nothing any more, because the record they patch was new with `gone`.
pub(super) fn hand_down<'a>(gone: &UndoEntry, later: impl Iterator<Item = &'a mut UndoEntry>) -> Vec<MutationId> {
    let mut idle = Vec::new();
    // The fields that a change in between has found and set. What comes after it is right about them.
    let mut covered = BTreeSet::new();
    for entry in later.filter(|entry| entry.table == gone.table && entry.record_id == gone.record_id) {
        if let MutationKind::Patch { patch } = &mut entry.inverse {
            for (field, op) in patch {
                if !covered.insert(field.clone()) {
                    continue;
                }
                match &gone.inverse {
                    MutationKind::Patch { patch } => {
                        if let Some(before) = patch.get(field) {
                            op.clone_from(before);
                        }
                    },
                    MutationKind::Insert { fields } => *op = op_of(fields, field),
                    MutationKind::Delete => {}
                }
            }
            if gone.inverse == MutationKind::Delete {
                idle.push(entry.source_mutation_id);
            }
            continue;
        }
        // It took everything away or replaced it, so it brings everything back.
        match (&mut entry.inverse, &gone.inverse) {
            (MutationKind::Insert { fields }, MutationKind::Patch { patch }) => {
                let left = patch.iter().filter(|(field, _)| !covered.contains(*field));
                apply_field_patch(fields, &left.map(|(field, op)| (field.clone(), op.clone())).collect());
            }
            (MutationKind::Insert { fields }, MutationKind::Insert { fields: before }) => {
                fields.retain(|field, _| covered.contains(field));
                let left = before.iter().filter(|(field, _)| !covered.contains(*field));
                fields.extend(left.map(|(field, value)| (field.clone(), value.clone())));
            }
            (inverse, _) => inverse.clone_from(&gone.inverse),
        }
        break;
    }
    idle
}
