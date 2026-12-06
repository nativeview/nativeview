//! Comprehensive CSS 2.1 Appendix E stacking order, `display: contents`, containing-block clip/
//! scroll hoisting, live `SkiaFrameHook` SC transitions, `TF_IS_TOP_LAYER` overlay/modal scrim,
//! and Track 2A P1-2 / P2-1 / P2-3 verification suite.
//!
//! Asserts 4-way parity across `HeadlessBackend::hit_test`, `SkiaBackend::hit_test`,
//! `SkiaBackend` Skia CPU raster pixels, and fresh `CompositorScene` display-list materialization.

use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};

use nativeview_abi::{ColorRgba, EventBatchBuf, EventSet, InteractionEvent, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::{
    FocusModality, InteractionState, PixelBuffer, SceneDirtyKind, SkiaBackend, SkiaFrameHook,
    StateStyleRule, TargetsOf,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, RowPatch};

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(
    name = "test.stacking_context_marker",
    storage = "sparse",
    flags = "stacking_context"
)]
struct TestScMarker {
    #[effect(paint)]
    pub intensity: f32,
}
use nativeview_tables::snapshots::VisualSnapshot;
use nativeview_tables::tables::{
    DebugId, Display, FlexDirection, GridLayout, GridTracks, Interaction, Isolation, Layout,
    Overflow, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Position, Scroll, StateRules,
    TextContent, Transform, Typography, Visibility, Visual, core_realization_order,
    register_core_tables,
};
use nativeview_tables::GridTrack;
use nativeview_tables::transform::Transform2D;

const VP: Viewport = Viewport {
    width: 240.0,
    height: 160.0,
    scale_factor: 1.0,
};

fn make_backends() -> (HeadlessBackend, SkiaBackend) {
    register_core_tables();
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, VP);
    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, VP);
    (headless, skia)
}

fn commit_both(
    store: &NodeStore,
    changes: &ChangeSet,
    headless: &mut HeadlessBackend,
    skia: &mut SkiaBackend,
) {
    headless.commit(store, changes).expect("headless commit");
    skia.commit(store, changes).expect("skia commit");
}

fn assert_hit_and_pixel(
    store: &NodeStore,
    headless: &HeadlessBackend,
    skia: &mut SkiaBackend,
    pt: (f32, f32),
    expected_hit: Option<NodeId>,
    expected_rgb: (u8, u8, u8),
    label: &str,
) {
    let (x, y) = pt;
    assert_eq!(
        headless.hit_test(store, x, y),
        expected_hit,
        "{label}: headless hit_test mismatch at ({x}, {y})"
    );
    assert_eq!(
        skia.hit_test(store, x, y),
        expected_hit,
        "{label}: skia hit_test mismatch at ({x}, {y})"
    );
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(
        px.get_rgb(x as u32, y as u32),
        Some(expected_rgb),
        "{label}: skia pixel mismatch at ({x}, {y})"
    );
}

#[test]
fn css21_step8_beats_inflow_and_z_auto_vs_z_zero_isolation() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    // 1. Positioned z:None (Step 8) paints & hits ABOVE later static in-flow sibling (Step 3/5).
    let (pos_a, static_b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .width(Length::points(240.0))
            .height(Length::points(160.0));
        let pos_a = tx.create();
        tx.edit::<Layout>(pos_a)
            .position(Position::Relative)
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(pos_a).background(Rgba::rgb(220, 38, 38)); // red
        tx.edit::<Interaction>(pos_a).listeners(EventSet::one(InteractionEvent::Press));

        let static_b = tx.create();
        tx.edit::<Layout>(static_b)
            .margin_top(Length::points(-40.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(static_b).background(Rgba::rgb(37, 99, 235)); // blue
        tx.edit::<Interaction>(static_b).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(NodeId::ROOT, &[pos_a, static_b]);
        tx.commit_into(&mut changes);
        (pos_a, static_b)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 30.0),
        Some(pos_a),
        (220, 38, 38),
        "Step 8 positioned beats later static in-flow",
    );
    let _ = static_b;

    // 2. z:None on Relative parent does NOT trap child z:10; z:Some(0) DOES trap child z:10
    //    beneath later sibling with z:Some(5)!
    let (parent_a, child_z10, sibling_z5) = {
        let mut tx = store.tx();
        let parent_a = tx.create();
        tx.edit::<Layout>(parent_a)
            .position(Position::Relative)
            .width(Length::points(100.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(parent_a).opacity(1.0);

        let child_z10 = tx.create();
        tx.edit::<Layout>(child_z10)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(60.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(child_z10)
            .background(Rgba::rgb(34, 197, 94))
            .z_index(Some(10)); // green
        tx.edit::<Interaction>(child_z10).listeners(EventSet::one(InteractionEvent::Press));

        let sibling_z5 = tx.create();
        tx.edit::<Layout>(sibling_z5)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(60.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(sibling_z5)
            .background(Rgba::rgb(234, 88, 12))
            .z_index(Some(5)); // orange
        tx.edit::<Interaction>(sibling_z5).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(parent_a, &[child_z10]);
        tx.set_children(NodeId::ROOT, &[parent_a, sibling_z5]);
        tx.commit_into(&mut changes);
        (parent_a, child_z10, sibling_z5)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    // `parent_a` has `z_index: None` -> NOT a stacking context -> `child_z10` beats `sibling_z5`!
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 30.0),
        Some(child_z10),
        (34, 197, 94),
        "z:None parent does not trap z:10 child",
    );

    // Flip `parent_a` to `z_index: Some(0)` -> creates a Real SC -> `child_z10` trapped under `sibling_z5`!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(parent_a).z_index(Some(0));
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_eq!(
        skia.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::CompositeOnly)
    );
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 30.0),
        Some(sibling_z5),
        (234, 88, 12),
        "z:Some(0) parent traps z:10 child below z:5 sibling",
    );
}

