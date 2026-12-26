//! `MotionDriver` runs the shared `crate::engine`: mid-flight spring interruptions
//! keep live velocity on every visual and transform channel, trajectories match
//! `DeclarativeMotionTickHook` frame for frame, delays hold the painted value, and reduced motion
//! snaps (or keeps opt-out springs running).

use nativeview_abi::ColorRgba;
use nativeview_compositor::{CompositorFrameHook, NodeTargets};
use nativeview_engine::{
    FrameTickHook, ScenePublishOverrides, OVERRIDE_BACKGROUND,
    OVERRIDE_BORDER_COLOR, OVERRIDE_BORDER_RADIUS, OVERRIDE_OPACITY, OVERRIDE_TEXT_COLOR,
    OVERRIDE_TRANSFORM,
};
use crate::engine::{ChannelValues, CornerValue};
use crate::{
    DeclarativeMotionTickHook, EasingCurve, Motion, SpringSpec, SpringState, TransitionProperty,
    TransitionSpec, Transitions,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::shape::RectShape;
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_tables::tables::{register_core_tables, Transform, Typography, Visual};
use nativeview_tables::transform::Transform2D;

use super::{channel_values, targets_values, MotionDriver};

const DT: f32 = 1.0 / 120.0;

fn spring() -> SpringSpec {
    SpringSpec::new(170.0, 12.0, 1.0)
}

fn springs_everywhere() -> Vec<TransitionSpec> {
    vec![TransitionSpec::spring(TransitionProperty::All, spring())]
}

/// Authored values of the six channels.
#[derive(Clone, Copy)]
struct Pose {
    bg: ColorRgba,
    border: ColorRgba,
    radius: f32,
    opacity: f32,
    text: ColorRgba,
    tx: f32,
    scale: f32,
}

const A: Pose = Pose {
    bg: ColorRgba::rgb(0, 0, 0),
    border: ColorRgba::rgb(0, 40, 80),
    radius: 0.0,
    opacity: 0.0,
    text: ColorRgba::rgb(0, 0, 0),
    tx: 0.0,
    scale: 1.0,
};
const B: Pose = Pose {
    bg: ColorRgba::rgb(255, 200, 100),
    border: ColorRgba::rgb(240, 10, 200),
    radius: 24.0,
    opacity: 1.0,
    text: ColorRgba::rgb(250, 250, 250),
    tx: 200.0,
    scale: 2.0,
};

fn apply_pose(tx: &mut Transaction<'_>, node: NodeId, p: Pose) {
    tx.edit::<Visual>(node)
        .background(Rgba::from(p.bg))
        .border_color(Rgba::from(p.border))
        .border_radius(p.radius)
        .opacity(p.opacity);
    tx.edit::<Typography>(node).color(Rgba::from(p.text));
    tx.edit::<Transform>(node).translate_x(p.tx).scale_x(p.scale);
}

fn write_pose(store: &mut NodeStore, node: NodeId, p: Pose) -> ChangeSet {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    apply_pose(&mut tx, node, p);
    tx.commit_into(&mut changes);
    changes
}

fn setup(specs: &[TransitionSpec]) -> (NodeStore, NodeId, ChangeSet) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new(specs.to_vec())));
        apply_pose(&mut tx, n, A);
        tx.commit_into(&mut changes);
        n
    };
    (store, node, changes)
}

/// Skia's resolved paint targets, read straight from the store rows.
pub(crate) fn targets(store: &NodeStore) -> impl Fn(NodeId) -> NodeTargets + '_ {
    |id| {
        let v = store.try_row::<Visual>(id);
        let t = store.try_row::<Transform>(id);
        NodeTargets {
            visual: VisualSnapshot {
                background: v.as_ref().map_or(ColorRgba::TRANSPARENT, |v| v.background().into()),
                border_color: v.as_ref().map_or(ColorRgba::TRANSPARENT, |v| v.border_color().into()),
                border_radius: v.as_ref().map_or(0.0, |v| v.border_radius()),
                corner_curve: v.as_ref().map_or(Default::default(), |v| v.corner_curve()),
                opacity: v.as_ref().map_or(1.0, |v| v.opacity()),
                text_color: store
                    .try_row::<Typography>(id)
                    .map_or(ColorRgba::BLACK, |t| t.color().into()),
                ..VisualSnapshot::default()
            },
            transform: t.map_or(Transform2D::IDENTITY, Transform2D::from_ref),
            border_shape: v.as_ref().map_or(nativeview_store::ResourceId::NONE, |v| v.border_shape()),
            filter: v.as_ref().map_or(nativeview_store::ResourceId::NONE, |v| v.filter()),
            backdrop_filter: v.as_ref().map_or(nativeview_store::ResourceId::NONE, |v| v.backdrop_filter()),
        }
    }
}

