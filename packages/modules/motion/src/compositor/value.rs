//! [`MotionValueHook`]: thin [`CompositorFrameHook`] adapter over [`MotionValueTickHook`] and
//! [`MotionValueArena`], painting bound channels straight from the arena with zero `NodeStore`
//! commits and zero steady-state allocations.

use nativeview_compositor::{CompositorFrameHook, TargetsOf};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::FrameTickHook;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::transform::Transform2D;

use crate::value::{route_dirty_tier, MotionChannel, MotionValueArena, MotionValueTickHook};
use crate::{MotionPreference, MotionValues};

/// [`CompositorFrameHook`] advancing a [`MotionValues`] arena and overriding the painted properties of
/// bound nodes (`.motion_x(..)`, `.motion_opacity(..)`, `.motion_bg(..)`, ...).
///
/// Register it after `MotionDriver`: the backend folds frame hooks in registration order, so bound
/// channels override the declarative transitions of the same property it is handed (and unbound
/// channels keep them).
pub struct MotionValueHook {
    inner: MotionValueTickHook,
    /// Binding changes a commit's scene sync did not repaint, routed on the next frame.
    carry: Vec<(NodeId, MotionChannel)>,
    /// Sorted scratch copy of a commit's created nodes.
    created: Vec<NodeId>,
}

impl MotionValueHook {
    /// Creates a hook painting `values`.
    pub fn new(values: MotionValues) -> Self {
        Self {
            inner: MotionValueTickHook::new(values),
            carry: Vec::new(),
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
        let (created, carry) = (&self.created, &mut self.carry);
        values.with_arena(|a| {
            if !changes.removed.is_empty() {
                a.retain_bound_nodes(|n| store.is_live(n));
            }
            if !a.has_pending_publish() {
                return;
            }
            a.take_publish_dirty();
            let mut keep = |node: NodeId, channel| {
                if store.is_live(node) && created.binary_search(&node).is_err() {
                    carry.push((node, channel));
                }
            };
            a.drain_changed(&mut keep);
            a.drain_released_with(keep);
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
        for (node, channel) in self.carry.drain(..) {
            route_dirty_tier(channel, node, composite, paint);
        }
        let _ = self
            .inner
            .tick_and_run_completions(dt_s, |_| {}, |a| a.drain_dirty_tiers(composite, paint));
        composite.len() + paint.len() > before
    }

    fn needs_next_frame(&self) -> bool {
        !self.carry.is_empty()
            || self
                .values()
                .with_arena_ref(|a| a.needs_frame() || a.has_pending_publish())
    }

    fn set_reduce_animations(&mut self, reduced: bool) -> bool {
        self.values().with_arena(|a| {
            a.set_preference(MotionPreference::from_reduced_motion(reduced));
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
        self.values().with_arena(|a| {
            a.set_preference(MotionPreference::from_reduced_motion(reduced));
            a.drain_dirty_tiers(composite, paint);
        });
        composite.len() + paint.len() > before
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

    fn overrides_epoch(&self) -> Option<u64> {
        Some(self.values().with_arena_ref(MotionValueArena::override_epoch))
    }

    fn reset(&mut self) {
        self.carry.clear();
        self.inner.on_scene_reset();
    }
}