#[test]
fn css21_negative_z_sc_boundaries_including_isolation_blur_and_step7_text() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (parent, neg_child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(160.0));
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .position(Position::Relative)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(parent).background(Rgba::rgb(30, 58, 138)); // navy
        tx.edit::<Interaction>(parent).listeners(EventSet::one(InteractionEvent::Press));

        // ADR-009: `TextContent` establishes an inline formatting context (`INLINE_CONTEXT`),
        // so block/positioned children (`neg_child`) live beside an in-flow `text {}` child
        // rather than inside a `TextContent` node.
        let label = tx.create();
        tx.edit::<TextContent>(label).text("XXXX");
        tx.edit::<Typography>(label)
            .color(Rgba::rgb(250, 204, 21))
            .font_size(24.0);

        let neg_child = tx.create();
        tx.edit::<Layout>(neg_child)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(neg_child)
            .background(Rgba::rgb(16, 185, 129)) // emerald
            .z_index(Some(-1));
        tx.edit::<Interaction>(neg_child).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(parent, &[neg_child, label]);
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.commit_into(&mut changes);
        (parent, neg_child)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);

    // Non-SC parent (`Position::Relative, z:None`): `neg_child` hoists behind `parent`'s navy bg!
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (100.0, 60.0),
        Some(parent),
        (30, 58, 138),
        "neg-z child hoists behind non-SC parent bg",
    );

    // Turn `parent` into Real SC via `Isolation::Isolate`: `neg_child` paints ABOVE `parent` bg
    // (emerald at 100,60), while `parent`'s own Step 7 yellow text paints ABOVE `neg_child`!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(parent).isolation(Isolation::Isolate);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (100.0, 60.0),
        Some(neg_child),
        (16, 185, 129),
        "Isolation::Isolate keeps neg-z child above SC bg",
    );
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    let mut saw_yellow_text = false;
    for py in 0..40u32 {
        for pxx in 0..80u32 {
            if let Some((r, g, b)) = px.get_rgb(pxx, py)
                && r > 200
                && g > 180
                && b < 80
            {
                saw_yellow_text = true;
            }
        }
    }
    assert!(
        saw_yellow_text,
        "SC's own Step 7 TextContent foreground must paint ABOVE Step 2 negative-z child"
    );
    // P2-1: Hitting directly inside `parent`'s Step 7 yellow `"XXXX"` text foreground rect
    // `(0..80, 0..40)` must hit `parent` (not `neg_child` behind it) on both Headless and Skia!
    assert_eq!(
        headless.hit_test(&store, 15.0, 15.0),
        Some(parent),
        "P2-1: Headless hit_test inside Step 7 SC text foreground must hit SC"
    );
    assert_eq!(
        skia.hit_test(&store, 15.0, 15.0),
        Some(parent),
        "P2-1: Skia hit_test inside Step 7 SC text foreground must hit SC"
    );

    // Clear `Isolation` back to `Auto`, attach a `table_flags::STACKING_CONTEXT` table ->
    // MUST also establish a Real SC!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(parent).isolation(Isolation::Auto);
        tx.edit::<TestScMarker>(parent).intensity(1.0);
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.try_row::<TestScMarker>(parent).unwrap().intensity(), 1.0);
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (100.0, 60.0),
        Some(neg_child),
        (16, 185, 129),
        "table_flags::STACKING_CONTEXT establishes Real SC",
    );
}

#[test]
fn css21_display_contents_no_clip_dom_bubbling_and_step7_block_overlap() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (wrapper, leaf, top_block, modal_ov) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        // 1. display:contents wrapper with overflow:hidden + bg + opacity + z_index + transform
        //    must NOT clip its child to 0x0 and must receive bubbled hits from `leaf`!
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper).display(Display::Contents);
        tx.edit::<Visual>(wrapper)
            .background(Rgba::rgb(255, 0, 255))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .opacity(0.2)
            .z_index(Some(-10));
        tx.edit::<Transform>(wrapper).translate_x(500.0);
        tx.edit::<Interaction>(wrapper).listeners(EventSet::one(InteractionEvent::Press));

        let leaf = tx.create();
        tx.edit::<Layout>(leaf)
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(leaf).background(Rgba::rgb(16, 185, 129));
        tx.set_children(wrapper, &[leaf]);

        // 2. Step 7 block sibling text paints ABOVE later overlapping block sibling Step 3 background!
        let top_block = tx.create();
        tx.edit::<Layout>(top_block)
            .display(Display::Block)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(top_block).background(Rgba::rgb(30, 58, 138));
        tx.edit::<TextContent>(top_block).text("MMMM");
        tx.edit::<Typography>(top_block)
            .color(Rgba::rgb(250, 204, 21))
            .font_size(24.0);

        let overlap_block = tx.create();
        tx.edit::<Layout>(overlap_block)
            .display(Display::Block)
            .margin_top(Length::points(-40.0))
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(overlap_block).background(Rgba::rgb(220, 38, 38));

        // 3. Closed modal overlay (will open below) + high-z document node.
        let high_z = tx.create();
        tx.edit::<Layout>(high_z)
            .position(Position::Absolute)
            .inset_left(Length::points(160.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(high_z)
            .background(Rgba::rgb(99, 102, 241))
            .z_index(Some(9999));
        tx.edit::<Interaction>(high_z).listeners(EventSet::one(InteractionEvent::Press));

        let modal_ov = tx.create();
        tx.edit::<Layout>(modal_ov)
            .position(Position::Fixed)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(90.0))
            .width(Length::points(80.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(modal_ov).background(Rgba::rgb(20, 184, 166));
        tx.edit::<Overlay>(modal_ov)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::NONE);

        tx.set_children(
            NodeId::ROOT,
            &[wrapper, top_block, overlap_block, high_z, modal_ov],
        );
        tx.commit_into(&mut changes);
        (wrapper, leaf, top_block, modal_ov)
    };
    let _ = (leaf, top_block);
    commit_both(&store, &changes, &mut headless, &mut skia);

    // `leaf` paints emerald (unclipped by display:contents) and hits bubble to `wrapper`!
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (20.0, 20.0),
        Some(wrapper),
        (16, 185, 129),
        "display:contents unclipped paint and DOM bubbling",
    );

    // `top_block`'s Step 7 yellow text must appear OVER `overlap_block`'s red Step 3 background (y=40..80)!
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    let mut saw_step7_yellow = false;
    for py in 40..80u32 {
        for pxx in 0..90u32 {
            if let Some((r, g, b)) = px.get_rgb(pxx, py)
                && r > 200
                && g > 180
                && b < 80
            {
                saw_step7_yellow = true;
            }
        }
    }
    assert!(
        saw_step7_yellow,
        "Step 7 block sibling text must paint above later overlapping block sibling's Step 3 background"
    );

    // Opening modal top-layer overlay blocks clicks on z_index=9999 document node underneath!
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal_ov).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_eq!(headless.hit_test(&store, 180.0, 25.0), None);
    assert_eq!(skia.hit_test(&store, 180.0, 25.0), None);
}

#[test]
fn css21_flex_grid_z_index_vs_block_static_z_index() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (container, first, second) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(160.0));
        let container = tx.create();
        tx.edit::<Layout>(container)
            .display(Display::Block)
            .width(Length::points(120.0))
            .height(Length::points(120.0));

        let first = tx.create();
        tx.edit::<Layout>(first)
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(first)
            .background(Rgba::rgb(220, 38, 38))
            .z_index(Some(5)); // red, static inside Block -> z_index MUST BE IGNORED
        tx.edit::<Interaction>(first).listeners(EventSet::one(InteractionEvent::Press));

        let second = tx.create();
        tx.edit::<Layout>(second)
            .margin_top(Length::points(-40.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(second).background(Rgba::rgb(37, 99, 235)); // blue
        tx.edit::<Interaction>(second).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(container, &[first, second]);
        tx.set_children(NodeId::ROOT, &[container]);
        tx.commit_into(&mut changes);
        (container, first, second)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 35.0),
        Some(second),
        (37, 99, 235),
        "Block child ignores z_index when position:static",
    );

    // Switch container to Flex -> `first` is now a flex item, so `z_index: Some(5)` applies!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(container)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 35.0),
        Some(first),
        (220, 38, 38),
        "Flex item honors z_index even with position:static",
    );

    // Switch container to Grid -> `first` is a grid item, so `z_index: Some(5)` still applies!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(container).display(Display::Grid);
        tx.set_resource(
            container,
            GridLayout::TEMPLATE_COLUMNS,
            Some(&GridTracks::new(vec![GridTrack::px(80.0)])),
        );
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (30.0, 35.0),
        Some(first),
        (220, 38, 38),
        "Grid item honors z_index even with position:static",
    );
}

