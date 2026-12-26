//! End-to-end 0-allocation guard proving that `MotionDriver` + `SkiaBackend`'s retained
//! `CompositorScene` runs steady-state 120 Hz `opacity` + `transform` ticks AND live retarget
//! commits with ZERO Rust heap allocations and ZERO chunk re-emissions.

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::retained::SceneDirtyKind;
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion::{EasingCurve, Motion, TransitionProperty, TransitionSpec, Transitions};
use nativeview_motion::MotionDriver;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Transform, Visual};

use nativeview_test_support::{AllocStats, measure_allocs};

static SERIAL_TEST: Mutex<()> = Mutex::new(());

#[test]
fn counting_alloc_probe_detects_real_heap_allocation() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        let v: Vec<u8> = black_box(vec![7u8; 256]);
        black_box(v);
    });
    assert!(
        allocs >= 1 && bytes >= 256,
        "CountingAlloc positive probe must observe real heap allocations, got ({allocs}, {bytes})"
    );
}

#[test]
fn motion_driver_compositor_120hz_composite_ticks_and_retargets_are_zero_alloc() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.register_frame_hook(MotionDriver::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 240.0,
            scale_factor: 1.0,
        },
    );

    let (nodes, paint_probe) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(240.0));
        let mut out = Vec::with_capacity(16);
        for i in 0..16u8 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(60.0))
                .height(Length::points(24.0));
            tx.edit::<Visual>(n)
                .background(Rgba::rgb(40 + i * 10, 90, 200))
                .opacity(1.0);
            tx.edit::<Transform>(n).translate_x(0.0);
            tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
                TransitionSpec::new(TransitionProperty::Opacity, 400).easing(EasingCurve::Linear),
                TransitionSpec::new(TransitionProperty::Transform, 400)
                    .easing(EasingCurve::Linear),
            ])));
            out.push(n);
        }
        let paint_probe = tx.create();
        tx.edit::<Layout>(paint_probe)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(paint_probe)
            .background(Rgba::rgb(10, 20, 30));
        let mut children = out.clone();
        children.push(paint_probe);
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
        (out, paint_probe)
    };
    backend.commit(&store, &changes).expect("initial commit");

    // Warm up transition state + scratch buffers with an initial trigger and a few ticks.
    {
        let mut tx = store.tx();
        for (i, &n) in nodes.iter().enumerate() {
            tx.edit::<Visual>(n).opacity(0.25 + (i as f32) * 0.02);
            tx.edit::<Transform>(n).translate_x(80.0 + (i as f32) * 4.0);
        }
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("warmup trigger");
    assert!(backend.needs_next_frame());
    assert!(backend.advance_animations(&store, 1.0 / 120.0));
    assert!(backend.advance_animations(&store, 1.0 / 120.0));

    // Precede the 30 composite ticks with an unrelated `PaintOnly` commit so the `CompositeOnly`
    // `last_dirty_kind` assertion below genuinely falsifies stale dirty-kind reporting!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(paint_probe)
            .background(Rgba::rgb(40, 50, 60));
        tx.commit_into(&mut changes);
    }
    backend
        .commit(&store, &changes)
        .expect("preceding paint commit");
    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::PaintOnly)
    );

    // Steady-state 120 Hz advance_animations ticks MUST allocate 0 bytes, emit 0 paint chunks,
    // and progress interpolated opacity & transform monotonically across all 30 ticks!
    let emitted_before = backend.scene().stats().chunks_emitted;
    let probe_node = nodes[0];
    let start_op = backend
        .scene()
        .effect_for_node(probe_node)
        .expect("probe effect")
        .opacity;
    let start_tx = backend
        .scene()
        .local_transform_for_node(probe_node)
        .unwrap_or_default()
        .translate_x;
    let mut prev_op = start_op;
    let mut prev_tx = start_tx;
    let mut monotonic = true;
    let ((), AllocStats { allocs: tick_allocs, bytes: tick_bytes, .. }) = measure_allocs(|| {
        for _ in 0..30 {
            let active = backend.advance_animations(&store, 1.0 / 120.0);
            assert!(active);
            let cur_op = backend
                .scene()
                .effect_for_node(probe_node)
                .unwrap()
                .opacity;
            let cur_tx = backend
                .scene()
                .local_transform_for_node(probe_node)
                .unwrap_or_default()
                .translate_x;
            if !(cur_op < prev_op && cur_tx > prev_tx) {
                monotonic = false;
            }
            prev_op = cur_op;
            prev_tx = cur_tx;
        }
    });
    assert!(
        monotonic && prev_op < start_op - 0.3 && prev_tx > start_tx + 35.0,
        "opacity/transform must progress monotonically over 30 ticks (op {start_op}->{prev_op}, tx {start_tx}->{prev_tx})"
    );
    assert_eq!(
        (tick_allocs, tick_bytes),
        (0, 0),
        "steady-state 120 Hz MotionDriver composite ticks must allocate 0 bytes"
    );
    assert_eq!(
        backend.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::CompositeOnly)
    );
    assert_eq!(
        backend.scene().stats().chunks_emitted,
        emitted_before,
        "composite-only motion ticks must not re-emit paint chunks"
    );

    // Steady-state retarget commits while transitions are already allocated MUST also allocate 0 bytes!
    let target_a = nodes[0];
    let target_b = nodes[1];
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(target_a).opacity(0.6);
        tx.edit::<Transform>(target_b).translate_x(40.0);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("warmup retarget");
    }
    let emitted_before_retarget = backend.scene().stats().chunks_emitted;
    let ((), AllocStats { allocs: retarget_allocs, bytes: retarget_bytes, .. }) = measure_allocs(|| {
        for step in 0..16u32 {
            let mut tx = store.tx();
            tx.edit::<Visual>(target_a)
                .opacity(0.3 + ((step & 7) as f32) * 0.05);
            tx.edit::<Transform>(target_b)
                .translate_x(20.0 + ((step & 7) as f32) * 5.0);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("retarget commit");
            let _ = backend.advance_animations(&store, 1.0 / 120.0);
        }
    });
    assert_eq!(
        (retarget_allocs, retarget_bytes),
        (0, 0),
        "steady-state MotionDriver retarget + tick must allocate 0 bytes"
    );
    assert_eq!(
        backend.scene().stats().chunks_emitted,
        emitted_before_retarget
    );

    // Reduced-motion snap completes cleanly with 0 allocs and puts display link to sleep.
    let ((), AllocStats { allocs: rm_allocs, bytes: rm_bytes, .. }) = measure_allocs(|| {
        backend.set_reduce_animations(&store, true);
    });
    assert_eq!(
        (rm_allocs, rm_bytes),
        (0, 0),
        "set_reduced_motion snap must allocate 0 bytes"
    );
    assert!(!backend.needs_next_frame());
}

