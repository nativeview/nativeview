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
            && NV_BASE_RESET_CSS.contains("@keyframes nv-ft")
            && NV_BASE_RESET_CSS.contains("animation-timeline:scroll(self y)")
            && NV_BASE_RESET_CSS.contains("animation-range:0px var(--nv-fe,0px),calc(100% - var(--nv-fe,0px)) 100%"),
        "expected pixel-bounded scroll-driven fading-edge base rules in NV_BASE_RESET_CSS"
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

#[test]
fn web_conditional_fading_edge_inherits_axes_and_scrollbars_and_composes_mask_and_rtl() {
    use nativeview_tables::{MediaQuery, StyleRule, StyleRules};
    use nativeview_tables::rules::RulePredicate;
    use nativeview_tables::tables::{
        MaskImage, MaskImageRes, MaskMode, Responsive, Scrollbars,
    };
    use nativeview_tables::paint::GradientStop;
    use nativeview_abi::ColorRgba;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    // 1. Horizontal scroller with scrollbar-none and conditional md:fading-edge-6 (24px):
    // must inherit ScrollAxes::Horizontal + Scrollbars::Never (no 6-layer Both / scrollbar strips).
    let cond_horiz = tx.create();
    tx.edit::<Scroll>(cond_horiz)
        .axes(ScrollAxes::Horizontal)
        .scrollbars(Scrollbars::Never);
    let mut fade_patch = RowPatch::new();
    fade_patch.set(Scroll::FADING_EDGE_LENGTH, 24.0);
    let rules = StyleRules(
        vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(768)),
            fade_patch.clone(),
        )]
        .into(),
    );
    tx.edit::<Responsive>(cond_horiz).style_rules(Some(&rules));

    // 2. Overflow-only responsive node (no base Scroll row): must emit nv-fex and inherit Horizontal.
    let overflow_only = tx.create();
    tx.edit::<Visual>(overflow_only).overflow_x(Overflow::Auto);
    let rules2 = StyleRules(
        vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(768)),
            fade_patch,
        )]
        .into(),
    );
    tx.edit::<Responsive>(overflow_only).style_rules(Some(&rules2));

    // 3. Node with BOTH Visual::mask_image (luminance) and Scroll::fading_edge_length:
    // must compose via intersect / source-in and preserve per-layer luminance,alpha mask-mode.
    let composed = tx.create();
    let mask = MaskImage::linear(
        180.0,
        vec![
            GradientStop::new(0.0, ColorRgba::WHITE),
            GradientStop::new(1.0, ColorRgba::TRANSPARENT),
        ],
    )
    .with_mode(MaskMode::Luminance);
    tx.edit::<Visual>(composed)
        .mask_image(Some(&MaskImageRes(mask)));
    tx.edit::<Scroll>(composed)
        .axes(ScrollAxes::Vertical)
        .scrollbars(Scrollbars::Never)
        .fading_edge_length(20.0);

    tx.set_children(NodeId::ROOT, &[cond_horiz, overflow_only, composed]);
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);

    // RTL-aware horizontal gradient angle + inline scroll timeline in base CSS.
    assert!(
        NV_BASE_RESET_CSS.contains("animation-timeline:scroll(self inline)"),
        "expected inline scroll timeline for RTL parity in NV_BASE_RESET_CSS"
    );
    assert!(
        ssr.style_css.contains("linear-gradient(calc(90deg + var(--nv-rtl,0) * 180deg),rgb(0 0 0 / var(--nv-fl,1))"),
        "expected RTL-aware horizontal fade gradient in CSS:\n{}",
        ssr.style_css
    );
    // Overflow-only responsive node gets nv-fex class in SSR HTML.
    let fex_count = ssr.html.matches("nv-fex").count();
    assert!(
        fex_count >= 2,
        "expected nv-fex on both cond_horiz and overflow_only nodes, got {fex_count}:\n{}",
        ssr.html
    );
    // Conditional horizontal rule with Scrollbars::Never must NOT emit vertical --nv-ft or scrollbar strips.
    let media_rule = ssr
        .style_css
        .split("@media")
        .skip(1)
        .find(|seg| seg.contains("--nv-fe:24px;") && !seg.contains("--nv-sb-block"))
        .expect("expected conditional horizontal scrollbar-none rule without --nv-sb-block");
    assert!(
        !media_rule.contains("--nv-ft"),
        "conditional horizontal fading-edge must inherit Horizontal axis, not Both:\n{media_rule}"
    );
    // Visual::mask_image + Scroll::fading_edge_length composition preserves both layers and modes.
    assert!(
        ssr.style_css.contains("linear-gradient(180deg,#ffffff 0%,transparent 100%),linear-gradient(to bottom,rgb(0 0 0 / var(--nv-ft,1))")
            && ssr.style_css.contains("mask-composite:intersect;-webkit-mask-composite:source-in;")
            && ssr.style_css.contains("mask-mode:luminance,alpha;"),
        "expected composed Visual::mask_image + Scroll fading-edge with per-layer mask-mode:\n{}",
        ssr.style_css
    );
}