#[test]
fn css21_containing_block_clips_fixed_escape_opacity_zero_vs_visibility_hidden() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (static_clip, abs_escapes, scroller_translucent, fixed_escapes, invisible_op0, hidden_vis) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        // 1. Static overflow:hidden does NOT clip an absolute child (whose CB is ROOT).
        let static_clip = tx.create();
        tx.edit::<Layout>(static_clip)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(static_clip)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);

        let abs_escapes = tx.create();
        tx.edit::<Layout>(abs_escapes)
            .position(Position::Absolute)
            .inset_left(Length::points(40.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(abs_escapes).background(Rgba::rgb(220, 38, 38));
        tx.edit::<Interaction>(abs_escapes).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(static_clip, &[abs_escapes]);

        // 2. Fixed inside `opacity: 0.5` + `Scroll` escapes scroll clip & offset yet inherits opacity!
        let scroller_translucent = tx.create();
        tx.edit::<Layout>(scroller_translucent)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(60.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        tx.edit::<Scroll>(scroller_translucent);
        tx.edit::<Visual>(scroller_translucent).opacity(0.5);

        let fixed_escapes = tx.create();
        tx.edit::<Layout>(fixed_escapes)
            .position(Position::Fixed)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(fixed_escapes).background(Rgba::rgb(0, 200, 0));
        tx.edit::<Interaction>(fixed_escapes).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(scroller_translucent, &[fixed_escapes]);

        // 3. opacity: 0.0 remains hittable; visibility: hidden is NOT hittable.
        let invisible_op0 = tx.create();
        tx.edit::<Layout>(invisible_op0)
            .position(Position::Absolute)
            .inset_left(Length::points(160.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(invisible_op0)
            .background(Rgba::rgb(255, 0, 0))
            .opacity(0.0);
        tx.edit::<Interaction>(invisible_op0).listeners(EventSet::one(InteractionEvent::Press));

        let hidden_vis = tx.create();
        tx.edit::<Layout>(hidden_vis)
            .position(Position::Absolute)
            .inset_left(Length::points(160.0))
            .inset_top(Length::points(60.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(hidden_vis)
            .background(Rgba::rgb(255, 0, 0))
            .visibility(Visibility::Hidden);
        tx.edit::<Interaction>(hidden_vis).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(
            NodeId::ROOT,
            &[static_clip, scroller_translucent, invisible_op0, hidden_vis],
        );
        tx.commit_into(&mut changes);
        (
            static_clip,
            abs_escapes,
            scroller_translucent,
            fixed_escapes,
            invisible_op0,
            hidden_vis,
        )
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    headless.set_scroll_offset(scroller_translucent, 0.0, 25.0);
    skia.set_scroll_offset(&store, scroller_translucent, 0.0, 25.0);
    let _ = hidden_vis;

    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (55.0, 25.0),
        Some(abs_escapes),
        (220, 38, 38),
        "static overflow:hidden does not clip absolute child",
    );

    // Flip static_clip to Position::Relative -> now it IS the CB and clips abs_escapes!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(static_clip).position(Position::Relative);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (55.0, 25.0),
        None,
        (0, 0, 0),
        "relative overflow:hidden clips absolute child outside 20x20",
    );

    // Fixed child escapes translucent scroll container's 30x30 clip, yet blends at ~0.5 opacity (g ~ 100)!
    assert_eq!(headless.hit_test(&store, 120.0, 25.0), Some(fixed_escapes));
    assert_eq!(skia.hit_test(&store, 120.0, 25.0), Some(fixed_escapes));
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    let (r, g, b) = px.get_rgb(120, 25).unwrap();
    assert!(
        r == 0 && (85..=115).contains(&g) && b == 0,
        "fixed descendant of opacity:0.5 scroller must escape clip yet inherit 0.5 opacity, got ({r},{g},{b})"
    );

    // opacity:0.0 stays hittable (while painting nothing); visibility:hidden is un-hittable!
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (175.0, 25.0),
        Some(invisible_op0),
        (0, 0, 0),
        "opacity:0 remains hittable",
    );
    assert_hit_and_pixel(
        &store,
        &headless,
        &mut skia,
        (175.0, 75.0),
        None,
        (0, 0, 0),
        "visibility:hidden is not hittable",
    );
}

#[test]
fn live_frame_hook_sc_flip_and_animated_anchor_overlay_p2_3_and_p1_2_p2_1() {
    struct AnimHook {
        sc_node: NodeId,
        anchor: NodeId,
        phase: Arc<AtomicU32>,
    }

    impl SkiaFrameHook for AnimHook {
        fn register_tables(&self) {}

        fn after_commit(&mut self, _store: &NodeStore, _changes: &ChangeSet, _targets: TargetsOf<'_>) {}

        fn sync_nodes(&mut self, _store: &NodeStore, _dirty: &[NodeId], _targets: TargetsOf<'_>) {}

        fn advance(&mut self, _dt_s: f32) -> bool {
            let p = self.phase.fetch_add(1, Ordering::Relaxed) + 1;
            p <= 2
        }

        fn advance_collecting(
            &mut self,
            _dt_s: f32,
            composite_dirty: &mut Vec<NodeId>,
            _paint_dirty: &mut Vec<NodeId>,
        ) -> bool {
            let p = self.phase.fetch_add(1, Ordering::Relaxed) + 1;
            if p == 1 {
                composite_dirty.push(self.sc_node);
                composite_dirty.push(self.anchor);
                true
            } else if p == 2 {
                composite_dirty.push(self.sc_node);
                true
            } else {
                false
            }
        }

        fn needs_next_frame(&self) -> bool {
            self.phase.load(Ordering::Relaxed) < 2
        }

        fn set_reduce_animations(&mut self, _reduced: bool) -> bool {
            false
        }

        fn apply_visual(&self, id: NodeId, style: &mut VisualSnapshot) {
            let p = self.phase.load(Ordering::Relaxed);
            if id == self.sc_node && p == 1 {
                style.opacity = 0.5;
            }
        }

        fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
            let p = self.phase.load(Ordering::Relaxed);
            if id == self.anchor && p >= 1 {
                return Some(Transform2D {
                    translate_x: 60.0,
                    ..Transform2D::IDENTITY
                });
            }
            base
        }

        fn reset(&mut self) {
            self.phase.store(0, Ordering::Relaxed);
        }
    }

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sc_node, child_z10, sibling_z5, anchor_a, anchor_b, overlay, focus_btn) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        let sc_node = tx.create();
        tx.edit::<Layout>(sc_node)
            .position(Position::Relative)
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        let child_z10 = tx.create();
        tx.edit::<Layout>(child_z10)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(child_z10)
            .background(Rgba::rgb(34, 197, 94))
            .z_index(Some(10));
        tx.edit::<Interaction>(child_z10).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(sc_node, &[child_z10]);

        let sibling_z5 = tx.create();
        tx.edit::<Layout>(sibling_z5)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(sibling_z5)
            .background(Rgba::rgb(234, 88, 12))
            .z_index(Some(5));
        tx.edit::<Interaction>(sibling_z5).listeners(EventSet::one(InteractionEvent::Press));

        let anchor_a = tx.create();
        tx.edit::<Layout>(anchor_a)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(80.0))
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<DebugId>(anchor_a).id("anch");

        let anchor_b = tx.create();
        tx.edit::<Layout>(anchor_b)
            .position(Position::Absolute)
            .inset_left(Length::points(150.0))
            .inset_top(Length::points(80.0))
            .width(Length::points(20.0))
            .height(Length::points(20.0));

        let overlay = tx.create();
        tx.edit::<Layout>(overlay)
            .position(Position::Fixed)
            .width(Length::points(40.0))
            .height(Length::points(30.0));
        tx.edit::<Visual>(overlay).background(Rgba::rgb(59, 130, 246)); // blue
        tx.edit::<Interaction>(overlay).listeners(EventSet::one(InteractionEvent::Press));
        tx.edit::<Overlay>(overlay)
            .layer(OverlayLayer::Popover)
            .anchor_id("anch")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(4.0)
            .options(OverlayFlags::OPEN);

        let mut fv = RowPatch::new();
        fv.set(Visual::BACKGROUND, Rgba::rgb(250, 204, 21));
        let focus_btn = tx.create();
        tx.edit::<Layout>(focus_btn)
            .position(Position::Absolute)
            .inset_left(Length::points(180.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(focus_btn).background(Rgba::rgb(100, 100, 100));
        tx.edit::<Interaction>(focus_btn).focusable(true);
        tx.set_resource(
            focus_btn,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::FOCUS_VISIBLE, fv)].into())),
        );

        tx.set_children(
            NodeId::ROOT,
            &[sc_node, sibling_z5, anchor_a, anchor_b, overlay, focus_btn],
        );
        tx.commit_into(&mut changes);
        (sc_node, child_z10, sibling_z5, anchor_a, anchor_b, overlay, focus_btn)
    };

    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, VP);
    let phase = Arc::new(AtomicU32::new(0));
    skia.register_frame_hook(AnimHook {
        sc_node,
        anchor: anchor_a,
        phase: Arc::clone(&phase),
    });
    skia.commit(&store, &changes).unwrap();

    // Initially `sc_node` is NOT an SC -> `child_z10` beats `sibling_z5`; overlay is under `anchor_a` at x=10..50, y=104..134.
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(child_z10));
    assert_eq!(skia.hit_test(&store, 25.0, 115.0), Some(overlay));
    assert_eq!(skia.visual_rect_of(&store, anchor_a).unwrap().x, 10.0);

    // Phase 1 via `advance_animations`: `sc_node` flips to opacity:0.5 (Real SC -> traps `child_z10` under `sibling_z5`)
    // AND animated `anchor_a` translates +60px -> overlay MUST move to x=70..110 (P2-3)!
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(sibling_z5));
    assert_eq!(skia.visual_rect_of(&store, anchor_a).unwrap().x, 70.0);
    assert_eq!(skia.hit_test(&store, 25.0, 115.0), None);
    assert_eq!(skia.hit_test(&store, 85.0, 115.0), Some(overlay));
    let mut px = PixelBuffer::new(VP.width as u32, VP.height as u32);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(px.get_rgb(85, 115), Some((59, 130, 246)));

    // Phase 2: `sc_node` returns to opacity:1.0 (Non-SC) -> `child_z10` immediately beats `sibling_z5` again!
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(child_z10));

    // P1-2 (tier None): moving `DebugId("anch")` from `anchor_a` to `anchor_b` (effect=0 -> SceneDirtyKind::None)
    // MUST still refresh top-layer overlay to x=150..190!
    {
        let mut tx = store.tx();
        tx.edit::<DebugId>(anchor_a).id("");
        tx.edit::<DebugId>(anchor_b).id("anch");
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).unwrap();
    assert_eq!(skia.hit_test(&store, 85.0, 115.0), None);
    assert_eq!(skia.hit_test(&store, 165.0, 115.0), Some(overlay));
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(px.get_rgb(165, 115), Some((59, 130, 246)));

    // P1-2 (tier PaintOnly): changing `Transform` on `anchor_b` + `Visual::background` on `focus_btn`
    // in the same commit MUST refresh top-layer overlay to x=150-30=120!
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(anchor_b).translate_x(-30.0);
        tx.edit::<Visual>(focus_btn).background(Rgba::rgb(120, 120, 120));
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).unwrap();
    assert_eq!(
        skia.scene().stats().last_dirty_kind,
        Some(SceneDirtyKind::PaintOnly)
    );
    assert_eq!(skia.hit_test(&store, 135.0, 115.0), Some(overlay));
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(px.get_rgb(135, 115), Some((59, 130, 246)));

    // P2-1: disabling focused `focus_btn` drops focus and emits its chunk ONLY ONCE (no redundant emit).
    skia.set_focused_node_with_modality(&store, Some(focus_btn), FocusModality::Keyboard);
    let emitted_before = skia.scene().stats().chunks_emitted;
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(focus_btn).disabled(true);
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).unwrap();
    assert_eq!(skia.focused_node(), None);
    assert_eq!(
        skia.scene().stats().chunks_emitted - emitted_before,
        1,
        "P2-1: disabling focused node must re-emit its chunk once, not twice"
    );
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(px.get_rgb(195, 20), Some((120, 120, 120)));
}