pub(crate) fn driver_values(driver: &MotionDriver, store: &NodeStore, node: NodeId) -> ChannelValues {
    let t = targets(store)(node);
    let mut style = t.visual;
    driver.apply_visual(node, &mut style);
    let corners = match driver.resolve_border_shape(node) {
        Some(shape) => CornerValue { shape: Some(shape), authored: true },
        None => targets_values(store, &t).corners.with_scalar_radius(style.border_radius),
    };
    let authored = targets_values(store, &t);
    // Published lists are sanitized when encoded; compare the values a renderer uses.
    let list = |backdrop, base: nativeview_tables::filter::FilterList| {
        driver.resolve_filter(node, backdrop).unwrap_or(base).sanitized()
    };
    ChannelValues {
        filter: list(false, authored.filter),
        backdrop_filter: list(true, authored.backdrop_filter),
        ..channel_values(&style, driver.resolve_transform(node, Some(t.transform)).expect("transform"), corners)
    }
}

fn hook_values(out: &ScenePublishOverrides, node: NodeId, base: ChannelValues) -> ChannelValues {
    let resource = |field: u32| {
        out.resources.iter().rev().find(|r| r.node == node && r.field == field).map(|r| out.resource_payload(r))
    };
    let shape = resource(nativeview_engine::OVERRIDE_RES_BORDER_SHAPE).and_then(RectShape::from_words);
    let filter = |field| resource(field).and_then(nativeview_tables::filter::FilterListView::new).map(|v| v.functions());
    let base = ChannelValues {
        filter: filter(nativeview_engine::OVERRIDE_RES_FILTER).unwrap_or(base.filter),
        backdrop_filter: filter(nativeview_engine::OVERRIDE_RES_BACKDROP_FILTER).unwrap_or(base.backdrop_filter),
        ..base
    };
    let Some(ov) = out.entries.iter().find(|o| o.node == node) else {
        return ChannelValues { corners: shape.map_or(base.corners, |s| CornerValue { shape: Some(s), authored: true }), ..base };
    };
    let has = |f| ov.mask & f != 0;
    ChannelValues {
        background: if has(OVERRIDE_BACKGROUND) { ov.background } else { base.background },
        border_color: if has(OVERRIDE_BORDER_COLOR) { ov.border_color } else { base.border_color },
        border_radius: if has(OVERRIDE_BORDER_RADIUS) { ov.border_radius } else { base.border_radius },
        opacity: if has(OVERRIDE_OPACITY) { ov.opacity } else { base.opacity },
        text_color: if has(OVERRIDE_TEXT_COLOR) { ov.text_color } else { base.text_color },
        transform: if has(OVERRIDE_TRANSFORM) { ov.transform } else { base.transform },
        corners: if let Some(s) = shape {
            CornerValue { shape: Some(s), authored: true }
        } else if has(OVERRIDE_BORDER_RADIUS) {
            base.corners.with_scalar_radius(ov.border_radius)
        } else {
            base.corners
        },
        ..base
    }
}

/// Native-host frame: tick then publish (a commit frame's tick only presents the start value).
fn hook_frame(hook: &mut DeclarativeMotionTickHook, store: &mut NodeStore, node: NodeId) -> ChannelValues {
    let mut scratch = ChangeSet::default();
    let mut tx = store.tx();
    hook.tick(&mut tx, DT, 0);
    tx.commit_into(&mut scratch);
    let mut out = ScenePublishOverrides::default();
    hook.collect_publish_overrides(&mut out);
    let t = targets(store)(node);
    hook_values(&out, node, targets_values(store, &t))
}

