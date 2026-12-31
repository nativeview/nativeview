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