#[test]
fn p1_2_transformed_static_container_is_containing_block_for_absolute_and_fixed() {
    register_core_tables();
    let vp = Viewport {
        width: 320.0,
        height: 220.0,
        scale_factor: 1.0,
    };
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, vp);
    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, vp);

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (t_box, abs_c, fixed_c) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .width(Length::points(320.0))
            .height(Length::points(220.0));

        // Position::Static container at (200, 100) with overflow:hidden + non-identity Transform.
        let t_box = tx.create();
        tx.edit::<Layout>(t_box)
            .position(Position::Static)
            .margin_left(Length::points(200.0))
            .margin_top(Length::points(100.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(t_box)
            .background(Rgba::rgb(30, 41, 59))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Transform>(t_box).translate_x(10.0);

        let abs_c = tx.create();
        tx.edit::<Layout>(abs_c)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(90.0))
            .height(Length::points(22.0));
        tx.edit::<Visual>(abs_c).background(Rgba::rgb(220, 38, 38)); // red
        tx.edit::<Interaction>(abs_c).listeners(EventSet::one(InteractionEvent::Press));

        let fixed_c = tx.create();
        tx.edit::<Layout>(fixed_c)
            .position(Position::Fixed)
            .inset_left(Length::points(15.0))
            .inset_top(Length::points(36.0))
            .width(Length::points(90.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(fixed_c).background(Rgba::rgb(16, 185, 129)); // emerald
        tx.edit::<Interaction>(fixed_c).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(t_box, &[abs_c, fixed_c]);
        tx.set_children(NodeId::ROOT, &[t_box]);
        tx.commit_into(&mut changes);
        (t_box, abs_c, fixed_c)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);

    // Taffy layout MUST position both Absolute and Fixed relative to `t_box` at (200, 100)!
    let tr = headless.layout_of(t_box).expect("t_box layout");
    let ar = headless.layout_of(abs_c).expect("abs_c layout");
    let fr = headless.layout_of(fixed_c).expect("fixed_c layout");
    assert_eq!((tr.x, tr.y, tr.width, tr.height), (200.0, 100.0, 80.0, 60.0));
    assert_eq!((ar.x, ar.y, ar.width, ar.height), (210.0, 110.0, 90.0, 22.0));
    assert_eq!((fr.x, fr.y, fr.width, fr.height), (215.0, 136.0, 90.0, 20.0));

    let mut px = PixelBuffer::new(320, 220);
    skia.rasterize(&mut px, ColorRgba::BLACK);

    // Inside transformed & clipped `t_box` (visual x = 210..290): both abs_c & fixed_c hit & paint!
    assert_eq!(headless.hit_test(&store, 230.0, 120.0), Some(abs_c));
    assert_eq!(skia.hit_test(&store, 230.0, 120.0), Some(abs_c));
    assert_eq!(px.get_rgb(230, 120), Some((220, 38, 38)));

    assert_eq!(headless.hit_test(&store, 235.0, 145.0), Some(fixed_c));
    assert_eq!(skia.hit_test(&store, 235.0, 145.0), Some(fixed_c));
    assert_eq!(px.get_rgb(235, 145), Some((16, 185, 129)));

    // Past `t_box` right edge (visual x = 290): overflow:hidden clips BOTH abs_c & fixed_c!
    assert_eq!(headless.hit_test(&store, 295.0, 120.0), None);
    assert_eq!(skia.hit_test(&store, 295.0, 120.0), None);
    assert_eq!(px.get_rgb(295, 120), Some((0, 0, 0)));

    assert_eq!(headless.hit_test(&store, 295.0, 145.0), None);
    assert_eq!(skia.hit_test(&store, 295.0, 145.0), None);
    assert_eq!(px.get_rgb(295, 145), Some((0, 0, 0)));

    // Neither hoisted to ROOT (20, 20) / (25, 45).
    assert_eq!(headless.hit_test(&store, 20.0, 20.0), None);
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), None);
    assert_eq!(px.get_rgb(20, 20), Some((0, 0, 0)));

    // Reset Transform back to identity -> `t_box` ceases to be CB, both relocate to ROOT!
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(t_box).translate_x(0.0);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    let ar2 = headless.layout_of(abs_c).expect("abs_c after clear");
    let fr2 = headless.layout_of(fixed_c).expect("fixed_c after clear");
    assert_eq!((ar2.x, ar2.y), (10.0, 10.0));
    assert_eq!((fr2.x, fr2.y), (15.0, 36.0));
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(headless.hit_test(&store, 20.0, 20.0), Some(abs_c));
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(abs_c));
    assert_eq!(px.get_rgb(20, 20), Some((220, 38, 38)));
    assert_eq!(headless.hit_test(&store, 25.0, 45.0), Some(fixed_c));
    assert_eq!(skia.hit_test(&store, 25.0, 45.0), Some(fixed_c));
    assert_eq!(px.get_rgb(25, 45), Some((16, 185, 129)));
}

