//! Skia pixel, layout, RTL, composition, and 0-alloc tests for Style IR v2 Slice S7:
//! - Composable `corner_shape` (`@md:rounded-t-xl` + `hover:corner-scoop`) & RTL logical `rounded-s-*`
//! - Per-side borders (`border-t-*`, `border-s-*` RTL) & `BorderStyle` (`dashed`, `dotted`, `double`, `none`)
//! - Decoupled focus ring (`ring-*`, `ring-offset-*`, `ring-offset-<color>`, `ring-inset`) coexisting with `outline-*`
//! - Parent-authored `divide-y` (`CHILDREN_NOT_FIRST`) affecting layout & paint with 0 host divider code
//! - Warm `CountingAlloc` 0-alloc cascade/layout/focus-toggle guard

use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, InteractionEvent, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{FocusModality, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StructuralFlags, StyleRule, StyleRules};
use nativeview_tables::shape::{BoxShape, BoxShapeRes, CornerKind, CornerSpec};
use nativeview_tables::tables::{
    register_core_tables, BorderStyle, BoxBorders, CornerShapeKind, Direction, FlexDirection,
    Interaction, Layout, Responsive, Visual,
};
use nativeview_test_support::count_allocs;

fn new_skia(width: f32, height: f32) -> SkiaBackend<nativeview_layout::TaffyStoreLayout> {
    let mut skia = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    skia.set_viewport(SurfaceId::ROOT, Viewport { width, height, scale_factor: 1.0 });
    skia
}

#[test]
fn per_side_borders_styles_and_rtl_logical_render_distinct_pixels() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let box_node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(160.0))
            .height(Length::points(160.0))
            .padding_top(Length::points(20.0))
            .padding_right(Length::points(20.0))
            .padding_bottom(Length::points(20.0))
            .padding_left(Length::points(20.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);

        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(100.0))
            .height(Length::points(80.0))
            .direction(Direction::Rtl);

        // RTL container: logical inline-start (index 3, logical_inline=true) -> physical RIGHT (red)
        // Top (index 0) -> blue solid; Bottom (index 2) -> green dashed.
        let mut bb = BoxBorders::EMPTY;
        bb.set_side_width(0, 8.0);
        bb.set_side_color(0, Rgba::rgb(0x3b, 0x82, 0xf6));
        bb.set_side_width(2, 8.0);
        bb.set_side_color(2, Rgba::rgb(0x22, 0xc5, 0x5e));
        bb.set_side_style(2, BorderStyle::Dashed);
        bb.logical_inline = true;
        bb.set_side_width(3, 8.0);
        bb.set_side_color(3, Rgba::rgb(0xef, 0x44, 0x44));

        tx.edit::<Visual>(n).background(Rgba::WHITE).box_borders(Some(&bb));
        tx.commit_into(&mut changes);
        n
    };

    let mut skia = new_skia(160.0, 160.0);
    skia.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(160, 160);
    skia.rasterize(&mut buf, ColorRgba::WHITE);

    let r = skia.layout_of(box_node).expect("layout rect");
    assert_eq!(
        buf.get_rgb((r.x + 50.0) as u32, (r.y + 4.0) as u32),
        Some((0x3b, 0x82, 0xf6)),
        "top border must paint blue"
    );
    assert_eq!(
        buf.get_rgb((r.x + r.width - 4.0) as u32, (r.y + 40.0) as u32),
        Some((0xef, 0x44, 0x44)),
        "RTL logical inline-start border must paint on physical right edge"
    );
    assert_eq!(
        buf.get_rgb((r.x + 4.0) as u32, (r.y + 40.0) as u32),
        Some((255, 255, 255)),
        "RTL unset inline-end must leave physical left edge unpainted"
    );
    let by = (r.y + r.height - 4.0) as u32;
    let mut green_px = 0usize;
    let mut white_px = 0usize;
    for x in (r.x as u32 + 10)..((r.x + r.width) as u32 - 10) {
        match buf.get_rgb(x, by) {
            Some((0x22, 0xc5, 0x5e)) => green_px += 1,
            Some((255, 255, 255)) => white_px += 1,
            _ => {}
        }
    }
    assert!(
        green_px > 10 && white_px > 5,
        "dashed bottom border must alternate green ({green_px}) and white ({white_px})"
    );
}

