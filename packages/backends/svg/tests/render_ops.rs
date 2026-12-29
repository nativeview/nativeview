//! Integration, golden SVG, `usvg` parse, and GitHub/Camo safety tests for
//! `nativeview-backend-svg`.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_svg::{SvgBackend, SvgDocumentBuffers, SvgExportOptions, SvgReplaySink};
use nativeview_compositor::ReplaySink;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_tables::font_settings::{FontTag, FontVariationAxis, FontVariations};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::shape::{BoxShape, BoxShapeRes};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadow, BoxShadows, CornerCurve, Display, FadingEdgeExtents,
    FlexDirection, Layout, Overflow, TextAlign, TextContent, TextDecoration, Transform,
    Typography, Visual,
};

fn assert_svg_valid_and_github_safe(svg: &str) {
    assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(svg.ends_with("</svg>"));
    assert!(!svg.contains("<script"), "SVG must never contain <script>");
    assert!(!svg.contains("javascript:"), "SVG must never contain javascript:");
    assert!(!svg.contains("<foreignObject"), "SVG must never contain <foreignObject>");
    assert!(!svg.contains("http://www.w3.org/1999/xlink"), "no legacy xlink needed");
    assert!(!svg.contains("https://"), "SVG must have zero external URLs");
    assert!(!svg.contains("<text"), "SVG must emit vector paths, never <text> elements");
    // Validate XML + SVG structure via `usvg`.
    let parsed = usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default());
    assert!(parsed.is_ok(), "usvg failed to parse SVG: {:?}\n{svg}", parsed.err());
    let tree = parsed.expect("usvg parsed SVG");
    assert!(tree.size().width() > 0.0 && tree.size().height() > 0.0);
}

fn check_svg_golden(name: &str, actual: &str) {
    assert_svg_valid_and_github_safe(actual);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/goldens")
        .join(format!("{name}.svg"));
    if std::env::var_os("NV_UPDATE_GOLDENS").is_some() {
        assert!(
            std::env::var_os("CI").is_none(),
            "NV_UPDATE_GOLDENS is forbidden under CI"
        );
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create goldens dir");
        }
        std::fs::write(&path, actual).expect("write svg golden");
        assert!(
            actual.len() <= 16 * 1024,
            "golden {name}.svg exceeds 16 KiB limit ({} bytes)",
            actual.len()
        );
        return;
    }
    let read = std::fs::read_to_string(&path);
    assert!(
        read.is_ok(),
        "missing golden {} ({:?}); run with NV_UPDATE_GOLDENS=1 to bless",
        path.display(),
        read.err()
    );
    let expected = read.expect("golden file readable");
    assert_eq!(actual, expected, "golden mismatch for {name}.svg");
}

