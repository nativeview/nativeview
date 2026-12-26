//! Commit, interaction-sync, frame-step, and reduced-motion reconciliation for [`MotionDriver`],
//! delegating all channel/keyframe/presence/rect/scroll/projection state to
//! [`crate::DeclarativeMotionTickHook`].

use nativeview_abi::hash::HashSet;
use nativeview_compositor::{StyleCascade, TargetsOf};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, ResourceId};
use nativeview_tables::tables::{Responsive, Transform, Typography};

use crate::{Motion, MotionPreference};

use super::source::{has_responsive_motion_style_rules, node_tracks_motion, CompositorSource};
use super::MotionDriver;

impl MotionDriver {
    pub(super) fn record_scroll_cleared(&mut self, id: NodeId, (comp, paint): (bool, bool)) {
        if comp { self.pending_scroll_comp.push(id); }
        if paint { self.pending_scroll_paint.push(id); }
    }

    /// Drains projection dirty/settled events into `composite_dirty` / `paint_dirty` (or marks
    /// `needs_full_sync` when `dirty_lists` is `None`). Returns whether any pose changed.
    pub(super) fn drain_projection(
        &mut self,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
        force_full_sync_on_any: bool,
    ) -> bool {
        let proj = self.inner.projection_mut();
        let mut any = false;
        let promoted = proj.drain_changed(|id| {
            any = true;
            if let Some(out) = composite_dirty.as_deref_mut() { out.push(id); }
            if let Some(out) = paint_dirty.as_deref_mut() { out.push(id); }
        });
        proj.drain_settled(|_| {});
        self.needs_full_sync |= promoted || (force_full_sync_on_any && any);
        any || promoted
    }

    fn affected(&self, store: &NodeStore, id: NodeId) -> bool {
        let mut cur = Some(id);
        while let Some(n) = cur {
            if self.changed.contains(&n) {
                return true;
            }
            cur = store.parent(n);
        }
        false
    }

    fn affected_by_resource(
        store: &NodeStore,
        id: NodeId,
        res_changed: &impl Fn(ResourceId) -> bool,
    ) -> bool {
        if store.try_row::<Motion>(id).is_some_and(|m| {
            res_changed(m.transitions())
                || res_changed(m.scroll_animations())
                || res_changed(m.animations())
        }) {
            return true;
        }
        let mut cur = Some(id);
        while let Some(n) = cur {
            if store.try_row::<Responsive>(n).is_some_and(|r| res_changed(r.style_rules())) {
                return true;
            }
            cur = store.parent(n);
        }
        false
    }

