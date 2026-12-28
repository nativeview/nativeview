//! [`MotionValueHook`]: thin [`CompositorFrameHook`] adapter over [`MotionValueTickHook`] and
//! [`MotionValueArena`], painting bound channels straight from the arena with zero `NodeStore`
//! commits and zero steady-state allocations.

use nativeview_abi::{push_unique, NvParamOverride};
use nativeview_compositor::{CompositorFrameHook, TargetsOf};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::{finalize_param_overrides_vec, param_overrides_slice_of, FrameTickHook};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::transform::Transform2D;

use crate::value::{route_dirty_tier, MotionChannel, MotionValueArena, MotionValueTickHook};
use crate::{MotionPreference, MotionValues};

#[inline]
fn refresh_param_snapshot(arena: &MotionValueArena, snapshot: &mut Vec<NvParamOverride>) {
    snapshot.clear();
    arena.for_each_param_override(|ov| snapshot.push(ov));
    finalize_param_overrides_vec(snapshot);
}

/// [`CompositorFrameHook`] advancing a [`MotionValues`] arena and overriding the painted properties of
/// bound nodes (`.motion_x(..)`, `.motion_opacity(..)`, `.motion_bg(..)`, `.motion_param(..)`, ...).
///
/// Register it after `MotionDriver`: the backend folds frame hooks in registration order, so bound
/// channels override the declarative transitions of the same property it is handed (and unbound
/// channels keep them).
pub struct MotionValueHook {
    inner: MotionValueTickHook,
    /// Binding changes a commit's scene sync did not repaint, routed on the next frame.
    carry: Vec<(NodeId, MotionChannel)>,
    /// Parameter binding changes a commit's scene sync did not repaint, routed on the next frame.
    param_carry: Vec<NodeId>,
    /// Finalized active [`NvParamOverride`] snapshot refreshed in place (0 allocs warm).
    param_snapshot: Vec<NvParamOverride>,
    /// Nodes whose parameter overrides changed or settled since the last `take_param_dirty`.
    param_dirty: Vec<NodeId>,
    /// Sorted scratch copy of a commit's created nodes.
    created: Vec<NodeId>,
}

impl MotionValueHook {
    /// Creates a hook painting `values`.
    pub fn new(values: MotionValues) -> Self {
        let mut param_snapshot = Vec::new();
        values.with_arena_ref(|a| {
            if !a.param_bindings().is_empty() {
                refresh_param_snapshot(a, &mut param_snapshot);
            }
        });
        Self {
            inner: MotionValueTickHook::new(values),
            carry: Vec::new(),
            param_carry: Vec::new(),
            param_snapshot,
            param_dirty: Vec::new(),
            created: Vec::new(),
        }
    }

    /// The painted arena.
    #[inline]
    pub const fn values(&self) -> MotionValues {
        self.inner.values()
    }
}

impl CompositorFrameHook for MotionValueHook {
    fn register_tables(&self) {}

