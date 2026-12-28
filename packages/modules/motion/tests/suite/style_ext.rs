//! Unit, merge/clear/override, `CountingAlloc` zero-alloc, and `DeclarativeMotionTickHook`
//! entry-pose integration tests for [`MotionStyleSpec`] and [`TypedStyleMotionExt`].

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_engine::{FrameTickHook, ScenePublishOverrides, TickDemand};
use nativeview_motion::{
    register_motion_style_hook, write_motion_specs, write_scroll_animations,
    AnimationSpec, Animations, DeclarativeMotionTickHook, EasingCurve, Motion, MotionStyleSpec,
    ScrollAnimationSpec, StartingPose,
    ScrollAnimations, ScrollDrivenProperty, ScrollTimelineSource, SpringSpec, TransitionProperty,
    TransitionSpec, TransitionTarget, Transitions, TypedStyleMotionExt,
    DEFAULT_TRANSITION_DURATION_MS, MAX_STYLE_TRANSITIONS,
};
use nativeview_store::{ChangeSet, NodeStore, Rgba};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{register_core_tables, Transform, Visual};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::count_allocs;

fn collect_node_transitions(store: &NodeStore, node: NodeId) -> Vec<TransitionSpec> {
    let Some(row) = store.try_row::<Motion>(node) else {
        return Vec::new();
    };
    let Some(view) = store.resource::<Transitions>(row.transitions()) else {
        return Vec::new();
    };
    view.iter().collect()
}

#[test]
fn target_builders_and_timing_curves_lower_to_expected_motion_specs() {
    register_core_tables();
    register_motion_style_hook();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (n_colors, n_tf, n_op, n_layout, n_all, n_spring, n_spring_override) = {
        let mut tx = store.tx();
        let nodes = [
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
        ];
        tx.set_children(NodeId::ROOT, &nodes);

        TypedStyle::new()
            .transition_colors()
            .duration_ms(220)
            .delay_ms(30)
            .ease_in_out()
            .apply_to_tx(&mut tx, nodes[0]);

        TypedStyle::new()
            .transition_transform()
            .ease_linear()
            .apply_to_tx(&mut tx, nodes[1]);

        TypedStyle::new()
            .transition_opacity()
            .duration_ms(120)
            .ease_in()
            .reduced_motion_instant(false)
            .apply_to_tx(&mut tx, nodes[2]);

        TypedStyle::new()
            .transition_layout()
            .duration_ms(260)
            .ease_out()
            .apply_to_tx(&mut tx, nodes[3]);

        TypedStyle::new()
            .transition_all()
            .duration_ms(180)
            .apply_to_tx(&mut tx, nodes[4]);

        TypedStyle::new()
            .transition_transform()
            .spring_snappy()
            .apply_to_tx(&mut tx, nodes[5]);

        TypedStyle::new()
            .transition_opacity()
            .spring_bouncy()
            .duration_ms(350)
            .apply_to_tx(&mut tx, nodes[6]);

        tx.commit_into(&mut changes);
        (nodes[0], nodes[1], nodes[2], nodes[3], nodes[4], nodes[5], nodes[6])
    };

    // Colors: BackgroundColor, Color, BorderColor
    let colors = collect_node_transitions(&store, n_colors);
    assert_eq!(colors.len(), 3);
    assert_eq!(
        colors.iter().map(|s| s.property).collect::<Vec<_>>(),
        vec![
            TransitionProperty::BackgroundColor,
            TransitionProperty::Color,
            TransitionProperty::BorderColor,
        ]
    );
    for s in &colors {
        assert_eq!(s.duration_ms.0, 220);
        assert_eq!(s.delay_ms.0, 30);
        assert_eq!(s.easing, EasingCurve::EaseInOut);
        assert!(s.reduced_motion_instant);
    }

    // Transform with default duration (150ms) and linear easing
    let tf = collect_node_transitions(&store, n_tf);
    assert_eq!(tf.len(), 1);
    assert_eq!(tf[0].property, TransitionProperty::Transform);
    assert_eq!(tf[0].duration_ms.0, DEFAULT_TRANSITION_DURATION_MS);
    assert_eq!(tf[0].easing, EasingCurve::Linear);

    // Opacity with opt-out reduced_motion_instant
    let op = collect_node_transitions(&store, n_op);
    assert_eq!(op.len(), 1);
    assert_eq!(op[0].property, TransitionProperty::Opacity);
    assert_eq!(op[0].duration_ms.0, 120);
    assert_eq!(op[0].easing, EasingCurve::EaseIn);
    assert!(!op[0].reduced_motion_instant);

    // Layout: Inset, Width, Height, Padding, Gap
    let layout = collect_node_transitions(&store, n_layout);
    assert_eq!(
        layout.iter().map(|s| s.property).collect::<Vec<_>>(),
        vec![
            TransitionProperty::Inset,
            TransitionProperty::Width,
            TransitionProperty::Height,
            TransitionProperty::Padding,
            TransitionProperty::Gap,
        ]
    );
    assert_eq!(layout[0].duration_ms.0, 260);
    assert_eq!(layout[0].easing, EasingCurve::EaseOut);

    // All
    let all = collect_node_transitions(&store, n_all);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].property, TransitionProperty::All);
    assert_eq!(all[0].duration_ms.0, 180);

    // Spring settle duration computed automatically when duration_ms is unset
    let spring = collect_node_transitions(&store, n_spring);
    assert_eq!(spring.len(), 1);
    assert_eq!(spring[0].easing, EasingCurve::Spring(SpringSpec::snappy()));
    let expected_snappy_ms = (SpringSpec::snappy().settle_duration_s() * 1000.0).round() as u32;
    assert_eq!(spring[0].duration_ms.0, expected_snappy_ms);

    // Explicit duration_ms overrides spring auto settle duration
    let spring_ov = collect_node_transitions(&store, n_spring_override);
    assert_eq!(spring_ov.len(), 1);
    assert_eq!(spring_ov[0].easing, EasingCurve::Spring(SpringSpec::bouncy()));
    assert_eq!(spring_ov[0].duration_ms.0, 350);

    // Gentle spring preset check
    let gentle = TypedStyle::new().transition_all().spring_gentle();
    assert_eq!(
        gentle.motion_style().and_then(|m| m.easing),
        Some(EasingCurve::Spring(SpringSpec::gentle()))
    );
}