#[test]
fn golden_squircle_card_gradients_and_shadows() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(180.0))
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(12.0))
            .padding_left(Length::points(16.0))
            .padding_top(Length::points(16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(12, 12, 16));

        let linear = BackgroundFillRes(BackgroundFill::linear(
            180.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(30, 32, 40)),
                GradientStop::new(1.0, ColorRgba::rgb(16, 17, 22)),
            ],
        ));
        let radial = BackgroundFillRes(BackgroundFill::radial(
            0.5,
            0.46,
            0.95,
            vec![
                GradientStop::new(0.0, ColorRgba::rgba(255, 165, 32, 90)),
                GradientStop::new(1.0, ColorRgba::TRANSPARENT),
            ],
        ));
        let left_shadows = BoxShadows(Arc::from([
            BoxShadow::new(0.0, 8.0, 18.0, Rgba::new(0, 0, 0, 120)),
            BoxShadow::new(0.0, 1.0, 0.0, Rgba::new(255, 255, 255, 24)).inset(),
        ]));
        let right_shadows = BoxShadows(Arc::from([
            BoxShadow::new(0.0, 10.0, 22.0, Rgba::new(0, 0, 0, 40))
                .spread(-10.0)
                .inset(),
        ]));

        let mut left = tx.spawn();
        left.edit::<Layout>()
            .width(Length::points(138.0))
            .height(Length::points(148.0));
        left.edit::<Visual>()
            .background_fill(Some(&linear))
            .border_radius(22.0)
            .corner_curve(CornerCurve::Continuous)
            .border_width(1.0)
            .border_color(Rgba::new(255, 255, 255, 36))
            .overflow_x(Overflow::Clip)
            .overflow_y(Overflow::Clip)
            .box_shadows(Some(&left_shadows));
        let left_id = left.id();

        let mut right = tx.spawn();
        right
            .edit::<Layout>()
            .width(Length::points(138.0))
            .height(Length::points(148.0));
        right
            .edit::<Visual>()
            .background_fill(Some(&radial))
            .border_radius(22.0)
            .corner_curve(CornerCurve::Continuous)
            .border_width(1.0)
            .border_color(Rgba::new(255, 200, 120, 48))
            .box_shadows(Some(&right_shadows));
        let right_id = right.id();

        tx.set_children(NodeId::ROOT, &[left_id, right_id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 180.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg_with_options(
        &store,
        SvgExportOptions::with_clear_color(ColorRgba::rgb(8, 8, 12)),
    );
    check_svg_golden("squircle_cards", &svg);
}

#[test]
fn golden_transforms_opacity_filters_and_box_shape() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(140.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(18, 22, 30));

        let shape = BoxShapeRes(BoxShape::circle(45.0, 45.0, 40.0));
        let filter = FilterListRes(FilterList::from_slice(&[
            Filter::Blur(1.5),
            Filter::DropShadow {
                x: 2.0,
                y: 4.0,
                blur: 3.0,
                spread: 1.0,
                color: Rgba::new(0, 0, 0, 128),
            },
        ]));

        let mut shaped = tx.spawn();
        shaped
            .edit::<Layout>()
            .width(Length::points(90.0))
            .height(Length::points(90.0));
        shaped
            .edit::<Visual>()
            .background(Rgba::rgb(59, 130, 246))
            .border_width(2.0)
            .border_color(Rgba::rgb(255, 255, 255))
            .border_shape(Some(&shape))
            .opacity(0.85)
            .filter(Some(&filter));
        shaped
            .edit::<Transform>()
            .translate_x(24.0)
            .translate_y(20.0);
        let shaped_id = shaped.id();

        tx.set_children(NodeId::ROOT, &[shaped_id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 140.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);
    check_svg_golden("shape_filter_transform", &svg);
}

#[test]
fn replay_sink_fading_edge_scrollbar_and_backdrop_dedup() {
    let mut bufs = SvgDocumentBuffers::new();
    {
        let mut sink = SvgReplaySink::new(&mut bufs, 1.0);
        sink.paint_backdrop(
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 200.0,
                height: 100.0,
            },
            ColorRgba::rgba(0, 0, 0, 128),
        );
        sink.push_fading_edge(
            LayoutRect {
                x: 10.0,
                y: 10.0,
                width: 180.0,
                height: 80.0,
            },
            FadingEdgeExtents {
                top: 16.0,
                bottom: 16.0,
                left: 0.0,
                right: 0.0,
            },
        );
        sink.paint_scrollbar_thumb(
            LayoutRect {
                x: 184.0,
                y: 14.0,
                width: 4.0,
                height: 40.0,
            },
            2.0,
            ColorRgba::rgba(255, 255, 255, 160),
        );
        sink.pop_fading_edge();

        // Empty scope must emit zero `<g>` tags or `<defs>`.
        sink.push_opacity(0.4);
        sink.push_clip(
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 50.0,
                height: 50.0,
            },
            8.0,
        );
        sink.pop_clip();
        sink.pop_opacity();
    }
    let mut svg = String::new();
    bufs.finish_into(200.0, 100.0, None, false, &mut svg);
    assert_svg_valid_and_github_safe(&svg);
    assert!(svg.contains("<mask id=\"m0\""), "{svg}");
    assert!(
        !svg.contains("opacity=\"0.4\""),
        "empty opacity scope must be elided: {svg}"
    );
    assert!(
        !svg.contains("<clipPath"),
        "empty clip scope must be elided: {svg}"
    );
    check_svg_golden("fading_edge_scrollbar", &svg);
}