#[test]
fn decoupled_ring_offset_color_and_outline_coexist_with_zero_alloc_focus_toggle() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(160.0))
            .height(Length::points(120.0))
            .padding_top(Length::points(30.0))
            .padding_left(Length::points(30.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);

        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(n).focusable(true);
        tx.edit::<Visual>(n)
            .background(Rgba::rgb(0x0f, 0x17, 0x2a))
            .outline_width(4.0)
            .outline_color(Rgba::rgb(0xef, 0x44, 0x44))
            .outline_offset(12.0);

        // focus-visible: blue 4px ring with 4px yellow-300 offset band!
        let mut ring_bb = BoxBorders::EMPTY;
        ring_bb.set_ring_width(4.0);
        ring_bb.set_ring_color(Rgba::rgb(0x3b, 0x82, 0xf6));
        ring_bb.set_ring_offset_width(4.0);
        ring_bb.set_ring_offset_color(Rgba::rgb(0xfd, 0xe0, 0x47));
        tx.with_temp_resources(|scope| {
            let ring_id = scope.intern(&ring_bb);
            let mut focus_patch = RowPatch::new();
            focus_patch.set_res_id(Visual::BOX_BORDERS, ring_id);
            let rules = StyleRules::new(vec![StyleRule::state(
                InteractionState::FOCUS_VISIBLE,
                focus_patch,
            )]);
            scope.tx().edit::<Responsive>(n).style_rules(Some(&rules));
        });

        tx.commit_into(&mut changes);
        n
    };

    let mut skia = new_skia(160.0, 120.0);
    skia.commit(&store, &changes).expect("commit");
    let rect = skia.layout_of(node).expect("layout rect");
    let mut buf = PixelBuffer::new(160, 120);

    skia.set_focused_node_with_modality(&store, Some(node), FocusModality::Keyboard);
    assert_eq!(skia.layout_of(node), Some(rect), "focus ring must cause 0 layout shift");
    skia.rasterize(&mut buf, ColorRgba::WHITE);

    let mid_y = (rect.y + rect.height * 0.5) as u32;
    assert_eq!(
        buf.get_rgb((rect.x - 2.0) as u32, mid_y),
        Some((0xfd, 0xe0, 0x47)),
        "ring-offset-color band"
    );
    assert_eq!(
        buf.get_rgb((rect.x - 6.0) as u32, mid_y),
        Some((0x3b, 0x82, 0xf6)),
        "decoupled focus ring"
    );
    assert_eq!(
        buf.get_rgb((rect.x - 14.0) as u32, mid_y),
        Some((0xef, 0x44, 0x44)),
        "outline must coexist with ring"
    );

    // Warm up focus/blur cycle, then assert 0 heap allocations in steady state.
    skia.set_focused_node_with_modality(&store, None, FocusModality::Programmatic);
    skia.set_focused_node_with_modality(&store, Some(node), FocusModality::Keyboard);
    skia.set_focused_node_with_modality(&store, None, FocusModality::Programmatic);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..8 {
            skia.set_focused_node_with_modality(&store, Some(node), FocusModality::Keyboard);
            skia.set_focused_node_with_modality(&store, None, FocusModality::Programmatic);
        }
    });
    assert_eq!(allocs, 0, "steady-state decoupled ring focus toggle must incur 0 heap allocs");
}