#[test]
fn motion_driver_spring_channels_tick_retarget_and_idle_are_zero_alloc() {
    use nativeview_abi::ColorRgba;
    use nativeview_compositor::{CompositorFrameHook, NodeTargets};
    use nativeview_motion::SpringSpec;
    use nativeview_engine::snapshots::VisualSnapshot;
    use nativeview_tables::transform::Transform2D;

    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let nodes: Vec<NodeId> = {
        let mut tx = store.tx();
        let nodes: Vec<NodeId> = (0..32).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &nodes);
        for &n in &nodes {
            tx.edit::<Motion>(n).transitions(Some(&Transitions::new([TransitionSpec::spring(
                TransitionProperty::All,
                SpringSpec::gentle(),
            )])));
        }
        tx.commit_into(&mut changes);
        nodes
    };
    let pose = |k: f32| {
        move |_| NodeTargets {
            visual: VisualSnapshot {
                background: ColorRgba::rgb((k * 200.0) as u8, 40, 90),
                border_color: ColorRgba::rgb(10, (k * 250.0) as u8, 30),
                border_radius: k * 20.0,
                opacity: 0.2 + k * 0.6,
                text_color: ColorRgba::rgb(0, 0, (k * 255.0) as u8),
                ..VisualSnapshot::default()
            },
            transform: Transform2D { translate_x: k * 300.0, scale_x: 1.0 + k, ..Transform2D::IDENTITY },
            border_shape: nativeview_store::ResourceId::NONE,
            filter: nativeview_store::ResourceId::NONE,
            backdrop_filter: nativeview_store::ResourceId::NONE,
        }
    };
    let (a, b, c) = (pose(0.0), pose(1.0), pose(0.4));
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &a);
    driver.sync_nodes(&store, &nodes, &b);
    let mut comp = Vec::with_capacity(64);
    let mut paint = Vec::with_capacity(64);
    // Warm: every node animates every channel.
    assert!(driver.advance_collecting(1.0 / 120.0, &mut comp, &mut paint));
    assert_eq!((comp.len(), paint.len()), (32, 32), "each node pushed once per dirty list");

    let mut style = VisualSnapshot::default();
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for frame in 0..120u32 {
            comp.clear();
            paint.clear();
            assert!(driver.advance_collecting(1.0 / 120.0, &mut comp, &mut paint));
            if frame % 20 == 10 {
                // Mid-flight spring interruptions on already-active nodes.
                let to: &dyn Fn(NodeId) -> NodeTargets = if frame % 40 == 10 { &c } else { &b };
                driver.sync_nodes(&store, &nodes, to);
            }
            for &n in &nodes {
                driver.apply_visual(n, &mut style);
                black_box(driver.resolve_transform(n, None));
            }
        }
    });
    assert_eq!((allocs, bytes), (0, 0), "active 120 Hz spring ticks and retargets must not allocate");

    for _ in 0..4000 {
        if !driver.needs_next_frame() {
            break;
        }
        comp.clear();
        paint.clear();
        driver.advance_collecting(1.0 / 120.0, &mut comp, &mut paint);
    }
    assert!(!driver.needs_next_frame(), "springs settle");
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..120 {
            assert!(!driver.advance_collecting(1.0 / 120.0, &mut comp, &mut paint));
        }
    });
    assert_eq!((allocs, bytes), (0, 0), "idle ticks must not allocate");
}