#[test]
fn deduplicates_identical_gradients_and_filters_across_tiles() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row);
        let grad = BackgroundFillRes(BackgroundFill::linear(
            180.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(28, 28, 34)),
                GradientStop::new(1.0, ColorRgba::rgb(12, 12, 16)),
            ],
        ));
        let shadows = BoxShadows(Arc::from([BoxShadow::new(
            0.0,
            4.0,
            12.0,
            Rgba::new(0, 0, 0, 100),
        )]));
        let mut ids = Vec::new();
        for _ in 0..3 {
            let mut tile = tx.spawn();
            tile.edit::<Layout>()
                .width(Length::points(90.0))
                .height(Length::points(90.0));
            tile.edit::<Visual>()
                .background_fill(Some(&grad))
                .border_radius(16.0)
                .box_shadows(Some(&shadows));
            ids.push(tile.id());
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
    }

    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 300.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);
    assert_svg_valid_and_github_safe(&svg);
    assert_eq!(
        svg.matches("<linearGradient").count(),
        1,
        "identical axis-aligned gradients across 3 tiles must deduplicate to 1: {svg}"
    );
    assert_eq!(
        svg.matches("<filter").count(),
        1,
        "identical shadows across 3 same-sized tiles must deduplicate to 1: {svg}"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn golden_vector_text_and_rich_paragraph() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(10.0))
            .padding_left(Length::points(16.0))
            .padding_top(Length::points(16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(12, 14, 20));

        // Plain single-run text repeating characters to exercise `<defs><path id="pN">` dedup.
        let mut heading = tx.spawn();
        heading
            .edit::<Layout>()
            .width(Length::points(288.0))
            .height(Length::points(28.0));
        heading.edit::<TextContent>().text("Camera Camera");
        heading
            .edit::<Typography>()
            .font_size(20.0)
            .font_weight(700)
            .color(Rgba::rgb(245, 247, 252));
        let heading_id = heading.id();

        // Rich multi-run paragraph with mixed weight, monospace family, highlight, and underline.
        let mut para = tx.spawn();
        para.edit::<Layout>()
            .width(Length::points(288.0))
            .height(Length::points(48.0));
        para.edit::<Typography>()
            .font_size(14.0)
            .font_weight(400)
            .text_align(TextAlign::Left)
            .color(Rgba::rgb(200, 208, 224));
        let para_id = para.id();

        let mut span_a = tx.spawn();
        span_a.edit::<Layout>().display(Display::Inline);
        span_a.edit::<TextContent>().text("4K ");
        span_a
            .edit::<Typography>()
            .font_weight(700)
            .text_decoration(TextDecoration::UNDERLINE)
            .color(Rgba::rgb(245, 158, 11));
        let span_a_id = span_a.id();

        let mut span_b = tx.spawn();
        span_b.edit::<Layout>().display(Display::Inline);
        span_b.edit::<TextContent>().text("nv()");
        span_b
            .edit::<Visual>()
            .background(Rgba::new(255, 255, 255, 24));
        span_b
            .edit::<Typography>()
            .font_family(Some(&nativeview_store::TextRes::from("ui-monospace, monospace")))
            .font_weight(500)
            .color(Rgba::rgb(147, 197, 253));
        let span_b_id = span_b.id();

        tx.set_children(para_id, &[span_a_id, span_b_id]);
        tx.set_children(NodeId::ROOT, &[heading_id, para_id]);
        tx.commit_into(&mut changes);
    }

    let engine = nativeview_export_fonts::bundled_export_text_engine();
    let mut backend = SvgBackend::with_text_engine(engine);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg_with_options(
        &store,
        SvgExportOptions::with_clear_color(ColorRgba::rgb(12, 14, 20)),
    );
    check_svg_golden("vector_text_paragraph", &svg);

    let glyph_defs = svg.matches("<path id=\"p").count();
    let glyph_uses = svg.matches("<use href=\"#p").count();
    assert!(glyph_defs >= 8, "expected interned glyph outlines, got {glyph_defs}");
    assert!(
        glyph_uses > glyph_defs,
        "repeated glyphs must share one <path id> in <defs> (defs={glyph_defs}, uses={glyph_uses})"
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn id_prefix_scopes_all_defs_and_prevents_inline_collisions() {
    use std::collections::HashSet;

    let build_scene = |bg: Rgba, label: &str| {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(200.0))
                .height(Length::points(80.0));
            let grad = BackgroundFillRes(BackgroundFill::linear(
                180.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::from(bg)),
                    GradientStop::new(1.0, ColorRgba::rgb(20, 24, 32)),
                ],
            ));
            let shadows = BoxShadows(Arc::from([BoxShadow::new(
                0.0,
                4.0,
                10.0,
                Rgba::new(0, 0, 0, 90),
            )]));
            tx.edit::<Visual>(NodeId::ROOT)
                .background_fill(Some(&grad))
                .border_radius(12.0)
                .overflow_x(Overflow::Clip)
                .overflow_y(Overflow::Clip)
                .box_shadows(Some(&shadows));
            let mut child = tx.spawn();
            child
                .edit::<Layout>()
                .width(Length::points(180.0))
                .height(Length::points(30.0));
            child.edit::<TextContent>().text(label);
            child
                .edit::<Typography>()
                .font_size(16.0)
                .color(Rgba::rgb(240, 244, 250));
            let cid = child.id();
            tx.set_children(NodeId::ROOT, &[cid]);
            tx.commit_into(&mut changes);
        }
        (store, changes)
    };

    let extract_ids = |svg: &str| -> HashSet<String> {
        let mut ids = HashSet::new();
        let mut rest = svg;
        while let Some(pos) = rest.find(" id=\"") {
            let after = &rest[pos + 5..];
            if let Some(end) = after.find('"') {
                ids.insert(after[..end].to_owned());
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
        ids
    };

    let engine = nativeview_export_fonts::bundled_export_text_engine();
    let mut backend = SvgBackend::with_text_engine(engine);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 80.0,
            scale_factor: 1.0,
        },
    );

    let (store_a, changes_a) = build_scene(Rgba::rgb(12, 16, 24), "Dark");
    backend.commit(&store_a, &changes_a).expect("commit a");
    let svg_a = backend.export_svg_with_options(
        &store_a,
        SvgExportOptions::default().with_id_prefix("card-dark-"),
    );

    backend.reset();
    let (store_b, changes_b) = build_scene(Rgba::rgb(245, 246, 250), "Light");
    backend.commit(&store_b, &changes_b).expect("commit b");
    // Digit-leading + unsafe XML chars must sanitize into a valid XML Name prefix (`n4k-light-`).
    let svg_b = backend.export_svg_with_options(
        &store_b,
        SvgExportOptions::default().with_id_prefix("4k\"<light>-"),
    );

    assert_svg_valid_and_github_safe(&svg_a);
    assert_svg_valid_and_github_safe(&svg_b);
    let ids_a = extract_ids(&svg_a);
    let ids_b = extract_ids(&svg_b);
    assert!(!ids_a.is_empty() && !ids_b.is_empty());
    assert!(ids_a.iter().all(|id| id.starts_with("card-dark-")), "{ids_a:?}");
    assert!(ids_b.iter().all(|id| id.starts_with("n4klight-")), "{ids_b:?}");
    let overlap: Vec<_> = ids_a.intersection(&ids_b).collect();
    assert!(
        overlap.is_empty(),
        "scoped SVGs must share zero <defs> IDs when inlined together: {overlap:?}"
    );
    assert!(svg_a.contains("<use href=\"#card-dark-p"), "{svg_a}");
    assert!(svg_b.contains("<use href=\"#n4klight-p"), "{svg_b}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn explicit_wght_variation_deduplicates_glyph_outlines_across_font_weights() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let fv = FontVariations::new([FontVariationAxis::new(FontTag::WGHT, 700.0).expect("wght")]);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(60.0));
        let mut para = tx.spawn();
        para.edit::<Layout>()
            .width(Length::points(220.0))
            .height(Length::points(40.0));
        let para_id = para.id();

        let mut s1 = tx.spawn();
        s1.edit::<Layout>().display(Display::Inline);
        s1.edit::<TextContent>().text("AA");
        s1.edit::<Typography>()
            .font_size(18.0)
            .font_weight(300)
            .font_variations(Some(&fv))
            .color(Rgba::rgb(255, 255, 255));
        let s1_id = s1.id();

        let mut s2 = tx.spawn();
        s2.edit::<Layout>().display(Display::Inline);
        s2.edit::<TextContent>().text("AA");
        s2.edit::<Typography>()
            .font_size(18.0)
            .font_weight(900)
            .font_variations(Some(&fv))
            .color(Rgba::rgb(200, 220, 255));
        let s2_id = s2.id();

        tx.set_children(para_id, &[s1_id, s2_id]);
        tx.set_children(NodeId::ROOT, &[para_id]);
        tx.commit_into(&mut changes);
    }

    let engine = nativeview_export_fonts::bundled_export_text_engine();
    let mut backend = SvgBackend::with_text_engine(engine);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 60.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);
    assert_svg_valid_and_github_safe(&svg);
    assert_eq!(
        svg.matches("<path id=\"p").count(),
        1,
        "explicit wght=700 variation must dedupe 'A' across font_weight=300 and 900: {svg}"
    );
    assert_eq!(svg.matches("<use href=\"#p0\"").count(), 4, "{svg}");
}

#[test]
fn small_glow_shadow_switches_to_user_space_on_use_filter_region() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        let glow = BoxShadows(Arc::from([BoxShadow::new(
            0.0,
            0.0,
            24.0,
            Rgba::new(255, 165, 32, 220),
        )]));
        let mut dot = tx.spawn();
        dot.edit::<Layout>()
            .width(Length::points(8.0))
            .height(Length::points(8.0));
        dot.edit::<Visual>()
            .background(Rgba::rgb(255, 200, 80))
            .border_radius(4.0)
            .box_shadows(Some(&glow));
        let dot_id = dot.id();
        tx.set_children(NodeId::ROOT, &[dot_id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = SvgBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 120.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let svg = backend.export_svg(&store);
    assert_svg_valid_and_github_safe(&svg);
    assert!(
        svg.contains("filterUnits=\"userSpaceOnUse\""),
        "small dot with large blur must use exact userSpaceOnUse filter region: {svg}"
    );
}