#[test]
fn merge_override_color_preservation_and_clear_semantics() {
    register_core_tables();
    register_motion_style_hook();
    let base = TypedStyle::new()
        .bg(ColorRgba::rgb(24, 24, 27))
        .transition_colors()
        .duration_ms(200)
        .ease_out();

    // Fixed color setters and merging a style with only color changes preserve MotionStyleSpec.
    let recolored = base
        .clone()
        .bg(ColorRgba::rgb(37, 99, 235))
        .color(ColorRgba::WHITE)
        .border_color(ColorRgba::rgb(148, 163, 184))
        .merged(&TypedStyle::new().bg(ColorRgba::rgb(15, 23, 42)));
    let spec = recolored.motion_style().expect("motion spec preserved across color writes");
    assert_eq!(spec.target, Some(TransitionTarget::Colors));
    assert_eq!(spec.duration_ms, Some(nativeview_abi::DurationMs(200)));

    // Partial fragment merge overrides only the fields it specifies.
    let tweaked = base
        .clone()
        .merged(&TypedStyle::new().duration_ms(320).delay_ms(40).spring_gentle());
    let t_spec = tweaked.motion_style().expect("merged motion spec");
    assert_eq!(t_spec.target, Some(TransitionTarget::Colors));
    assert_eq!(t_spec.duration_ms, Some(nativeview_abi::DurationMs(320)));
    assert_eq!(t_spec.delay_ms, Some(nativeview_abi::DurationMs(40)));
    assert_eq!(t_spec.easing, Some(EasingCurve::Spring(SpringSpec::gentle())));

    // `transition_none()` suppresses transitions on merge and clears existing Motion rows.
    let suppressed = tweaked.clone().merged(&TypedStyle::new().transition_none());
    assert_eq!(suppressed.motion_style().and_then(|m| m.target), Some(TransitionTarget::None));
    let mut buf = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
    assert_eq!(write_motion_specs(suppressed.motion_style().unwrap(), &mut buf), 0);

    // Apply -> suppress -> clear_diff_from with and without coexisting scroll animations.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (plain_node, scroll_node, fresh_none_node) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c]);

        base.apply_to_tx(&mut tx, a);
        base.apply_to_tx(&mut tx, b);
        write_scroll_animations(
            &mut tx,
            b,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::nearest_scroll(false),
                0.0,
                1.0,
            )],
        );
        // `transition_none()` on a fresh node without a Motion row allocates nothing.
        TypedStyle::new().transition_none().apply_to_tx(&mut tx, c);

        tx.commit_into(&mut changes);
        (a, b, c)
    };

    assert!(store.has::<Motion>(plain_node));
    assert!(store.has::<Motion>(scroll_node));
    assert!(!store.has::<Motion>(fresh_none_node));

    // Switching `plain_node` to `suppressed` detaches `Motion` (no scroll animations).
    // Clearing `scroll_node` via `clear_diff_from(None)` clears transitions while preserving `scroll_animations`.
    {
        let mut tx = store.tx();
        suppressed.apply_to_tx_with_prev(Some(&base), &mut tx, plain_node, None);
        base.clear_diff_from(None, &mut tx, scroll_node, None);
        tx.commit_into(&mut changes);
    }

    assert!(!store.has::<Motion>(plain_node), "plain node detaches empty Motion row");
    assert!(store.has::<Motion>(scroll_node), "scroll_animations keep Motion row alive");
    assert!(collect_node_transitions(&store, scroll_node).is_empty());
    let scroll_res = store
        .resource::<ScrollAnimations>(store.row::<Motion>(scroll_node).scroll_animations());
    assert!(scroll_res.is_some(), "scroll_animations preserved when clearing transitions");
}

