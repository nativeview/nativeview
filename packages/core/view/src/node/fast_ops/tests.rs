use core::cell::{Cell, OnceCell};
#[cfg(not(target_arch = "wasm32"))]
use core::mem::{align_of, size_of};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{register_core_tables, Visual};
use nativeview_tables::transform::Transform2D;
use nativeview_tables::TestIdExt;

use crate::{LeafNode, Node, ReactiveSurface};

#[cfg(not(target_arch = "wasm32"))]
use super::payloads::FnCopy;
use super::FastOp;
#[cfg(not(target_arch = "wasm32"))]
use super::{INLINE_ALIGN, INLINE_BYTES};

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

#[test]
fn oversized_fast_op_closure_boxes_and_drops_cleanly() {
    let drop_token = Rc::new(());
    let captured = Rc::clone(&drop_token);
    let pad = [7u64; 8]; // 64 bytes > INLINE_BYTES (40 bytes) -> hits boxed FastOp fallback
    let unmounted = Node::new()
        .class(TypedStyle::new().opacity(0.2))
        .opacity(move || {
            let _keep = (&captured, pad[0]);
            0.75f32
        });
    assert_eq!(Rc::strong_count(&drop_token), 2);
    drop(unmounted);
    assert_eq!(
        Rc::strong_count(&drop_token),
        1,
        "dropping unmounted Node must drop boxed FastOp and ErasedClass without leaking"
    );
}

#[test]
fn style_class_and_style_opt_ordering_parity() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let red = ColorRgba::rgb(200, 10, 10);
        let blue = ColorRgba::rgb(10, 10, 200);
        Node::new()
            .child(
                LeafNode::new()
                    .test_id("style-then-class")
                    .style(TypedStyle::new().bg(red).border_width(3.0))
                    .class(TypedStyle::new().bg(blue).radius(9.0)),
            )
            .child(
                LeafNode::new()
                    .test_id("class-then-style")
                    .class(TypedStyle::new().bg(blue).radius(9.0))
                    .style(TypedStyle::new().bg(red).border_width(3.0)),
            )
            .child(
                LeafNode::new()
                    .test_id("style-cleared-by-none")
                    .style(TypedStyle::new().bg(red))
                    .style_opt(None),
            )
            .child(
                LeafNode::new()
                    .test_id("class-kept-when-style-opt-none")
                    .class(TypedStyle::new().bg(blue))
                    .style(TypedStyle::new().bg(red))
                    .style_opt(None),
            )
    });
    surface.reconcile(FrameId(1));
    assert_eq!(surface.probe().effects_run, 0);

    // `.style(...)` always overlays `.class(...)` regardless of builder call order.
    for tid in ["style-then-class", "class-then-style"] {
        let id = surface.store().find_by_test_id(tid).expect(tid);
        let vis = surface.store().row::<Visual>(id);
        assert_eq!(vis.background(), Rgba::rgb(200, 10, 10), "{tid}");
        assert!((vis.border_width() - 3.0).abs() < 1e-6, "{tid}");
        assert!((vis.border_radius() - 9.0).abs() < 1e-6, "{tid}");
    }

    let cleared = surface
        .store()
        .find_by_test_id("style-cleared-by-none")
        .expect("cleared");
    assert!(surface.store().try_row::<Visual>(cleared).is_none());

    let kept = surface
        .store()
        .find_by_test_id("class-kept-when-style-opt-none")
        .expect("kept");
    assert_eq!(
        surface.store().row::<Visual>(kept).background(),
        Rgba::rgb(10, 10, 200)
    );
}

#[test]
fn inline_fast_op_supports_interior_mutability_on_apply_reactive() {
    fn make_inline_fn_copy<T: Copy + 'static, F: Fn() -> T + 'static>(
        f: F,
        write: fn(&mut Transaction<'_>, NodeId, T),
    ) -> FastOp {
        #[cfg(not(target_arch = "wasm32"))]
        assert!(
            size_of::<FnCopy<T, F>>() <= INLINE_BYTES
                && align_of::<FnCopy<T, F>>() <= INLINE_ALIGN,
            "payload must stay inline to exercise InlineStorage UnsafeCell"
        );
        FastOp::fn_copy(f, write)
    }

    let calls = Cell::new(0u32);
    let cached = OnceCell::new();
    let op = make_inline_fn_copy(
        move || {
            let step = calls.get() + 1;
            calls.set(step);
            let base = *cached.get_or_init(|| 0.25f32);
            (base * step as f32).min(1.0)
        },
        |tx, id, opacity| {
            tx.edit::<Visual>(id).opacity(opacity);
        },
    );

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let id = tx.create();
        op.apply_reactive(&mut tx, id);
        tx.commit_into(&mut changes);
        id
    };
    assert!((store.row::<Visual>(node).opacity() - 0.25).abs() < 1e-6);

    let mut tx = store.tx();
    op.apply_reactive(&mut tx, node);
    tx.commit_into(&mut changes);
    assert!((store.row::<Visual>(node).opacity() - 0.5).abs() < 1e-6);
}

#[test]
fn fast_op_is_not_send_or_sync() {
    trait AmbiguousIfSend<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSend<()> for T {}
    impl<T: ?Sized + Send> AmbiguousIfSend<u8> for T {}

    trait AmbiguousIfSync<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSync<()> for T {}
    impl<T: ?Sized + Sync> AmbiguousIfSync<u8> for T {}

    // Compiles iff `FastOp` implements neither `Send` nor `Sync`; otherwise type inference
    // fails with trait ambiguity between the blanket impl and the `Send`/`Sync` impl.
    <FastOp as AmbiguousIfSend<_>>::check();
    <FastOp as AmbiguousIfSync<_>>::check();
}