#[test]
fn fading_edge_precision_classes_conditional_overflow_patch_clear_and_scrollbar_none() {
    use nativeview_abi::ColorRgba;
    use nativeview_store::Length;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::paint::GradientStop;
    use nativeview_tables::tables::{
        Layout, MaskImage, MaskImageRes, Overflow, Responsive, Scrollbars, Visual,
    };
    use nativeview_tables::{InteractionState, RulePredicate, StyleRule, StyleRules};

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();

    // 1. Unrelated responsive rule (`overflow-y-auto md:p-6`): must NOT emit `.nv-fey` / `.nv-fex`.
    let unrelated = tx.create();
    tx.edit::<Visual>(unrelated).overflow_y(Overflow::Auto);
    let mut pad_patch = RowPatch::new();
    pad_patch.set(Layout::PADDING_TOP, Length::points(24.0));
    let pad_rules = StyleRules(
        vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(768)),
            pad_patch,
        )]
        .into(),
    );
    tx.edit::<Responsive>(unrelated).style_rules(Some(&pad_rules));

    // 2. Conditional overflow + fading edge (`md:overflow-x-auto md:fading-edge-6`):
    // must emit `.nv-fex` ONLY (not `.nv-fey`) and resolve Horizontal (not Both).
    let cond_ov = tx.create();
    let mut cond_ov_patch = RowPatch::new();
    cond_ov_patch.set(Visual::OVERFLOW_X, Overflow::Auto);
    cond_ov_patch.set(Scroll::FADING_EDGE_LENGTH, 24.0);
    let cond_ov_rules = StyleRules(
        vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(768)),
            cond_ov_patch,
        )]
        .into(),
    );
    tx.edit::<Responsive>(cond_ov).style_rules(Some(&cond_ov_rules));

    // 3. `hover:fading-edge-none hover:mask-b-from-50%` over base fading-edge + Auto scrollbars:
    // must reset mask-size/mask-position/mask-clip/-webkit-mask-clip cleanly.
    let clear_to_grad = tx.create();
    tx.edit::<Scroll>(clear_to_grad)
        .axes(ScrollAxes::Vertical)
        .scrollbars(Scrollbars::Auto)
        .fading_edge_length(24.0);
    let grad = MaskImage::linear(
        180.0,
        vec![
            GradientStop::new(0.5, ColorRgba::BLACK),
            GradientStop::new(1.0, ColorRgba::TRANSPARENT),
        ],
    );
    tx.with_temp_resources(|scope| {
        let mut clear_patch = RowPatch::new();
        clear_patch.set(Scroll::FADING_EDGE_LENGTH, 0.0);
        let mask_id = scope.intern(&MaskImageRes(grad));
        clear_patch.set_res_id(Visual::MASK_IMAGE, mask_id);
        let clear_rules = StyleRules(
            vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                clear_patch,
            )]
            .into(),
        );
        scope
            .tx()
            .edit::<Responsive>(clear_to_grad)
            .style_rules(Some(&clear_rules));
    });

    // 4. Conditional `md:scrollbar-none` on base vertical fading-edge + Auto scrollbars:
    // must re-emit fading-edge mask without `--nv-sb-inline` and reset mask-size/position/clip.
    let cond_sb_none = tx.create();
    tx.edit::<Scroll>(cond_sb_none)
        .axes(ScrollAxes::Vertical)
        .scrollbars(Scrollbars::Auto)
        .fading_edge_length(16.0);
    let mut sb_none_patch = RowPatch::new();
    sb_none_patch.set(Scroll::SCROLLBARS, Scrollbars::Never);
    let sb_none_rules = StyleRules(
        vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(768)),
            sb_none_patch,
        )]
        .into(),
    );
    tx.edit::<Responsive>(cond_sb_none).style_rules(Some(&sb_none_rules));

    // 5. `Scrollbars::Always` fading-edge node emits `.nv-sba`; `Scrollbars::Auto` does NOT.
    let always_bars = tx.create();
    tx.edit::<Scroll>(always_bars)
        .axes(ScrollAxes::Vertical)
        .scrollbars(Scrollbars::Always)
        .fading_edge_length(20.0);

    tx.set_children(
        NodeId::ROOT,
        &[unrelated, cond_ov, clear_to_grad, cond_sb_none, always_bars],
    );
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);

    // Count `.nv-fex` (only cond_ov = 1), `.nv-fey` (clear_to_grad + cond_sb_none + always_bars = 3;
    // NOT unrelated and NOT cond_ov!), and `.nv-sba` (only always_bars = 1).
    assert_eq!(ssr.html.matches("nv-fex").count(), 1, "HTML:\n{}", ssr.html);
    assert_eq!(ssr.html.matches("nv-fey").count(), 3, "HTML:\n{}", ssr.html);
    assert_eq!(ssr.html.matches("nv-sba").count(), 1, "HTML:\n{}", ssr.html);
    assert!(
        NV_BASE_RESET_CSS.contains(":where(:root[data-nv-overlay-scrollbars=\"true\"] .nv-sba){--nv-sb-inline:12px;--nv-sb-block:12px}"),
        "base CSS must scope persistent 12px overlay scrollbar exemption to .nv-sba"
    );

    // `md:overflow-x-auto md:fading-edge-6` must resolve Horizontal (no `--nv-ft`), not Both.
    let cond_ov_rule = ssr
        .style_css
        .split("@media")
        .skip(1)
        .find(|seg| seg.contains("overflow-x:auto;") && seg.contains("--nv-fe:24px;"))
        .expect("expected md:overflow-x-auto md:fading-edge-6 rule");
    assert!(
        cond_ov_rule.contains("--nv-fl") && !cond_ov_rule.contains("--nv-ft"),
        "expected Horizontal-only mask for md:overflow-x-auto md:fading-edge-6:\n{cond_ov_rule}"
    );

    // `hover:fading-edge-none hover:mask-b-from-50%` must explicitly reset sizing/pos/clip.
    let hover_rule = ssr
        .style_css
        .split("{")
        .find(|seg| seg.contains("--nv-fe:0px;"))
        .expect("expected :hover declaration block with --nv-fe:0px");
    assert!(
        hover_rule.contains("--nv-fe:0px;")
            && hover_rule.contains("mask-size:100% 100%;-webkit-mask-size:100% 100%;")
            && hover_rule.contains("mask-position:0 0;-webkit-mask-position:0 0;")
            && hover_rule.contains("mask-clip:border-box;-webkit-mask-clip:border-box;"),
        "expected full mask geometry reset on hover:fading-edge-none + gradient mask:\n{hover_rule}"
    );

    // `md:scrollbar-none` over base fading-edge must re-emit single-layer mask without --nv-sb-inline.
    let sb_none_rule = ssr
        .style_css
        .split("@media")
        .skip(1)
        .find(|seg| seg.contains("scrollbar-width:none;") && seg.contains("--nv-fe:16px;"))
        .expect("expected md:scrollbar-none rule to re-emit fading-edge mask");
    assert!(
        !sb_none_rule.contains("--nv-sb-inline")
            && sb_none_rule.contains("mask-size:100% 100%;-webkit-mask-size:100% 100%;")
            && sb_none_rule.contains("mask-clip:padding-box;-webkit-mask-clip:padding-box;"),
        "md:scrollbar-none must clear scrollbar exemption layers and reset mask geometry:\n{sb_none_rule}"
    );
}

