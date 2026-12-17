//! End-to-end tests for declarative scroll-driven animations (`ScrollAnimations` flat resource,
//! `ScrollTimeline`, `ViewTimeline`, `ViewTimelineRange`, `DeclarativeMotionTickHook` +
//! `SurfaceRuntime`, `prefers-reduced-motion`, nested scrollers, zero-relayout, and
//! `CountingAlloc == 0` with positive control probe).

use std::hint::black_box;
use std::sync::atomic::Ordering;

use nativeview_engine::{TickDemand, TickPriority};
use nativeview_motion::{
    evaluate_keyframes, evaluate_scroll_animation_channels, write_scroll_animations,
    write_transitions, DeclarativeMotionTickHook, EasingCurve, KeyframeStop, Motion,
    MotionPreference, ScrollAnimationSpec, ScrollAnimations, ScrollContainerGeometry,
    ScrollDrivenProperty, ScrollSubjectGeometry, ScrollTimeline, ScrollTimelineSource,
    TransitionProperty, TransitionSpec, ViewTimeline, ViewTimelineRange,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout, Scroll, ScrollAxes, Transform, Visual};
use nativeview_test_support::count_allocs;

use crate::common::{make_counting_runtime, node_has_table, read_prop, submit_delta};

fn with_scene(rt: &nv_runtime::SurfaceRuntime, f: impl FnOnce(&nativeview_abi::NvSceneView)) {
    let guard = rt.acquire_scene().expect("acquire_scene");
    f(guard.view());
}

#[test]
fn scroll_animations_flat_resource_roundtrips_and_rejects_hostile_words() {
    let mut store = NodeStore::new();
    let specs = vec![
        ScrollAnimationSpec::new(
            ScrollDrivenProperty::Opacity,
            ScrollTimelineSource::nearest_scroll_with_insets(false, 20.0, 40.0),
            [
                KeyframeStop::eased(0.0, 0.1, EasingCurve::EaseInOut),
                KeyframeStop::linear(0.5, 0.9),
                KeyframeStop::linear(1.0, 0.4),
            ],
        )
        .reduced_motion_instant(false),
        ScrollAnimationSpec::from_to(
            ScrollDrivenProperty::RotateDeg,
            ScrollTimelineSource::view_with_insets(true, ViewTimelineRange::Contain, 12.0, 24.0),
            -15.0,
            45.0,
        ),
    ];

    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    write_scroll_animations(&mut tx, node, &specs);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.row::<Motion>(node);
    let view = store
        .resource::<ScrollAnimations>(row.scroll_animations())
        .expect("ScrollAnimations resource");
    assert_eq!(view.len(), 2);
    let decoded: Vec<_> = view.iter().collect();
    assert_eq!(decoded[0].property(), ScrollDrivenProperty::Opacity);
    assert_eq!(
        decoded[0].timeline(),
        ScrollTimelineSource::nearest_scroll_with_insets(false, 20.0, 40.0)
    );
    assert!(!decoded[0].reduced_motion_instant());
    assert_eq!(decoded[0].stop_count(), 3);
    assert_eq!(decoded[0].stop(0).unwrap().easing, EasingCurve::EaseInOut);
    assert!((decoded[0].evaluate_at(0.5) - 0.9).abs() < 1e-5);

    assert_eq!(decoded[1].property(), ScrollDrivenProperty::RotateDeg);
    assert_eq!(
        decoded[1].timeline(),
        ScrollTimelineSource::view_with_insets(true, ViewTimelineRange::Contain, 12.0, 24.0)
    );
    assert!(decoded[1].reduced_motion_instant());
    assert!((decoded[1].evaluate_at(0.5) - 15.0).abs() < 1e-5);

    // Direct re-export smoke check from nativeview_physics.
    assert!((ScrollTimeline::FULL.progress(250.0, 1200.0, 200.0) - 0.25).abs() < 1e-5);
    assert!((ViewTimeline::new(ViewTimelineRange::Cover).progress(200.0, 100.0, 150.0, 200.0) - 0.5).abs() < 1e-5);
    assert!((evaluate_keyframes(&[KeyframeStop::linear(0.0, 10.0), KeyframeStop::linear(1.0, 30.0)], 0.25) - 15.0).abs() < 1e-5);

    // Hostile/invalid words rejected by FlatResource::validate.
    assert!(!ScrollAnimations::validate(&[]));
    assert!(!ScrollAnimations::validate(&[1])); // truncated header
    assert!(!ScrollAnimations::validate(&[1, 99, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0])); // bad property
    // Unsorted stops rejected on write_words.
    let mut out = Vec::new();
    let unsorted = ScrollAnimations::new([ScrollAnimationSpec::new(
        ScrollDrivenProperty::Opacity,
        ScrollTimelineSource::nearest_scroll(false),
        [KeyframeStop::linear(0.8, 1.0), KeyframeStop::linear(0.2, 0.0)],
    )]);
    assert!(!unsorted.write_words(&mut out));
    assert!(out.is_empty());
    // Empty stops rejected.
    let empty_stops = ScrollAnimations::new([ScrollAnimationSpec::new(
        ScrollDrivenProperty::Opacity,
        ScrollTimelineSource::nearest_scroll(false),
        [],
    )]);
    assert!(!empty_stops.write_words(&mut out));
    // NaN inset rejected.
    let nan_inset = ScrollAnimations::new([ScrollAnimationSpec::from_to(
        ScrollDrivenProperty::Opacity,
        ScrollTimelineSource::nearest_scroll_with_insets(false, f32::NAN, 0.0),
        0.0,
        1.0,
    )]);
    assert!(!nan_inset.write_words(&mut out));

    // >16 stops evaluation matches nativeview_physics::evaluate_keyframes exactly.
    let many_stops: Vec<KeyframeStop> = (0..=20)
        .map(|i| KeyframeStop::linear(i as f32 / 20.0, (i as f32) * 5.0))
        .collect();
    let mut tx = store.tx();
    write_scroll_animations(
        &mut tx,
        node,
        &[ScrollAnimationSpec::new(
            ScrollDrivenProperty::TranslateY,
            ScrollTimelineSource::nearest_scroll(false),
            many_stops.clone(),
        )],
    );
    tx.commit_into(&mut ChangeSet::default());
    let view = store
        .resource::<ScrollAnimations>(store.row::<Motion>(node).scroll_animations())
        .expect("many-stop view");
    let spec_view = view.iter().next().unwrap();
    for p in [0.0, 0.03, 0.37, 0.5, 0.99, 1.0] {
        let a = spec_view.evaluate_at(p);
        let b = evaluate_keyframes(&many_stops, p);
        assert!((a - b).abs() < 1e-4, "p={p}: {a} vs {b}");
    }
}