#[test]
fn presence_exit_ticks_are_zero_alloc() {
    use nativeview_compositor::{CompositorFrameHook, NodeTargets};
    use nativeview_motion::{update_presence_motion, ExitToken, FadeOut, SpringSpec};
    use nativeview_engine::snapshots::VisualSnapshot;
    use nativeview_tables::transform::Transform2D;

    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let exit = FadeOut::new().spring(SpringSpec::gentle());
    let (pose, spec) = (exit.as_pose().expect("pose"), exit.spec);
    let nodes: Vec<NodeId> = {
        let mut tx = store.tx();
        let nodes: Vec<NodeId> = (0..8).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &nodes);
        for &n in &nodes {
            tx.edit::<Visual>(n).opacity(1.0);
            update_presence_motion(&mut tx, n, |p| p.exit = Some((pose, spec)));
        }
        tx.commit_into(&mut changes);
        nodes
    };
    let targets = |id: NodeId| NodeTargets {
        visual: VisualSnapshot { opacity: store.try_row::<Visual>(id).map_or(1.0, |v| v.opacity()), ..VisualSnapshot::default() },
        transform: Transform2D::IDENTITY,
        border_shape: nativeview_store::ResourceId::NONE,
        filter: nativeview_store::ResourceId::NONE,
        backdrop_filter: nativeview_store::ResourceId::NONE,
    };
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &targets);
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        for &n in &nodes {
            update_presence_motion(&mut tx, n, |p| p.exiting = Some(ExitToken::next()));
        }
        tx.commit_into(&mut changes);
    }
    let targets = |id: NodeId| NodeTargets {
        visual: VisualSnapshot { opacity: store.try_row::<Visual>(id).map_or(1.0, |v| v.opacity()), ..VisualSnapshot::default() },
        transform: Transform2D::IDENTITY,
        border_shape: nativeview_store::ResourceId::NONE,
        filter: nativeview_store::ResourceId::NONE,
        backdrop_filter: nativeview_store::ResourceId::NONE,
    };
    driver.after_commit(&store, &changes, &targets);
    let mut composite = Vec::with_capacity(64);
    let mut paint = Vec::with_capacity(64);
    driver.advance_collecting(1.0 / 120.0, &mut composite, &mut paint);
    let ((), stats) = measure_allocs(|| {
        for _ in 0..30 {
            composite.clear();
            paint.clear();
            assert!(driver.advance_collecting(1.0 / 120.0, &mut composite, &mut paint));
            let mut style = VisualSnapshot::default();
            driver.apply_visual(black_box(nodes[3]), &mut style);
            black_box(style.opacity);
        }
    });
    assert_eq!(stats.allocs, 0, "exiting MotionDriver ticks allocate");
}