    pub(super) fn commit_impl(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        targets: TargetsOf<'_>,
        cascade: Option<&StyleCascade<'_>>,
    ) {
        let src = CompositorSource { store, targets, cascade };
        let had_overrides = self.has_any_overrides() || self.inner.has_tracked();

        if !changes.removed.is_empty() {
            self.inner.retain_live(&src);
            self.rect_descendants.retain_live(store);
        }
        for slot in [Motion::slot(), Responsive::slot()] {
            if let Some(tc) = changes.table(slot) {
                for &id in &tc.detached {
                    if !node_tracks_motion(store, id) {
                        let cleared = self.inner.untrack_direct(id);
                        self.record_scroll_cleared(id, cleared);
                        self.rect_descendants.clear_glider(id);
                    } else if let Some(idx) = self.inner.slot_index_of(id)
                        && self.inner.sync_anchor_metadata(&src, idx)
                    {
                        self.rect_descendants.clear_glider(id);
                    }
                }
            }
        }

        let motion_det = changes.table(Motion::slot()).map_or(&[][..], |t| t.detached.as_slice());
        self.inner.projection_mut().on_commit(store, &changes.created, &changes.touched, &changes.removed, motion_det);
        self.drain_projection(None, None, true);

        let total_res_changed = changes.resources_defined.len() + changes.resources_released.len();
        if total_res_changed > 0 {
            if self.inner.has_scroll_anims() {
                self.inner.refresh_all_scroll_specs(&src);
            }
            if self.inner.has_keyframes() {
                let pending = &mut self.pending_kf_dirty;
                self.inner.refresh_all_keyframes_with(&src, |id, mask| pending.push((id, mask)));
            }
        }

        for &id in &changes.created {
            if let Some(idx) = self.inner.ensure_tracked(&src, id) {
                self.inner.sync_scroll_origin_direct(store, idx);
                self.inner.start_mount_entry(&src, idx);
                self.inner.sync_presence(&src, idx);
            }
        }
        for &id in &changes.touched {
            if node_tracks_motion(store, id) {
                if let Some(idx) = self.inner.slot_index_of(id) {
                    if self.inner.sync_anchor_metadata(&src, idx) {
                        self.rect_descendants.clear_glider(id);
                    }
                    let cleared = self.inner.sync_scroll_metadata(&src, idx);
                    self.record_scroll_cleared(id, cleared);
                    self.inner.sync_scroll_origin_direct(store, idx);
                    let kf_dirty = self.inner.sync_keyframes(&src, idx);
                    if total_res_changed > 0 && !kf_dirty.is_empty() {
                        self.pending_kf_dirty.push((id, kf_dirty));
                    }
                    self.inner.sync_presence(&src, idx);
                } else if let Some(idx) = self.inner.ensure_tracked(&src, id) {
                    self.inner.sync_scroll_origin_direct(store, idx);
                    self.inner.sync_presence(&src, idx);
                }
            } else if self.inner.slot_index_of(id).is_some() {
                let cleared = self.inner.untrack_direct(id);
                self.record_scroll_cleared(id, cleared);
                self.rect_descendants.clear_glider(id);
            }
        }

        let resp_epoch = cascade.map_or(0, |c| c.responsive.responsive_epoch());
        let responsive_changed = cascade.is_some() && resp_epoch != self.last_responsive_epoch;
        if responsive_changed {
            self.last_responsive_epoch = resp_epoch;
        }
        if changes.suppress_transitions {
            self.inner.snap_all_rects_direct();
            self.rect_descendants.snap_all();
            if self.inner.projection_mut().snap_all() {
                self.drain_projection(None, None, true);
            }
        }

        let detached_visual = [Transform::slot(), Typography::slot()]
            .into_iter()
            .any(|s| changes.table(s).is_some_and(|tc| !tc.detached.is_empty()));
        let global_refresh = changes.tokens_changed || changes.suppress_transitions;
        if !self.inner.has_tracked()
            || (!global_refresh
                && !responsive_changed
                && !detached_visual
                && changes.created.is_empty()
                && changes.touched.is_empty()
                && total_res_changed == 0)
        {
            self.inner.clear_all_just_started();
            if had_overrides || self.has_any_overrides() {
                self.bump_override_epoch();
            }
            return;
        }

        self.bump_override_epoch();
        self.changed.clear();
        self.changed.extend(changes.created.iter().chain(changes.touched.iter()).copied());
        for slot in [Transform::slot(), Typography::slot()] {
            if let Some(tc) = changes.table(slot) {
                self.changed.extend(tc.detached.iter().copied());
            }
        }

        let res_set = (total_res_changed > 4).then(|| {
            let mut set = HashSet::default();
            set.reserve(total_res_changed);
            set.extend(changes.resources_defined.iter().copied());
            set.extend(changes.resources_released.iter().copied());
            set
        });
        let res_changed = |rid: ResourceId| -> bool {
            !rid.is_none()
                && match &res_set {
                    Some(set) => set.contains(&rid),
                    None => changes.resources_defined.contains(&rid) || changes.resources_released.contains(&rid),
                }
        };

        let mut ids = core::mem::take(&mut self.scratch);
        ids.clear();
        self.inner.for_each_tracked_id(|id| {
            let hit = global_refresh
                || self.affected(store, id)
                || (total_res_changed > 0 && Self::affected_by_resource(store, id, &res_changed))
                || (responsive_changed && has_responsive_motion_style_rules(store, id));
            if hit {
                ids.push(id);
            }
        });

        let res_or_responsive = total_res_changed > 0 || responsive_changed;
        for &id in &ids {
            if let Some(idx) = self.inner.slot_index_of(id) {
                self.inner.sync_or_snap_node(&src, idx, changes.suppress_transitions);
                if res_or_responsive {
                    if self.inner.sync_anchor_metadata(&src, idx) {
                        self.rect_descendants.clear_glider(id);
                    }
                    let kf_dirty = self.inner.sync_keyframes(&src, idx);
                    if !kf_dirty.is_empty() {
                        self.pending_kf_dirty.push((id, kf_dirty));
                    }
                }
                if detached_visual {
                    self.inner.sync_scroll_origin_direct(store, idx);
                }
            }
        }
        self.scratch = ids;
        self.inner.clear_all_just_started();
    }