#[test]
fn composable_corner_shape_and_divide_y_work_end_to_end() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (tile, child0, child1) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(800.0))
            .height(Length::points(300.0))
            .padding_top(Length::points(20.0))
            .padding_left(Length::points(20.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);

        let tile = tx.create();
        let list = tx.create();
        let c0 = tx.create();
        let c1 = tx.create();
        tx.set_children(NodeId::ROOT, &[tile, list]);
        tx.set_children(list, &[c0, c1]);

        // Independent rules: @media(min-width: 768) sets top corners 40px, hover sets corner-scoop!
        tx.edit::<Layout>(tile)
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(tile).background(Rgba::rgb(0x25, 0x63, 0xeb));
        let top_shape = BoxShapeRes(BoxShape::Rect {
            corners: [
                CornerSpec::new(40.0, CornerKind::Round),
                CornerSpec::new(40.0, CornerKind::Round),
                CornerSpec::new(0.0, CornerKind::Round),
                CornerSpec::new(0.0, CornerKind::Round),
            ],
        });
        tx.with_temp_resources(|scope| {
            let top_shape_id = scope.intern(&top_shape);
            let mut md_patch = RowPatch::new();
            md_patch.set_res_id(Visual::BORDER_SHAPE, top_shape_id);
            let mut hover_patch = RowPatch::new();
            hover_patch.set(Visual::CORNER_SHAPE, CornerShapeKind::Scoop);
            let tile_rules = StyleRules::new(vec![
                StyleRule::new(RulePredicate::media(MediaQuery::min_width(768)), md_patch),
                StyleRule::state(InteractionState::HOVER, hover_patch),
            ]);
            scope.tx().edit::<Responsive>(tile).style_rules(Some(&tile_rules));
        });

        // Parent-authored divide-y-4 divide-red-500 -> CHILDREN_NOT_FIRST rule
        tx.edit::<Layout>(list)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(100.0));
        let mut div_bb = BoxBorders::EMPTY;
        div_bb.set_side_width(0, 4.0);
        div_bb.set_side_color(0, Rgba::rgb(0xef, 0x44, 0x44));
        tx.with_temp_resources(|scope| {
            let div_id = scope.intern(&div_bb);
            let mut div_patch = RowPatch::new();
            div_patch.set_res_id(Visual::BOX_BORDERS, div_id);
            let mut div_pred = RulePredicate::default();
            div_pred.state.structural = StructuralFlags::CHILDREN_NOT_FIRST;
            let div_rules = StyleRules::new(vec![StyleRule::new(div_pred, div_patch)]);
            scope.tx().edit::<Responsive>(list).style_rules(Some(&div_rules));
        });

        tx.edit::<Layout>(c0).height(Length::points(20.0));
        tx.edit::<Visual>(c0).background(Rgba::WHITE);
        tx.edit::<Layout>(c1).height(Length::points(20.0));
        tx.edit::<Visual>(c1).background(Rgba::WHITE);

        tx.commit_into(&mut changes);
        (tile, c0, c1)
    };

    let mut skia = new_skia(800.0, 300.0);
    skia.commit(&store, &changes).expect("commit");
    let tr = skia.layout_of(tile).expect("tile rect");
    let mut events = EventBatchBuf::new();
    skia.resolve_mouse(
        &store,
        InteractionEvent::PointerMove,
        tr.x + tr.width * 0.5,
        tr.y + tr.height * 0.5,
        &mut events,
    );

    let mut buf = PixelBuffer::new(800, 300);
    skia.rasterize(&mut buf, ColorRgba::WHITE);

    // Top-left (tr.x + 14, tr.y + 14) is carved out by 40px scoop -> white;
    // Bottom-left (tr.x + 4, tr.y + 116) stays square (radius 0) -> blue!
    assert_eq!(
        buf.get_rgb((tr.x + 14.0) as u32, (tr.y + 14.0) as u32),
        Some((255, 255, 255)),
        "@md:rounded-t + hover:corner-scoop must carve top corner"
    );
    assert_eq!(
        buf.get_rgb((tr.x + 4.0) as u32, (tr.y + tr.height - 4.0) as u32),
        Some((0x25, 0x63, 0xeb)),
        "bottom corner stays sharp blue"
    );

    let r0 = skia.layout_of(child0).expect("c0 rect");
    let r1 = skia.layout_of(child1).expect("c1 rect");
    assert_eq!(
        buf.get_rgb((r0.x + 20.0) as u32, (r0.y + 2.0) as u32),
        Some((255, 255, 255)),
        "first child has no divide-y top border"
    );
    assert_eq!(
        buf.get_rgb((r1.x + 20.0) as u32, (r1.y + 2.0) as u32),
        Some((0xef, 0x44, 0x44)),
        "second child paints 4px red divide-y top border"
    );
}

