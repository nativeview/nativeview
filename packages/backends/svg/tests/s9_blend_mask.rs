//! SVG export tests for Style IR v2 Slice S9 (`Visual::mix_blend_mode` & `Visual::mask_image`).

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_svg::SvgBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{
    BlendMode, FlexDirection, Layout, MaskImage, MaskImageRes, MaskMode, Visual,
};

#[test]
fn svg_exports_mix_blend_mode_and_all_four_mask_kinds() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(20, 20, 30));

        let lin = MaskImageRes(MaskImage::linear(
            180.0,
            vec![
                GradientStop::new(0.0, ColorRgba::BLACK),
                GradientStop::new(1.0, ColorRgba::TRANSPARENT),
            ],
        ));
        let rad = MaskImageRes(
            MaskImage::radial(
                0.5,
                0.5,
                1.0,
                0.6,
                vec![
                    GradientStop::new(0.0, ColorRgba::WHITE),
                    GradientStop::new(1.0, ColorRgba::BLACK),
                ],
            )
            .with_mode(MaskMode::Luminance),
        );
        let conic = MaskImageRes(MaskImage::conic_deg(
            0.5,
            0.5,
            90.0,
            vec![
                GradientStop::new(0.0, ColorRgba::BLACK),
                GradientStop::new(1.0, ColorRgba::TRANSPARENT),
            ],
        ));
        let img = MaskImageRes(MaskImage::image("/assets/shape.svg").with_mode(MaskMode::Alpha));

        let n1 = tx.create();
        tx.edit::<Layout>(n1).width(Length::points(80.0)).height(Length::points(80.0));
        tx.edit::<Visual>(n1)
            .background(Rgba::rgb(255, 0, 0))
            .mix_blend_mode(BlendMode::Multiply)
            .mask_image(Some(&lin));

        let n2 = tx.create();
        tx.edit::<Layout>(n2).width(Length::points(80.0)).height(Length::points(80.0));
        tx.edit::<Visual>(n2)
            .background(Rgba::rgb(0, 255, 0))
            .mix_blend_mode(BlendMode::Difference)
            .mask_image(Some(&rad));

        let n3 = tx.create();
        tx.edit::<Layout>(n3).width(Length::points(80.0)).height(Length::points(80.0));
        tx.edit::<Visual>(n3)
            .background(Rgba::rgb(0, 0, 255))
            .mask_image(Some(&conic));

        let n4 = tx.create();
        tx.edit::<Layout>(n4).width(Length::points(80.0)).height(Length::points(80.0));
        tx.edit::<Visual>(n4)
            .background(Rgba::rgb(255, 255, 0))
            .mask_image(Some(&img));

        tx.set_children(NodeId::ROOT, &[n1, n2, n3, n4]);
        tx.commit_into(&mut changes);
    }

    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 120.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);

    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .unwrap_or_else(|e| panic!("usvg failed: {e}\n{svg}"));
    assert!(tree.size().width() > 0.0);

    assert!(svg.contains("style=\"mix-blend-mode:multiply\""), "missing multiply blend: {svg}");
    assert!(svg.contains("style=\"mix-blend-mode:difference\""), "missing difference blend: {svg}");
    assert!(svg.contains("style=\"mask-type:alpha\""), "missing alpha mask-type: {svg}");
    assert!(svg.contains("style=\"mask-type:luminance\""), "missing luminance mask-type: {svg}");
    assert!(svg.contains("<image href=\"/assets/shape.svg\""), "missing image mask href: {svg}");
    assert!(svg.contains("<radialGradient"), "missing radial mask gradient: {svg}");
    assert!(svg.contains("<linearGradient"), "missing linear mask gradient: {svg}");
    assert!(svg.matches("mask=\"url(#").count() >= 4, "expected 4 mask group refs: {svg}");
}