#[test]
fn write_transitions_and_write_scroll_animations_coexist_cleanly() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    write_transitions(&mut tx, n, &[TransitionSpec::new(TransitionProperty::Opacity, 200)]);
    write_scroll_animations(
        &mut tx,
        n,
        &[ScrollAnimationSpec::from_to(
            ScrollDrivenProperty::TranslateY,
            ScrollTimelineSource::nearest_scroll(false),
            0.0,
            -50.0,
        )],
    );
    tx.commit_into(&mut ChangeSet::default());
    assert!(!store.row::<Motion>(n).transitions().is_none());
    assert!(!store.row::<Motion>(n).scroll_animations().is_none());

    // Clearing transitions keeps scroll_animations & Motion row.
    let mut tx = store.tx();
    write_transitions(&mut tx, n, &[]);
    tx.commit_into(&mut ChangeSet::default());
    assert!(store.has::<Motion>(n));
    assert!(store.row::<Motion>(n).transitions().is_none());
    assert!(!store.row::<Motion>(n).scroll_animations().is_none());

    // Clearing scroll_animations now detaches Motion completely.
    let mut tx = store.tx();
    write_scroll_animations(&mut tx, n, &[]);
    tx.commit_into(&mut ChangeSet::default());
    assert!(!store.has::<Motion>(n));
}