#[test]
fn p2_1_round2_display_none_transform_reveal_then_clear_releases_oof_cb() {
    register_core_tables();
    let vp = Viewport {
        width: 320.0,
        height: 220.0,
        scale_factor: 1.0,
    };
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, vp);
    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, vp);

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    // 1. Created with `Display::None` + non-identity `Transform` (`was_transformed` must still be true!).
    let (t_box, abs_c, fixed_c) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .width(Length::points(320.0))
            .height(Length::points(220.0));

        let t_box = tx.create();
        tx.edit::<Layout>(t_box)
            .display(Display::None)
            .position(Position::Static)
            .margin_left(Length::points(200.0))
            .margin_top(Length::points(100.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(t_box)
            .background(Rgba::rgb(30, 41, 59))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Transform>(t_box).translate_x(10.0);

        let abs_c = tx.create();
        tx.edit::<Layout>(abs_c)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(90.0))
            .height(Length::points(22.0));
        tx.edit::<Visual>(abs_c).background(Rgba::rgb(220, 38, 38));
        tx.edit::<Interaction>(abs_c).listeners(EventSet::one(InteractionEvent::Press));

        let fixed_c = tx.create();
        tx.edit::<Layout>(fixed_c)
            .position(Position::Fixed)
            .inset_left(Length::points(15.0))
            .inset_top(Length::points(36.0))
            .width(Length::points(90.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(fixed_c).background(Rgba::rgb(16, 185, 129));
        tx.edit::<Interaction>(fixed_c).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(t_box, &[abs_c, fixed_c]);
        tx.set_children(NodeId::ROOT, &[t_box]);
        tx.commit_into(&mut changes);
        (t_box, abs_c, fixed_c)
    };
    commit_both(&store, &changes, &mut headless, &mut skia);
    assert_eq!(headless.hit_test(&store, 230.0, 120.0), None);
    assert_eq!(skia.hit_test(&store, 230.0, 120.0), None);

    // 2. Reveal `t_box` (`Display::None -> Display::Flex`): Taffy lays out both OOF children inside `t_box`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(t_box).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    let ar1 = headless.layout_of(abs_c).expect("abs_c revealed");
    let fr1 = headless.layout_of(fixed_c).expect("fixed_c revealed");
    assert_eq!((ar1.x, ar1.y), (210.0, 110.0));
    assert_eq!((fr1.x, fr1.y), (215.0, 136.0));
    let mut px = PixelBuffer::new(320, 220);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(headless.hit_test(&store, 230.0, 120.0), Some(abs_c));
    assert_eq!(skia.hit_test(&store, 230.0, 120.0), Some(abs_c));
    assert_eq!(px.get_rgb(230, 120), Some((220, 38, 38)));
    assert_eq!(headless.hit_test(&store, 235.0, 145.0), Some(fixed_c));
    assert_eq!(skia.hit_test(&store, 235.0, 145.0), Some(fixed_c));
    assert_eq!(px.get_rgb(235, 145), Some((16, 185, 129)));

    // 3. Clear `Transform` to identity: `was_transformed` MUST detect `true -> false`, dirty layout,
    //    and escape BOTH `abs_c` and `fixed_c` back to `NodeId::ROOT` across layout/StackingPlan/Skia/hit-test!
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(t_box).translate_x(0.0);
        tx.commit_into(&mut changes);
    }
    commit_both(&store, &changes, &mut headless, &mut skia);
    let ar2 = headless.layout_of(abs_c).expect("abs_c after clear");
    let fr2 = headless.layout_of(fixed_c).expect("fixed_c after clear");
    assert_eq!((ar2.x, ar2.y), (10.0, 10.0), "abs_c must escape back to ROOT after Transform clear");
    assert_eq!((fr2.x, fr2.y), (15.0, 36.0), "fixed_c must escape back to ROOT after Transform clear");
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(headless.hit_test(&store, 20.0, 20.0), Some(abs_c));
    assert_eq!(skia.hit_test(&store, 20.0, 20.0), Some(abs_c));
    assert_eq!(px.get_rgb(20, 20), Some((220, 38, 38)));
    assert_eq!(headless.hit_test(&store, 25.0, 45.0), Some(fixed_c));
    assert_eq!(skia.hit_test(&store, 25.0, 45.0), Some(fixed_c));
    assert_eq!(px.get_rgb(25, 45), Some((16, 185, 129)));
    assert_eq!(headless.hit_test(&store, 230.0, 120.0), None);
    assert_eq!(skia.hit_test(&store, 230.0, 120.0), None);
}

