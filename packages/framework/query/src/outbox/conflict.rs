//! Field-level 3-way conflict detection and resolution (`ConflictPolicy::{KeepMine, KeepTheirs,
//! Merge}`) for [`super::MutationQueue`].

use std::collections::BTreeMap;

use crate::entity::{
    EntityCache, EntityRow, EntityValue, FieldOp, FieldPatch, OptimisticOverlay, OverlayKind,
    SnapshotStamp,
};
use crate::types::MutationId;

use super::types::{compute_inverse, DispatchToken, MutationStatus};
use super::{MutationKind, MutationQueue, QueuedMutation};

pub(super) enum ConflictCacheDelta {
    None,
    DiscardOverlays(Vec<MutationId>),
    ReplaceOverlay(OptimisticOverlay),
}

/// Single field-level 3-way conflict between local mutation (`mine`), server truth (`theirs`),
/// and the original baseline (`base`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldConflict {
    /// Conflicting field name.
    pub field: String,
    /// Field value when the local mutation was created (`None` if absent).
    pub base: Option<EntityValue>,
    /// Local optimistic operation.
    pub mine: FieldOp,
    /// Server's current value (`None` if deleted/absent on server).
    pub theirs: Option<EntityValue>,
}

/// Policy controlling how field-level conflicts are resolved when a server rejects a mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    /// Rebase local changes on top of the latest server version and re-queue to overwrite server
    /// fields with local intent.
    KeepMine,
    /// Accept server truth, discard the conflicting local mutation, and remove its optimistic
    /// overlay cleanly.
    KeepTheirs,
    /// 3-way field-level merge: preserve non-overlapping server updates, keep non-overlapping
    /// local edits, and resolve overlapping fields using `prefer_mine_on_overlap`.
    Merge {
        /// When both client and server changed the exact same field, `true` keeps local value and
        /// `false` keeps server value.
        prefer_mine_on_overlap: bool,
    },
}

/// Detailed report produced by [`super::MutationQueue::resolve_conflict`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictResolution {
    /// True overlapping field conflicts detected between `mine` and `theirs`.
    pub conflicts: Vec<FieldConflict>,
    /// `true` if the mutation remains queued (`Pending`) for re-dispatch; `false` if retired.
    pub requeued: bool,
}

/// Detects overlapping 3-way field conflicts between a queued patch mutation and `server_row`.
pub(super) fn detect_field_conflicts(
    m: &QueuedMutation,
    server_row: &EntityRow,
) -> Vec<FieldConflict> {
    let mut conflicts = Vec::new();
    let base = m.base_fields.as_ref();
    if let MutationKind::Patch { patch } = &m.kind {
        for (field, mine_op) in patch {
            let base_val = base.and_then(|b| b.get(field)).cloned();
            let server_val = server_row.fields.get(field).cloned();
            let server_changed = server_val != base_val;
            let mine_matches_server = match (mine_op, &server_val) {
                (FieldOp::Set(v), Some(sv)) => v == sv,
                (FieldOp::Delete, None) => true,
                _ => false,
            };
            if server_changed && !mine_matches_server {
                conflicts.push(FieldConflict {
                    field: field.clone(),
                    base: base_val,
                    mine: mine_op.clone(),
                    theirs: server_val,
                });
            }
        }
    }
    conflicts
}

/// Computes the merged field patch keeping non-overlapping local edits and applying
/// `prefer_mine_on_overlap` for true conflicts.
pub(super) fn merge_field_patch(
    patch: &FieldPatch,
    base: Option<&BTreeMap<String, EntityValue>>,
    server_row: &EntityRow,
    prefer_mine_on_overlap: bool,
) -> FieldPatch {
    let mut merged: FieldPatch = BTreeMap::new();
    for (field, mine_op) in patch {
        let base_val = base.and_then(|b| b.get(field));
        let server_val = server_row.fields.get(field);
        let server_changed = server_val != base_val;
        let mine_matches_server = match (mine_op, server_val) {
            (FieldOp::Set(v), Some(sv)) => v == sv,
            (FieldOp::Delete, None) => true,
            _ => false,
        };
        if mine_matches_server {
            continue;
        }
        if !server_changed || prefer_mine_on_overlap {
            merged.insert(field.clone(), mine_op.clone());
        }
    }
    merged
}

