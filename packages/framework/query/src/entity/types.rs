//! Core data types for [`super::EntityCache`]: snapshots, server rows, realtime patches,
//! non-mutating optimistic overlays, global monotonic mutation IDs, and stable subscription IDs.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::collections::{BTreeMap, BTreeSet};

use crate::types::{MutationId, Shared};

use super::value::{EntityId, FieldMap, FieldOp, FieldPatch, RecordKey};

static NEXT_GLOBAL_MUTATION_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_MUTATION_SEQ_U32: AtomicU32 = AtomicU32::new(1);

/// Allocates a process-wide unique monotonic [`MutationId`] so multiple [`crate::MutationQueue`]
/// instances sharing one [`super::EntityCache`] never collide on overlay IDs.
#[inline]
pub fn next_mutation_id() -> MutationId {
    MutationId(NEXT_GLOBAL_MUTATION_ID.fetch_add(1, Ordering::Relaxed))
}

/// Allocates a non-zero 32-bit sequence number skipping `0` cleanly on wraparound (never mapping
/// two distinct counter values onto `1`).
#[inline]
pub fn next_mutation_seq_u32() -> u32 {
    loop {
        let cur = NEXT_MUTATION_SEQ_U32.load(Ordering::Relaxed);
        let next = if cur == u32::MAX { 1 } else { cur + 1 };
        if NEXT_MUTATION_SEQ_U32
            .compare_exchange_weak(cur, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return cur.max(1);
        }
    }
}

/// Advances the global mutation ID allocators past `min_next` after restoring persisted outboxes.
///
/// Wraps cleanly into `1..=u32::MAX` (so restoring low word `u32::MAX` wraps the 32-bit allocator
/// to `1` instead of clamping back onto `u32::MAX`!).
#[inline]
pub fn advance_mutation_id_floor(min_next: u64) {
    let clamped_u64 = min_next.max(1);
    let _ = NEXT_GLOBAL_MUTATION_ID.fetch_max(clamped_u64, Ordering::Relaxed);
    if min_next > u64::from(u32::MAX) {
        // Restored low word was `u32::MAX` -> wrap 32-bit sequence cursor to `1` cleanly.
        NEXT_MUTATION_SEQ_U32.store(1, Ordering::Relaxed);
    } else {
        let target = (min_next as u32).max(1);
        let _ = NEXT_MUTATION_SEQ_U32.fetch_max(target, Ordering::Relaxed);
    }
}

/// Stable subscription handle returned by [`super::EntityCache::subscribe_record`].
///
/// Survives atomic `tmp:` -> server ID rewrites without leaking: unsubscribing by handle always
/// locates the current resolved [`RecordKey`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntitySubId(pub u64);

/// Notification callback invoked at most once per transaction when a subscribed record changes.
#[cfg(not(target_arch = "wasm32"))]
pub type EntityChangeCallback = Shared<dyn Fn(&RecordKey) + Send + Sync + 'static>;

/// Notification callback invoked at most once per transaction when a subscribed record changes.
#[cfg(target_arch = "wasm32")]
pub type EntityChangeCallback = Shared<dyn Fn(&RecordKey) + 'static>;

/// Monotonic server snapshot stamp used to skip stale catch-up snapshots and out-of-order patches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct SnapshotStamp {
    /// Monotonic server log / transaction sequence number.
    pub sequence: u64,
    /// Server wall-clock timestamp in milliseconds at this snapshot.
    pub server_time_ms: u64,
}

impl SnapshotStamp {
    /// Creates a new [`SnapshotStamp`].
    #[inline]
    pub const fn new(sequence: u64, server_time_ms: u64) -> Self {
        Self {
            sequence,
            server_time_ms,
        }
    }
}

/// Server-committed row stored inside [`super::EntityCache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityRow {
    /// Primary identifier of this row.
    pub id: EntityId,
    /// Normalized field values.
    pub fields: FieldMap,
    /// `true` when the row is tombstoned (deleted).
    pub deleted: bool,
    /// Last server sequence number applied to this row.
    pub version: u64,
}