#[test]
fn runtime_scroll_timeline_composes_channels_without_layout_and_respects_reduced_motion() {
    let (mut rt, layout_passes) = make_counting_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add_tick_hook");
    let _ = waker;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    // Vertical scroll container: viewport 400x200, content 1000px (max scroll = 800px).
    let (scroller, hero, progress_bar) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(200.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

        let hero = tx.create();
        tx.edit::<Layout>(hero)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(hero).opacity(1.0).border_radius(0.0);
        tx.edit::<Transform>(hero).origin_x(0.25).origin_y(0.75);
        write_scroll_animations(
            &mut tx,
            hero,
            &[
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::Opacity,
                    ScrollTimelineSource::nearest_scroll(false),
                    1.0,
                    0.2,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::TranslateX,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    40.0,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::TranslateY,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    -80.0,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::ScaleX,
                    ScrollTimelineSource::nearest_scroll(false),
                    1.0,
                    1.5,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::ScaleY,
                    ScrollTimelineSource::nearest_scroll(false),
                    1.0,
                    0.5,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::RotateDeg,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    90.0,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::BorderRadius,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    24.0,
                ),
            ],
        );

        let bar = tx.create();
        tx.edit::<Layout>(bar)
            .width(Length::points(400.0))
            .height(Length::points(800.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(bar).opacity(1.0);
        // Opts OUT of reduced-motion disabling (essential reading progress).
        write_scroll_animations(
            &mut tx,
            bar,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::ScaleX,
                ScrollTimelineSource::nearest_scroll(false),
                0.0,
                1.0,
            )
            .reduced_motion_instant(false)],
        );

        tx.set_children(sc, &[hero, bar]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, hero, bar)
    };
    submit_delta(&store, &changes, &mut enc, &mut buf, &mut rt);
    let initial_layouts = layout_passes.load(Ordering::Relaxed);
    assert!(initial_layouts >= 1);

    // At top (scroll_y = 0.0 -> progress = 0.0):
    with_scene(&rt, |v| {
        assert!((read_prop(v, hero, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);
        assert!((read_prop(v, hero, Visual::BORDER_RADIUS).unwrap() - 0.0).abs() < 1e-4);
        assert!((read_prop(v, hero, Transform::TRANSLATE_Y).unwrap() - 0.0).abs() < 1e-4);
        assert!((read_prop(v, hero, Transform::ORIGIN_X).unwrap() - 0.25).abs() < 1e-4);
        assert!((read_prop(v, hero, Transform::ORIGIN_Y).unwrap() - 0.75).abs() < 1e-4);
        assert!((read_prop(v, progress_bar, Transform::SCALE_X).unwrap() - 0.0).abs() < 1e-4);
    });

    // Scroll to midpoint (scroll_y = 400.0 / 800.0 -> progress = 0.5):
    let (_, sy) = rt.scroll_by(scroller, 0.0, 400.0).expect("scroll mid");
    assert!((sy - 400.0).abs() < 1e-3);
    let out = rt.tick_ex(1.0 / 60.0, 16).expect("tick mid");
    assert!(out.changed);
    assert_eq!(out.demand, TickDemand::Idle, "scroll-driven animations sleep when not scrolling");
    assert_eq!(
        layout_passes.load(Ordering::Relaxed),
        initial_layouts,
        "scroll-driven update must trigger 0 layout passes"
    );
    with_scene(&rt, |v| {
        assert!((read_prop(v, hero, Visual::OPACITY).unwrap() - 0.6).abs() < 1e-3);
        assert!((read_prop(v, hero, Visual::BORDER_RADIUS).unwrap() - 12.0).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::TRANSLATE_X).unwrap() - 20.0).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::TRANSLATE_Y).unwrap() - (-40.0)).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::SCALE_X).unwrap() - 1.25).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::SCALE_Y).unwrap() - 0.75).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::ROTATE_DEG).unwrap() - 45.0).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::ORIGIN_X).unwrap() - 0.25).abs() < 1e-4);
        assert!((read_prop(v, hero, Transform::ORIGIN_Y).unwrap() - 0.75).abs() < 1e-4);
        assert!((read_prop(v, progress_bar, Transform::SCALE_X).unwrap() - 0.5).abs() < 1e-3);
    });

    // Scroll past bottom (clamped at 800.0 -> progress = 1.0):
    let (_, sy) = rt.scroll_by(scroller, 0.0, 9999.0).expect("scroll bottom");
    assert!((sy - 800.0).abs() < 1e-3);
    rt.tick_ex(1.0 / 60.0, 32).expect("tick bottom");
    assert_eq!(layout_passes.load(Ordering::Relaxed), initial_layouts);
    with_scene(&rt, |v| {
        assert!((read_prop(v, hero, Visual::OPACITY).unwrap() - 0.2).abs() < 1e-3);
        assert!((read_prop(v, hero, Visual::BORDER_RADIUS).unwrap() - 24.0).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::ROTATE_DEG).unwrap() - 90.0).abs() < 1e-3);
        assert!((read_prop(v, progress_bar, Transform::SCALE_X).unwrap() - 1.0).abs() < 1e-3);
    });

    // Enable prefers-reduced-motion: hero disables & restores authored state; progress_bar stays active!
    rt.set_reduced_motion(true).expect("set_reduced_motion(true)");
    let out = rt.tick_ex(1.0 / 60.0, 48).expect("tick reduced");
    assert!(out.changed);
    assert_eq!(layout_passes.load(Ordering::Relaxed), initial_layouts);
    with_scene(&rt, |v| {
        assert!((read_prop(v, hero, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-3);
        assert!((read_prop(v, hero, Visual::BORDER_RADIUS).unwrap() - 0.0).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::ROTATE_DEG).unwrap() - 0.0).abs() < 1e-3);
        assert!((read_prop(v, progress_bar, Transform::SCALE_X).unwrap() - 1.0).abs() < 1e-3);
    });

    // Disable reduced motion: hero immediately resumes at bottom pose!
    rt.set_reduced_motion(false).expect("set_reduced_motion(false)");
    rt.tick_ex(1.0 / 60.0, 64).expect("tick full");
    with_scene(&rt, |v| {
        assert!((read_prop(v, hero, Visual::OPACITY).unwrap() - 0.2).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::ROTATE_DEG).unwrap() - 90.0).abs() < 1e-3);
    });

    // Detach scroll animations on hero -> restores authored state cleanly!
    {
        let mut tx = store.tx();
        write_scroll_animations(&mut tx, hero, &[]);
        tx.commit_into(&mut changes);
    }
    submit_delta(&store, &changes, &mut enc, &mut buf, &mut rt);
    with_scene(&rt, |v| {
        assert!((read_prop(v, hero, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-3);
        assert!((read_prop(v, hero, Transform::ROTATE_DEG).unwrap() - 0.0).abs() < 1e-3);
    });

    // Remove progress_bar node -> cleans up without panic.
    {
        let mut tx = store.tx();
        tx.set_children(scroller, &[hero]);
        tx.remove(progress_bar);
        tx.commit_into(&mut changes);
    }
    submit_delta(&store, &changes, &mut enc, &mut buf, &mut rt);
    with_scene(&rt, |v| {
        assert!(!node_has_table::<Motion>(v, progress_bar));
    });
}

#[test]
fn runtime_view_timeline_ranges_nested_scrollers_and_non_scrollable_container() {
    let (mut rt, layout_passes) = make_counting_runtime();
    rt.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add hook");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    // Outer vertical scroller (viewport 400x200) containing:
    // - top spacer (400px tall)
    // - subject card (100px tall at y=400..500) testing ViewTimelineRange::{Cover,Contain,Entry,Exit}
    // - inner horizontal scroller (viewport 400x100, content 1000px) with child bound to BOTH axes!
    // - non-scrollable container (viewport 400x100, content 50px <= viewport)
    let (outer_v, card_cover, card_entry, card_contain, card_exit, inner_h, dual_child, non_scroll_child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);

        let outer_v = tx.create();
        tx.edit::<Layout>(outer_v)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(outer_v).axes(ScrollAxes::Vertical);

        let top_spacer = tx.create();
        tx.edit::<Layout>(top_spacer)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);

        let make_card = |tx: &mut nativeview_store::Transaction<'_>, range: ViewTimelineRange| {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(100.0))
                .height(Length::points(100.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(c).opacity(1.0);
            write_scroll_animations(
                tx,
                c,
                &[ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::Opacity,
                    ScrollTimelineSource::view(false, range),
                    0.0,
                    1.0,
                )],
            );
            c
        };
        // Row at y=400..500 holding 4 side-by-side cards so all 4 have identical vertical geometry!
        let row = tx.create();
        tx.edit::<Layout>(row)
            .width(Length::points(400.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row)
            .flex_shrink(0.0);
        let c_cover = make_card(&mut tx, ViewTimelineRange::Cover);
        let c_entry = make_card(&mut tx, ViewTimelineRange::Entry);
        let c_contain = make_card(&mut tx, ViewTimelineRange::Contain);
        let c_exit = make_card(&mut tx, ViewTimelineRange::Exit);
        tx.set_children(row, &[c_cover, c_entry, c_contain, c_exit]);

        let inner_h = tx.create();
        tx.edit::<Layout>(inner_h)
            .width(Length::points(400.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(inner_h).axes(ScrollAxes::Horizontal);

        let dual_child = tx.create();
        tx.edit::<Layout>(dual_child)
            .width(Length::points(1000.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(dual_child).opacity(1.0);
        // Vertical tracks outer_v, horizontal tracks inner_h!
        write_scroll_animations(
            &mut tx,
            dual_child,
            &[
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::TranslateX,
                    ScrollTimelineSource::nearest_scroll(true),
                    0.0,
                    120.0,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::TranslateY,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    60.0,
                ),
            ],
        );
        tx.set_children(inner_h, &[dual_child]);

        let bot_spacer = tx.create();
        tx.edit::<Layout>(bot_spacer)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);
        tx.set_children(outer_v, &[top_spacer, row, inner_h, bot_spacer]);

        // Non-scrollable container: viewport 100px, content 50px <= viewport.
        let non_scroll = tx.create();
        tx.edit::<Layout>(non_scroll)
            .width(Length::points(400.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Scroll>(non_scroll).axes(ScrollAxes::Vertical);
        let non_scroll_child = tx.create();
        tx.edit::<Layout>(non_scroll_child)
            .width(Length::points(400.0))
            .height(Length::points(50.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(non_scroll_child).opacity(1.0);
        write_scroll_animations(
            &mut tx,
            non_scroll_child,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::nearest_scroll(false),
                0.25,
                1.0,
            )],
        );
        tx.set_children(non_scroll, &[non_scroll_child]);

        tx.set_children(NodeId::ROOT, &[outer_v, non_scroll]);
        tx.commit_into(&mut changes);
        (outer_v, c_cover, c_entry, c_contain, c_exit, inner_h, dual_child, non_scroll_child)
    };
    submit_delta(&store, &changes, &mut enc, &mut buf, &mut rt);
    let layouts = layout_passes.load(Ordering::Relaxed);

    // Non-scrollable container stays at progress 0.0 -> opacity = 0.25.
    with_scene(&rt, |v| {
        assert!((read_prop(v, non_scroll_child, Visual::OPACITY).unwrap() - 0.25).abs() < 1e-3);
    });

    // Cards are at y=400..500 inside viewport height=200:
    // - scroll_y = 250: port=[250,450] -> Entry=0.5, Cover=50/300=1/6, Contain=0.0, Exit=0.0
    rt.scroll_by(outer_v, 0.0, 250.0).unwrap();
    rt.tick_ex(1.0 / 60.0, 16).unwrap();
    with_scene(&rt, |v| {
        assert!((read_prop(v, card_entry, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
        assert!((read_prop(v, card_cover, Visual::OPACITY).unwrap() - (50.0 / 300.0)).abs() < 1e-3);
        assert!((read_prop(v, card_contain, Visual::OPACITY).unwrap() - 0.0).abs() < 1e-3);
        assert!((read_prop(v, card_exit, Visual::OPACITY).unwrap() - 0.0).abs() < 1e-3);
    });

    // - scroll_y = 350: port=[350,550] -> Entry=1.0, Contain=0.5, Cover=0.5, Exit=0.0
    rt.scroll_by(outer_v, 0.0, 100.0).unwrap();
    rt.tick_ex(1.0 / 60.0, 32).unwrap();
    with_scene(&rt, |v| {
        assert!((read_prop(v, card_entry, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-3);
        assert!((read_prop(v, card_contain, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
        assert!((read_prop(v, card_cover, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
        assert!((read_prop(v, card_exit, Visual::OPACITY).unwrap() - 0.0).abs() < 1e-3);
    });

    // - scroll_y = 450: port=[450,650] -> Entry=1.0, Contain=1.0, Exit=0.5, Cover=250/300
    rt.scroll_by(outer_v, 0.0, 100.0).unwrap();
    rt.tick_ex(1.0 / 60.0, 48).unwrap();
    with_scene(&rt, |v| {
        assert!((read_prop(v, card_contain, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-3);
        assert!((read_prop(v, card_exit, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
        assert!((read_prop(v, card_cover, Visual::OPACITY).unwrap() - (250.0 / 300.0)).abs() < 1e-3);
    });

    // Nested scroller: inner_h scrolls horizontally by 300 / 600 = 0.5 while outer_v is at 450 / 800 = 0.5625.
    rt.scroll_by(inner_h, 300.0, 0.0).unwrap();
    rt.tick_ex(1.0 / 60.0, 64).unwrap();
    assert_eq!(layout_passes.load(Ordering::Relaxed), layouts);
    with_scene(&rt, |v| {
        assert!((read_prop(v, dual_child, Transform::TRANSLATE_X).unwrap() - 60.0).abs() < 1e-2);
        assert!(
            (read_prop(v, dual_child, Transform::TRANSLATE_Y).unwrap() - (60.0 * 450.0 / 800.0)).abs()
                < 1e-2
        );
    });
}

#[test]
fn scroll_driven_steady_state_ticks_and_evaluator_allocate_zero() {
    // Positive control probe: prove CountingAlloc sees real allocations.
    let (_, probe_allocs) = count_allocs(|| black_box(Vec::<u8>::with_capacity(64)));
    assert!(probe_allocs >= 1, "CountingAlloc positive probe must observe allocation");

    let (mut rt, layout_passes) = make_counting_runtime();
    rt.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add hook");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (scroller, card) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(200.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);

        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(400.0))
            .height(Length::points(1000.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(card).opacity(1.0);
        write_scroll_animations(
            &mut tx,
            card,
            &[
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::Opacity,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    1.0,
                ),
                ScrollAnimationSpec::from_to(
                    ScrollDrivenProperty::TranslateY,
                    ScrollTimelineSource::nearest_scroll(false),
                    0.0,
                    -100.0,
                ),
            ],
        );
        tx.set_children(sc, &[card]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, card)
    };
    submit_delta(&store, &changes, &mut enc, &mut buf, &mut rt);

    // Warm up publish/override buffers with 2 scroll ticks.
    for i in 1..=2u64 {
        rt.scroll_by(scroller, 0.0, 40.0).unwrap();
        rt.tick_ex(1.0 / 60.0, i * 16).unwrap();
    }
    let layouts_before = layout_passes.load(Ordering::Relaxed);

    // 1. Direct shared evaluator = 0 allocs.
    let specs_view = store
        .resource::<ScrollAnimations>(store.row::<Motion>(card).scroll_animations())
        .unwrap();
    let geom = ScrollContainerGeometry {
        scroll_x: 0.0,
        scroll_y: 200.0,
        viewport_x: 0.0,
        viewport_y: 0.0,
        viewport_width: 400.0,
        viewport_height: 200.0,
        content_width: 400.0,
        content_height: 1000.0,
        virtual_top_spacer: 0.0,
        border_width: 0.0,
        is_rtl: false,
    };
    let subj = ScrollSubjectGeometry { x: 0.0, y: 0.0, width: 400.0, height: 1000.0 };
    let (_, eval_allocs) = count_allocs(|| {
        for _ in 0..100 {
            black_box(evaluate_scroll_animation_channels(
                specs_view,
                &geom,
                subj,
                MotionPreference::Full,
            ));
        }
    });
    assert_eq!(eval_allocs, 0, "evaluate_scroll_animation_channels must allocate 0 bytes");

    // 2. Full SurfaceRuntime scroll_by + tick_ex + scene publish = 0 allocs & 0 layout passes!
    let (ticks_changed, rt_allocs) = count_allocs(|| {
        let mut changed = 0usize;
        for i in 0..32u64 {
            rt.scroll_by(scroller, 0.0, 10.0).unwrap();
            let o = rt.tick_ex(1.0 / 60.0, 100 + i * 16).unwrap();
            if o.changed {
                changed += 1;
            }
        }
        changed
    });
    assert_eq!(ticks_changed, 32);
    assert_eq!(layout_passes.load(Ordering::Relaxed), layouts_before);
    assert_eq!(
        rt_allocs, 0,
        "steady-state scroll-driven SurfaceRuntime ticks must allocate 0 bytes"
    );
}
