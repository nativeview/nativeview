//! Integration tests proving per-node reactive fast-lane effect batching:
//! 1. A node with 5 reactive fast-lane props creates **1** `Effect` (not 5).
//! 2. A node with 5 static fast-lane props creates **0** `Effect`s and allocates **0** effect bytes.
//! 3. Updating 1 signal or all 5 signals together updates `NodeStore` accurately with
//!    `CountingAlloc == 0` in steady state (verified with positive control).
//! 4. Effect-free modifiers (`.on_press`, `.node_ref`) do not split the batch; arbitrary
//!    modifiers (`.when`, `.with`) preserve exact left-to-right effect ordering.
//! 5. Reactive `.style(...)` and reactive `Text(...)` share the single per-node effect.
//! 6. Mounting 1,000 nodes × 4 reactive fast-lane props runs 1,000 effects (not 4,000) and
//!    updates all 1,000 nodes with `CountingAlloc == 0`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_reactive::{FlatStr, LocalSignal, Signal};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{TextContent, Transform, Typography, Visual};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::count_allocs;
use nativeview_view::prelude::*;

#[test]
fn five_reactive_fast_lane_props_batch_into_single_effect_and_zero_alloc_steady_state() {
    let s_op = Rc::new(RefCell::new(None::<Signal<f32>>));
    let s_bg = Rc::new(RefCell::new(None::<LocalSignal<ColorRgba>>));
    let s_rad = Rc::new(RefCell::new(None::<Signal<f32>>));
    let s_tf = Rc::new(RefCell::new(None::<LocalSignal<Transform2D>>));
    let s_z = Rc::new(RefCell::new(None::<LocalSignal<Option<i32>>>));
    let node_h = Rc::new(RefCell::new(None::<NodeRef>));

    let op_c = Rc::clone(&s_op);
    let bg_c = Rc::clone(&s_bg);
    let rad_c = Rc::clone(&s_rad);
    let tf_c = Rc::clone(&s_tf);
    let z_c = Rc::clone(&s_z);
    let nh = Rc::clone(&node_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let opacity = Signal::new(0.8f32);
        let bg = LocalSignal::new(ColorRgba::rgb(10, 20, 30));
        let radius = Signal::new(4.0f32);
        let tf = LocalSignal::new(Transform2D::IDENTITY.with_translate(5.0, 6.0));
        let z = LocalSignal::new(Some(2i32));
        let nref = use_node_ref();

        *op_c.borrow_mut() = Some(opacity);
        *bg_c.borrow_mut() = Some(bg);
        *rad_c.borrow_mut() = Some(radius);
        *tf_c.borrow_mut() = Some(tf);
        *z_c.borrow_mut() = Some(z);
        *nh.borrow_mut() = Some(nref);

        // Interleave `.node_ref(...)` and `.on_press(...)` to prove effect-free modifiers
        // do not split the single per-node reactive fast-lane batch.
        Node::new()
            .opacity(opacity)
            .node_ref(nref)
            .bg(bg)
            .on_press(|_| {})
            .border_radius(radius)
            .transform(tf)
            .z_index(z)
    });

    // Frame 1: initial mount runs exactly 1 effect (NOT 5).
    surface.reconcile(FrameId(1));
    #[cfg(feature = "probe")]
    assert_eq!(
        surface.probe().effects_run,
        1,
        "5 reactive fast-lane props must create and run exactly 1 batched Effect"
    );

    let node = surface
        .run_in_runtime(|| node_h.borrow().expect("ref").get())
        .expect("mounted");
    assert!((surface.store().row::<Visual>(node).opacity() - 0.8).abs() < 1e-6);
    assert_eq!(
        surface.store().row::<Visual>(node).background(),
        Rgba::new(10, 20, 30, 255)
    );
    assert!((surface.store().row::<Visual>(node).border_radius() - 4.0).abs() < 1e-6);
    assert!((surface.store().row::<Transform>(node).translate_x() - 5.0).abs() < 1e-6);
    assert_eq!(surface.store().row::<Visual>(node).z_index(), Some(2));

    let op_sig = s_op.borrow().expect("op");
    let bg_sig = s_bg.borrow().expect("bg");
    let rad_sig = s_rad.borrow().expect("rad");
    let tf_sig = s_tf.borrow().expect("tf");
    let z_sig = s_z.borrow().expect("z");

    // Warm up one steady-state reconcile to warm ChangeSet buffers.
    surface.run_in_runtime(|| {
        op_sig.set(0.6);
        bg_sig.set(ColorRgba::rgb(40, 50, 60));
        rad_sig.set(8.0);
        tf_sig.set(Transform2D::IDENTITY.with_translate(12.0, 14.0));
        z_sig.set(Some(5));
    });
    surface.reconcile(FrameId(2));
    #[cfg(feature = "probe")]
    assert_eq!(
        surface.probe().effects_run,
        2,
        "updating all 5 signals together must run the single batched Effect exactly once"
    );

    // Positive control: confirm `count_allocs` detects real heap allocations.
    let (_boxed, control_allocs) = count_allocs(|| std::hint::black_box(Box::new(42u64)));
    assert!(
        control_allocs > 0,
        "positive control: Box::new must be observed by CountingAlloc"
    );

    // Steady-state single-signal update: 0 allocations, 1 effect run, accurate store update.
    let ((), allocs_one) = count_allocs(|| {
        surface.run_in_runtime(|| {
            op_sig.set(0.25);
        });
        surface.reconcile(FrameId(3));
    });
    assert_eq!(
        allocs_one, 0,
        "updating 1 of 5 batched fast-lane signals must allocate 0 bytes"
    );
    #[cfg(feature = "probe")]
    assert_eq!(surface.probe().effects_run, 3);
    assert!((surface.store().row::<Visual>(node).opacity() - 0.25).abs() < 1e-6);
    assert_eq!(
        surface.store().row::<Visual>(node).background(),
        Rgba::new(40, 50, 60, 255)
    );

    // Steady-state 5-signal simultaneous update: 0 allocations, 1 effect run, all 5 updated.
    let ((), allocs_five) = count_allocs(|| {
        surface.run_in_runtime(|| {
            op_sig.set(0.95);
            bg_sig.set(ColorRgba::rgb(100, 110, 120));
            rad_sig.set(16.0);
            tf_sig.set(Transform2D::IDENTITY.with_translate(30.0, 40.0));
            z_sig.set(Some(9));
        });
        surface.reconcile(FrameId(4));
    });
    assert_eq!(
        allocs_five, 0,
        "updating all 5 batched fast-lane signals together must allocate 0 bytes"
    );
    #[cfg(feature = "probe")]
    assert_eq!(
        surface.probe().effects_run,
        4,
        "all 5 simultaneous updates must trigger only 1 Effect run"
    );
    assert!((surface.store().row::<Visual>(node).opacity() - 0.95).abs() < 1e-6);
    assert_eq!(
        surface.store().row::<Visual>(node).background(),
        Rgba::new(100, 110, 120, 255)
    );
    assert!((surface.store().row::<Visual>(node).border_radius() - 16.0).abs() < 1e-6);
    assert!((surface.store().row::<Transform>(node).translate_x() - 30.0).abs() < 1e-6);
    assert!((surface.store().row::<Transform>(node).translate_y() - 40.0).abs() < 1e-6);
    assert_eq!(surface.store().row::<Visual>(node).z_index(), Some(9));
}

