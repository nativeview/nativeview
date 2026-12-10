//! [`MotionValueSkiaHook`]: plays a [`MotionValues`] arena on the Skia backend, painting bound
//! channels straight from the arena (no `NodeStore` commits, no reactive re-renders).

use nativeview_backend_skia::{SkiaFrameHook, TargetsOf};
use nativeview_motion::value::{CompletionCallback, MotionChannel, MotionValueArena};
use nativeview_motion::{MotionPreference, MotionValues};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::snapshots::VisualSnapshot;
use nativeview_tables::transform::Transform2D;

/// `SkiaFrameHook` advancing a [`MotionValues`] arena and overriding the painted properties of
/// bound nodes (`.motion_x(..)`, `.motion_opacity(..)`, `.motion_bg(..)`, ...).
///
/// Register it next to `MotionDriver`; bound channels win over declarative transitions of the
/// same property because this hook overrides the values it is handed.
pub struct MotionValueSkiaHook {
    values: MotionValues,
    completions: Vec<(CompletionCallback, bool)>,
}

impl MotionValueSkiaHook {
    /// Creates a hook painting `values`.
    pub fn new(values: MotionValues) -> Self {
        Self {
            values,
            completions: Vec::with_capacity(16),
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

impl SkiaFrameHook for MotionValueSkiaHook {
    fn register_tables(&self) {}

    fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, _targets: TargetsOf<'_>) {
        if !changes.removed.is_empty() {
            self.values.with_arena(|a| a.retain_bound_nodes(|n| store.is_live(n)));
        }
    }

    fn sync_nodes(&mut self, _store: &NodeStore, _dirty: &[NodeId], _targets: TargetsOf<'_>) {}

    fn advance(&mut self, dt_s: f32) -> bool {
        let (mut composite, mut paint) = (Vec::new(), Vec::new());
        self.advance_collecting(dt_s, &mut composite, &mut paint)
    }

    fn advance_collecting(&mut self, dt_s: f32, composite: &mut Vec<NodeId>, paint: &mut Vec<NodeId>) -> bool {
        let before = composite.len() + paint.len();
        self.values.tick_collecting(dt_s, &mut self.completions, |_| {});
        self.values.with_arena(|a| {
            a.take_publish_dirty();
            a.drain_changed(|node, channel| route(channel, node, composite, paint));
            a.drain_released_with(|node, channel| route(channel, node, composite, paint));
        });
        MotionValues::run_completions(&mut self.completions);
        composite.len() + paint.len() > before
    }

    fn needs_next_frame(&self) -> bool {
        self.values.with_arena_ref(|a| a.needs_frame() || a.has_pending_publish())
    }

    fn set_reduce_animations(&mut self, reduced: bool) -> bool {
        self.values.with_arena(|a| {
            a.set_preference(MotionPreference::from_reduced_motion(reduced));
            a.has_pending_publish()
        })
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

    fn reset(&mut self) {
        self.values.with_arena(|a| a.retain_bound_nodes(|_| false));
    }
}

fn apply_visual(arena: &MotionValueArena, node: NodeId, style: &mut VisualSnapshot) {
    for b in arena.bindings_of(node) {
        let id = nativeview_motion::value::MotionValueId(b.value);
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
        let v = arena.value(nativeview_motion::value::MotionValueId(b.value));
        match b.channel {
            MotionChannel::TranslateX => tf.translate_x = v,
            MotionChannel::TranslateY => tf.translate_y = v,
            MotionChannel::ScaleX => tf.scale_x = v,
            MotionChannel::ScaleY => tf.scale_y = v,
            MotionChannel::RotateDeg => tf.rotate_deg = v,
            _ => {}
        }
    }
    Some(tf)
}