#[test]
fn starting_opacity_and_scale_enter_automatically_on_mount() {
    register_core_tables();
    register_motion_style_hook();
    let style = TypedStyle::new()
        .opacity(1.0)
        .scale(1.0)
        .duration_ms(200)
        .ease_linear()
        .starting_opacity(0.0)
        .starting_scale(0.9);

    // Non-finite inputs are ignored; -0.0 canonicalizes to +0.0.
    let sanitized = TypedStyle::new()
        .starting_opacity(-0.0)
        .starting_opacity(f32::NAN)
        .starting_scale(-0.0)
        .starting_scale(f32::INFINITY);
    let san_spec = sanitized.motion_style().expect("spec");
    assert_eq!(san_spec.starting_opacity, Some(0.0));
    assert_eq!(san_spec.starting_scale, Some(0.0));
    assert!(!san_spec.starting_opacity.unwrap().is_sign_negative());
    assert!(!san_spec.starting_scale.unwrap().is_sign_negative());

    let pose = style.starting_pose().expect("starting pose");
    assert_eq!(pose.opacity, Some(0.0));
    assert_eq!(pose.transform, Some(Transform2D::scale(0.9)));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        style.apply_to_tx(&mut tx, n);
        // Ensure Visual and Transform rows exist with final target values.
        tx.edit::<Visual>(n).opacity(1.0);
        tx.edit::<Transform>(n).scale_x(1.0).scale_y(1.0);
        tx.commit_into(&mut changes);
        n
    };

    // Implicitly lowered [Opacity, Transform] specs for the starting pose.
    let specs = collect_node_transitions(&store, node);
    assert_eq!(
        specs.iter().map(|s| s.property).collect::<Vec<_>>(),
        vec![TransitionProperty::Opacity, TransitionProperty::Transform]
    );

    // `starting:*` lowers to the `nv.motion` starting pose: the hook enters the newly created
    // node on its own, with no `trigger_enter` call.
    let row = store.try_row::<Motion>(node).expect("motion row");
    let lowered = store.resource::<StartingPose>(row.starting_pose()).expect("starting pose resource");
    assert_eq!(lowered.pose(), pose);
    let mut hook = DeclarativeMotionTickHook::new();
    let _ = hook.on_commit(&store, &changes);

    // Frame 0 presents the starting pose (`opacity = 0.0`, `scale = 0.9`).
    let frame0_demand = {
        let mut tx = store.tx();
        let d = hook.tick(&mut tx, 0.016, 16);
        tx.commit_into(&mut changes);
        d
    };
    assert_eq!(frame0_demand, TickDemand::NextFrame);

    let mut overrides = ScenePublishOverrides::default();
    hook.collect_publish_overrides(&mut overrides);
    let ov0 = overrides
        .entries
        .iter()
        .find(|e| e.node == node)
        .expect("frame 0 starting pose override");
    assert!(ov0.opacity.abs() < 1e-4, "frame 0 opacity should start at 0.0, got {}", ov0.opacity);
    assert!(
        (ov0.transform.scale_x - 0.9).abs() < 1e-4,
        "frame 0 scale should start at 0.9, got {}",
        ov0.transform.scale_x
    );

    // Next tick advances halfway through the 200ms linear enter transition (100ms).
    let demand = {
        let mut tx = store.tx();
        let d = hook.tick(&mut tx, 0.1, 116);
        tx.commit_into(&mut changes);
        d
    };
    assert_eq!(demand, TickDemand::NextFrame);

    overrides.clear();
    hook.collect_publish_overrides(&mut overrides);
    let ov = overrides
        .entries
        .iter()
        .find(|e| e.node == node)
        .expect("active enter override");
    assert!((ov.opacity - 0.5).abs() < 1e-2, "expected ~0.5 opacity midpoint, got {}", ov.opacity);
    assert!(
        (ov.transform.scale_x - 0.95).abs() < 1e-2,
        "expected ~0.95 scale midpoint, got {}",
        ov.transform.scale_x
    );

    // Tick past 200ms -> settles cleanly to idle.
    let settled = {
        let mut tx = store.tx();
        let d = hook.tick(&mut tx, 0.15, 266);
        tx.commit_into(&mut changes);
        d
    };
    assert_eq!(settled, TickDemand::Idle);
}