#[test]
fn p1_3_skia_retained_state_rules_visibility_overflow_position_and_display() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (
        vis_parent,
        vis_child,
        ov_box,
        ov_child,
        pos_first,
        pos_second,
        disp_box,
        disp_first,
        disp_second,
    ) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        // 1. :hover toggles Visibility::Hidden on parent; child has explicit Visibility::Visible!
        let mut hide_patch = RowPatch::new();
        hide_patch.set(Visual::VISIBILITY, Visibility::Hidden);
        let vis_parent = tx.create();
        tx.edit::<Layout>(vis_parent)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(60.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(vis_parent).background(Rgba::rgb(220, 38, 38)); // red
        tx.edit::<Interaction>(vis_parent).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_resource(
            vis_parent,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::HOVER, hide_patch)].into())),
        );
        let vis_child = tx.create();
        tx.edit::<Layout>(vis_child)
            .width(Length::points(24.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(vis_child)
            .background(Rgba::rgb(16, 185, 129)) // emerald
            .visibility(Visibility::Visible);
        tx.edit::<Interaction>(vis_child).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(vis_parent, &[vis_child]);

        // 2. :hover toggles Overflow::Hidden on a 30x40 container with a 60x30 child!
        let mut clip_patch = RowPatch::new();
        clip_patch.set(Visual::OVERFLOW_X, Overflow::Hidden);
        clip_patch.set(Visual::OVERFLOW_Y, Overflow::Hidden);
        let ov_box = tx.create();
        tx.edit::<Layout>(ov_box)
            .position(Position::Absolute)
            .inset_left(Length::points(80.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(30.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(ov_box).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_resource(
            ov_box,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::HOVER, clip_patch)].into())),
        );
        let ov_child = tx.create();
        tx.edit::<Layout>(ov_child)
            .width(Length::points(60.0))
            .height(Length::points(30.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(ov_child).background(Rgba::rgb(59, 130, 246)); // blue
        tx.edit::<Interaction>(ov_child).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(ov_box, &[ov_child]);

        // 3. :hover toggles Position::Static -> Position::Relative (z:None) on earlier sibling!
        let mut rel_patch = RowPatch::new();
        rel_patch.set(Layout::POSITION, Position::Relative);
        let pos_wrap = tx.create();
        tx.edit::<Layout>(pos_wrap)
            .display(Display::Block)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(70.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        let pos_first = tx.create();
        tx.edit::<Layout>(pos_first)
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(pos_first).background(Rgba::rgb(234, 88, 12)); // orange
        tx.edit::<Interaction>(pos_first).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_resource(
            pos_first,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::HOVER, rel_patch)].into())),
        );
        let pos_second = tx.create();
        tx.edit::<Layout>(pos_second)
            .margin_top(Length::points(-20.0))
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(pos_second).background(Rgba::rgb(139, 92, 246)); // violet
        tx.edit::<Interaction>(pos_second).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(pos_wrap, &[pos_first, pos_second]);

        // 4. :hover toggles Display::Block -> Display::Flex so static child z_index(5) activates!
        let mut flex_patch = RowPatch::new();
        flex_patch.set(Layout::DISPLAY, Display::Flex);
        let disp_box = tx.create();
        tx.edit::<Layout>(disp_box)
            .display(Display::Block)
            .flex_direction(FlexDirection::Column)
            .position(Position::Absolute)
            .inset_left(Length::points(110.0))
            .inset_top(Length::points(70.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Interaction>(disp_box).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_resource(
            disp_box,
            Interaction::STATE_RULES,
            Some(&StateRules(vec![StateStyleRule::new(InteractionState::HOVER, flex_patch)].into())),
        );
        let disp_first = tx.create();
        tx.edit::<Layout>(disp_first)
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(disp_first)
            .background(Rgba::rgb(250, 204, 21)) // yellow
            .z_index(Some(5));
        tx.edit::<Interaction>(disp_first).listeners(EventSet::one(InteractionEvent::Press));
        let disp_second = tx.create();
        tx.edit::<Layout>(disp_second)
            .margin_top(Length::points(-20.0))
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(disp_second).background(Rgba::rgb(20, 184, 166)); // teal
        tx.edit::<Interaction>(disp_second).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(disp_box, &[disp_first, disp_second]);

        tx.set_children(NodeId::ROOT, &[vis_parent, ov_box, pos_wrap, disp_box]);
        tx.commit_into(&mut changes);
        (
            vis_parent, vis_child, ov_box, ov_child, pos_first, pos_second, disp_box, disp_first,
            disp_second,
        )
    };
    let _ = (ov_box, disp_box);
    commit_both(&store, &changes, &mut headless, &mut skia);

    let hover_both = |headless: &mut HeadlessBackend, skia: &mut SkiaBackend, x: f32, y: f32| {
        let mut out = EventBatchBuf::new();
        let _ = headless.scene_mut().resolve_mouse(&store, InteractionEvent::PointerMove, x, y, &mut out);
        let _ = skia.resolve_mouse(&store, InteractionEvent::PointerMove, x, y, &mut out);
    };
    let leave_both = |headless: &mut HeadlessBackend, skia: &mut SkiaBackend| {
        let mut out = EventBatchBuf::new();
        let _ = headless.scene_mut().resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut out);
        let _ = skia.resolve_mouse(&store, InteractionEvent::PointerLeave, 0.0, 0.0, &mut out);
    };

    // 1. Visibility :hover test.
    assert_hit_and_pixel(&store, &headless, &mut skia, (40.0, 30.0), Some(vis_parent), (220, 38, 38), "vis before hover");
    hover_both(&mut headless, &mut skia, 40.0, 30.0);
    assert_hit_and_pixel(&store, &headless, &mut skia, (40.0, 30.0), None, (0, 0, 0), "vis_parent hidden on hover");
    assert_hit_and_pixel(&store, &headless, &mut skia, (10.0, 10.0), Some(vis_child), (16, 185, 129), "vis_child explicit Visible overrides hidden parent");
    leave_both(&mut headless, &mut skia);

    // 2. Overflow :hover test (x=125 is outside ov_box's 80..110 width).
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 15.0), Some(ov_child), (59, 130, 246), "ov_child visible before hover");
    hover_both(&mut headless, &mut skia, 90.0, 15.0);
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 15.0), None, (0, 0, 0), "ov_child clipped when ov_box hovers Overflow::Hidden");
    leave_both(&mut headless, &mut skia);

    // 3. Position :hover test (overlap at y=95..110 -> test (20, 100)).
    assert_hit_and_pixel(&store, &headless, &mut skia, (20.0, 100.0), Some(pos_second), (139, 92, 246), "pos_second beats static pos_first before hover");
    hover_both(&mut headless, &mut skia, 20.0, 75.0); // hover non-overlapping top of pos_first
    assert_hit_and_pixel(&store, &headless, &mut skia, (20.0, 100.0), Some(pos_first), (234, 88, 12), "pos_first rises to Step 8 on :hover Position::Relative");
    leave_both(&mut headless, &mut skia);

    // 4. Display :hover test (overlap at x=125, y=100; hover disp_box at (180, 140)).
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 100.0), Some(disp_second), (20, 184, 166), "Block ignores static z_index before hover");
    hover_both(&mut headless, &mut skia, 180.0, 140.0);
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 100.0), Some(disp_first), (250, 204, 21), "Flex activates static z_index:5 on :hover Display::Flex");
}