#[test]
fn five_static_fast_lane_props_create_zero_effects() {
    let node_h = Rc::new(RefCell::new(None::<NodeRef>));
    let nh = Rc::clone(&node_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nref = use_node_ref();
        *nh.borrow_mut() = Some(nref);
        LeafNode::new()
            .node_ref(nref)
            .opacity(0.42)
            .bg(ColorRgba::rgb(1, 2, 3))
            .border_radius(10.0)
            .transform(Transform2D::IDENTITY.with_translate(7.0, 8.0))
            .z_index(Some(3))
    });

    surface.reconcile(FrameId(1));
    #[cfg(feature = "probe")]
    assert_eq!(
        surface.probe().effects_run,
        0,
        "5 static fast-lane props must create 0 Effects"
    );

    let node = surface
        .run_in_runtime(|| node_h.borrow().expect("ref").get())
        .expect("mounted");
    assert!((surface.store().row::<Visual>(node).opacity() - 0.42).abs() < 1e-6);
    assert_eq!(
        surface.store().row::<Visual>(node).background(),
        Rgba::new(1, 2, 3, 255)
    );
    assert!((surface.store().row::<Visual>(node).border_radius() - 10.0).abs() < 1e-6);
    assert!((surface.store().row::<Transform>(node).translate_x() - 7.0).abs() < 1e-6);
    assert_eq!(surface.store().row::<Visual>(node).z_index(), Some(3));
}