/// Paint-relevant presented value of every channel, as `f32` axes for direction checks.
fn axes(v: &ChannelValues) -> [f32; 9] {
    [
        f32::from(v.background.r),
        f32::from(v.border_color.r),
        v.border_radius,
        v.opacity,
        f32::from(v.text_color.r),
        v.transform.translate_x,
        v.transform.scale_x,
        f32::from(v.background.g),
        f32::from(v.border_color.b),
    ]
}

#[test]
fn skia_spring_interruption_keeps_velocity_on_every_channel() {
    let (mut store, node, changes) = setup(&springs_everywhere());
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &targets(&store));
    let changes = write_pose(&mut store, node, B);
    driver.after_commit(&store, &changes, &targets(&store));

    let mut reference = [
        SpringState::new(A.radius, B.radius),
        SpringState::new(A.opacity, B.opacity),
        SpringState::new(A.tx, B.tx),
        SpringState::new(A.scale, B.scale),
    ];
    let scalars = |v: &ChannelValues| [v.border_radius, v.opacity, v.transform.translate_x, v.transform.scale_x];
    let mut prev = driver_values(&driver, &store, node);
    let mut cur = prev;
    for _ in 0..5 {
        assert!(driver.advance(DT));
        prev = cur;
        cur = driver_values(&driver, &store, node);
        for r in &mut reference {
            r.step(&spring(), DT);
        }
        for (r, v) in reference.iter().zip(scalars(&cur)) {
            assert_eq!(r.value.to_bits(), v.to_bits(), "scalar channels follow the reference spring");
        }
    }
    for (i, (p, c)) in axes(&prev).iter().zip(axes(&cur)).enumerate() {
        assert!(c > *p, "axis {i} rises toward B before the interruption ({p} -> {c})");
    }

    // Interrupt mid-flight back to A (below every current value).
    let changes = write_pose(&mut store, node, A);
    driver.after_commit(&store, &changes, &targets(&store));
    assert_eq!(driver_values(&driver, &store, node), cur, "retarget paints the in-flight value");
    for (r, to) in reference.iter_mut().zip([A.radius, A.opacity, A.tx, A.scale]) {
        r.retarget(to);
    }
    assert!(driver.advance(DT));
    let next = driver_values(&driver, &store, node);
    for r in &mut reference {
        r.step(&spring(), DT);
    }
    for (r, v) in reference.iter().zip(scalars(&next)) {
        assert_eq!(r.value.to_bits(), v.to_bits(), "velocity carried through the retarget");
    }
    // A rest restart would immediately fall toward A; live velocity keeps every axis rising.
    for (i, (c, n)) in axes(&cur).iter().zip(axes(&next)).enumerate() {
        assert!(n > *c, "axis {i} keeps its momentum after the interruption ({c} -> {n})");
    }
    for _ in 0..2000 {
        if !driver.advance(DT) {
            break;
        }
    }
    assert!(!driver.needs_next_frame());
    let t = targets(&store)(node);
    assert_eq!(driver_values(&driver, &store, node), targets_values(&store, &t));
}

#[test]
fn skia_driver_and_declarative_hook_trajectories_match_frame_for_frame() {
    let specs = [
        TransitionSpec::spring(TransitionProperty::BackgroundColor, spring()),
        TransitionSpec::new(TransitionProperty::BorderColor, 150).easing(EasingCurve::Linear).delay_ms(30),
        TransitionSpec::spring(TransitionProperty::BorderRadius, SpringSpec::bouncy()).delay_ms(20),
        TransitionSpec::spring(TransitionProperty::Opacity, SpringSpec::snappy()),
        TransitionSpec::new(TransitionProperty::Color, 200).easing(EasingCurve::EaseInOut),
        TransitionSpec::spring(TransitionProperty::Transform, spring()),
    ];
    let (mut store, node, changes) = setup(&specs);
    let mut driver = MotionDriver::new();
    let mut hook = DeclarativeMotionTickHook::new();
    driver.after_commit(&store, &changes, &targets(&store));
    hook.on_commit(&store, &changes);

    let mut frames = 0usize;
    for (pose, run) in [(B, 14usize), (A, usize::MAX)] {
        let changes = write_pose(&mut store, node, pose);
        driver.after_commit(&store, &changes, &targets(&store));
        hook.on_commit(&store, &changes);
        // Commit frame: both present the retarget start value without stepping.
        assert_eq!(hook_frame(&mut hook, &mut store, node), driver_values(&driver, &store, node));
        for _ in 0..run {
            driver.advance(DT);
            let h = hook_frame(&mut hook, &mut store, node);
            assert_eq!(h, driver_values(&driver, &store, node), "frame {frames}");
            frames += 1;
            let hook_idle = hook.active_node_count() == 0;
            assert_eq!(hook_idle, !driver.needs_next_frame(), "both settle on frame {frames}");
            if hook_idle {
                break;
            }
            assert!(frames < 4000, "settles");
        }
    }
    assert!(hook.active_node_count() == 0 && !driver.needs_next_frame());
}

