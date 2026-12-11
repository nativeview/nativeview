//! End-to-end Skia parity & 0-allocation tests for declarative scroll-driven animations in
//! `MotionDriver` (`CompositorFrameHook::on_scroll`), sharing `nativeview-motion`'s evaluator.

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::{PaintOp, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion::{
    write_scroll_animations, Motion, ScrollAnimationSpec, ScrollAnimations, ScrollDrivenProperty,
    ScrollTimelineSource, ViewTimelineRange,
};
use nativeview_motion_skia::MotionDriver;
use nativeview_store::wire::WireDecoder;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, ResourceId, Rgba};
use nativeview_tables::tables::{
    Direction, Display, FlexDirection, Layout, Scroll, ScrollAxes, Transform, Visual,
};

use nativeview_test_support::{measure_allocs, AllocStats};
nativeview_test_support::install_counting_allocator!();

static SERIAL_TEST: Mutex<()> = Mutex::new(());

#[test]
fn skia_scroll_driven_compositor_updates_are_zero_alloc_and_respect_reduced_motion() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let ((), AllocStats { allocs: probe_allocs, bytes: probe_bytes, .. }) = measure_allocs(|| {
        let v: Vec<u8> = black_box(vec![3u8; 128]);
        black_box(v);
    });
    assert!(
        probe_allocs >= 1 && probe_bytes >= 128,
        "CountingAlloc positive probe must observe heap allocations"
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.register_frame_hook(MotionDriver::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let (scroller, hero, bar) = {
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
        tx.edit::<Visual>(hero)
            .background(Rgba::rgb(40, 80, 160))
            .opacity(1.0)
            .border_radius(0.0);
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
            ],
        );

        let bar = tx.create();
        tx.edit::<Layout>(bar)
            .width(Length::points(400.0))
            .height(Length::points(800.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(bar)
            .background(Rgba::rgb(20, 160, 80))
            .opacity(1.0);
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
    backend.commit(&store, &changes).expect("initial commit");

    // Warm up compositor buffers with 2 scroll updates.
    backend.set_scroll_offset(&store, scroller, 0.0, 100.0);
    backend.set_scroll_offset(&store, scroller, 0.0, 200.0);

    // Steady-state scroll updates for compositor-only channels: 0 allocs & 0 paint chunks!
    let chunks_before = backend.scene().stats().chunks_emitted;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for i in 1..=32u32 {
            let y = 200.0 + (i as f32) * 10.0;
            backend.set_scroll_offset(&store, scroller, 0.0, y);
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state Skia scroll-driven updates must allocate 0 bytes"
    );
    assert_eq!(
        backend.scene().stats().chunks_emitted,
        chunks_before,
        "compositor-only scroll-driven updates must not re-emit paint chunks"
    );

    // Midpoint (400 / 800 = 0.5): check exact composed Transform2D & opacity on BOTH
    // `animated_*` AND materialized `CompositorScene` + `DisplayList`!
    backend.set_scroll_offset(&store, scroller, 0.0, 400.0);
    let style = backend.animated_style(&store, hero).expect("style");
    let tf = backend.animated_transform(&store, hero).expect("tf");
    assert!((style.opacity - 0.6).abs() < 1e-3);
    assert!((tf.translate_x - 20.0).abs() < 1e-3);
    assert!((tf.translate_y - (-40.0)).abs() < 1e-3);
    assert!((tf.scale_x - 1.25).abs() < 1e-3);
    assert!((tf.scale_y - 0.75).abs() < 1e-3);
    assert!((tf.rotate_deg - 45.0).abs() < 1e-3);
    assert!((tf.origin_x - 0.25).abs() < 1e-4);
    assert!((tf.origin_y - 0.75).abs() < 1e-4);
    assert!((backend.animated_transform(&store, bar).unwrap().scale_x - 0.5).abs() < 1e-3);

    // Inspect materialized CompositorScene nodes directly.
    let hero_tf_node = backend.scene().transform_for_node(hero).expect("hero TransformNode");
    assert!((hero_tf_node.local_transform.translate_x - 20.0).abs() < 1e-3);
    assert!((hero_tf_node.local_transform.translate_y - (-40.0)).abs() < 1e-3);
    assert!((hero_tf_node.local_transform.rotate_deg - 45.0).abs() < 1e-3);
    let hero_eff = backend.scene().effect_for_node(hero).expect("hero EffectNode");
    assert!((hero_eff.opacity - 0.6).abs() < 1e-3);
    let dl = backend.materialize_display_list();
    assert!(
        dl.ops.iter().any(|op| matches!(op, PaintOp::SaveOpacity(a) if (*a - 0.6).abs() < 1e-3)),
        "DisplayList must materialize scroll-driven SaveOpacity(0.6): {:?}",
        dl.ops
    );
    assert!(
        dl.ops.iter().any(|op| matches!(op, PaintOp::PushTransform { .. })),
        "DisplayList must materialize scroll-driven PushTransform"
    );

    // Bottom (clamped at 800 -> progress 1.0):
    let (_, sy) = backend.set_scroll_offset(&store, scroller, 0.0, 9999.0);
    assert!((sy - 800.0).abs() < 1e-3);
    assert!((backend.animated_style(&store, hero).unwrap().opacity - 0.2).abs() < 1e-3);
    assert!((backend.animated_transform(&store, hero).unwrap().rotate_deg - 90.0).abs() < 1e-3);

    // Reduced motion disables hero (instant) while keeping bar active (opt-out), with 0 allocs!
    let ((), AllocStats { allocs: rm_allocs, .. }) = measure_allocs(|| {
        backend.set_reduce_animations(&store, true);
    });
    assert_eq!(rm_allocs, 0);
    assert!((backend.animated_style(&store, hero).unwrap().opacity - 1.0).abs() < 1e-3);
    assert!((backend.animated_transform(&store, hero).unwrap().rotate_deg - 0.0).abs() < 1e-3);
    assert!((backend.animated_transform(&store, bar).unwrap().scale_x - 1.0).abs() < 1e-3);

    // Re-enabling full motion immediately restores hero's bottom pose!
    backend.set_reduce_animations(&store, false);
    assert!((backend.animated_style(&store, hero).unwrap().opacity - 0.2).abs() < 1e-3);
    assert!((backend.animated_transform(&store, hero).unwrap().rotate_deg - 90.0).abs() < 1e-3);
}

#[test]
fn skia_scroll_driven_view_timelines_border_radius_nested_scrollers_and_cleanup() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.register_frame_hook(MotionDriver::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );

    let (outer_v, c_cover, c_entry, c_contain, c_exit, inner_h, dual, non_scroll_child) = {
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

        let top = tx.create();
        tx.edit::<Layout>(top)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);

        let row = tx.create();
        tx.edit::<Layout>(row)
            .width(Length::points(400.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row)
            .flex_shrink(0.0);

        let make_card = |tx: &mut nativeview_store::Transaction<'_>, range: ViewTimelineRange| {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(100.0))
                .height(Length::points(100.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(c)
                .background(Rgba::rgb(120, 60, 200))
                .opacity(1.0)
                .border_radius(0.0);
            write_scroll_animations(
                tx,
                c,
                &[
                    ScrollAnimationSpec::from_to(
                        ScrollDrivenProperty::Opacity,
                        ScrollTimelineSource::view(false, range),
                        0.0,
                        1.0,
                    ),
                    ScrollAnimationSpec::from_to(
                        ScrollDrivenProperty::BorderRadius,
                        ScrollTimelineSource::view(false, range),
                        0.0,
                        20.0,
                    ),
                ],
            );
            c
        };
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

        let dual = tx.create();
        tx.edit::<Layout>(dual)
            .width(Length::points(1000.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(dual).background(Rgba::rgb(50, 50, 50));
        write_scroll_animations(
            &mut tx,
            dual,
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
                    80.0,
                ),
            ],
        );
        tx.set_children(inner_h, &[dual]);

        let bot = tx.create();
        tx.edit::<Layout>(bot)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);
        tx.set_children(outer_v, &[top, row, inner_h, bot]);

        let non_scroll = tx.create();
        tx.edit::<Layout>(non_scroll)
            .width(Length::points(400.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Scroll>(non_scroll).axes(ScrollAxes::Vertical);
        let non_scroll_child = tx.create();
        tx.edit::<Layout>(non_scroll_child)
            .width(Length::points(400.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(non_scroll_child).opacity(1.0);
        write_scroll_animations(
            &mut tx,
            non_scroll_child,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::nearest_scroll(false),
                0.3,
                1.0,
            )],
        );
        tx.set_children(non_scroll, &[non_scroll_child]);

        tx.set_children(NodeId::ROOT, &[outer_v, non_scroll]);
        tx.commit_into(&mut changes);
        (outer_v, c_cover, c_entry, c_contain, c_exit, inner_h, dual, non_scroll_child)
    };
    backend.commit(&store, &changes).expect("commit");

    assert!((backend.animated_style(&store, non_scroll_child).unwrap().opacity - 0.3).abs() < 1e-3);

    // scroll_y = 350 -> Entry=1.0, Contain=0.5, Cover=0.5, Exit=0.0
    backend.set_scroll_offset(&store, outer_v, 0.0, 350.0);
    assert!((backend.animated_style(&store, c_entry).unwrap().opacity - 1.0).abs() < 1e-3);
    assert!((backend.animated_style(&store, c_contain).unwrap().opacity - 0.5).abs() < 1e-3);
    assert!((backend.animated_style(&store, c_contain).unwrap().border_radius - 10.0).abs() < 1e-2);
    assert!((backend.animated_style(&store, c_cover).unwrap().opacity - 0.5).abs() < 1e-3);
    assert!((backend.animated_style(&store, c_exit).unwrap().opacity - 0.0).abs() < 1e-3);

    // Nested horizontal scroll (300 / 600 = 0.5) while outer_v at 350 / 800.
    backend.set_scroll_offset(&store, inner_h, 300.0, 0.0);
    let tf = backend.animated_transform(&store, dual).unwrap();
    assert!((tf.translate_x - 60.0).abs() < 1e-2);
    assert!((tf.translate_y - (80.0 * 350.0 / 800.0)).abs() < 1e-2);

    // Detach scroll animations on c_contain -> restores authored opacity (1.0) & border_radius (0.0)
    // in BOTH `animated_style` AND materialized `CompositorScene` / `DisplayList`!
    {
        let mut tx = store.tx();
        write_scroll_animations(&mut tx, c_contain, &[]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach commit");
    assert!((backend.animated_style(&store, c_contain).unwrap().opacity - 1.0).abs() < 1e-3);
    assert!((backend.animated_style(&store, c_contain).unwrap().border_radius - 0.0).abs() < 1e-3);
    assert!((backend.scene().effect_for_node(c_contain).unwrap().opacity - 1.0).abs() < 1e-3);
}

fn build_redefine_scroll_anims_frame(id: ResourceId, res: &ScrollAnimations) -> Vec<u8> {
    use nativeview_store::wire::{Op, MAGIC, VERSION};
    let mut payload_words = Vec::new();
    assert!(res.write_words(&mut payload_words));
    let byte_len = (payload_words.len() * 4) as u32;
    let mut body = Vec::with_capacity(24 + payload_words.len() * 4);
    body.extend_from_slice(&id.0.to_le_bytes());
    body.extend_from_slice(&(ScrollAnimations::KIND.0 as u32).to_le_bytes());
    body.extend_from_slice(&((ScrollAnimations::KIND.0 >> 32) as u32).to_le_bytes());
    body.extend_from_slice(&1u32.to_le_bytes()); // ephemeral = true
    body.extend_from_slice(&0u32.to_le_bytes()); // child_count = 0
    body.extend_from_slice(&byte_len.to_le_bytes());
    for w in &payload_words {
        body.extend_from_slice(&w.to_le_bytes());
    }
    let mut frame = Vec::with_capacity(32 + body.len());
    frame.extend_from_slice(&MAGIC.to_le_bytes());
    frame.extend_from_slice(&VERSION.to_le_bytes());
    frame.extend_from_slice(&0u16.to_le_bytes());
    frame.extend_from_slice(&1u64.to_le_bytes());
    frame.extend_from_slice(&1u32.to_le_bytes());
    let total_words = (6 + 2 + body.len() / 4) as u32;
    frame.extend_from_slice(&total_words.to_le_bytes());
    let head = (Op::DefineResources as u32) | (1u32 << 16);
    frame.extend_from_slice(&head.to_le_bytes());
    frame.extend_from_slice(&((body.len() / 4) as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    frame
}

#[test]
fn skia_mount_already_scrolled_layout_growth_hidden_scroller_rtl_and_in_place_redef() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.register_frame_hook(MotionDriver::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    // 1. Mount scroller with tall spacer BEFORE any scroll-driven child exists, then scroll to y = 400!
    let (scroller, spacer, rtl_sc, rtl_item) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(400.0))
            .height(Length::points(900.0))
            .flex_shrink(0.0);
        tx.set_children(sc, &[spacer]);

        // RTL horizontal scroller (viewport 200, content 600 -> max_x = 400, scroll_x in [-400, 0]).
        let rtl_sc = tx.create();
        tx.edit::<Layout>(rtl_sc)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .direction(Direction::Rtl)
            .flex_direction(FlexDirection::Row)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(rtl_sc).axes(ScrollAxes::Horizontal);
        let rtl_item = tx.create();
        tx.edit::<Layout>(rtl_item)
            .width(Length::points(600.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(rtl_item)
            .background(Rgba::rgb(20, 120, 200))
            .opacity(1.0);
        write_scroll_animations(
            &mut tx,
            rtl_item,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::nearest_scroll(true),
                0.0,
                1.0,
            )],
        );
        tx.set_children(rtl_sc, &[rtl_item]);

        tx.set_children(NodeId::ROOT, &[sc, rtl_sc]);
        tx.commit_into(&mut changes);
        (sc, spacer, rtl_sc, rtl_item)
    };
    backend.commit(&store, &changes).expect("initial commit");

    // Scroll `scroller` to y = 400 (max = 800 -> progress 0.5) BEFORE any scroll-driven child mounts!
    let (_, sy) = backend.set_scroll_offset(&store, scroller, 0.0, 400.0);
    assert!((sy - 400.0).abs() < 1e-2);

    // Now mount a visible scroll-driven child at y=400..900 (right inside the scrolled viewport!)
    // plus a trailing sibling `tail` whose growth changes max_scroll from 800 -> 1600!
    let (late_child, tail) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(spacer).height(Length::points(400.0));
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(400.0))
            .height(Length::points(500.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(child)
            .background(Rgba::rgb(200, 40, 40))
            .opacity(1.0)
            .border_radius(0.0);
        let specs = ScrollAnimations::new([
            ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::Opacity,
                ScrollTimelineSource::nearest_scroll(false),
                1.0,
                0.2,
            ),
            ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::BorderRadius,
                ScrollTimelineSource::nearest_scroll(false),
                0.0,
                20.0,
            ),
        ]);
        tx.edit::<Motion>(child).scroll_animations_ephemeral(&specs);
        let tail = tx.create();
        tx.edit::<Layout>(tail)
            .width(Length::points(400.0))
            .height(Length::points(0.0))
            .flex_shrink(0.0);
        tx.set_children(scroller, &[spacer, child, tail]);
        tx.commit_into(&mut changes);
        (child, tail)
    };
    backend.commit(&store, &changes).expect("mount late child");
    // Must immediately reflect scroll_y = 400 / 800 = 0.5 (opacity = 0.6, radius = 10) in CompositorScene!
    assert!(
        (backend.scene().effect_for_node(late_child).unwrap().opacity - 0.6).abs() < 1e-2,
        "child mounted inside already-scrolled container must immediately match live scroll offset"
    );

    // 2. Sibling growth (tail grows from 0 -> 800 -> total 1700, max = 1600 -> progress 400/1600 = 0.25):
    //    `sync_layout` dirty propagation must update materialized CompositorScene & DisplayList!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(tail).height(Length::points(800.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("sibling growth");
    assert!(
        (backend.scene().effect_for_node(late_child).unwrap().opacity - 0.8).abs() < 1e-2,
        "sibling growth must propagate composite dirty to CompositorScene (expected 0.8)"
    );
    let dl = backend.materialize_display_list();
    assert!(
        dl.ops.iter().any(|op| matches!(op, PaintOp::FillRoundedRect { radius, .. } if (*radius - 5.0).abs() < 0.2)),
        "sibling growth must propagate border_radius=5.0 to DisplayList: {:?}",
        dl.ops
    );

    // 3. In-place `Op::DefineResources` update on `ScrollAnimations` (0 touched nodes, 0 layout):
    //    must immediately update materialized CompositorScene!
    let sa_rid = store.row::<Motion>(late_child).scroll_animations();
    let updated_specs = ScrollAnimations::new([ScrollAnimationSpec::from_to(
        ScrollDrivenProperty::Opacity,
        ScrollTimelineSource::nearest_scroll(false),
        0.0,
        1.0,
    )]);
    let redef_frame = build_redefine_scroll_anims_frame(sa_rid, &updated_specs);
    let mut dec = WireDecoder::default();
    {
        let mut tx = store.tx();
        dec.apply(&mut tx, &redef_frame).expect("redef ScrollAnimations");
        tx.commit_into(&mut changes);
    }
    assert!(changes.created.is_empty() && changes.touched.is_empty());
    backend.commit(&store, &changes).expect("in-place redef commit");
    assert!(
        (backend.scene().effect_for_node(late_child).unwrap().opacity - 0.25).abs() < 1e-2,
        "in-place ScrollAnimations DefineResources update must sync CompositorScene (expected 0.25)"
    );

    // 4. RTL horizontal scroll (-200 of [-400, 0] -> progress = 0.5) materialized in CompositorScene!
    let (rx, _) = backend.set_scroll_offset(&store, rtl_sc, -200.0, 0.0);
    assert!((rx - (-200.0)).abs() < 1e-2);
    assert!(
        (backend.scene().effect_for_node(rtl_item).unwrap().opacity - 0.5).abs() < 1e-2,
        "RTL horizontal scroll must materialize opacity 0.5 in CompositorScene"
    );

    // 5. Hidden scroller cleanup (`Display::None` on `rtl_sc` clears cached scroller!).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(rtl_sc).display(Display::None);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("hide rtl_sc");
    assert!(
        (backend.animated_style(&store, rtl_item).unwrap().opacity - 1.0).abs() < 1e-2,
        "hiding scroller must clear stale cached scroller state"
    );
}