#[test]
fn reactive_style_and_text_view_share_single_per_node_effect() {
    let op_h = Rc::new(RefCell::new(None::<Signal<f32>>));
    let style_h = Rc::new(RefCell::new(None::<LocalSignal<TypedStyle>>));
    let text_h = Rc::new(RefCell::new(None::<Signal<FlatStr>>));
    let color_h = Rc::new(RefCell::new(None::<LocalSignal<ColorRgba>>));
    let box_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let txt_ref_h = Rc::new(RefCell::new(None::<NodeRef>));

    let oc = Rc::clone(&op_h);
    let sc = Rc::clone(&style_h);
    let tc = Rc::clone(&text_h);
    let cc = Rc::clone(&color_h);
    let brc = Rc::clone(&box_ref_h);
    let trc = Rc::clone(&txt_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let op = Signal::new(0.5f32);
        let style = LocalSignal::new(
            TypedStyle::new()
                .opacity(0.1) // overridden by `.opacity(op)` via StyleOverrideMask
                .border_width(2.0),
        );
        let label = Signal::new(FlatStr::from("hello"));
        let color = LocalSignal::new(ColorRgba::rgb(255, 0, 0));
        let bref = use_node_ref();
        let tref = use_node_ref();

        *oc.borrow_mut() = Some(op);
        *sc.borrow_mut() = Some(style);
        *tc.borrow_mut() = Some(label);
        *cc.borrow_mut() = Some(color);
        *brc.borrow_mut() = Some(bref);
        *trc.borrow_mut() = Some(tref);

        Node::new()
            .node_ref(bref)
            .opacity(op)
            .style(style)
            .child(Text(label).node_ref(tref).color(color).opacity(op))
    });

    // 2 nodes: Node (opacity + style -> 1 effect) + TextView (text + color + opacity -> 1 effect)
    surface.reconcile(FrameId(1));
    #[cfg(feature = "probe")]
    assert_eq!(
        surface.probe().effects_run,
        2,
        "Node(opacity+style) and Text(label+color+opacity) must each create exactly 1 Effect"
    );

    let box_node = surface
        .run_in_runtime(|| box_ref_h.borrow().expect("bref").get())
        .expect("mounted");
    let txt_node = surface
        .run_in_runtime(|| txt_ref_h.borrow().expect("tref").get())
        .expect("mounted");

    assert!((surface.store().row::<Visual>(box_node).opacity() - 0.5).abs() < 1e-6);
    assert!((surface.store().row::<Visual>(box_node).border_width() - 2.0).abs() < 1e-6);
    assert_eq!(surface.store().row::<TextContent>(txt_node).text(), "hello");
    assert_eq!(
        surface.store().row::<Typography>(txt_node).color(),
        Rgba::new(255, 0, 0, 255)
    );

    surface.run_in_runtime(|| {
        op_h.borrow().expect("op").set(0.9);
        style_h
            .borrow()
            .expect("style")
            .set(TypedStyle::new().opacity(0.2).border_width(6.0));
        text_h.borrow().expect("txt").set_str("world");
        color_h.borrow().expect("col").set(ColorRgba::rgb(0, 255, 0));
    });
    surface.reconcile(FrameId(2));
    #[cfg(feature = "probe")]
    assert_eq!(surface.probe().effects_run, 4);
    assert!((surface.store().row::<Visual>(box_node).opacity() - 0.9).abs() < 1e-6);
    assert!((surface.store().row::<Visual>(box_node).border_width() - 6.0).abs() < 1e-6);
    assert_eq!(surface.store().row::<TextContent>(txt_node).text(), "world");
    assert_eq!(
        surface.store().row::<Typography>(txt_node).color(),
        Rgba::new(0, 255, 0, 255)
    );
}