#[test]
fn skia_spring_delay_holds_the_painted_value_then_steps_the_remainder() {
    let (mut store, node, changes) = setup(&[TransitionSpec::spring(TransitionProperty::Opacity, spring()).delay_ms(50)]);
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &targets(&store));
    let changes = write_pose(&mut store, node, Pose { opacity: 1.0, ..A });
    driver.after_commit(&store, &changes, &targets(&store));
    assert!(driver.needs_next_frame());
    let (mut paint, mut comp) = (Vec::new(), Vec::new());
    assert!(!driver.advance_collecting(0.04, &mut comp, &mut paint), "inside the delay");
    assert!(comp.is_empty() && paint.is_empty());
    assert_eq!(driver_values(&driver, &store, node).opacity, 0.0);
    assert!(driver.advance_collecting(0.02, &mut comp, &mut paint));
    assert_eq!((comp.as_slice(), paint.is_empty()), (&[node][..], true), "opacity is composite-only");
    let mut reference = SpringState::new(0.0, 1.0);
    reference.step(&spring(), 0.01);
    // `0.04 + 0.02 - 0.05` leaves `0.01 ± 1 ulp` of stepping time.
    assert!((driver_values(&driver, &store, node).opacity - reference.value).abs() < 1e-6);
}

#[test]
fn skia_reduced_motion_snaps_in_flight_springs_and_keeps_opt_outs() {
    let (mut store, node, changes) = setup(&springs_everywhere());
    let mut driver = MotionDriver::new();
    driver.after_commit(&store, &changes, &targets(&store));
    let changes = write_pose(&mut store, node, B);
    driver.after_commit(&store, &changes, &targets(&store));
    for _ in 0..4 {
        driver.advance(DT);
    }
    let (mut comp, mut paint) = (Vec::new(), Vec::new());
    assert!(driver.set_reduce_animations_collecting(&store, true, &mut comp, &mut paint));
    assert!(!driver.needs_next_frame(), "every in-flight spring snapped");
    assert_eq!(comp, [node]);
    assert_eq!(paint, [node]);
    let at_b = driver_values(&driver, &store, node);
    let t = targets(&store)(node);
    assert_eq!(at_b, targets_values(&store, &t));
    // New retargets under reduced motion jump.
    let changes = write_pose(&mut store, node, A);
    driver.after_commit(&store, &changes, &targets(&store));
    assert!(!driver.needs_next_frame());

    // Opt-out specs keep springing under reduced motion.
    let keep = [TransitionSpec::spring(TransitionProperty::All, spring()).reduced_motion_instant(false)];
    let (mut store, node, changes) = setup(&keep);
    let mut driver = MotionDriver::new();
    driver.set_reduce_animations(true);
    driver.after_commit(&store, &changes, &targets(&store));
    let changes = write_pose(&mut store, node, B);
    driver.after_commit(&store, &changes, &targets(&store));
    assert!(driver.needs_next_frame());
    assert!(driver.advance(DT));
    let mid = driver_values(&driver, &store, node);
    assert!(mid.opacity > 0.0 && mid.opacity < 1.0 && mid.transform.translate_x < B.tx);
}

