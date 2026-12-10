//! Live publish-time / animated overrides one hit test consults ([`HitOverrides`]), so hits land
//! where hosts painted: animated transforms and rects, paint-time top-layer promotion
//! (`OVERRIDE_TOP_LAYER_PROMOTE`), and clip overrides (`OVERRIDE_CLIP_RECT`).

use nativeview_engine::LayoutRect;
use nativeview_store::NodeId;
use nativeview_tables::clip::ClipShape;
use nativeview_tables::transform::Transform2D;

use super::super::stacking::StackingOverrides;

/// Live overrides a hit test layers over the laid-out scene. Every method defaults to "no
/// override", so implementors only supply the channels they drive.
pub trait HitOverrides {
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

    /// Nodes promoted into the top layer, back to front (document order). Read only when the
    /// scene builds its own stacking plan; a caller-supplied plan already carries them.
    #[inline]
    fn promoted(&self) -> &[NodeId] {
        &[]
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

impl<O: HitOverrides + ?Sized> HitOverrides for &O {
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
    fn promoted(&self) -> &[NodeId] {
        (**self).promoted()
    }
}

/// The sanitized clip override of `id` under `ov` as a clip shape for a `width x height` box.
#[inline]
pub(crate) fn clip_override_shape<O: HitOverrides + ?Sized>(
    ov: &O,
    id: NodeId,
    width: f32,
    height: f32,
) -> Option<ClipShape> {
    let (r, radius) = ov.resolve_clip_rect(id).and_then(|(r, radius)| r.sanitized_clip(radius))?;
    Some(ClipShape::inset_rect(r.x, r.y, r.width, r.height, radius, width, height))
}

/// [`StackingOverrides`] view of [`HitOverrides`] for plans the scene builds itself.
pub(crate) struct HitStackingOverrides<'a, O: ?Sized>(pub(crate) &'a O);

impl<O: HitOverrides + ?Sized> StackingOverrides for HitStackingOverrides<'_, O> {
    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        self.0.resolve_transform(id, base)
    }

    #[inline]
    fn has_clip_override(&self, id: NodeId) -> bool {
        self.0
            .resolve_clip_rect(id)
            .is_some_and(|(r, radius)| r.sanitized_clip(radius).is_some())
    }
}