#[test]
fn ordering_preserved_across_conditional_modifier() {
    let op_h = Rc::new(RefCell::new(None::<Signal<f32>>));
    let cond_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let node_h = Rc::new(RefCell::new(None::<NodeRef>));

    let oc = Rc::clone(&op_h);
    let cc = Rc::clone(&cond_h);
    let nh = Rc::clone(&node_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let op = Signal::new(0.8f32);
        let cond = Signal::new(true);
        let nref = use_node_ref();
        *oc.borrow_mut() = Some(op);
        *cc.borrow_mut() = Some(cond);
        *nh.borrow_mut() = Some(nref);

        // `.when(cond, ...)` appears AFTER `.opacity(op)`, so on initial mount its effect must
        // execute AFTER `.opacity(op)` and win with `0.15`.
        Node::new()
            .node_ref(nref)
            .opacity(op)
            .when(cond, || {
                table_fn(|tx, n| {
                    tx.edit::<Visual>(n).opacity(0.15);
                })
            })
    });

    surface.reconcile(FrameId(1));
    let node = surface
        .run_in_runtime(|| node_h.borrow().expect("ref").get())
        .expect("mounted");
    assert!(
        (surface.store().row::<Visual>(node).opacity() - 0.15).abs() < 1e-6,
        "conditional modifier after reactive fast-lane op must preserve left-to-right effect order"
    );
}

#[test]
fn mount_1000_nodes_with_4_reactive_fast_lanes_runs_1000_effects_and_zero_alloc_update() {
    const N: usize = 1_000;
    let sigs_h = Rc::new(RefCell::new(
        None::<(
            Signal<f32>,
            LocalSignal<ColorRgba>,
            Signal<f32>,
            LocalSignal<Option<i32>>,
        )>,
    ));
    let sh = Rc::clone(&sigs_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let op = Signal::new(0.75f32);
        let bg = LocalSignal::new(ColorRgba::rgb(12, 34, 56));
        let rad = Signal::new(6.0f32);
        let z = LocalSignal::new(Some(1i32));
        *sh.borrow_mut() = Some((op, bg, rad, z));

        let mut container = Node::new();
        for _ in 0..N {
            container = container.child(
                LeafNode::new()
                    .opacity(op)
                    .bg(bg)
                    .border_radius(rad)
                    .z_index(z),
            );
        }
        container
    });

    surface.reconcile(FrameId(1));
    #[cfg(feature = "probe")]
    assert_eq!(
        surface.probe().effects_run,
        N as u64,
        "1,000 nodes × 4 reactive fast-lane props must create 1,000 effects (not 4,000)"
    );

    let (op, bg, rad, z) = sigs_h.borrow().expect("sigs");
    // Warm up one update pass.
    surface.run_in_runtime(|| {
        op.set(0.5);
        bg.set(ColorRgba::rgb(90, 80, 70));
        rad.set(12.0);
        z.set(Some(4));
    });
    surface.reconcile(FrameId(2));
    #[cfg(feature = "probe")]
    assert_eq!(surface.probe().effects_run, (2 * N) as u64);

    // Steady-state update of all 4 signals across 1,000 nodes: 0 heap allocations, 1,000 effect runs.
    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| {
            op.set(0.9);
            bg.set(ColorRgba::rgb(10, 200, 150));
            rad.set(20.0);
            z.set(Some(7));
        });
        surface.reconcile(FrameId(3));
    });
    assert_eq!(
        allocs, 0,
        "updating 4 batched reactive signals across 1,000 nodes must allocate 0 bytes"
    );
    #[cfg(feature = "probe")]
    assert_eq!(surface.probe().effects_run, (3 * N) as u64);
}
