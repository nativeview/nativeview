//! Live publish-time / animated overrides one hit test consults ([`HitOverrides`]), so hits land
//! where hosts painted: animated transforms and rects, paint-time top-layer promotion
//! (`OVERRIDE_TOP_LAYER_PROMOTE`), and clip overrides (`OVERRIDE_CLIP_RECT`).

use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_engine::LayoutRect;
use nativeview_store::NodeId;
use nativeview_tables::BoxShape;
use nativeview_tables::tables::BlendMode;
use nativeview_tables::transform::Transform2D;

use super::super::stacking::StackingOverrides;

/// Process-unique source identity for [`HitOverrides::overrides_epoch`].
///
/// [`Self::EMPTY`] (`0`) is reserved for guaranteed-empty no-op override providers; every
/// stateful provider allocates a distinct id via [`Self::next`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct HitOverrideSourceId(u64);

/// Monotonic allocator backing [`HitOverrideSourceId::next`]; starts at `1` so `0` stays reserved
/// for [`HitOverrideSourceId::EMPTY`].
static NEXT_HIT_OVERRIDE_SOURCE_ID: AtomicU64 = AtomicU64::new(1);

impl HitOverrideSourceId {
    /// Reserved source id for guaranteed-empty no-op override providers (e.g. `NoFrameHooks`).
    pub const EMPTY: Self = Self(0);

    /// Allocates a process-unique source identifier for [`HitOverrides::overrides_epoch`].
    #[inline]
    pub fn next() -> Self {
        Self(NEXT_HIT_OVERRIDE_SOURCE_ID.fetch_add(1, Ordering::Relaxed))
    }

    /// Raw `u64` identifier.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Live overrides a hit test layers over the laid-out scene. Every method defaults to "no
/// override", so implementors only supply the channels they drive.
pub trait HitOverrides {
    /// Ignore this subtree, including descendants with explicit pointer events.
    fn is_inert(&self, _node: NodeId) -> bool { false }

    /// `true` while any node's layout rect is overridden: static scroll-band culling is skipped
    /// so gliding nodes never fall outside their static band.
    #[inline]
    fn has_rect_overrides(&self) -> bool {
        false
    }

    /// Effective transform of `id` given its committed `base`.
    #[inline]
    fn resolve_transform(&self, _id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        base
    }

    /// Effective layout rect of `id` given its canonical `base`.
    #[inline]
    fn resolve_rect(&self, _id: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        base
    }

    /// Viewport-space rect promoted `id` is placed at directly (its own `OVERRIDE_RECT`); `None`
    /// keeps it at its layout box carried by its ancestors' offsets
    /// ([`super::super::LaidOutScene::promoted_box`]).
    #[inline]
    fn promoted_rect(&self, _id: NodeId) -> Option<LayoutRect> {
        None
    }

    /// Live clip of `id` as `(rect in its own border-box space, corner radius)`, replacing any
    /// authored `clip-path`. Non-finite values are ignored.
    #[inline]
    fn resolve_clip_rect(&self, _id: NodeId) -> Option<(LayoutRect, f32)> {
        None
    }

    /// Effective `mix-blend-mode` of `id` given its committed `base`.
    #[inline]
    fn resolve_mix_blend_mode(&self, _id: NodeId, base: BlendMode) -> BlendMode {
        base
    }

    /// `true` when an active override supplies a non-empty `mask-image` for `id`.
    #[inline]
    fn has_mask_image_override(&self, _id: NodeId) -> bool {
        false
    }

    /// Nodes promoted into the top layer, back to front (document order). Read only when the
    /// scene builds its own stacking plan; a caller-supplied plan already carries them.
    #[inline]
    fn promoted(&self) -> &[NodeId] {
        &[]
    }