#[test]
fn svg_exports_cutout_mask_bounds_and_rounded_even_dash_pattern() {
    use nativeview_tables::shape::{BoxShape, DimCoord};
    use nativeview_tables::tables::{BorderStyle, BoxBorders, DashPattern};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(20, 24, 36));

        // 1. Unclipped cutout (`clip_to_box: false`): expands <mask> bounds past box for outer ring.
        let unclipped_cut = MaskImageRes(MaskImage::cutout_one(BoxShape::circle(
            DimCoord::frac(0.85),
            DimCoord::frac(0.85),
            DimCoord::frac(0.25),
        )));
        let n_unclipped = tx.create();
        tx.edit::<Layout>(n_unclipped)
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        let mut ring_borders = BoxBorders::EMPTY;
        ring_borders.set_ring_width(4.0);
        ring_borders.set_ring_color(Rgba::rgb(0, 220, 255));
        tx.edit::<Visual>(n_unclipped)
            .background(Rgba::rgb(240, 80, 80))
            .border_radius(40.0)
            .box_borders(Some(&ring_borders))
            .mask_image(Some(&unclipped_cut));

        // 2. Clipped cutout (`clip_to_box: true`): keeps <mask> bounds at exact box rect.
        let clipped_cut = MaskImageRes(MaskImage::cutout_clipped([BoxShape::circle(
            DimCoord::frac(0.5),
            DimCoord::frac(0.5),
            DimCoord::frac(0.2),
        )]));
        let n_clipped = tx.create();
        tx.edit::<Layout>(n_clipped)
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(n_clipped)
            .background(Rgba::rgb(80, 200, 120))
            .mask_image(Some(&clipped_cut));

        // 3. Per-side dashed border with `DashPattern::rounded_even(6.0, 6.0)`.
        let mut dash_borders = BoxBorders::EMPTY;
        dash_borders.set_side_width(0, 2.0);
        dash_borders.set_side_color(0, Rgba::WHITE);
        dash_borders.set_side_style(0, BorderStyle::Dashed);
        dash_borders.set_side_width(2, 3.0);
        dash_borders.set_side_color(2, Rgba::rgb(56, 189, 248));
        dash_borders.set_side_style(2, BorderStyle::Dashed);
        dash_borders.set_dash(DashPattern::rounded_even(6.0, 6.0));
        let n_dash = tx.create();
        tx.edit::<Layout>(n_dash)
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(n_dash)
            .background(Rgba::rgb(30, 41, 59))
            .box_borders(Some(&dash_borders));

        tx.set_children(NodeId::ROOT, &[n_unclipped, n_clipped, n_dash]);
        tx.commit_into(&mut changes);
    }

    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 240.0, height: 120.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);

    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .unwrap_or_else(|e| panic!("usvg failed: {e}\n{svg}"));
    assert!(tree.size().width() > 0.0);

    // Unclipped cutout expands mask bounds to [-256, -256] with width/height 592.
    assert!(
        svg.contains("x=\"-256\" y=\"-256\" width=\"592\" height=\"592\""),
        "expected expanded unclipped cutout mask bounds: {svg}"
    );
    // Clipped cutout keeps exact box bounds (x=80, y=0, 80x80).
    assert!(
        svg.contains("x=\"80\" y=\"0\" width=\"80\" height=\"80\" style=\"mask-type:luminance\""),
        "expected exact clipped cutout mask bounds: {svg}"
    );
    assert!(svg.contains("fill=\"#fff\""), "missing white cutout matte: {svg}");
    assert!(svg.contains("fill=\"#000\" fill-rule=\"evenodd\""), "missing black cutout hole: {svg}");
    assert!(
        svg.contains("stroke-linecap=\"round\" stroke-dasharray=\""),
        "missing rounded-even dash attributes: {svg}"
    );
}

