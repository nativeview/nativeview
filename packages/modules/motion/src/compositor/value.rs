//! [`MotionValueHook`]: plays a [`MotionValues`] arena on the Skia backend, painting bound
//! channels straight from the arena (no `NodeStore` commits, no reactive re-renders).

use nativeview_compositor::{CompositorFrameHook, TargetsOf};
use crate::value::{CompletionCallback, MotionChannel, MotionValueArena};
use crate::{MotionPreference, MotionValues};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::transform::Transform2D;

/// [`CompositorFrameHook`] advancing a [`MotionValues`] arena and overriding the painted properties of
/// bound nodes (`.motion_x(..)`, `.motion_opacity(..)`, `.motion_bg(..)`, ...).
///
/// Register it after `MotionDriver`: the backend folds frame hooks in registration order, so bound
/// channels override the declarative transitions of the same property it is handed (and unbound
/// channels keep them).
pub struct MotionValueHook {
    values: MotionValues,
    completions: Vec<(CompletionCallback, bool)>,
    /// Binding changes a commit's scene sync did not repaint, routed on the next frame.
    carry: Vec<(NodeId, MotionChannel)>,
    /// Sorted scratch copy of a commit's created nodes.
    created: Vec<NodeId>,
}

impl MotionValueHook {
    /// Creates a hook painting `values`.
    pub fn new(values: MotionValues) -> Self {
        Self {
            values,
            completions: Vec::with_capacity(16),
            carry: Vec::new(),
            created: Vec::new(),
        }
    }

    /// The painted arena.
    #[inline]
    pub const fn values(&self) -> MotionValues {
        self.values
    }
}

/// Routes a changed channel to the compositor tier (transform/opacity) or the paint tier.
#[inline]
fn route(channel: MotionChannel, node: NodeId, composite: &mut Vec<NodeId>, paint: &mut Vec<NodeId>) {
    let list = if channel.is_transform() || channel == MotionChannel::Opacity { composite } else { paint };
    if list.last() != Some(&node) {
        list.push(node);
    }
}

/// Routes every changed and released binding of `arena` and clears its publish flag.
fn drain(arena: &mut MotionValueArena, composite: &mut Vec<NodeId>, paint: &mut Vec<NodeId>) {
    arena.take_publish_dirty();
    arena.drain_changed(|node, channel| route(channel, node, composite, paint));
    arena.drain_released_with(|node, channel| route(channel, node, composite, paint));
}

impl CompositorFrameHook for MotionValueHook {
    fn register_tables(&self) {}

    /// Nodes created by this commit are painted with their bound values by the commit's own scene
    /// sync; every other pending binding change is carried to the next frame.
    fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, _targets: TargetsOf<'_>) {
        self.created.clear();
        self.created.extend_from_slice(&changes.created);
        self.created.sort_unstable();
        let (created, carry) = (&self.created, &mut self.carry);
        self.values.with_arena(|a| {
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

    fn advance_collecting(&mut self, dt_s: f32, composite: &mut Vec<NodeId>, paint: &mut Vec<NodeId>) -> bool {
        let before = composite.len() + paint.len();
        for (node, channel) in self.carry.drain(..) {
            route(channel, node, composite, paint);
        }
        self.values.tick_collecting(dt_s, &mut self.completions, |_| {}, |a| drain(a, composite, paint));
        MotionValues::run_completions(&mut self.completions);
        composite.len() + paint.len() > before
    }

    fn needs_next_frame(&self) -> bool {
        !self.carry.is_empty() || self.values.with_arena_ref(|a| a.needs_frame() || a.has_pending_publish())
    }

    fn set_reduce_animations(&mut self, reduced: bool) -> bool {
        self.values.with_arena(|a| {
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
        self.values.with_arena(|a| {
            a.set_preference(MotionPreference::from_reduced_motion(reduced));
            drain(a, composite, paint);
        });
        composite.len() + paint.len() > before
    }

    fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        self.values.with_arena_ref(|a| apply_visual(a, node, style));
    }

    fn overrides_text_color(&self, node: NodeId) -> bool {
        self.values
            .with_arena_ref(|a| a.bindings_of(node).iter().any(|b| b.channel == MotionChannel::TextColor))
    }

    fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        self.values.with_arena_ref(|a| resolve_transform(a, node, target))
    }

    fn overrides_epoch(&self) -> Option<u64> {
        Some(self.values.with_arena_ref(MotionValueArena::override_epoch))
    }

    fn reset(&mut self) {
        self.carry.clear();
        self.values.with_arena(|a| a.retain_bound_nodes(|_| false));
    }
}

fn apply_visual(arena: &MotionValueArena, node: NodeId, style: &mut VisualSnapshot) {
    for b in arena.bindings_of(node) {
        let id = crate::value::MotionValueId(b.value);
        match b.channel {
            MotionChannel::Opacity => style.opacity = arena.value(id).clamp(0.0, 1.0),
            MotionChannel::BorderRadius => style.border_radius = arena.value(id).max(0.0),
            MotionChannel::Background => style.background = arena.color(id),
            MotionChannel::BorderColor => style.border_color = arena.color(id),
            MotionChannel::TextColor => style.text_color = arena.color(id),
            _ => {}
        }
    }
}

fn resolve_transform(arena: &MotionValueArena, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
    let bindings = arena.bindings_of(node);
    if !bindings.iter().any(|b| b.channel.is_transform()) {
        return target;
    }
    let mut tf = target.unwrap_or(Transform2D::IDENTITY);
    for b in bindings {
        let v = arena.value(crate::value::MotionValueId(b.value));
        match b.channel {
            MotionChannel::TranslateX => tf.translate_x = v,
            MotionChannel::TranslateY => tf.translate_y = v,
            MotionChannel::ScaleX => tf.scale_x = v,
            MotionChannel::ScaleY => tf.scale_y = v,
            MotionChannel::RotateDeg => tf.rotate_deg = v,
            MotionChannel::RotateX => tf.rotate_x = v,
            MotionChannel::RotateY => tf.rotate_y = v,
            MotionChannel::TranslateZ => tf.translate_z = v,
            MotionChannel::Perspective => tf.perspective = v.max(0.0),
            _ => {}
        }
    }
    Some(tf)
}