#[test]
fn p1_4_display_inline_parent_never_inverts_block_flex_or_text_children() {
    let (mut headless, mut skia) = make_backends();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (inline_parent, blk_child, flex_child, txt_child, escaped_z10, sibling_z5) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .display(Display::Block)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        let inline_parent = tx.create();
        tx.edit::<Layout>(inline_parent)
            .display(Display::Inline)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(180.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(inline_parent).background(Rgba::rgb(220, 38, 38)); // red
        tx.edit::<Interaction>(inline_parent).listeners(EventSet::one(InteractionEvent::Press));

        let blk_child = tx.create();
        tx.edit::<Layout>(blk_child)
            .display(Display::Block)
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(blk_child).background(Rgba::rgb(37, 99, 235)); // blue
        tx.edit::<Interaction>(blk_child).listeners(EventSet::one(InteractionEvent::Press));

        let flex_child = tx.create();
        tx.edit::<Layout>(flex_child)
            .display(Display::Flex)
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(flex_child).background(Rgba::rgb(16, 185, 129)); // emerald
        tx.edit::<Interaction>(flex_child).listeners(EventSet::one(InteractionEvent::Press));

        let txt_child = tx.create();
        tx.edit::<Layout>(txt_child)
            .display(Display::Block)
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(txt_child).background(Rgba::rgb(147, 51, 234)); // purple
        tx.edit::<TextContent>(txt_child).text("HI");
        tx.edit::<Interaction>(txt_child).listeners(EventSet::one(InteractionEvent::Press));

        let escaped_z10 = tx.create();
        tx.edit::<Layout>(escaped_z10)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(90.0))
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(escaped_z10)
            .background(Rgba::rgb(250, 204, 21))
            .z_index(Some(10));
        tx.edit::<Interaction>(escaped_z10).listeners(EventSet::one(InteractionEvent::Press));

        let sibling_z5 = tx.create();
        tx.edit::<Layout>(sibling_z5)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(90.0))
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(sibling_z5)
            .background(Rgba::rgb(234, 88, 12))
            .z_index(Some(5));
        tx.edit::<Interaction>(sibling_z5).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(inline_parent, &[blk_child, flex_child, txt_child, escaped_z10]);
        tx.set_children(NodeId::ROOT, &[inline_parent, sibling_z5]);
        tx.commit_into(&mut changes);
        (inline_parent, blk_child, flex_child, txt_child, escaped_z10, sibling_z5)
    };
    let _ = sibling_z5;
    commit_both(&store, &changes, &mut headless, &mut skia);

    // Every child paints & hits ABOVE its `Display::Inline` parent (never inverted)!
    assert_hit_and_pixel(&store, &headless, &mut skia, (25.0, 20.0), Some(blk_child), (37, 99, 235), "Block child above Display::Inline parent");
    assert_hit_and_pixel(&store, &headless, &mut skia, (75.0, 20.0), Some(flex_child), (16, 185, 129), "Flex child above Display::Inline parent");
    assert_hit_and_pixel(&store, &headless, &mut skia, (125.0, 35.0), Some(txt_child), (147, 51, 234), "TextContent child above Display::Inline parent");
    // Uncovered area of `inline_parent` still paints & hits `inline_parent`.
    assert_hit_and_pixel(&store, &headless, &mut skia, (165.0, 50.0), Some(inline_parent), (220, 38, 38), "Display::Inline parent own area");
    // Non-SC `Display::Inline` does not trap `escaped_z10` behind `sibling_z5`.
    assert_hit_and_pixel(&store, &headless, &mut skia, (45.0, 110.0), Some(escaped_z10), (250, 204, 21), "z:10 child escapes Display::Inline parent above z:5 sibling");
}