#[test]
fn motion_style_extension_clone_merge_noop_apply_and_clear_are_zero_alloc() {
    register_core_tables();
    register_motion_style_hook();
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    let style_a = TypedStyle::new()
        .transition_colors()
        .duration_ms(180)
        .ease_out();
    let style_override = TypedStyle::new().duration_ms(240).delay_ms(20);
    let style_equivalent = TypedStyle::new()
        .transition_colors()
        .duration_ms(180)
        .ease_out();

    // 1. Cloning a TypedStyle with MotionStyleSpec is 0 allocs (Arc::clone).
    let (_, clone_allocs) = count_allocs(|| {
        for _ in 0..64 {
            let c = style_a.clone();
            std::hint::black_box(&c);
        }
    });
    assert_eq!(clone_allocs, 0, "TypedStyle::clone with MotionStyleSpec must allocate 0 bytes");

    // 2. Merging into a uniquely-owned TypedStyle with MotionStyleSpec is 0 allocs.
    let mut unique = TypedStyle::new()
        .transition_colors()
        .duration_ms(180)
        .ease_out();
    let (_, merge_allocs) = count_allocs(|| {
        for _ in 0..32 {
            unique.merge(&style_override);
        }
    });
    assert_eq!(merge_allocs, 0, "in-place MotionStyleSpec merge must allocate 0 bytes");
    assert_eq!(unique.motion_style().and_then(|m| m.duration_ms), Some(nativeview_abi::DurationMs(240)));
    assert_eq!(unique.motion_style().and_then(|m| m.delay_ms), Some(nativeview_abi::DurationMs(20)));

    // 3. No-op diff apply (`apply_to_tx_with_prev`) and `clear_diff_from` allocate 0 bytes.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).background(Rgba::rgb(10, 10, 10));
        style_a.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    // Warm one empty transaction so NodeStore scratch buffers have steady capacity.
    {
        let mut tx = store.tx();
        style_equivalent.apply_to_tx_with_prev(Some(&style_a), &mut tx, node, None);
        tx.commit_into(&mut changes);
    }

    let (_, noop_apply_allocs) = count_allocs(|| {
        for _ in 0..32 {
            let mut tx = store.tx();
            style_equivalent.apply_to_tx_with_prev(Some(&style_a), &mut tx, node, None);
            tx.commit_into(&mut changes);
        }
    });
    assert_eq!(
        noop_apply_allocs, 0,
        "unchanged MotionStyleSpec diff apply must allocate 0 bytes"
    );

    // Pre-warm a detach transaction on a scratch node carrying a distinct Transitions resource so
    // `ChangeSet` detach and `resources_released` buffers reach steady capacity.
    let scratch_style = TypedStyle::new()
        .transition_colors()
        .duration_ms(190)
        .ease_out();
    let scratch = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[node, n]);
        scratch_style.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    {
        let mut tx = store.tx();
        scratch_style.clear_diff_from(None, &mut tx, scratch, None);
        tx.commit_into(&mut changes);
    }

    let (_, clear_allocs) = count_allocs(|| {
        let mut tx = store.tx();
        style_a.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    });
    assert_eq!(clear_allocs, 0, "MotionStyleSpec clear_from must allocate 0 bytes");
    assert!(!store.has::<Motion>(node));

    // Also verify MotionStyleSpec::new() is empty.
    assert!(MotionStyleSpec::new().is_empty());
}