    /// Nodes created by this commit are painted with their bound values by the commit's own scene
    /// sync; every other pending binding change is carried to the next frame.
    fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, _targets: TargetsOf<'_>) {
        self.created.clear();
        self.created.extend_from_slice(&changes.created);
        self.created.sort_unstable();
        let values = self.inner.values();
        let (created, carry, param_carry, param_snapshot) = (
            &self.created,
            &mut self.carry,
            &mut self.param_carry,
            &mut self.param_snapshot,
        );
        values.with_arena(|a| {
            if !changes.removed.is_empty() {
                a.retain_bound_nodes(|n| store.is_live(n));
            }
            if !a.has_pending_publish() {
                return;
            }
            a.take_publish_dirty();
            let mut param_touched = false;
            a.drain_changed_all(
                |node, channel| {
                    if store.is_live(node) && created.binary_search(&node).is_err() {
                        carry.push((node, channel));
                    }
                },
                |node, _| {
                    param_touched = true;
                    if store.is_live(node) && created.binary_search(&node).is_err() {
                        push_unique(param_carry, node);
                    }
                },
            );
            a.drain_released_with(|node, channel| {
                if store.is_live(node) && created.binary_search(&node).is_err() {
                    carry.push((node, channel));
                }
            });
            a.drain_released_params_with(|node, _| {
                param_touched = true;
                if store.is_live(node) && created.binary_search(&node).is_err() {
                    push_unique(param_carry, node);
                }
            });
            if param_touched || (!a.param_bindings().is_empty() && param_snapshot.is_empty()) {
                refresh_param_snapshot(a, param_snapshot);
            }
        });
    }

    fn sync_nodes(&mut self, _store: &NodeStore, _dirty: &[NodeId], _targets: TargetsOf<'_>) {}

    fn advance(&mut self, dt_s: f32) -> bool {
        let (mut composite, mut paint) = (Vec::new(), Vec::new());
        self.advance_collecting(dt_s, &mut composite, &mut paint)
    }

    fn advance_collecting(
        &mut self,
        dt_s: f32,
        composite: &mut Vec<NodeId>,
        paint: &mut Vec<NodeId>,
    ) -> bool {
        let before = composite.len() + paint.len();
        let param_before = self.param_dirty.len();
        for (node, channel) in self.carry.drain(..) {
            route_dirty_tier(channel, node, composite, paint);
        }
        for node in self.param_carry.drain(..) {
            push_unique(&mut self.param_dirty, node);
        }
        let param_dirty = &mut self.param_dirty;
        let param_snapshot = &mut self.param_snapshot;
        let _ = self.inner.tick_and_run_completions(
            dt_s,
            |_| {},
            |a| {
                let before_drain = param_dirty.len();
                a.drain_dirty_tiers_with_params(composite, paint, param_dirty);
                if param_dirty.len() > before_drain
                    || (!a.param_bindings().is_empty() && param_snapshot.is_empty())
                {
                    refresh_param_snapshot(a, param_snapshot);
                }
            },
        );
        composite.len() + paint.len() > before || self.param_dirty.len() > param_before
    }

    fn needs_next_frame(&self) -> bool {
        !self.carry.is_empty()
            || !self.param_carry.is_empty()
            || self
                .values()
                .with_arena_ref(|a| a.needs_frame() || a.has_pending_publish())
    }

    fn set_reduce_animations(&mut self, reduced: bool) -> bool {
        let values = self.inner.values();
        let param_snapshot = &mut self.param_snapshot;
        values.with_arena(|a| {
            a.set_preference(MotionPreference::from_reduced_motion(reduced));
            if !a.param_bindings().is_empty() || !param_snapshot.is_empty() {
                refresh_param_snapshot(a, param_snapshot);
            }
            a.has_pending_publish()
        })
    }

    fn set_reduce_animations_collecting(
        &mut self,
        _store: &NodeStore,
        reduced: bool,
        composite: &mut Vec<NodeId>,
        paint: &mut Vec<NodeId>,
    ) -> bool {
        let before = composite.len() + paint.len();
        let param_before = self.param_dirty.len();
        let values = self.inner.values();
        let (param_dirty, param_snapshot) = (&mut self.param_dirty, &mut self.param_snapshot);
        values.with_arena(|a| {
            a.set_preference(MotionPreference::from_reduced_motion(reduced));
            a.drain_dirty_tiers_with_params(composite, paint, param_dirty);
            if param_dirty.len() > param_before
                || (!a.param_bindings().is_empty() && param_snapshot.is_empty())
            {
                refresh_param_snapshot(a, param_snapshot);
            }
        });
        composite.len() + paint.len() > before || self.param_dirty.len() > param_before
    }

    fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        self.values().with_arena_ref(|a| a.apply_visual(node, style));
    }

    fn overrides_text_color(&self, node: NodeId) -> bool {
        self.values().with_arena_ref(|a| a.overrides_text_color(node))
    }

    fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        self.values()
            .with_arena_ref(|a| a.resolve_transform(node, target))
    }

    #[inline]
    fn param_overrides(&self, node: NodeId) -> &[NvParamOverride] {
        param_overrides_slice_of(&self.param_snapshot, node)
    }

    #[inline]
    fn has_param_overrides(&self) -> bool {
        !self.param_snapshot.is_empty()
    }

    fn collect_all_param_overrides(&self, out: &mut Vec<NvParamOverride>) {
        out.extend_from_slice(&self.param_snapshot);
    }

    fn take_param_dirty(&mut self, out: &mut Vec<NodeId>) {
        out.append(&mut self.param_dirty);
    }

    fn overrides_epoch(&self) -> Option<u64> {
        Some(self.values().with_arena_ref(MotionValueArena::override_epoch))
    }

    fn reset(&mut self) {
        self.carry.clear();
        self.param_carry.clear();
        self.param_snapshot.clear();
        self.param_dirty.clear();
        self.inner.on_scene_reset();
    }
}