#[test]
fn p2_2_hit_test_where_with_transform_detects_live_identity_flip_without_commit() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (parent_a, child_z10, sibling_z5, mov_box) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        let mov_box = tx.create();
        tx.edit::<Layout>(mov_box)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(mov_box).listeners(EventSet::one(InteractionEvent::Press));

        let parent_a = tx.create();
        tx.edit::<Layout>(parent_a)
            .position(Position::Relative)
            .inset_top(Length::points(60.0))
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        let child_z10 = tx.create();
        tx.edit::<Layout>(child_z10)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(child_z10).z_index(Some(10));
        tx.edit::<Interaction>(child_z10).listeners(EventSet::one(InteractionEvent::Press));
        tx.set_children(parent_a, &[child_z10]);

        let sibling_z5 = tx.create();
        tx.edit::<Layout>(sibling_z5)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(60.0))
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(sibling_z5).z_index(Some(5));
        tx.edit::<Interaction>(sibling_z5).listeners(EventSet::one(InteractionEvent::Press));

        tx.set_children(NodeId::ROOT, &[mov_box, parent_a, sibling_z5]);
        tx.commit_into(&mut changes);
        (parent_a, child_z10, sibling_z5, mov_box)
    };

    let mut headless = HeadlessBackend::new();
    headless.set_viewport(SurfaceId::ROOT, VP);
    headless.commit(&store, &changes).unwrap();
    let scene = headless.scene();
    let accepts = |id| nativeview_layout::LaidOutScene::<nativeview_layout::TaffyStoreLayout>::is_event_target(&store, id);

    // Warm cache with identity transforms.
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 20.0, |_, b| b, accepts), Some(mov_box));
    assert_eq!(scene.hit_test_where_with_transform(&store, 80.0, 20.0, |_, b| b, accepts), None);
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 80.0, |_, b| b, accepts), Some(child_z10));

    // WITHOUT any NodeStore commit, animate `mov_box` (+60px) and `parent_a` (+1px, becoming Real SC)!
    let anim = |id: NodeId, base: Option<Transform2D>| {
        if id == mov_box {
            Some(Transform2D::translate(60.0, 0.0))
        } else if id == parent_a {
            Some(Transform2D::translate(1.0, 0.0))
        } else {
            base
        }
    };
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 20.0, anim, accepts), None);
    assert_eq!(scene.hit_test_where_with_transform(&store, 80.0, 20.0, anim, accepts), Some(mov_box));
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 80.0, anim, accepts), Some(sibling_z5));

    // Return to identity without commit -> immediately restores original hit targets!
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 20.0, |_, b| b, accepts), Some(mov_box));
    assert_eq!(scene.hit_test_where_with_transform(&store, 20.0, 80.0, |_, b| b, accepts), Some(child_z10));
}

#[test]
fn p2_3_skia_composite_animations_skip_overlay_reconcile_for_unanchored_or_unrelated_nodes() {
    struct GateHook {
        unrelated: NodeId,
        anchor_parent: NodeId,
        anchor: NodeId,
        step: Arc<AtomicU32>,
    }

    impl SkiaFrameHook for GateHook {
        fn register_tables(&self) {}
        fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
        fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
        fn advance(&mut self, _: f32) -> bool {
            self.step.fetch_add(1, Ordering::Relaxed) < 3
        }
        fn advance_collecting(
            &mut self,
            _: f32,
            composite_dirty: &mut Vec<NodeId>,
            _: &mut Vec<NodeId>,
        ) -> bool {
            let s = self.step.fetch_add(1, Ordering::Relaxed) + 1;
            match s {
                1 => composite_dirty.push(self.unrelated),
                2 => composite_dirty.push(self.anchor),
                3 => composite_dirty.push(self.anchor_parent),
                _ => return false,
            }
            true
        }
        fn needs_next_frame(&self) -> bool {
            self.step.load(Ordering::Relaxed) < 3
        }
        fn set_reduce_animations(&mut self, _: bool) -> bool { false }
        fn apply_visual(&self, id: NodeId, style: &mut VisualSnapshot) {
            let s = self.step.load(Ordering::Relaxed);
            if s == 1 && id == self.unrelated {
                style.opacity = 0.6;
            } else if s == 2 && id == self.anchor {
                style.opacity = 0.7;
            }
        }
        fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
            let s = self.step.load(Ordering::Relaxed);
            if s == 1 && id == self.unrelated {
                return Some(Transform2D::translate(30.0, 0.0));
            }
            if s >= 3 && id == self.anchor_parent {
                return Some(Transform2D::translate(50.0, 0.0));
            }
            base
        }
        fn reset(&mut self) { self.step.store(0, Ordering::Relaxed); }
    }

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (unrelated, anchor_parent, anchor, modal, popover) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .position(Position::Relative)
            .width(Length::points(240.0))
            .height(Length::points(160.0));

        let unrelated = tx.create();
        tx.edit::<Layout>(unrelated)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(unrelated).opacity(1.0);

        let anchor_parent = tx.create();
        tx.edit::<Layout>(anchor_parent)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(40.0))
            .width(Length::points(30.0))
            .height(Length::points(30.0));
        let anchor = tx.create();
        tx.edit::<Layout>(anchor)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(anchor).opacity(1.0);
        tx.edit::<DebugId>(anchor).id("gate-anchor");
        tx.set_children(anchor_parent, &[anchor]);

        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .position(Position::Fixed)
            .width(Length::points(60.0))
            .height(Length::points(40.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);

        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .position(Position::Fixed)
            .width(Length::points(40.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(popover).background(Rgba::rgb(59, 130, 246));
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .anchor_id("gate-anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(4.0)
            .options(OverlayFlags::NONE);

        tx.set_children(NodeId::ROOT, &[unrelated, anchor_parent, modal, popover]);
        tx.commit_into(&mut changes);
        (unrelated, anchor_parent, anchor, modal, popover)
    };
    let _ = modal;

    let mut skia = SkiaBackend::new();
    skia.set_viewport(SurfaceId::ROOT, VP);
    let step = Arc::new(AtomicU32::new(0));
    skia.register_frame_hook(GateHook {
        unrelated,
        anchor_parent,
        anchor,
        step: Arc::clone(&step),
    });
    skia.commit(&store, &changes).unwrap();

    // Open unanchored modal only -> step 1 animates `unrelated` (opacity + transform): 0 overlay reconciles!
    let r0 = skia.layout_tree().scene().overlay_reconcile_count();
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(
        skia.layout_tree().scene().overlay_reconcile_count(),
        r0,
        "unanchored modal must skip overlay reconcile during unrelated 120 Hz animation"
    );

    // Now open anchored popover as well, reset hook to test steps 1..3.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(popover).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).unwrap();
    let r1 = skia.layout_tree().scene().overlay_reconcile_count();
    let pop_x0 = skia.visual_rect_of(&store, popover).unwrap().x;
    assert_eq!(pop_x0, 10.0);

    // Step 1 (unrelated opacity+transform) and Step 2 (anchor opacity-only) MUST skip overlay reconcile!
    step.store(0, Ordering::Relaxed);
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.layout_tree().scene().overlay_reconcile_count(), r1, "unrelated node must skip overlay reconcile");
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.layout_tree().scene().overlay_reconcile_count(), r1, "anchor opacity-only must skip overlay reconcile");

    // Step 3 (anchor_parent transform +50px) MUST reconcile and move popover to x=60!
    skia.advance_animations(&store, 1.0 / 60.0);
    assert_eq!(skia.layout_tree().scene().overlay_reconcile_count(), r1 + 1, "anchor ancestor transform must reconcile");
    assert_eq!(skia.visual_rect_of(&store, popover).unwrap().x, 60.0);
}