#[test]
fn skia_driver_and_declarative_hook_corner_shape_trajectories_match_frame_for_frame() {
    use nativeview_tables::shape::{BoxShape, BoxShapeRes, CornerKind, CornerSpec};
    let shape_of = |kind, r| BoxShapeRes(BoxShape::Rect { corners: [CornerSpec::new(r, kind); 4] });
    let specs = [TransitionSpec::spring(TransitionProperty::CornerShape, SpringSpec::bouncy())];
    let (mut store, node, changes) = setup(&specs);
    let mut driver = MotionDriver::new();
    let mut hook = DeclarativeMotionTickHook::new();
    driver.after_commit(&store, &changes, &targets(&store));
    hook.on_commit(&store, &changes);

    let mut frames = 0usize;
    for (kind, r, curve) in [
        (CornerKind::Bevel, 20.0, None),
        (CornerKind::Squircle, 8.0, None),
        // Back to scalar corners with a curve change: the shape animates back to them.
        (CornerKind::Round, 12.0, Some(nativeview_tables::tables::CornerCurve::Continuous)),
    ] {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        match curve {
            None => {
                tx.edit::<Visual>(node).border_shape(Some(&shape_of(kind, r)));
            }
            Some(c) => {
                tx.edit::<Visual>(node).border_shape(None).border_radius(r).corner_curve(c);
            }
        }
        tx.commit_into(&mut changes);
        driver.after_commit(&store, &changes, &targets(&store));
        hook.on_commit(&store, &changes);
        assert_eq!(hook_frame(&mut hook, &mut store, node), driver_values(&driver, &store, node));
        assert!(driver.resolve_border_shape(node).is_some(), "the driver paints an in-flight shape");
        loop {
            driver.advance(DT);
            let h = hook_frame(&mut hook, &mut store, node);
            assert_eq!(h, driver_values(&driver, &store, node), "frame {frames}");
            frames += 1;
            let hook_idle = hook.active_node_count() == 0;
            assert_eq!(hook_idle, !driver.needs_next_frame(), "both settle on frame {frames}");
            if hook_idle {
                break;
            }
            assert!(frames < 4000, "settles");
        }
        assert_eq!(driver.resolve_border_shape(node), None, "settled on the authored corners");
    }
}

#[test]
fn skia_driver_and_declarative_hook_filter_trajectories_match_frame_for_frame() {
    use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
    let list = |l: &[Filter]| (!l.is_empty()).then(|| FilterListRes(FilterList::from_slice(l)));
    let specs = [
        TransitionSpec::spring(TransitionProperty::Filter, SpringSpec::bouncy()),
        TransitionSpec::new(TransitionProperty::BackdropFilter, 250).easing(EasingCurve::EaseInOut),
    ];
    let (mut store, node, changes) = setup(&specs);
    let mut driver = MotionDriver::new();
    let mut hook = DeclarativeMotionTickHook::new();
    driver.after_commit(&store, &changes, &targets(&store));
    hook.on_commit(&store, &changes);

    let mut frames = 0usize;
    for (filter, backdrop) in [
        (vec![Filter::Blur(8.0), Filter::Saturate(2.0)], vec![Filter::Blur(16.0)]),
        (vec![Filter::Blur(0.0), Filter::Saturate(1.0), Filter::HueRotate(180.0)], vec![]),
        (vec![], vec![Filter::Blur(4.0), Filter::Opacity(0.5)]),
    ] {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Visual>(node).filter(list(&filter).as_ref()).backdrop_filter(list(&backdrop).as_ref());
        tx.commit_into(&mut changes);
        driver.after_commit(&store, &changes, &targets(&store));
        hook.on_commit(&store, &changes);
        assert_eq!(hook_frame(&mut hook, &mut store, node), driver_values(&driver, &store, node));
        loop {
            driver.advance(DT);
            let h = hook_frame(&mut hook, &mut store, node);
            assert_eq!(h, driver_values(&driver, &store, node), "frame {frames}");
            frames += 1;
            let hook_idle = hook.active_node_count() == 0;
            assert_eq!(hook_idle, !driver.needs_next_frame(), "both settle on frame {frames}");
            if hook_idle {
                break;
            }
            assert!(frames < 4000, "settles");
        }
        assert_eq!(driver.resolve_filter(node, false), None, "settled on the authored list");
    }
    assert!(frames > 30, "the lists animated");
}

