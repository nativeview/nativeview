//! Unboxed fast-lane element operations ([`FastOp`], [`ElementOp`]) and per-node reactive
//! effect batching so $K$ reactive fast-lane props on one `Node` / `LeafNode` / `TextView` share
//! a single `EffectSlot` and a single `with_mount_cx` lookup per flush.

use nativeview_abi::ColorRgba;
use nativeview_reactive::{create_effect_with_payload_in_scope, ScopeId};
use nativeview_store::{Length, NodeId, Transaction};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, Display, MaintainVisibleContentPosition,
};
use nativeview_tables::transform::Transform2D;
use smallvec::SmallVec;

use crate::context::{with_mount_cx, MountCx};
use crate::modifier::AnyModifier;
use crate::prop::{OptProp, OptTextProp, Prop, TextProp};

/// Unboxed fast-lane `NodeStore` property operation stored directly inside [`super::ElementCore`]
/// without per-modifier `Box<dyn FnOnce>` allocation.
pub(crate) enum FastOp {
    F32(Prop<f32>, fn(&mut Transaction<'_>, NodeId, f32)),
    Color(Prop<ColorRgba>, fn(&mut Transaction<'_>, NodeId, ColorRgba)),
    Length(Prop<Length>, fn(&mut Transaction<'_>, NodeId, Length)),
    Display(Prop<Display>, fn(&mut Transaction<'_>, NodeId, Display)),
    Bool(Prop<bool>, fn(&mut Transaction<'_>, NodeId, bool)),
    Transform(Prop<Transform2D>, fn(&mut Transaction<'_>, NodeId, Transform2D)),
    AnchorSizeMatch(
        Prop<AnchorSizeMatch>,
        fn(&mut Transaction<'_>, NodeId, AnchorSizeMatch),
    ),
    AnchorPlacement(
        Prop<AnchorPlacement>,
        fn(&mut Transaction<'_>, NodeId, AnchorPlacement),
    ),
    OptI32(OptProp<i32>, fn(&mut Transaction<'_>, NodeId, Option<i32>)),
    OptMedia(
        OptProp<MediaQuery>,
        fn(&mut Transaction<'_>, NodeId, Option<MediaQuery>),
    ),
    OptMvcp(
        OptProp<MaintainVisibleContentPosition>,
        fn(&mut Transaction<'_>, NodeId, Option<MaintainVisibleContentPosition>),
    ),
    OptText(OptTextProp, fn(&mut Transaction<'_>, NodeId, Option<&str>)),
    Text(TextProp, fn(&mut Transaction<'_>, NodeId, &str)),
}

impl FastOp {
    /// Applies immediately onto `tx` when static (returning `None`), or returns `Some(self)` when
    /// reactive so the caller can batch it into a single per-node effect.
    #[inline]
    pub(crate) fn apply_if_static(self, tx: &mut Transaction<'_>, node: NodeId) -> Option<Self> {
        match self {
            Self::F32(Prop::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::Color(Prop::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::Length(Prop::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::Display(Prop::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::Bool(Prop::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::Transform(Prop::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::AnchorSizeMatch(Prop::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::AnchorPlacement(Prop::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::OptI32(OptProp::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::OptMedia(OptProp::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::OptMvcp(OptProp::Static(v), f) => {
                f(tx, node, v);
                None
            }
            Self::OptText(OptTextProp::Static(v), f) => {
                f(tx, node, v.as_deref());
                None
            }
            Self::Text(TextProp::Static(v), f) => {
                f(tx, node, v.as_ref());
                None
            }
            reactive => Some(reactive),
        }
    }

    /// Evaluates a reactive fast-lane op (subscribing the active effect) and writes to `tx`.
    #[inline]
    pub(crate) fn apply_reactive(&self, tx: &mut Transaction<'_>, node: NodeId) {
        match self {
            Self::F32(p, f) => {
                let v = p.with(|val| *val);
                f(tx, node, v);
            }
            Self::Color(p, f) => {
                let v = p.with(|val| *val);
                f(tx, node, v);
            }
            Self::Length(p, f) => {
                let v = p.with(|val| *val);
                f(tx, node, v);
            }
            Self::Display(p, f) => {
                let v = p.with(|val| *val);
                f(tx, node, v);
            }
            Self::Bool(p, f) => {
                let v = p.with(|val| *val);
                f(tx, node, v);
            }
            Self::Transform(p, f) => {
                let v = p.with(|val| *val);
                f(tx, node, v);
            }
            Self::AnchorSizeMatch(p, f) => {
                let v = p.with(|val| *val);
                f(tx, node, v);
            }
            Self::AnchorPlacement(p, f) => {
                let v = p.with(|val| *val);
                f(tx, node, v);
            }
            Self::OptI32(p, f) => {
                let v = p.with(|opt| opt.copied());
                f(tx, node, v);
            }
            Self::OptMedia(p, f) => {
                let v = p.with(|opt| opt.copied());
                f(tx, node, v);
            }
            Self::OptMvcp(p, f) => {
                let v = p.with(|opt| opt.copied());
                f(tx, node, v);
            }
            Self::OptText(p, f) => {
                p.with_str(|s| f(tx, node, s));
            }
            Self::Text(p, f) => {
                p.with_str(|s| f(tx, node, s));
            }
        }
    }
}

/// Ordered per-element operation stored in [`super::ElementCore`].
pub(crate) enum ElementOp {
    /// Unboxed static or reactive fast-lane property write.
    Fast(FastOp),
    /// Known effect-free modifier (event listeners, `NodeRef`) that never needs to split a
    /// pending reactive `FastOp` batch.
    StaticMod(AnyModifier),
    /// Arbitrary modifier (`.with(...)`, `.when(...)`, `.aria(...)`, `.global_key_target(...)`)
    /// that may register reactive effects; flushes any pending `FastOp` batch first to preserve
    /// exact left-to-right effect creation order.
    Mod(AnyModifier),
}

/// Inline buffer collecting reactive [`FastOp`]s during a single node mount.
pub(crate) type ReactiveFastBatch = SmallVec<[FastOp; 4]>;

/// Registers all pending reactive [`FastOp`]s in `batch` as a **single** `EffectSlot` in `scope`.
///
/// Uses a lean single-op closure when `batch.len() == 1`, and an exact-fit `Box<[FastOp]>` slice
/// when `batch.len() >= 2` so long-lived effect closures never capture a stack-sized `SmallVec`.
pub(crate) fn flush_reactive_fast_batch(
    batch: &mut ReactiveFastBatch,
    node: NodeId,
    scope: ScopeId,
) {
    if batch.is_empty() {
        return;
    }
    if batch.len() == 1 {
        let op = batch.pop().expect("len == 1");
        let _eid = create_effect_with_payload_in_scope(scope, move |payload| {
            let _ = with_mount_cx(payload, |cx| {
                if cx.tx.store().is_live(node) && !cx.scope_is_faulted() {
                    op.apply_reactive(&mut cx.tx, node);
                }
            });
        });
        #[cfg(feature = "devtools")]
        nativeview_reactive::devtools::bind_effect_node(_eid, node.raw());
        return;
    }
    let ops: Box<[FastOp]> = core::mem::take(batch).into_boxed_slice();
    let _eid = create_effect_with_payload_in_scope(scope, move |payload| {
        let _ = with_mount_cx(payload, |cx| {
            if !cx.tx.store().is_live(node) {
                return;
            }
            apply_fast_batch_cx(&ops, cx, node);
        });
    });
    #[cfg(feature = "devtools")]
    nativeview_reactive::devtools::bind_effect_node(_eid, node.raw());
}

/// Applies all ops in `batch` onto `cx.tx` for `node`, stopping early if a prior op faults the
/// current reactive scope.
#[inline]
pub(crate) fn apply_fast_batch_cx(batch: &[FastOp], cx: &mut MountCx<'_>, node: NodeId) {
    for op in batch {
        if cx.scope_is_faulted() {
            return;
        }
        op.apply_reactive(&mut cx.tx, node);
    }
}

#[cfg(test)]
mod tests {
    use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
    use nativeview_reactive::{LocalSignal, Signal};
    use nativeview_tables::transform::Transform2D;

    use crate::{LeafNode, Node, ReactiveSurface};

    #[test]
    fn probe_verifies_single_effect_for_5_reactive_and_zero_for_5_static() {
        let mut reactive = ReactiveSurface::new(SurfaceId::ROOT, || {
            let op = Signal::new(0.5f32);
            let bg = LocalSignal::new(ColorRgba::rgb(1, 2, 3));
            let rad = Signal::new(4.0f32);
            let tf = LocalSignal::new(Transform2D::IDENTITY);
            let z = LocalSignal::new(Some(1i32));
            Node::new()
                .opacity(op)
                .bg(bg)
                .border_radius(rad)
                .transform(tf)
                .z_index(z)
        });
        reactive.reconcile(FrameId(1));
        assert_eq!(reactive.probe().effects_run, 1);

        let mut static_surf = ReactiveSurface::new(SurfaceId::ROOT, || {
            LeafNode::new()
                .opacity(0.5)
                .bg(ColorRgba::rgb(1, 2, 3))
                .border_radius(4.0)
                .transform(Transform2D::IDENTITY)
                .z_index(Some(1))
        });
        static_surf.reconcile(FrameId(1));
        assert_eq!(static_surf.probe().effects_run, 0);
    }
}
