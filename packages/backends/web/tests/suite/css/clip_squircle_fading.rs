use nativeview_backend_web::{NV_BASE_RESET_CSS, WebBackend};
use nativeview_backend_web::css::patch::write_row_patch_view_decls;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::tables::{
    CornerCurve, Layout, Overflow, Scroll, ScrollAxes, Visual, register_core_tables,
};
use nativeview_tables::{BoxShape, BoxShapeRes, pct};

#[test]
fn web_ssr_emits_overflow_clip_squircle_clip_path_and_fading_edge_mask() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    let card = tx.create();
    tx.edit::<Layout>(card)
        .width(Length::points(120.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(card)
        .background(Rgba::rgb(20, 30, 40))
        .border_radius(20.0)
        .corner_curve(CornerCurve::Continuous)
        .overflow_x(Overflow::Clip)
        .overflow_y(Overflow::Clip)
        .clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))));

    // `CornerCurve::Continuous` without base `border_radius` emits gentle `superellipse(1.25)`
    // so `:hover` / `@media` rules adding unscaled `border_radius` inherit continuous corners.
    let squircle_only = tx.create();
    tx.edit::<Layout>(squircle_only)
        .width(Length::points(60.0))
        .height(Length::points(60.0));
    tx.edit::<Visual>(squircle_only)
        .corner_curve(CornerCurve::Continuous)
        .clip_path(Some(&BoxShapeRes(BoxShape::polygon([
            (pct(50.0), pct(0.0)),
            (pct(100.0), pct(100.0)),
            (pct(0.0), pct(100.0)),
        ]))));

    let scroller = tx.create();
    tx.edit::<Layout>(scroller)
        .width(Length::points(120.0))
        .height(Length::points(200.0));
    tx.edit::<Scroll>(scroller)
        .axes(ScrollAxes::Vertical)
        .fading_edge_length(24.0);

    tx.set_children(NodeId::ROOT, &[card, squircle_only, scroller]);
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);

    assert!(ssr.style_css.contains("overflow:clip;"), "expected overflow:clip in CSS:\n{}", ssr.style_css);
    assert!(
        ssr.style_css.contains("border-radius:30.573px;corner-shape:superellipse(1.7);"),
        "expected Apple G2 continuous superellipse for card:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("corner-shape:superellipse(1.25);"),
        "expected gentle continuous superellipse even without base border_radius:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("clip-path:circle(50% at 50% 50%);"),
        "expected clip-path:circle(...) in CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("clip-path:polygon(evenodd, 50% 0px, 100% 100%, 0px 100%);"),
        "expected evenodd polygon clip-path in CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("--nv-fe:24px;"),
        "expected --nv-fe custom property in CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("min(var(--nv-fe,0px),50%)"),
        "expected clamped min(var(--nv-fe,0px),50%) gradient stop in CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("rgb(0 0 0 / var(--nv-ft,1))")
            && ssr.style_css.contains("rgb(0 0 0 / var(--nv-fb,1))"),
        "expected scroll-gated fade alpha vars in CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("-webkit-mask-image:linear-gradient(to bottom,"),
        "expected -webkit-mask-image in CSS:\n{}",
        ssr.style_css
    );
    assert!(ssr.html.contains("nv-fey"), "expected .nv-fey scroll-timeline class in HTML:\n{}", ssr.html);
    assert!(
        NV_BASE_RESET_CSS.contains("@property --nv-ft")
            && NV_BASE_RESET_CSS.contains("@keyframes nv-fy")
            && NV_BASE_RESET_CSS.contains("animation-timeline:scroll(self y)"),
        "expected scroll-driven fading-edge base rules in NV_BASE_RESET_CSS"
    );

    // RowPatch emission for Scroll::FADING_EDGE_LENGTH (enable & disable).
    let mut patch_on = RowPatch::new();
    patch_on.set(Scroll::FADING_EDGE_LENGTH, 18.0);
    let mut words_on = Vec::new();
    nativeview_store::FlatResource::write_words(&patch_on, &mut words_on);
    let mut css_on = String::new();
    write_row_patch_view_decls(
        nativeview_store::RowPatchView::from_words(&words_on).unwrap(),
        Some(&store),
        &mut css_on,
    );
    assert!(
        css_on.contains("--nv-fe:18px;") && css_on.contains("min(var(--nv-fe,0px),50%)"),
        "expected Scroll::FADING_EDGE_LENGTH in patch CSS, got: {css_on}"
    );

    let mut patch_off = RowPatch::new();
    patch_off.set(Scroll::FADING_EDGE_LENGTH, 0.0);
    let mut words_off = Vec::new();
    nativeview_store::FlatResource::write_words(&patch_off, &mut words_off);
    let mut css_off = String::new();
    write_row_patch_view_decls(
        nativeview_store::RowPatchView::from_words(&words_off).unwrap(),
        Some(&store),
        &mut css_off,
    );
    assert!(
        css_off.contains("--nv-fe:0px;mask-image:none;-webkit-mask-image:none;"),
        "expected clearing Scroll::FADING_EDGE_LENGTH in patch CSS, got: {css_off}"
    );
}