#[test]
fn inset_ring_paints_inside_padding_box_past_border_width_with_zero_layout_shift() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (with_border, no_border) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .padding_top(Length::points(20.0))
            .padding_left(Length::points(20.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);

        // Box A: 1px red border + 1px blue inset ring -> red at [0,1) px, blue at [1,2) px (2px total).
        let a = tx.create();
        tx.edit::<Layout>(a)
            .width(Length::points(60.0))
            .height(Length::points(60.0));
        let mut bb_a = BoxBorders::EMPTY;
        bb_a.set_ring_width(1.0);
        bb_a.set_ring_color(Rgba::rgb(0x25, 0x63, 0xeb));
        bb_a.set_ring_inset(true);
        tx.edit::<Visual>(a)
            .background(Rgba::rgb(0x11, 0x18, 0x27))
            .border_width(1.0)
            .border_color(Rgba::rgb(0xef, 0x44, 0x44))
            .box_borders(Some(&bb_a));

        // Box B: no border + 2px blue inset ring -> blue starts at outer edge [0,2) px.
        let b = tx.create();
        tx.edit::<Layout>(b)
            .width(Length::points(60.0))
            .height(Length::points(60.0))
            .margin_left(Length::points(20.0));
        let mut bb_b = BoxBorders::EMPTY;
        bb_b.set_ring_width(2.0);
        bb_b.set_ring_color(Rgba::rgb(0x25, 0x63, 0xeb));
        bb_b.set_ring_inset(true);
        tx.edit::<Visual>(b)
            .background(Rgba::rgb(0x11, 0x18, 0x27))
            .box_borders(Some(&bb_b));

        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };

    let mut skia = new_skia(200.0, 100.0);
    skia.commit(&store, &changes).expect("commit");
    let ra = skia.layout_of(with_border).expect("box A rect");
    let rb = skia.layout_of(no_border).expect("box B rect");
    assert_eq!((ra.width, ra.height), (60.0, 60.0));
    assert_eq!((rb.width, rb.height), (60.0, 60.0));

    let mut buf = PixelBuffer::new(200, 100);
    skia.rasterize(&mut buf, ColorRgba::WHITE);

    let mid_y = (ra.y + ra.height * 0.5) as u32;
    assert_eq!(
        buf.get_rgb(ra.x as u32, mid_y),
        Some((0xef, 0x44, 0x44)),
        "outer 1px border must remain visible at x+0"
    );
    assert_eq!(
        buf.get_rgb(ra.x as u32 + 1, mid_y),
        Some((0x25, 0x63, 0xeb)),
        "inset ring must paint inside padding box at x+1 (2px combined stroke)"
    );
    assert_eq!(
        buf.get_rgb(ra.x as u32 + 2, mid_y),
        Some((0x11, 0x18, 0x27)),
        "box fill starts cleanly at x+2"
    );

    let mid_yb = (rb.y + rb.height * 0.5) as u32;
    assert_eq!(buf.get_rgb(rb.x as u32, mid_yb), Some((0x25, 0x63, 0xeb)));
    assert_eq!(buf.get_rgb(rb.x as u32 + 1, mid_yb), Some((0x25, 0x63, 0xeb)));
    assert_eq!(buf.get_rgb(rb.x as u32 + 2, mid_yb), Some((0x11, 0x18, 0x27)));
}

