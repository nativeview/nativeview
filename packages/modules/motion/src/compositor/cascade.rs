//! Zero-alloc cascaded [`Motion`] resource lookups and commit/sync reconciliation helpers for
//! [`super::MotionDriver`].

use nativeview_abi::hash::HashSet;
use nativeview_compositor::{StyleCascade, TargetsOf};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, ResourceId};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::Responsive;

use super::{targets_values, MotionDriver};
use crate::{Motion, StartingPose};

/// Returns `true` when `id` carries `StyleRules` containing at least one `nv.motion` patch.
#[inline]
pub(crate) fn has_motion_style_rules(store: &NodeStore, id: NodeId) -> bool {
    style_rules_of(store, id)
        .is_some_and(|rules| rules.summary_mask().contains(RuleSummaryMask::AFFECTS_MOTION))
}

/// Returns `true` when `id` carries `StyleRules` containing at least one `nv.motion` patch
/// gated on `@media` or `@container` queries.
#[inline]
pub(crate) fn has_responsive_motion_style_rules(store: &NodeStore, id: NodeId) -> bool {
    style_rules_of(store, id).is_some_and(|rules| {
        let m = rules.summary_mask();
        m.contains(RuleSummaryMask::AFFECTS_MOTION)
            && m.intersects(RuleSummaryMask::HAS_MEDIA | RuleSummaryMask::HAS_CONTAINER)
    })
}

/// Returns `true` when `MotionDriver` should track `id` (either a base `Motion` row or a
/// `StyleRules` table patching `nv.motion`).
#[inline]
pub(crate) fn node_tracks_motion(store: &NodeStore, id: NodeId) -> bool {
    store.has::<Motion>(id) || has_motion_style_rules(store, id)
}

/// Resolves the cascaded `(transitions, animations)` resource handles for `id` with zero heap
/// allocations. Falls back to the base `Motion` row when `cascade` is `None` or when no
/// `AFFECTS_MOTION` rules exist on `id`.
#[inline]
pub(crate) fn resolve_motion_resources(
    store: &NodeStore,
    id: NodeId,
    cascade: Option<&StyleCascade<'_>>,
) -> (ResourceId, ResourceId) {
    if let Some(cascade) = cascade {
        const WORDS: usize = Motion::DESC.words();
        let mut buf = [0u32; WORDS];
        if cascade.resolve_table::<Motion>(store, id, &mut buf) {
            return (Motion::TRANSITIONS.get(&buf), Motion::ANIMATIONS.get(&buf));
        }
    }
    store
        .try_row::<Motion>(id)
        .map_or((ResourceId::NONE, ResourceId::NONE), |m| {
            (m.transitions(), m.animations())
        })
}