    /// Optional `(source_id, epoch)` identifying the current stacking-relevant override state
    /// (transform identity/non-identity, clip overrides, and promoted nodes).
    ///
    /// When `Some(ep)` matches the last applied epoch cached on [`super::super::LaidOutScene`]
    /// (and the scene's stacking cache key matches), `hit_test_where_with_overrides` skips the
    /// `O(scopes + items)` `has_override_mismatch` scan in **O(1)**. Ad-hoc closures return `None`
    /// and safely fall back to `has_override_mismatch`.
    #[inline]
    fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> {
        None
    }
}

/// [`HitOverrides`] resolving only live transforms through a closure.
#[derive(Clone, Copy)]
pub struct TransformOverrides<F>(pub F);

impl<F: Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>> HitOverrides for TransformOverrides<F> {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        (self.0)(id, base)
    }
}

/// [`HitOverrides`] resolving live transforms through a closure paired with a caller-maintained
/// `(source_id, epoch)` (allocated via [`HitOverrideSourceId::next`]), enabling the O(1)
/// steady-state fast path in [`super::super::LaidOutScene::hit_test_where_with_overrides`].
#[derive(Clone, Copy)]
pub struct EpochTransformOverrides<F> {
    source_id: HitOverrideSourceId,
    epoch: u64,
    resolve: F,
}

impl<F> EpochTransformOverrides<F> {
    /// Creates an epoch-keyed transform override provider.
    #[inline]
    pub const fn new(source_id: HitOverrideSourceId, epoch: u64, resolve: F) -> Self {
        Self { source_id, epoch, resolve }
    }
}

impl<F: Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>> HitOverrides
    for EpochTransformOverrides<F>
{
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        (self.resolve)(id, base)
    }

    #[inline]
    fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> {
        Some((self.source_id, self.epoch))
    }
}

impl<O: HitOverrides + ?Sized> HitOverrides for &O {
    fn is_inert(&self, node: NodeId) -> bool { (**self).is_inert(node) }
    #[inline]
    fn has_rect_overrides(&self) -> bool {
        (**self).has_rect_overrides()
    }
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        (**self).resolve_transform(id, base)
    }
    #[inline]
    fn resolve_rect(&self, id: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        (**self).resolve_rect(id, base)
    }
    #[inline]
    fn promoted_rect(&self, id: NodeId) -> Option<LayoutRect> {
        (**self).promoted_rect(id)
    }
    #[inline]
    fn resolve_clip_rect(&self, id: NodeId) -> Option<(LayoutRect, f32)> {
        (**self).resolve_clip_rect(id)
    }
    #[inline]
    fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        (**self).resolve_mix_blend_mode(id, base)
    }
    #[inline]
    fn has_mask_image_override(&self, id: NodeId) -> bool {
        (**self).has_mask_image_override(id)
    }
    #[inline]
    fn promoted(&self) -> &[NodeId] {
        (**self).promoted()
    }
    #[inline]
    fn overrides_epoch(&self) -> Option<(HitOverrideSourceId, u64)> {
        (**self).overrides_epoch()
    }
}

/// The sanitized clip override of `id` under `ov` as a clip shape for a `width x height` box.
#[inline]
pub(crate) fn clip_override_shape<O: HitOverrides + ?Sized>(
    ov: &O,
    id: NodeId,
    width: f32,
    height: f32,
) -> Option<BoxShape> {
    let (r, radius) = ov.resolve_clip_rect(id).and_then(|(r, radius)| r.sanitized_clip(radius))?;
    Some(BoxShape::inset_rect(r.x, r.y, r.width, r.height, radius, width, height))
}

/// [`StackingOverrides`] view of [`HitOverrides`] for plans the scene builds itself.
pub(crate) struct HitStackingOverrides<'a, O: ?Sized>(pub(crate) &'a O);

impl<O: HitOverrides + ?Sized> StackingOverrides for HitStackingOverrides<'_, O> {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        self.0.resolve_transform(id, base)
    }

    #[inline]
    fn clip_override(&self, id: NodeId) -> Option<(LayoutRect, f32)> {
        self.0.resolve_clip_rect(id)
    }

    #[inline]
    fn resolve_mix_blend_mode(&self, id: NodeId, base: BlendMode) -> BlendMode {
        self.0.resolve_mix_blend_mode(id, base)
    }

    #[inline]
    fn has_mask_image_override(&self, id: NodeId) -> bool {
        self.0.has_mask_image_override(id)
    }
}