    pub(super) fn sync_nodes_impl(
        &mut self,
        store: &NodeStore,
        dirty: &[NodeId],
        targets: TargetsOf<'_>,
        cascade: Option<&StyleCascade<'_>>,
    ) {
        let src = CompositorSource { store, targets, cascade };
        let mut synced = false;
        for &id in dirty {
            if store.is_live(id) && let Some(idx) = self.inner.slot_index_of(id) {
                self.inner.sync_or_snap_node(&src, idx, false);
                if self.inner.sync_anchor_metadata(&src, idx) {
                    self.rect_descendants.clear_glider(id);
                }
                let _ = self.inner.sync_keyframes(&src, idx);
                synced = true;
            }
        }
        if synced {
            self.inner.clear_all_just_started();
            self.bump_override_epoch();
        }
    }

    pub(super) fn step_all_collecting(
        &mut self,
        dt_s: f32,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
    ) -> bool {
        let dt_s = self.inner.scale_dt(dt_s);
        let mut rect_events = core::mem::take(&mut self.scratch);
        let mut settled_rects = core::mem::take(&mut self.settled_scratch);
        rect_events.clear();
        settled_rects.clear();
        let mut changed = self.inner.step_slots_direct(
            dt_s,
            composite_dirty.as_deref_mut(),
            paint_dirty.as_deref_mut(),
            |id, moved, settled| {
                if settled { settled_rects.push(id); } else if moved { rect_events.push(id); }
            },
        );
        for &id in &rect_events {
            self.rect_descendants.on_step(id, true, false, self.inner.active_rect_delta(id));
        }
        for &id in &settled_rects {
            self.rect_descendants.on_step(id, false, true, None);
        }
        self.scratch = rect_events;
        self.settled_scratch = settled_rects;

        let proj = self.inner.projection_mut();
        let mut proj_changed = !proj.needs_layout() && proj.match_revealed();
        proj_changed |= self.projection_handle.apply_to(proj);
        proj_changed |= proj.tick(dt_s);
        changed |= proj_changed | self.drain_projection(composite_dirty, paint_dirty, false);
        changed
    }

    pub(super) fn set_reduce_animations_impl(
        &mut self,
        reduced: bool,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
    ) -> bool {
        let pref = MotionPreference::from_reduced_motion(reduced);
        if self.inner.preference() == pref {
            return false;
        }
        self.inner.set_preference_direct(reduced);
        let mut changed = self.inner.set_preference_scroll_and_keyframes_direct(
            pref,
            composite_dirty.as_deref_mut(),
            paint_dirty.as_deref_mut(),
        );
        self.inner.projection_mut().set_preference(pref);
        changed |= self.drain_projection(None, None, true);
        if pref.is_reduced() {
            changed |= self.step_all_collecting(0.0, composite_dirty, paint_dirty);
        }
        if changed {
            self.bump_override_epoch();
        }
        changed
    }
}