impl EntityRow {
    /// Creates a live row with `id`, `fields`, and server `version`.
    pub fn new(id: impl Into<EntityId>, fields: FieldMap, version: u64) -> Self {
        Self {
            id: id.into(),
            fields,
            deleted: false,
            version,
        }
    }

    /// Creates a tombstoned row marker at `version`.
    pub fn tombstone(id: impl Into<EntityId>, version: u64) -> Self {
        Self {
            id: id.into(),
            fields: BTreeMap::new(),
            deleted: true,
            version,
        }
    }
}

/// Incoming realtime server row event applied to server truth without disturbing overlays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealtimeRowPatch {
    /// Upserts a complete row from the server at `sequence`.
    Upsert {
        /// Target table name.
        table: String,
        /// Target row ID.
        id: EntityId,
        /// Complete server field map.
        fields: FieldMap,
        /// Server sequence number for this change.
        sequence: u64,
    },
    /// Applies a sparse field-level delta to an existing live server row at `sequence`.
    Patch {
        /// Target table name.
        table: String,
        /// Target row ID.
        id: EntityId,
        /// Sparse field patch.
        patch: FieldPatch,
        /// Server sequence number for this change.
        sequence: u64,
    },
    /// Marks a server row as deleted (tombstoned) at `sequence`.
    Delete {
        /// Target table name.
        table: String,
        /// Target row ID.
        id: EntityId,
        /// Server sequence number for this delete.
        sequence: u64,
    },
}

/// Operation performed by a queued outbox mutation or optimistic relational entity overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MutationKind {
    /// Inserts a new row (typically with a `tmp:` ID before server commit).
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
    /// Does this to `row`, which is the record `id` or none if it is not there. A deleted record leaves its
    /// tombstone.
    pub(crate) fn apply_to(&self, id: &EntityId, row: &mut Option<EntityRow>) {
        let version = row.as_ref().map_or(0, |row| row.version);
        match self {
            Self::Insert { fields } => *row = Some(EntityRow::new(id.clone(), fields.clone(), version)),
            Self::Patch { patch } => {
                if let Some(row) = row.as_mut().filter(|row| !row.deleted) {
                    apply_field_patch(&mut row.fields, patch);
                }
            }
            Self::Delete => *row = Some(EntityRow::tombstone(id.clone(), version)),
        }
    }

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
}

/// Kind of non-mutating optimistic overlay layered on top of server truth.
pub type OverlayKind = MutationKind;

/// Ordered non-mutating optimistic overlay owned by a queued mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptimisticOverlay {
    /// Globally unique mutation owning this overlay.
    pub mutation_id: MutationId,
    /// Durable ownership discriminator (e.g. the mutation's 64-bit `idempotency_key`, or `0` for
    /// manual direct-cache overlays) distinguishing same-owner reattachment from foreign clients
    /// that happen to share low-32 bits and identical payload.
    pub owner_tag: u64,
    /// Target table name.
    pub table: String,
    /// Target row ID (rewritten automatically when `tmp:` resolves to a server ID).
    pub id: EntityId,
    /// Overlay operation.
    pub kind: OverlayKind,
}

/// One table batch inside [`super::EntityCache::apply_multi_table_snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableSnapshotBatch {
    /// Table name.
    pub table: String,
    /// Rows included in this snapshot batch.
    pub rows: Vec<EntityRow>,
    /// When `true`, rows absent from `rows` are tombstoned and watermarked at `stamp.sequence`.
    pub replace_table: bool,
}

/// Applies sparse [`FieldPatch`] operations onto `fields` in place.
pub fn apply_field_patch(fields: &mut FieldMap, patch: &FieldPatch) {
    for (key, op) in patch {
        match op {
            FieldOp::Set(val) => {
                fields.insert(key.clone(), val.clone());
            }
            FieldOp::Delete => {
                fields.remove(key);
            }
        }
    }
}