#[test]
fn svg_export_places_scrollbar_thumbs_outside_fading_edge_mask_in_ltr_and_rtl() {
    use nativeview_tables::tables::{Direction, Scroll, ScrollAxes, Scrollbars};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (ltr_sc, rtl_sc) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        // 1. LTR vertical scroller with fading edges + visible scrollbar thumb.
        let ltr = tx.create();
        tx.edit::<Layout>(ltr)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        tx.edit::<Scroll>(ltr)
            .axes(ScrollAxes::Vertical)
            .scrollbars(Scrollbars::Auto)
            .fading_edge_length(30.0)
            .requested_scroll_y(Some(50.0))
            .requested_scroll_seq(1);
        let ltr_child = tx.create();
        tx.edit::<Layout>(ltr_child)
            .width(Length::points(200.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(ltr_child).background(Rgba::WHITE);
        tx.set_children(ltr, &[ltr_child]);

        // 2. RTL both-axes scroller with fading edges + visible vertical (left-edge) & horizontal thumbs.
        let rtl = tx.create();
        tx.edit::<Layout>(rtl)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row)
            .direction(Direction::Rtl);
        tx.edit::<Scroll>(rtl)
            .axes(ScrollAxes::Both)
            .scrollbars(Scrollbars::Auto)
            .fading_edge_length(30.0)
            .requested_scroll_y(Some(20.0))
            .requested_scroll_seq(1);
        let rtl_child = tx.create();
        tx.edit::<Layout>(rtl_child)
            .width(Length::points(500.0))
            .height(Length::points(300.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(rtl_child).background(Rgba::rgb(230, 240, 255));
        tx.set_children(rtl, &[rtl_child]);

        tx.set_children(NodeId::ROOT, &[ltr, rtl]);
        tx.commit_into(&mut changes);
        (ltr, rtl)
    };
    let _ = (ltr_sc, rtl_sc);

    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);

    // Valid SVG document.
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .unwrap_or_else(|e| panic!("usvg failed: {e}\n{svg}"));
    assert!(tree.size().width() > 0.0);

    // Walk `<g ...>` / `</g>` nesting over the SVG body (after `</defs>`) and verify EVERY
    // scrollbar thumb `<rect>` (`fill="#94a3b8"`, i.e. `SCROLLBAR_THUMB_COLOR = rgb(148,163,184)`)
    // is emitted at mask-group depth 0 (strictly outside every `<g mask="url(#m...)">`).
    let body = svg.split_once("</defs>").map_or(svg.as_str(), |(_, b)| b);
    let mut mask_depth = 0usize;
    let mut group_stack: Vec<bool> = Vec::new();
    let mut masked_content_rects = 0usize;
    let mut unmasked_thumb_rects = 0usize;
    let mut has_ltr_right_thumb = false;
    let mut has_rtl_left_thumb = false;
    let mut cursor = body;
    while let Some(lt) = cursor.find('<') {
        cursor = &cursor[lt..];
        let Some(gt) = cursor.find('>') else { break };
        let tag = &cursor[..=gt];
        cursor = &cursor[gt + 1..];
        if tag.starts_with("<g ") || tag == "<g>" {
            let is_mask = tag.contains("mask=\"url(#m");
            group_stack.push(is_mask);
            if is_mask {
                mask_depth += 1;
            }
        } else if tag == "</g>" {
            if let Some(true) = group_stack.pop() {
                mask_depth -= 1;
            }
        } else if tag.starts_with("<rect ") {
            if tag.contains("fill=\"#94a3b8\"") {
                assert_eq!(
                    mask_depth, 0,
                    "scrollbar thumb rect must sit strictly outside fading-edge mask group: {tag}\n{svg}"
                );
                unmasked_thumb_rects += 1;
                if tag.contains("x=\"191\"") && tag.contains("width=\"6\"") {
                    has_ltr_right_thumb = true;
                }
                if tag.contains("x=\"3\"") && tag.contains("width=\"6\"") {
                    has_rtl_left_thumb = true;
                }
            } else if mask_depth > 0 {
                masked_content_rects += 1;
            }
        }
    }
    assert!(masked_content_rects >= 2, "expected content rects inside fading-edge masks: {svg}");
    assert_eq!(unmasked_thumb_rects, 3, "expected 1 LTR vertical + 2 RTL thumbs outside masks: {svg}");
    assert!(has_ltr_right_thumb, "expected LTR vertical thumb on right edge (x=191): {svg}");
    assert!(has_rtl_left_thumb, "expected RTL vertical thumb on left edge (x=3): {svg}");
}