impl MutationQueue {
    pub(super) fn prepare_conflict_resolution(
        &mut self,
        cache: &EntityCache,
        token: DispatchToken,
        server_row: &EntityRow,
        _server_stamp: SnapshotStamp,
        policy: ConflictPolicy,
    ) -> Option<(ConflictResolution, String, ConflictCacheDelta)> {
        let pos = self.queue.iter().position(|m| {
            token.matches_mutation(m)
                && matches!(m.status, MutationStatus::InFlight | MutationStatus::Conflicted)
        })?;
        if server_row.id != self.queue[pos].record_id {
            return None;
        }
        let id = self.queue[pos].id;
        let table = self.queue[pos].table.clone();
        let auth_row = cache.preview_commit_server_row(&table, server_row);
        let conflicts = detect_field_conflicts(&self.queue[pos], &auth_row);
        match policy {
            ConflictPolicy::KeepMine => {
                let m = &mut self.queue[pos];
                m.base_version = auth_row.version;
                m.base_fields = (!auth_row.deleted).then_some(auth_row.fields);
                m.status = MutationStatus::Pending;
                m.retry_after_ms = 0;
                m.last_error = None;
                Some((
                    ConflictResolution {
                        conflicts,
                        requeued: true,
                    },
                    table,
                    ConflictCacheDelta::None,
                ))
            }
            ConflictPolicy::KeepTheirs => {
                let dropped = self.discard_queue_only(id);
                Some((
                    ConflictResolution {
                        conflicts,
                        requeued: false,
                    },
                    table,
                    ConflictCacheDelta::DiscardOverlays(dropped),
                ))
            }
            ConflictPolicy::Merge {
                prefer_mine_on_overlap,
            } => {
                let m = &mut self.queue[pos];
                if let MutationKind::Patch { patch } = &mut m.kind {
                    let merged = merge_field_patch(
                        patch,
                        m.base_fields.as_ref(),
                        &auth_row,
                        prefer_mine_on_overlap,
                    );
                    if merged.is_empty() {
                        let dropped = self.discard_queue_only(id);
                        return Some((
                            ConflictResolution {
                                conflicts,
                                requeued: false,
                            },
                            table,
                            ConflictCacheDelta::DiscardOverlays(dropped),
                        ));
                    }
                    *patch = merged.clone();
                    m.base_version = auth_row.version;
                    m.base_fields = (!auth_row.deleted).then(|| auth_row.fields.clone());
                    m.status = MutationStatus::Pending;
                    m.retry_after_ms = 0;
                    m.last_error = None;
                    let overlay = OptimisticOverlay {
                        mutation_id: id,
                        owner_tag: m.idempotency_key,
                        table: m.table.clone(),
                        id: m.record_id.clone(),
                        kind: OverlayKind::Patch {
                            patch: merged.clone(),
                        },
                    };
                    if let Some(u) = self.undo_stack.iter_mut().find(|e| e.source_mutation_id == id)
                    {
                        u.forward = MutationKind::Patch { patch: merged };
                        if let Some(inv) = compute_inverse(&u.forward, Some(&auth_row)) {
                            u.inverse = inv;
                        }
                    }
                    Some((
                        ConflictResolution {
                            conflicts,
                            requeued: true,
                        },
                        table,
                        ConflictCacheDelta::ReplaceOverlay(overlay),
                    ))
                } else if prefer_mine_on_overlap {
                    m.base_version = auth_row.version;
                    m.base_fields = (!auth_row.deleted).then_some(auth_row.fields);
                    m.status = MutationStatus::Pending;
                    m.retry_after_ms = 0;
                    m.last_error = None;
                    Some((
                        ConflictResolution {
                            conflicts,
                            requeued: true,
                        },
                        table,
                        ConflictCacheDelta::None,
                    ))
                } else {
                    let dropped = self.discard_queue_only(id);
                    Some((
                        ConflictResolution {
                            conflicts,
                            requeued: false,
                        },
                        table,
                        ConflictCacheDelta::DiscardOverlays(dropped),
                    ))
                }
            }
        }
    }

    /// Resolves a server conflict strictly for an active matching [`DispatchToken`] using `policy`
    /// (`KeepMine`, `KeepTheirs`, or `Merge`) so late conflicts from older attempts never clobber
    /// newer attempts.
    pub fn resolve_conflict(
        &mut self,
        cache: &mut EntityCache,
        token: DispatchToken,
        server_row: EntityRow,
        server_stamp: SnapshotStamp,
        policy: ConflictPolicy,
    ) -> Option<ConflictResolution> {
        let (res, table, delta) =
            self.prepare_conflict_resolution(cache, token, &server_row, server_stamp, policy)?;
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
        Some(res)
    }
}