#[test]
fn presence_blur_enter_and_exit_ticks_are_zero_alloc() {
    use nativeview_compositor::{CompositorFrameHook, NodeTargets};
    use nativeview_engine::snapshots::VisualSnapshot;
    use nativeview_motion::{
        update_presence_motion, write_starting_pose, ExitToken, FadeIn, FadeOut, SpringSpec,
    };
    use nativeview_tables::transform::Transform2D;

    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let enter = FadeIn::new().blur(4.0).spring(SpringSpec::gentle());
    let exit = FadeOut::new().blur(4.0).spring(SpringSpec::gentle());
    let (enter_pose, enter_spec) = (enter.as_pose().expect("enter pose"), enter.spec);
    let (exit_pose, exit_spec) = (exit.as_pose().expect("exit pose"), exit.spec);
    let nodes: Vec<NodeId> = {
        let mut tx = store.tx();
        let nodes: Vec<NodeId> = (0..8).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &nodes);
        for &n in &nodes {
            tx.edit::<Visual>(n).opacity(1.0);
            write_starting_pose(&mut tx, n, Some(enter_pose));
            update_presence_motion(&mut tx, n, |p| {
                p.enter = Some(enter_spec);
                p.exit = Some((exit_pose, exit_spec));
            });
        }
        tx.commit_into(&mut changes);
        nodes
    };
    let targets = |id: NodeId| NodeTargets {
        visual: VisualSnapshot { opacity: store.try_row::<Visual>(id).map_or(1.0, |v| v.opacity()), ..VisualSnapshot::default() },
        transform: Transform2D::IDENTITY,
        border_shape: nativeview_store::ResourceId::NONE,
        filter: nativeview_store::ResourceId::NONE,
        backdrop_filter: nativeview_store::ResourceId::NONE,
    };
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &targets);
    let mut composite = Vec::with_capacity(64);
    let mut paint = Vec::with_capacity(64);
    assert!(driver.advance_collecting(1.0 / 120.0, &mut composite, &mut paint));
    let ((), enter_stats) = measure_allocs(|| {
        for _ in 0..30 {
            composite.clear();
            paint.clear();
            assert!(driver.advance_collecting(1.0 / 120.0, &mut composite, &mut paint));
            black_box(driver.resolve_filter(black_box(nodes[3]), false));
        }
    });
    assert_eq!(enter_stats.allocs, 0, "entering blur MotionDriver ticks must not allocate");

    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        for &n in &nodes {
            update_presence_motion(&mut tx, n, |p| p.exiting = Some(ExitToken::next()));
        }
        tx.commit_into(&mut changes);
    }
    let targets = |id: NodeId| NodeTargets {
        visual: VisualSnapshot { opacity: store.try_row::<Visual>(id).map_or(1.0, |v| v.opacity()), ..VisualSnapshot::default() },
        transform: Transform2D::IDENTITY,
        border_shape: nativeview_store::ResourceId::NONE,
        filter: nativeview_store::ResourceId::NONE,
        backdrop_filter: nativeview_store::ResourceId::NONE,
    };
    driver.after_commit(&store, &changes, &targets);
    assert!(driver.advance_collecting(1.0 / 120.0, &mut composite, &mut paint));
    let ((), exit_stats) = measure_allocs(|| {
        for _ in 0..30 {
            composite.clear();
            paint.clear();
            assert!(driver.advance_collecting(1.0 / 120.0, &mut composite, &mut paint));
            black_box(driver.resolve_filter(black_box(nodes[3]), false));
        }
    });
    assert_eq!(exit_stats.allocs, 0, "exiting blur MotionDriver ticks must not allocate");
}

#[test]
fn motion_style_cascade_resolve_table_and_fast_skip_are_zero_alloc() {
    use nativeview_engine::InteractionTracker;
    use nativeview_layout::{NoResponsivePatches, StyleCascade};
    use nativeview_store::NvTable;
    use nativeview_style::{tw, StyleEnv, ThemeValues};

    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    nativeview_motion::register_motion_style_hook();
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (motion_node, plain_node) = {
        let mut tx = store.tx();
        let m = tx.create();
        let p = tx.create();
        tx.set_children(NodeId::ROOT, &[m, p]);
        tw!("hover:transition-colors hover:duration-200 hover:animate-pulse")
            .resolve(&theme, &env)
            .apply_to_tx(&mut tx, m);
        tw!("hover:bg-[#3b82f6]")
            .resolve(&theme, &env)
            .apply_to_tx(&mut tx, p);
        tx.commit_into(&mut changes);
        (m, p)
    };

    let mut tracker = InteractionTracker::default();
    let _ = tracker.pointer_move_with(nativeview_engine::tracker::PointerKey::MOUSE, Some(motion_node), |id| store.parent(id));
    let cascade = StyleCascade {
        responsive: &NoResponsivePatches,
        interaction: Some(&tracker),
        inert: None,
    };

    const WORDS: usize = Motion::DESC.words();
    let mut buf = [0u32; WORDS];
    assert!(cascade.resolve_table::<Motion>(&store, motion_node, &mut buf));
    assert!(!Motion::TRANSITIONS.get(&buf).is_none());
    assert!(!Motion::ANIMATIONS.get(&buf).is_none());
    assert!(!cascade.resolve_table::<Motion>(&store, plain_node, &mut buf));

    let ((), stats) = measure_allocs(|| {
        for _ in 0..256 {
            black_box(cascade.resolve_table::<Motion>(&store, motion_node, &mut buf));
            black_box(cascade.resolve_table::<Motion>(&store, plain_node, &mut buf));
        }
    });
    assert_eq!(
        (stats.allocs, stats.bytes),
        (0, 0),
        "warm StyleCascade::resolve_table::<Motion> must be strictly 0-alloc"
    );
}