/// `Visual::clip_path` shapes CSS `clip-path` cannot paint exactly get the pixel-fitted overlay:
/// rounded polygon vertices always, `shape()` geometry only without `clip-path: shape()` support.
#[test]
fn clip_path_overlay_only_for_shapes_css_cannot_paint_exactly() {
    use nativeview_backend_web::WebCap;
    use nativeview_backend_web::css::needs_wasm_clip_path_overlay;
    use nativeview_store::{FlatResource, ValidatedWords};
    use nativeview_tables::{CornerSpec, ShapeCmd, px};

    let needs = |shape: BoxShape, shape_fn_supported: bool| {
        let mut words = Vec::new();
        assert!(BoxShapeRes(shape).write_words(&mut words));
        let view = BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&words).unwrap());
        let mut asked = None;
        let out = needs_wasm_clip_path_overlay(view, |cond| {
            asked = Some(cond);
            shape_fn_supported
        });
        if let Some(cond) = asked {
            assert_eq!(cond, WebCap::ClipPathShape);
        }
        out
    };
    let tri = || BoxShape::polygon([(pct(50.0), pct(0.0)), (pct(100.0), pct(100.0)), (pct(0.0), pct(100.0))]);
    // Exact basic shapes never need the overlay.
    for exact in [
        BoxShape::None,
        BoxShape::Capsule,
        BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)),
        BoxShape::ellipse(pct(50.0), pct(50.0), pct(50.0), pct(25.0)),
        BoxShape::inset(4.0, 8.0, 4.0, 8.0, 10.0),
        BoxShape::rect(12.0),
        tri(),
    ] {
        assert!(!needs(exact.clone(), false), "{exact:?}");
    }
    // Rounded polygon vertices: CSS `polygon()` has no rounding.
    assert!(needs(tri().round(8.0), true));
    // Custom corners and paths paint through `shape()` where supported.
    let squircle = BoxShape::squircle(16.0);
    let scoop_inset = BoxShape::inset(4.0, 4.0, 4.0, 4.0, 0.0).corner(nativeview_tables::Corner::TopLeft, CornerSpec::scoop(10.0));
    let path = BoxShape::path([ShapeCmd::MoveTo(px(0.0), px(0.0)), ShapeCmd::LineTo(pct(100.0), pct(50.0)), ShapeCmd::Close]);
    for shaped in [squircle, scoop_inset, path] {
        assert!(!needs(shaped.clone(), true), "{shaped:?}");
        assert!(needs(shaped.clone(), false), "{shaped:?}");
    }
    // Degenerate shapes never need it.
    assert!(!needs(BoxShape::path([]), false));
}

#[test]
fn base_reset_defaults_the_document_to_both_color_schemes_at_zero_specificity() {
    // `light-dark()` follows the OS under `ColorSchemeHint::Auto`, like Skia.
    let base = NV_BASE_RESET_CSS.split_once("@layer nv-base{").expect("base layer").1;
    assert!(base.contains(":where(:root){color-scheme:light dark}"), "{base}");
}