#[test]
fn flat_clip_default_vs_follow_curve_and_inset_shape_zero_corner_horns() {
    use nativeview_tables::shape::DimCoord;
    use nativeview_tables::tables::{BorderCornerJoin, CornerCurve};

    register_core_tables();
    let (red, blue, bg) = (Rgba::rgb(0xef, 0x44, 0x44), Rgba::rgb(0x25, 0x63, 0xeb), Rgba::rgb(0xe6, 0xe6, 0xe6));
    let is_red = |px: Option<(u8, u8, u8)>| px.is_some_and(|(r, g, b)| r > 180 && g < 90 && b < 90);
    let is_blue = |px: Option<(u8, u8, u8)>| px.is_some_and(|(r, g, b)| b > 180 && r < 90 && g < 120);

    // 1. Default FlatClip across T/R/B/L + RTL Start/End on Circular r=16, Continuous squircle, & BoxShape::Inset.
    for (curve, inset_sh) in [(CornerCurve::Circular, false), (CornerCurve::Continuous, false), (CornerCurve::Circular, true)] {
        for (side_idx, rtl, logical) in [(0, false, false), (1, false, false), (2, false, false), (3, false, false), (3, true, true), (1, true, true)] {
            let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
            let node = {
                let mut tx = store.tx();
                tx.edit::<Layout>(NodeId::ROOT).width(Length::points(120.0)).height(Length::points(80.0))
                    .padding_left(Length::points(10.0)).padding_top(Length::points(10.0));
                tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
                let n = tx.create();
                tx.set_children(NodeId::ROOT, &[n]);
                tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(60.0))
                    .direction(if rtl { Direction::Rtl } else { Direction::Ltr });
                let mut bb = BoxBorders::EMPTY;
                bb.logical_inline = logical;
                bb.set_side_width(side_idx, 4.0);
                bb.set_side_color(side_idx, red);
                let sh = inset_sh.then(|| BoxShapeRes(BoxShape::inset(DimCoord::px(10.0), DimCoord::px(10.0), DimCoord::px(10.0), DimCoord::px(10.0), 12.0)));
                tx.edit::<Visual>(n)
                    .background(bg)
                    .corner_curve(curve)
                    .border_radius(if inset_sh { 0.0 } else { 16.0 })
                    .border_shape(sh.as_ref())
                    .box_borders(Some(&bb));
                tx.commit_into(&mut changes);
                n
            };
            let mut skia = new_skia(120.0, 80.0);
            skia.commit(&store, &changes).expect("commit");
            let mut buf = PixelBuffer::new(120, 80);
            skia.rasterize(&mut buf, ColorRgba::WHITE);
            let r = skia.layout_of(node).expect("rect");
            let pad = if inset_sh { 10u32 } else { 0u32 };
            let (x0, y0, w, h) = (r.x as u32 + pad, r.y as u32 + pad, r.width as u32 - 2 * pad, r.height as u32 - 2 * pad);
            let phys = if logical && rtl { match side_idx { 1 => 3, 3 => 1, _ => side_idx } } else { side_idx };
            let sample = match phys { 0 => (x0 + w / 2, y0 + 2), 1 => (x0 + w - 2, y0 + h / 2), 2 => (x0 + w / 2, y0 + h - 2), _ => (x0 + 2, y0 + h / 2) };
            assert!(is_red(buf.get_rgb(sample.0, sample.1)), "flat band missing phys={phys} curve={curve:?} inset={inset_sh}");
            let horns = (0..h).flat_map(|dy| (0..w).map(move |dx| (dx, dy))).filter(|&(dx, dy)| {
                let in_strip = match phys { 0 => dy < 4, 1 => dx >= w - 4, 2 => dy >= h - 4, _ => dx < 4 };
                !in_strip && is_red(buf.get_rgb(x0 + dx, y0 + dy))
            }).count();
            assert_eq!(horns, 0, "FlatClip must paint ZERO corner horns (phys={phys}, curve={curve:?}, inset={inset_sh})");
        }
    }

    // 2. Opposite-sided FlatClip (top red + bottom blue on r=16) vs FollowCurve opt-out (left red on r=16).
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (opp, follow) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row)
            .width(Length::points(240.0)).height(Length::points(80.0))
            .padding_left(Length::points(10.0)).padding_top(Length::points(10.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
        let (a, b) = (tx.create(), tx.create());
        tx.edit::<Layout>(a).width(Length::points(100.0)).height(Length::points(60.0));
        let mut opp_bb = BoxBorders::EMPTY;
        opp_bb.set_side_width(0, 4.0); opp_bb.set_side_color(0, red);
        opp_bb.set_side_width(2, 4.0); opp_bb.set_side_color(2, blue);
        tx.edit::<Visual>(a).background(bg).border_radius(16.0).box_borders(Some(&opp_bb));
        tx.edit::<Layout>(b).width(Length::points(100.0)).height(Length::points(60.0)).margin_left(Length::points(20.0));
        let mut left_bb = BoxBorders::EMPTY;
        left_bb.set_side_width(3, 4.0); left_bb.set_side_color(3, red);
        tx.edit::<Visual>(b).background(bg).border_radius(16.0)
            .border_corner_join(BorderCornerJoin::FollowCurve).box_borders(Some(&left_bb));
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut changes);
        (a, b)
    };
    let mut skia = new_skia(240.0, 80.0);
    skia.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(240, 80);
    skia.rasterize(&mut buf, ColorRgba::WHITE);
    let (ra, rb) = (skia.layout_of(opp).expect("opp"), skia.layout_of(follow).expect("follow"));
    assert!(is_red(buf.get_rgb(ra.x as u32 + 50, ra.y as u32 + 2)));
    assert!(is_blue(buf.get_rgb(ra.x as u32 + 50, ra.y as u32 + 58)));
    assert!((4..56u32).all(|y| (0..100u32).all(|x| {
        let px = buf.get_rgb(ra.x as u32 + x, ra.y as u32 + y);
        !is_red(px) && !is_blue(px)
    })), "opposite FlatClip must have zero horns");
    assert!(is_red(buf.get_rgb(rb.x as u32 + 6, rb.y as u32 + 5)), "FollowCurve top-left arc missing");
    assert!(is_red(buf.get_rgb(rb.x as u32 + 6, rb.y as u32 + 54)), "FollowCurve bottom-left arc missing");
}

