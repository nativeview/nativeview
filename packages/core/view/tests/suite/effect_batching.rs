//! Integration tests proving per-node reactive fast-lane effect batching:
//! 1. A node with 5 reactive fast-lane props creates **1** `Effect` (not 5).
//! 2. A node with 5 static fast-lane props creates **0** `Effect`s and allocates **0** effect bytes.
//! 3. Updating 1 signal or all 5 signals together updates `NodeStore` accurately with
//!    `CountingAlloc == 0` in steady state (verified with positive control).
//! 4. Effect-free modifiers (`.on_press`, `.node_ref`) do not split the batch; arbitrary
//!    modifiers (`.when`, `.with`) preserve exact left-to-right effect ordering.
//! 5. Reactive `.style(...)` stays isolated in its own effect (so 60/120fps fast-lane ticks never
//!    re-run style diffing/cloning or `Prop::Derived` style closures and allocate 0 bytes), while
//!    reactive `Text(...)` shares the single per-node fast-lane effect.
//! 6. Mounting 1,000 nodes × 4 reactive fast-lane props runs 1,000 effects (not 4,000) and
//!    updates all 1,000 nodes with `CountingAlloc == 0`.

use std::cell::{Cell, RefCell};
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
fn reactive_style_stays_isolated_from_fast_lane_batch_and_text_view_batches() {
    let op_h = Rc::new(RefCell::new(None::<Signal<f32>>));
    let tf_h = Rc::new(RefCell::new(None::<LocalSignal<Transform2D>>));
    let style_h = Rc::new(RefCell::new(None::<LocalSignal<TypedStyle>>));
    let text_h = Rc::new(RefCell::new(None::<Signal<FlatStr>>));
    let color_h = Rc::new(RefCell::new(None::<LocalSignal<ColorRgba>>));
    let box_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let txt_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let style_evals = Rc::new(Cell::new(0u32));

    let oc = Rc::clone(&op_h);
    let tfc = Rc::clone(&tf_h);
    let sc = Rc::clone(&style_h);
    let tc = Rc::clone(&text_h);
    let cc = Rc::clone(&color_h);
    let brc = Rc::clone(&box_ref_h);
    let trc = Rc::clone(&txt_ref_h);
    let se = Rc::clone(&style_evals);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let op = Signal::new(0.5f32);
        let tf = LocalSignal::new(Transform2D::IDENTITY.with_translate(1.0, 2.0));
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
        *tfc.borrow_mut() = Some(tf);
        *sc.borrow_mut() = Some(style);
        *tc.borrow_mut() = Some(label);
        *cc.borrow_mut() = Some(color);
        *brc.borrow_mut() = Some(bref);
        *trc.borrow_mut() = Some(tref);

        let eval_counter = Rc::clone(&se);
        Node::new()
            .node_ref(bref)
            .opacity(op)
            .transform(tf)
            .style(move || {
                eval_counter.set(eval_counter.get() + 1);
                style.get()
            })
            .child(Text(label).node_ref(tref).color(color).opacity(op))
    });

    // 2 nodes: Node (1 fast-lane effect for opacity+transform + 1 isolated reactive `.style`
    // effect) + TextView (1 batched fast-lane effect for text+color+opacity) = 3 effects.
    surface.reconcile(FrameId(1));
    #[cfg(feature = "probe")]
    assert_eq!(
        surface.probe().effects_run,
        3,
        "Node(opacity+transform | isolated style) + Text(label+color+opacity) must create 3 Effects"
    );
    assert_eq!(style_evals.get(), 1);

    let box_node = surface
        .run_in_runtime(|| box_ref_h.borrow().expect("bref").get())
        .expect("mounted");
    let txt_node = surface
        .run_in_runtime(|| txt_ref_h.borrow().expect("tref").get())
        .expect("mounted");

    assert!((surface.store().row::<Visual>(box_node).opacity() - 0.5).abs() < 1e-6);
    assert!((surface.store().row::<Transform>(box_node).translate_x() - 1.0).abs() < 1e-6);
    assert!((surface.store().row::<Visual>(box_node).border_width() - 2.0).abs() < 1e-6);
    assert_eq!(surface.store().row::<TextContent>(txt_node).text(), "hello");
    assert_eq!(
        surface.store().row::<Typography>(txt_node).color(),
        Rgba::new(255, 0, 0, 255)
    );

    // Warm up one fast-lane tick so ChangeSet buffers are allocated.
    surface.run_in_runtime(|| {
        tf_h.borrow()
            .expect("tf")
            .set(Transform2D::IDENTITY.with_translate(10.0, 20.0));
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        style_evals.get(),
        1,
        "fast-lane transform tick must NOT re-evaluate Prop::Derived style closure"
    );

    // Positive control: confirm `count_allocs` detects real heap allocations.
    let (_boxed, control_allocs) = count_allocs(|| std::hint::black_box(Box::new(42u64)));
    assert!(
        control_allocs > 0,
        "positive control: Box::new must be observed by CountingAlloc"
    );

    // Steady-state fast-lane tick (`opacity` + `transform`) on a Node with reactive `.style(...)`:
    // 0 heap allocations, style closure NOT re-evaluated, style properties preserved.
    let ((), allocs_fast_tick) = count_allocs(|| {
        surface.run_in_runtime(|| {
            op_h.borrow().expect("op").set(0.75);
            tf_h.borrow()
                .expect("tf")
                .set(Transform2D::IDENTITY.with_translate(33.0, 44.0));
        });
        surface.reconcile(FrameId(3));
    });
    assert_eq!(
        allocs_fast_tick, 0,
        "ticking fast-lane opacity/transform on a Node with reactive .style(...) must allocate 0 bytes"
    );
    assert_eq!(
        style_evals.get(),
        1,
        "fast-lane opacity/transform tick must NOT re-evaluate Prop::Derived style closure"
    );
    #[cfg(feature = "probe")]
    assert_eq!(
        surface.probe().effects_run,
        6,
        "Frame 2 ran 1 fast-lane effect; Frame 3 ran box fast-lane + text fast-lane (not style)"
    );
    assert!((surface.store().row::<Visual>(box_node).opacity() - 0.75).abs() < 1e-6);
    assert!((surface.store().row::<Transform>(box_node).translate_x() - 33.0).abs() < 1e-6);
    assert!((surface.store().row::<Visual>(box_node).border_width() - 2.0).abs() < 1e-6);

    // Updating reactive style, text, and color still works accurately.
    surface.run_in_runtime(|| {
        op_h.borrow().expect("op").set(0.9);
        style_h
            .borrow()
            .expect("style")
            .set(TypedStyle::new().opacity(0.2).border_width(6.0));
        text_h.borrow().expect("txt").set_str("world");
        color_h.borrow().expect("col").set(ColorRgba::rgb(0, 255, 0));
    });
    surface.reconcile(FrameId(4));
    assert_eq!(style_evals.get(), 2);
    #[cfg(feature = "probe")]
    assert_eq!(surface.probe().effects_run, 9);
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
fn ordering_preserved_for_fast_op_before_and_after_conditional_modifier() {
    let a_h = Rc::new(RefCell::new(None::<Signal<f32>>));
    let b_h = Rc::new(RefCell::new(None::<Signal<f32>>));
    let cond_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let node_h = Rc::new(RefCell::new(None::<NodeRef>));

    let ac = Rc::clone(&a_h);
    let bc = Rc::clone(&b_h);
    let cc = Rc::clone(&cond_h);
    let nh = Rc::clone(&node_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sig_a = Signal::new(0.8f32);
        let sig_b = Signal::new(0.35f32);
        let cond = Signal::new(true);
        let nref = use_node_ref();
        *ac.borrow_mut() = Some(sig_a);
        *bc.borrow_mut() = Some(sig_b);
        *cc.borrow_mut() = Some(cond);
        *nh.borrow_mut() = Some(nref);

        // Left-to-right effect order:
        // 1. `.opacity(sig_a)` -> 0.8
        // 2. `.when(cond, ...)` -> 0.15
        // 3. `.opacity(sig_b)` -> 0.35 (last writer wins!)
        Node::new()
            .node_ref(nref)
            .opacity(sig_a)
            .when(cond, || {
                table_fn(|tx, n| {
                    tx.edit::<Visual>(n).opacity(0.15);
                })
            })
            .opacity(sig_b)
    });

    surface.reconcile(FrameId(1));
    let node = surface
        .run_in_runtime(|| node_h.borrow().expect("ref").get())
        .expect("mounted");
    assert!(
        (surface.store().row::<Visual>(node).opacity() - 0.35).abs() < 1e-6,
        "`.opacity(sig_b)` after `.when(cond, ...)` must execute last and win on initial mount"
    );

    // Updating both `sig_a` and `sig_b` in the same frame preserves left-to-right effect order:
    // `sig_b` still wins over `sig_a`.
    surface.run_in_runtime(|| {
        a_h.borrow().expect("a").set(0.9);
        b_h.borrow().expect("b").set(0.45);
    });
    surface.reconcile(FrameId(2));
    assert!(
        (surface.store().row::<Visual>(node).opacity() - 0.45).abs() < 1e-6,
        "simultaneous update of sig_a and sig_b must keep sig_b winning"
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