#[test]
fn web_ssr_and_row_patch_emit_scroll_snap_css() {
    use nativeview_tables::tables::{
        ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness,
    };

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let carousel = tx.create();
    tx.edit::<Scroll>(carousel)
        .axes(ScrollAxes::Horizontal)
        .scroll_snap_axis(ScrollSnapAxis::X)
        .scroll_snap_strictness(ScrollSnapStrictness::Mandatory)
        .scroll_padding_left(16)
        .scroll_padding_right(16);
    let card = tx.create();
    tx.edit::<Layout>(card)
        .scroll_snap_align(ScrollSnapAlign::Center)
        .scroll_snap_stop(ScrollSnapStop::Always);
    let picker = tx.create();
    tx.edit::<Scroll>(picker)
        .axes(ScrollAxes::Vertical)
        .scroll_snap_axis(ScrollSnapAxis::Y)
        .scroll_snap_strictness(ScrollSnapStrictness::Proximity)
        .scroll_padding_top(12)
        .scroll_padding_right(12)
        .scroll_padding_bottom(12)
        .scroll_padding_left(12);
    tx.set_children(carousel, &[card]);
    tx.set_children(NodeId::ROOT, &[carousel, picker]);
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains("scroll-snap-type:x mandatory;"),
        "expected x mandatory:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("scroll-padding-left:16px;")
            && ssr.style_css.contains("scroll-padding-right:16px;"),
        "expected horizontal scroll padding:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("scroll-snap-align:center;")
            && ssr.style_css.contains("scroll-snap-stop:always;"),
        "expected child snap align & stop:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("scroll-snap-type:y proximity;")
            && ssr.style_css.contains("scroll-padding:12px;"),
        "expected y proximity + compact scroll-padding:\n{}",
        ssr.style_css
    );

    // State/responsive RowPatch emission for both Scroll and Layout snap fields.
    let mut patch = RowPatch::new();
    patch.set(Scroll::SCROLL_SNAP_AXIS, ScrollSnapAxis::Both);
    patch.set(Scroll::SCROLL_SNAP_STRICTNESS, ScrollSnapStrictness::Mandatory);
    patch.set(Scroll::SCROLL_PADDING_TOP, 8u16);
    patch.set(Layout::SCROLL_SNAP_ALIGN, ScrollSnapAlign::End);
    patch.set(Layout::SCROLL_SNAP_STOP, ScrollSnapStop::Always);
    let mut words = Vec::new();
    nativeview_store::FlatResource::write_words(&patch, &mut words);
    let mut css = String::new();
    write_row_patch_view_decls(
        nativeview_store::RowPatchView::from_words(&words).unwrap(),
        Some(&store),
        &mut css,
    );
    assert!(css.contains("scroll-snap-type:both mandatory;"), "{css}");
    assert!(css.contains("scroll-padding-top:8px;"), "{css}");
    assert!(css.contains("scroll-snap-align:end;"), "{css}");
    assert!(css.contains("scroll-snap-stop:always;"), "{css}");
}

#[test]
fn web_fading_edge_exempts_scrollbar_gutter_when_scrollbars_visible() {
    use nativeview_tables::tables::Scrollbars;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    let with_bars = tx.create();
    tx.edit::<Scroll>(with_bars)
        .axes(ScrollAxes::Vertical)
        .scrollbars(Scrollbars::Auto)
        .fading_edge_length(24.0);

    let both_bars = tx.create();
    tx.edit::<Scroll>(both_bars)
        .axes(ScrollAxes::Both)
        .scrollbars(Scrollbars::Always)
        .fading_edge_length(20.0);

    let hidden_bars = tx.create();
    tx.edit::<Scroll>(hidden_bars)
        .axes(ScrollAxes::Horizontal)
        .scrollbars(Scrollbars::Never)
        .fading_edge_length(16.0);

    tx.set_children(NodeId::ROOT, &[with_bars, both_bars, hidden_bars]);
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);

    assert!(
        ssr.style_css.contains("mask-clip:padding-box,padding-box,border-box,padding-box;")
            && ssr.style_css.contains("mask-position:0 0,calc((1 - var(--nv-rtl,0)) * 100%) 0,0 0,0 0;")
            && ssr.style_css.contains("mask-size:100% 100%,var(--nv-sb-inline,0px) 100%,100% 100%,100% 100%;")
            && ssr.style_css.contains("mask-composite:add,add,subtract;"),
        "visible 1-axis scrollbars must exempt both classic gutter and overlay strip:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("mask-clip:padding-box,padding-box,border-box,padding-box,padding-box,padding-box;")
            && ssr.style_css.contains("mask-composite:add,add,subtract,subtract,intersect;")
            && ssr.style_css.contains("overflow:scroll;"),
        "visible 2-axis Always scrollbars must emit overflow:scroll and exempt both strips:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("overflow-y:auto;overflow-x:clip;")
            && ssr.style_css.contains("scrollbar-width:none;"),
        "Auto vs Never scrollbars must emit distinct overflow and scrollbar-width rules:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.base_css.contains("@property --nv-sb-inline{syntax:\"<length>\";inherits:true;initial-value:0px}")
            && ssr.base_css.contains("@property --nv-sb-block{syntax:\"<length>\";inherits:true;initial-value:0px}")
            && ssr.base_css.contains("data-nv-overlay-scrollbars=\"true\""),
        "base stylesheet must declare inherited --nv-sb-* properties and thin overlay rule:\n{}",
        ssr.base_css
    );
}