#[test]
fn spinner_recipe_and_transparent_track_render_smooth_curved_top_arc() {
    register_core_tables();
    let (blue, gray) = (Rgba::rgb(0x25, 0x63, 0xeb), Rgba::rgb(0x80, 0x80, 0x80));
    let is_blue = |px: Option<(u8, u8, u8)>| px.is_some_and(|(r, g, b)| b > 180 && r < 90 && g < 130);
    let is_gray = |px: Option<(u8, u8, u8)>| px.is_some_and(|(r, _, b)| r > 90 && r < 170 && r.abs_diff(b) < 25);
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (solid_spin, trans_spin, circle_spin) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row)
            .width(Length::points(240.0)).height(Length::points(80.0))
            .padding_left(Length::points(10.0)).padding_top(Length::points(10.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
        let mut top_blue = BoxBorders::EMPTY;
        top_blue.set_side_color(0, blue);
        let (a, b, c) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(a).width(Length::points(60.0)).height(Length::points(60.0));
        tx.edit::<Visual>(a).background(Rgba::WHITE).border_radius(9999.0).border_width(2.0).border_color(gray).box_borders(Some(&top_blue));
        tx.edit::<Layout>(b).width(Length::points(60.0)).height(Length::points(60.0)).margin_left(Length::points(20.0));
        tx.edit::<Visual>(b).background(Rgba::WHITE).border_radius(9999.0).border_width(2.0).border_color(Rgba::TRANSPARENT).box_borders(Some(&top_blue));
        tx.edit::<Layout>(c).width(Length::points(60.0)).height(Length::points(60.0)).margin_left(Length::points(20.0));
        let circle = BoxShapeRes(BoxShape::circle(30.0, 30.0, 30.0));
        tx.edit::<Visual>(c).background(Rgba::WHITE).border_shape(Some(&circle)).border_width(4.0).border_color(gray).box_borders(Some(&top_blue));
        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.commit_into(&mut changes);
        (a, b, c)
    };
    let mut skia = new_skia(240.0, 80.0);
    skia.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(240, 80);
    skia.rasterize(&mut buf, ColorRgba::WHITE);
    for (node, mid_r, has_track) in [(solid_spin, 29.0f32, true), (trans_spin, 29.0, false), (circle_spin, 28.0, true)] {
        let r = skia.layout_of(node).expect("rect");
        let (cx, cy) = (r.x + 30.0, r.y + 30.0);
        for deg in (-36..=36).step_by(6) {
            let rad = (deg as f32).to_radians();
            let (px, py) = ((cx + mid_r * rad.sin()).floor() as u32, (cy - mid_r * rad.cos()).floor() as u32);
            assert!(is_blue(buf.get_rgb(px, py)), "spinner curved arc gap at deg={deg} ({px},{py})");
        }
        let bot = buf.get_rgb(cx.floor() as u32, (cy + mid_r).floor() as u32);
        assert!(if has_track { is_gray(bot) } else { bot == Some((255, 255, 255)) }, "spinner track mismatch: {bot:?}");
    }
}