#[test]
fn skia_driver_and_declarative_hook_blur_enter_exit_trajectories_match() {
    use nativeview_tables::filter::{Filter, FilterList};
    use crate::{update_presence_motion, write_starting_pose, ExitToken, FadeIn, FadeOut};

    let blur_of = |v: &ChannelValues| match v.filter.as_slice() {
        [] => 0.0,
        [Filter::Blur(px)] => *px,
        other => panic!("expected blur or none, got {other:?}"),
    };

    register_core_tables();
    let enter = FadeIn::new().blur(4.0).duration_ms(120).easing(EasingCurve::Linear);
    let exit = FadeOut::new().blur(4.0).duration_ms(120).easing(EasingCurve::Linear);
    let enter_pose = enter.as_pose().expect("enter pose");
    let exit_pose = exit.as_pose().expect("exit pose");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).opacity(1.0);
        write_starting_pose(&mut tx, n, Some(enter_pose));
        update_presence_motion(&mut tx, n, |p| {
            p.enter = Some(enter.spec);
            p.exit = Some((exit_pose, exit.spec));
        });
        tx.commit_into(&mut changes);
        n
    };

    let mut driver = MotionDriver::new();
    let mut hook = DeclarativeMotionTickHook::new();
    driver.after_commit(&store, &changes, &targets(&store));
    hook.on_commit(&store, &changes);

    // Enter: starts at blur(4.0) on frame 0 and de-blurs smoothly to none with frame-for-frame parity.
    let d0 = driver_values(&driver, &store, node);
    let h0 = hook_frame(&mut hook, &mut store, node);
    assert_eq!(h0, d0, "enter frame 0 parity");
    assert!((blur_of(&d0) - 4.0).abs() < 1e-4, "enter starts at blur(4.0), got {:?}", d0.filter);

    let mut prev_blur = blur_of(&d0);
    let mut enter_frames = 0usize;
    loop {
        driver.advance(DT);
        let h = hook_frame(&mut hook, &mut store, node);
        let d = driver_values(&driver, &store, node);
        assert_eq!(h, d, "enter frame {enter_frames} parity");
        let cur = blur_of(&d);
        assert!(cur <= prev_blur + 1e-5, "enter blur decreases: {prev_blur} -> {cur}");
        prev_blur = cur;
        enter_frames += 1;
        let idle = hook.active_node_count() == 0;
        assert_eq!(idle, !driver.needs_next_frame(), "enter settles together on frame {enter_frames}");
        if idle {
            break;
        }
        assert!(enter_frames < 200);
    }
    assert!(enter_frames >= 10);
    assert_eq!(driver.resolve_filter(node, false), None, "settled enter clears filter override");
    assert_eq!(driver_values(&driver, &store, node).filter, FilterList::NONE);

    // Exit: none -> blur(4.0) with frame-for-frame parity, then holds blur(4.0) on both drivers!
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        update_presence_motion(&mut tx, node, |p| p.exiting = Some(ExitToken::next()));
        tx.commit_into(&mut changes);
    }
    driver.after_commit(&store, &changes, &targets(&store));
    hook.on_commit(&store, &changes);
    let d_exit0 = driver_values(&driver, &store, node);
    let h_exit0 = hook_frame(&mut hook, &mut store, node);
    assert_eq!(h_exit0, d_exit0, "exit frame 0 parity");
    assert_eq!(blur_of(&d_exit0), 0.0, "exit starts at blur(0)");

    let mut prev_blur = 0.0f32;
    let mut exit_frames = 0usize;
    loop {
        driver.advance(DT);
        let h = hook_frame(&mut hook, &mut store, node);
        let d = driver_values(&driver, &store, node);
        assert_eq!(h, d, "exit frame {exit_frames} parity");
        let cur = blur_of(&d);
        assert!(cur >= prev_blur - 1e-5, "exit blur increases: {prev_blur} -> {cur}");
        prev_blur = cur;
        exit_frames += 1;
        let idle = hook.active_node_count() == 0;
        assert_eq!(idle, !driver.needs_next_frame(), "exit settles together on frame {exit_frames}");
        if idle {
            break;
        }
        assert!(exit_frames < 200);
    }
    assert!(exit_frames >= 10);
    assert_eq!(
        driver.resolve_filter(node, false),
        Some(FilterList::from_slice(&[Filter::Blur(4.0)])),
        "settled exit must hold blur(4.0) on MotionDriver"
    );
    assert_eq!(
        hook_frame(&mut hook, &mut store, node),
        driver_values(&driver, &store, node),
        "held exit pose matches on both drivers"
    );
}