impl MotionDriver {
    pub(super) fn commit_impl(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        targets: TargetsOf<'_>,
        cascade: Option<&StyleCascade<'_>>,
    ) {
        let had_overrides = self.has_any_overrides() || !self.tracked.is_empty();
        if !changes.removed.is_empty() {
            self.retain_live(store);
        }
        for slot in [Motion::slot(), Responsive::slot()] {
            if let Some(tc) = changes.table(slot) {
                for &id in &tc.detached {
                    if !node_tracks_motion(store, id) {
                        self.untrack(id);
                    }
                }
            }
        }
        self.projection.after_commit(store, changes);
        for &id in &changes.created {
            let pose = store
                .try_row::<Motion>(id)
                .and_then(|m| store.resource::<StartingPose>(m.starting_pose()));
            if let Some(pose) = pose {
                self.tracked.insert(id);
                self.start_mount_entry(store, id, pose.pose(), targets);
            }
        }
        for &id in changes.created.iter().chain(changes.touched.iter()) {
            if node_tracks_motion(store, id) {
                if self.tracked.insert(id) {
                    self.last_target.entry(id).or_insert_with(|| targets_values(store, &targets(id)));
                }
                let (_, anim_res) = resolve_motion_resources(store, id, cascade);
                self.scroll_anims.sync_commit(store, id, self.preference);
                self.keyframes.sync_res(store, id, anim_res, self.preference);
                self.sync_presence(store, id, targets);
            } else if self.tracked.contains(&id) {
                self.untrack(id);
            }
        }
        if !self.keyframes.is_empty()
            && (!changes.resources_defined.is_empty() || !changes.resources_released.is_empty())
        {
            self.keyframes.sync_all(store, cascade, self.preference);
        }
        self.report_settled_exits();
        let resp_epoch = cascade.map_or(0, |c| c.responsive.responsive_epoch());
        let responsive_changed = cascade.is_some() && resp_epoch != self.last_responsive_epoch;
        if responsive_changed {
            self.last_responsive_epoch = resp_epoch;
        }
        if changes.suppress_transitions {
            self.rect_glides.snap_all();
            self.projection.snap_all();
        }
        let total_res_changed =
            changes.resources_defined.len() + changes.resources_released.len();
        let global_refresh = changes.tokens_changed || changes.suppress_transitions;
        if self.tracked.is_empty()
            || (!global_refresh
                && !responsive_changed
                && changes.created.is_empty()
                && changes.touched.is_empty()
                && total_res_changed == 0)
        {
            if had_overrides || self.has_any_overrides() {
                self.bump_override_epoch();
            }
            return;
        }
        self.bump_override_epoch();
        self.changed.clear();
        self.changed.extend(changes.created.iter().chain(changes.touched.iter()).copied());
        let mut ids = std::mem::take(&mut self.scratch);
        ids.clear();
        if global_refresh {
            ids.extend(self.tracked.iter().copied());
        } else if total_res_changed > 0 {
            let res_set = (total_res_changed > 4).then(|| {
                let mut set = HashSet::default();
                set.reserve(total_res_changed);
                set.extend(changes.resources_defined.iter().copied());
                set.extend(changes.resources_released.iter().copied());
                set
            });
            let res_changed = |rid: ResourceId| -> bool {
                if rid.is_none() {
                    return false;
                }
                if let Some(ref set) = res_set {
                    set.contains(&rid)
                } else {
                    changes.resources_defined.contains(&rid)
                        || changes.resources_released.contains(&rid)
                }
            };
            ids.extend(self.tracked.iter().copied().filter(|&id| {
                self.affected(store, id)
                    || Self::affected_by_resource(store, id, &res_changed)
                    || (responsive_changed && has_responsive_motion_style_rules(store, id))
            }));
        } else {
            ids.extend(self.tracked.iter().copied().filter(|&id| {
                self.affected(store, id)
                    || (responsive_changed && has_responsive_motion_style_rules(store, id))
            }));
        }
        for &id in &ids {
            let (trans_res, anim_res) = resolve_motion_resources(store, id, cascade);
            if changes.suppress_transitions {
                let next = self.exits.apply(id, targets_values(store, &targets(id)));
                self.last_target.insert(id, next);
                self.active.remove(&id);
            } else {
                self.sync(store, id, targets, trans_res);
            }
            self.keyframes.sync_res(store, id, anim_res, self.preference);
            self.scroll_anims.sync_commit(store, id, self.preference);
        }
        self.scratch = ids;
    }

    pub(super) fn sync_nodes_impl(
        &mut self,
        store: &NodeStore,
        dirty: &[NodeId],
        targets: TargetsOf<'_>,
        cascade: Option<&StyleCascade<'_>>,
    ) {
        let mut synced = false;
        for &id in dirty {
            if self.tracked.contains(&id) && store.is_live(id) {
                let (trans_res, anim_res) = resolve_motion_resources(store, id, cascade);
                self.sync(store, id, targets, trans_res);
                self.keyframes.sync_res(store, id, anim_res, self.preference);
                synced = true;
            }
        }
        if synced {
            self.bump_override_epoch();
        }
    }
}