#[test]
fn edge_stripe_bordered_borderless_rtl_and_zero_alloc_steady_state() {
    use nativeview_tables::shape::DimCoord;
    use nativeview_tables::tables::{EdgeStripe, EdgeStripeSide};

    register_core_tables();
    let (blue, border_col, card_bg) = (Rgba::rgb(0x25, 0x63, 0xeb), Rgba::rgb(0x40, 0x40, 0x40), Rgba::rgb(0xf5, 0xf5, 0xf5));
    let is_blue = |px: Option<(u8, u8, u8)>| px.is_some_and(|(r, g, b)| b > 180 && r < 90 && g < 130);
    let is_border = |px: Option<(u8, u8, u8)>| px.is_some_and(|(r, _, b)| r > 35 && r < 110 && r.abs_diff(b) < 25);
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (ltr_card, rtl_card, borderless, inset_card) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row)
            .width(Length::points(580.0)).height(Length::points(100.0))
            .padding_left(Length::points(10.0)).padding_top(Length::points(10.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
        let mut stripe_bb = BoxBorders::EMPTY;
        stripe_bb.set_stripe(EdgeStripe::new(EdgeStripeSide::Start, 4.0, blue));
        let mut flat_bb = BoxBorders::EMPTY;
        flat_bb.set_side_width(3, 4.0);
        flat_bb.set_side_color(3, blue);
        let (a, b, c, d, e) = (tx.create(), tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(a).width(Length::points(100.0)).height(Length::points(60.0));
        tx.edit::<Visual>(a).background(card_bg).border_radius(12.0).border_width(1.0).border_color(border_col).box_borders(Some(&stripe_bb));
        tx.edit::<Layout>(b).width(Length::points(100.0)).height(Length::points(60.0)).margin_left(Length::points(10.0)).direction(Direction::Rtl);
        tx.edit::<Visual>(b).background(card_bg).border_radius(12.0).border_width(1.0).border_color(border_col).box_borders(Some(&stripe_bb));
        tx.edit::<Layout>(c).width(Length::points(100.0)).height(Length::points(60.0)).margin_left(Length::points(10.0));
        tx.edit::<Visual>(c).background(card_bg).border_radius(12.0).box_borders(Some(&stripe_bb));
        tx.edit::<Layout>(d).width(Length::points(100.0)).height(Length::points(80.0)).margin_left(Length::points(10.0));
        let inset_sh = BoxShapeRes(BoxShape::inset(DimCoord::px(10.0), DimCoord::px(10.0), DimCoord::px(10.0), DimCoord::px(10.0), 12.0));
        tx.edit::<Visual>(d).background(card_bg).border_shape(Some(&inset_sh)).border_width(2.0).border_color(border_col).box_borders(Some(&stripe_bb));
        tx.edit::<Layout>(e).width(Length::points(100.0)).height(Length::points(60.0)).margin_left(Length::points(10.0));
        tx.edit::<Visual>(e).background(card_bg).border_radius(16.0).box_borders(Some(&flat_bb));
        tx.set_children(NodeId::ROOT, &[a, b, c, d, e]);
        tx.commit_into(&mut changes);
        (a, b, c, d)
    };
    let mut skia = new_skia(580.0, 100.0);
    skia.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(580, 100);
    skia.rasterize(&mut buf, ColorRgba::WHITE);

    let (ra, rb, rc, rd) = (
        skia.layout_of(ltr_card).expect("ra"), skia.layout_of(rtl_card).expect("rb"),
        skia.layout_of(borderless).expect("rc"), skia.layout_of(inset_card).expect("rd"),
    );
    assert!(is_border(buf.get_rgb(ra.x as u32, ra.y as u32 + 30)), "LTR 1px outer border intact");
    assert!(is_blue(buf.get_rgb(ra.x as u32 + 2, ra.y as u32 + 30)), "LTR 4px stripe painted");
    assert!(is_blue(buf.get_rgb(ra.x as u32 + 4, ra.y as u32 + 4)), "LTR stripe tucks inside inner r=11 corner");
    assert_eq!(buf.get_rgb(ra.x as u32 + 6, ra.y as u32 + 30), Some((0xf5, 0xf5, 0xf5)), "LTR interior clean");
    assert!(!is_blue(buf.get_rgb(ra.x as u32 + 4, ra.y as u32 + 3)), "LTR zero bleed into 1px outer corner border");
    assert!(!is_blue(buf.get_rgb(ra.x as u32 + 3, ra.y as u32 + 4)), "LTR zero bleed into left outer corner border");
    assert!(!is_blue(buf.get_rgb(ra.x as u32 + 8, ra.y as u32 + 3)), "LTR zero corner horn past stripe");

    assert!(is_border(buf.get_rgb(rb.x as u32 + 99, rb.y as u32 + 30)), "RTL 1px outer right border intact");
    assert!(is_blue(buf.get_rgb(rb.x as u32 + 96, rb.y as u32 + 30)), "RTL 4px right stripe painted");
    assert_eq!(buf.get_rgb(rb.x as u32 + 3, rb.y as u32 + 30), Some((0xf5, 0xf5, 0xf5)), "RTL left unstriped");

    assert_eq!(buf.get_rgb(rc.x as u32, rc.y as u32), Some((255, 255, 255)), "borderless outer corner clipped");
    assert!(is_blue(buf.get_rgb(rc.x as u32 + 1, rc.y as u32 + 30)), "borderless flush stripe painted");
    assert_eq!(buf.get_rgb(rc.x as u32 + 5, rc.y as u32 + 30), Some((0xf5, 0xf5, 0xf5)), "borderless interior clean");

    assert_eq!(buf.get_rgb(rd.x as u32 + 4, rd.y as u32 + 40), Some((255, 255, 255)), "outside inset margin white");
    assert!(is_border(buf.get_rgb(rd.x as u32 + 10, rd.y as u32 + 40)), "inset 2px border intact");
    assert!(is_blue(buf.get_rgb(rd.x as u32 + 13, rd.y as u32 + 40)), "inset stripe flush inside border");

    // Warm steady-state zero-Rust-alloc guard across all 5 cards (bordered/borderless/inset stripe + FlatClip).
    let mut surface = nativeview_backend_skia::CpuSkiaSurface::new(580, 100).expect("cpu skia surface");
    let (scene, _) = skia.scene_paint_parts();
    surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::WHITE, None).expect("warm render");
    let ((), allocs) = count_allocs(|| {
        for _ in 0..8 {
            surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::WHITE, None).expect("steady render");
        }
    });
    assert_eq!(allocs, 0, "steady-state draw_box_borders with FlatClip + EdgeStripe must incur 0 Rust allocs");
}