#[test]
fn fading_edge_fallback_math_overlay_proximity_and_scroll_offset_parent() {
    use nativeview_backend_web::css::{compute_fading_edge_alphas, pointer_near_scrollbar_edge};
    use nativeview_backend_web::overlay_anchor::offset_parent_local_pos;

    // 1. P0 #2: `position: absolute` inside scrolled LTR/RTL offsetParent yields zero drift.
    // LTR: op at x=10, clientLeft=3, scrollLeft=100, target at viewport x=75 -> local left = 162.
    assert_eq!(offset_parent_local_pos(75.0, 20.0, 10.0, 5.0, 3.0, 2.0, 100.0, 40.0), (162.0, 53.0));
    // RTL: op at x=10, clientLeft=3, scrollLeft=-100, target at viewport x=35 -> local left = -78.
    assert_eq!(offset_parent_local_pos(35.0, 10.0, 10.0, 5.0, 3.0, 2.0, -100.0, 0.0), (-78.0, 3.0));

    // 2. P1 #5: Firefox/Safari<26 fallback alphas match pixel-bounded ramp in LTR and RTL.
    // Non-overflowing -> crisp (1, 1).
    assert_eq!(compute_fading_edge_alphas(0.0, 100.0, 100.0, 24.0, false), (1.0, 1.0));
    assert_eq!(compute_fading_edge_alphas(0.0, 100.0, 100.0, 0.0, false), (1.0, 1.0));
    // LTR long feed (max_scroll = 1900, fade = 24).
    assert_eq!(compute_fading_edge_alphas(0.0, 2000.0, 100.0, 24.0, false), (1.0, 0.0));
    assert_eq!(compute_fading_edge_alphas(12.0, 2000.0, 100.0, 24.0, false), (0.5, 0.0));
    assert_eq!(compute_fading_edge_alphas(24.0, 2000.0, 100.0, 24.0, false), (0.0, 0.0));
    assert_eq!(compute_fading_edge_alphas(1000.0, 2000.0, 100.0, 24.0, false), (0.0, 0.0));
    assert_eq!(compute_fading_edge_alphas(1888.0, 2000.0, 100.0, 24.0, false), (0.0, 0.5));
    assert_eq!(compute_fading_edge_alphas(1900.0, 2000.0, 100.0, 24.0, false), (0.0, 1.0));
    // RTL horizontal scroller (scrollLeft in [-400, 0], fade = 24):
    // scrollLeft=0 (physical right start) -> start=1 (crisp right), end=0 (faded left).
    assert_eq!(compute_fading_edge_alphas(0.0, 500.0, 100.0, 24.0, true), (1.0, 0.0));
    assert_eq!(compute_fading_edge_alphas(-12.0, 500.0, 100.0, 24.0, true), (0.5, 0.0));
    assert_eq!(compute_fading_edge_alphas(-200.0, 500.0, 100.0, 24.0, true), (0.0, 0.0));
    assert_eq!(compute_fading_edge_alphas(-388.0, 500.0, 100.0, 24.0, true), (0.0, 0.5));
    // scrollLeft=-400 (physical left end) -> start=0 (faded right), end=1 (crisp left).
    assert_eq!(compute_fading_edge_alphas(-400.0, 500.0, 100.0, 24.0, true), (0.0, 1.0));
    // Short overflow (max_scroll = 20 < fade = 24) ramps proportionally.
    let (s0, e0) = compute_fading_edge_alphas(0.0, 120.0, 100.0, 24.0, false);
    assert_eq!(s0, 1.0);
    assert!((e0 - (1.0 - 20.0 / 24.0)).abs() < 1e-5, "e0={e0}");

    // 3. P1 #6: Overlay scrollbar hover proximity respects LTR/RTL edge side.
    assert_eq!(pointer_near_scrollbar_edge(100.0, 50.0, 200.0, 100.0, true, true, false), (false, false));
    assert_eq!(pointer_near_scrollbar_edge(192.0, 50.0, 200.0, 100.0, true, false, false), (true, false));
    assert_eq!(pointer_near_scrollbar_edge(8.0, 50.0, 200.0, 100.0, true, false, false), (false, false));
    assert_eq!(pointer_near_scrollbar_edge(8.0, 50.0, 200.0, 100.0, true, false, true), (true, false));
    assert_eq!(pointer_near_scrollbar_edge(100.0, 92.0, 200.0, 100.0, false, true, false), (false, true));
}
