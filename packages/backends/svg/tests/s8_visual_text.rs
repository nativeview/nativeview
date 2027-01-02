//! SVG export tests for Style IR v2 Slice S8 (`BackgroundFill::Conic`, `Transform::{skew_x, skew_y}`,
//! and `TextDecorationStyle` underline rendering).

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_svg::SvgBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    BackgroundFillRes, FlexDirection, Layout, TextContent, TextDecoration, TextDecorationStyle,
    Transform, Typography, Visual,
};

#[test]
fn svg_exports_conic_wedges_skew_transform_and_decoration_styles() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(12, 12, 16));

        let conic = BackgroundFillRes(BackgroundFill::conic_deg(
            0.5,
            0.5,
            45.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(0.5, ColorRgba::rgb(0, 255, 0)),
                GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
            ],
        ));
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(card)
            .background_fill(Some(&conic))
            .border_radius(12.0);
        tx.edit::<Transform>(card).skew_x(12.0).skew_y(-4.0);

        let mut children = vec![card];
        for (style, label) in [
            (TextDecorationStyle::Double, "Double"),
            (TextDecorationStyle::Dotted, "Dotted"),
            (TextDecorationStyle::Dashed, "Dashed"),
            (TextDecorationStyle::Wavy, "Wavy"),
        ] {
            let t = tx.create();
            tx.edit::<Layout>(t)
                .width(Length::points(180.0))
                .height(Length::points(24.0));
            tx.edit::<Typography>(t)
                .color(Rgba::WHITE)
                .font_size(14.0)
                .text_decoration(TextDecoration::UNDERLINE)
                .text_decoration_style(style);
            tx.edit::<TextContent>(t).text(label);
            children.push(t);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
    }

    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 320.0, height: 200.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);

    // Must parse cleanly via usvg and stay GitHub-safe.
    assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(svg.ends_with("</svg>"));
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .unwrap_or_else(|e| panic!("usvg failed: {e}\n{svg}"));
    assert!(tree.size().width() > 0.0);

    // Conic gradient renders clipped wedge fan (`<clipPath` + multiple `<path d="M...L...Z"`).
    assert!(svg.contains("<clipPath"), "conic must clip its wedge fan: {svg}");
    assert!(svg.matches(" Z\"").count() >= 36 || svg.matches("Z\"").count() >= 36, "expected conic wedge paths");
    assert!(svg.contains("transform-box:fill-box"), "{svg}");
    assert!(svg.contains("transform-origin:center"), "{svg}");
    // Skew transform appears in matrix(...)
    assert!(svg.contains("transform=\"matrix("), "skewed box must emit transform matrix");
    // Dotted/dashed/wavy decoration markers when system fonts are available.
    if nativeview_text::CosmicTextEngine::shared().has_system_fonts() {
        assert!(svg.contains("stroke-dasharray="), "dotted/dashed underline must emit stroke-dasharray");
        assert!(svg.contains("<path d=\"M") && svg.contains("Q"), "wavy underline must emit quadratic wave path");
    }
}

#[test]
fn svg_translucent_conic_wedges_do_not_overlap_adjacent_seams() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        let conic = BackgroundFillRes(BackgroundFill::conic_deg(
            0.5,
            0.5,
            0.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgba(255, 0, 0, 128)),
                GradientStop::new(1.0, ColorRgba::rgba(0, 0, 255, 128)),
            ],
        ));
        tx.edit::<Visual>(NodeId::ROOT).background_fill(Some(&conic));
        tx.commit_into(&mut changes);
    }
    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 100.0, height: 100.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);

    // Every translucent wedge's end vertex (x1, y1) must match the next wedge's start vertex (x0, y0)
    // exactly (zero angular overlap, preventing double-blended dark radial seams).
    let mut wedges: Vec<(String, String)> = Vec::new();
    for seg in svg.split("<path d=\"M50 50L").skip(1) {
        if let Some(body) = seg.split("Z\"").next()
            && let Some((p0, p1)) = body.split_once('L')
        {
            wedges.push((p0.to_owned(), p1.to_owned()));
        }
    }
    assert!(wedges.len() >= 36, "expected >=36 translucent conic wedges, got {}", wedges.len());
    for win in wedges.windows(2) {
        assert_eq!(
            win[0].1, win[1].0,
            "adjacent translucent wedges must share exact boundary without overlap: {:?}",
            win
        );
    }
}

#[test]
fn svg_zero_thickness_underline_emits_hairline() {
    if !nativeview_text::CosmicTextEngine::shared().has_system_fonts() {
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(160.0))
            .height(Length::points(40.0));
        let t = tx.create();
        tx.edit::<Layout>(t)
            .width(Length::points(160.0))
            .height(Length::points(40.0));
        tx.edit::<Typography>(t)
            .color(Rgba::BLACK)
            .font_size(20.0)
            .text_decoration(TextDecoration::UNDERLINE)
            .text_decoration_color(Some(Rgba::rgb(255, 0, 0)))
            .text_decoration_thickness(Length::points(0.0))
            .text_underline_offset(Length::points(4.0));
        tx.edit::<TextContent>(t).text("MMMM");
        tx.set_children(NodeId::ROOT, &[t]);
        tx.commit_into(&mut changes);
    }
    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 160.0, height: 40.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);
    assert!(
        svg.contains("fill=\"#ff0000\"") && svg.contains("height=\"1\""),
        "zero-thickness red underline must emit a 1-unit hairline rect: {svg}"
    );
}

#[test]
fn svg_double_zero_thickness_emits_two_separated_hairline_rects() {
    if !nativeview_text::CosmicTextEngine::shared().has_system_fonts() {
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(160.0)).height(Length::points(40.0));
        let t = tx.create();
        tx.edit::<Layout>(t).width(Length::points(160.0)).height(Length::points(40.0));
        tx.edit::<Typography>(t)
            .color(Rgba::BLACK)
            .font_size(20.0)
            .text_decoration(TextDecoration::UNDERLINE)
            .text_decoration_style(TextDecorationStyle::Double)
            .text_decoration_color(Some(Rgba::rgb(255, 0, 0)))
            .text_decoration_thickness(Length::points(0.0))
            .text_underline_offset(Length::points(4.0));
        tx.edit::<TextContent>(t).text("nnnn");
        tx.set_children(NodeId::ROOT, &[t]);
        tx.commit_into(&mut changes);
    }
    let mut backend = SvgBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 160.0, height: 40.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);
    let mut bars: Vec<(f32, f32)> = Vec::new();
    for seg in svg.split("<rect ").skip(1) {
        let Some(tag) = seg.split("/>").next() else { continue; };
        if !tag.contains("fill=\"#ff0000\"") { continue; }
        let attr = |name: &str| -> Option<f32> {
            let pat = format!("{name}=\"");
            let rest = tag.split(&pat).nth(1)?;
            rest.split('"').next()?.parse().ok()
        };
        if let (Some(y), Some(h)) = (attr("y"), attr("height")) {
            bars.push((y, h));
        }
    }
    bars.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(bars.len(), 2, "expected 2 red hairline rects in SVG: {bars:?}\n{svg}");
    assert!((bars[0].1 - 1.0).abs() < 0.01 && (bars[1].1 - 1.0).abs() < 0.01, "expected 1px hairlines: {bars:?}");
    let gap = bars[1].0 - (bars[0].0 + bars[0].1);
    assert!(gap >= 0.99, "double zero-thickness hairline rects must leave a visible gap, got gap={gap} ({bars:?})");
}