fn collect_node_animations(store: &NodeStore, node: NodeId) -> Vec<AnimationSpec> {
    store
        .try_row::<Motion>(node)
        .and_then(|row| store.resource::<Animations>(row.animations()))
        .map_or_else(Vec::new, |v| v.iter().map(|s| s.to_spec()).collect())
}

#[test]
fn animate_presets_and_starting_pose_lower_independently_of_transitions() {
    register_core_tables();
    register_motion_style_hook();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let presets = [
        (TypedStyle::new().animate_spin(), AnimationSpec::spin()),
        (TypedStyle::new().animate_pulse(), AnimationSpec::pulse()),
        (TypedStyle::new().animate_bounce(), AnimationSpec::bounce()),
        (TypedStyle::new().animate_ping(), AnimationSpec::ping()),
    ];
    let nodes = {
        let mut tx = store.tx();
        let nodes: Vec<NodeId> = presets.iter().map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &nodes);
        for ((style, _), &n) in presets.iter().zip(&nodes) {
            style.apply_to_tx(&mut tx, n);
        }
        tx.commit_into(&mut changes);
        nodes
    };
    for ((_, spec), &n) in presets.iter().zip(&nodes) {
        assert_eq!(collect_node_animations(&store, n), vec![spec.clone()]);
        assert!(collect_node_transitions(&store, n).is_empty(), "animate-* alone adds no transitions");
    }

    // Changing only the preset rewrites only `animations` (never skipped as "no transition change").
    let node = nodes[0];
    let spin = TypedStyle::new().transition_opacity().animate_spin();
    let pulse = TypedStyle::new().transition_opacity().animate_pulse();
    let starting = pulse.clone().starting_opacity(0.0);
    let none = starting.clone().animate_none();
    {
        let mut tx = store.tx();
        spin.apply_to_tx_with_prev(Some(&presets[0].0), &mut tx, node, None);
        pulse.apply_to_tx_with_prev(Some(&spin), &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(collect_node_animations(&store, node), vec![AnimationSpec::pulse()]);
    assert_eq!(collect_node_transitions(&store, node).len(), 1);
    {
        let mut tx = store.tx();
        starting.apply_to_tx_with_prev(Some(&pulse), &mut tx, node, None);
        none.apply_to_tx_with_prev(Some(&starting), &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    let row = store.try_row::<Motion>(node).expect("row");
    assert!(row.animations().is_none(), "animate-none clears the preset");
    let pose = store.resource::<StartingPose>(row.starting_pose()).expect("starting pose").pose();
    assert_eq!(pose.opacity, Some(0.0));

    // Clearing the style removes every field it wrote and detaches the row.
    {
        let mut tx = store.tx();
        none.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert!(!store.has::<Motion>(node), "nothing left on nv.motion");
}

#[test]
fn style_lowering_keeps_animations_written_by_other_sources() {
    register_core_tables();
    register_motion_style_hook();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        nativeview_motion::write_animations(&mut tx, n, &[AnimationSpec::ping()]);
        TypedStyle::new().transition_colors().apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(collect_node_animations(&store, node), vec![AnimationSpec::ping()]);
    assert_eq!(collect_node_transitions(&store, node).len(), 3);

    // An explicit `animate-none` (like `transition-none`) clears animations from any writer,
    // even on the first application.
    {
        let mut tx = store.tx();
        TypedStyle::new().transition_colors().animate_none().apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    assert!(collect_node_animations(&store, node).is_empty(), "animate-none clears");
    assert_eq!(collect_node_transitions(&store, node).len(), 3, "transitions kept");
}

#[test]
fn transition_shape_lowers_to_radius_and_corner_shape_specs() {
    let style = TypedStyle::new().transition_shape().duration_ms(300).ease_in_out();
    let spec = style.motion_style().expect("motion spec");
    assert_eq!(spec.target, Some(TransitionTarget::Shape));
    let mut buf = [TransitionSpec::all(0); MAX_STYLE_TRANSITIONS];
    let n = write_motion_specs(spec, &mut buf);
    let props: Vec<_> = buf[..n].iter().map(|s| s.property).collect();
    assert_eq!(props, [TransitionProperty::BorderRadius, TransitionProperty::CornerShape]);
    assert!(buf[..n].iter().all(|s| s.duration_ms.0 == 300 && s.easing == EasingCurve::EaseInOut));
}
