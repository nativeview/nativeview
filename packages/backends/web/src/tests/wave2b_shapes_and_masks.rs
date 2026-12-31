//! Wave 2B unit tests: `MaskImageKind::Cutout` dual fast path, custom `DashPattern` routing,
//! `CornerRadiusMode::Concentric` CSS var SSR emission & non-circular chrome hooks, and
//! Safari/Firefox squircle inset shadow `@supports not` suppression.

use nativeview_abi::ColorRgba;
use nativeview_store::{FlatResource, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    register_core_tables, BorderStyle, BoxBorders, BoxShadow, BoxShadows, CornerCurve,
    CornerRadiusMode, CornerShapeKind, DashPattern, Layout, MaskImage, MaskImageRes, MaskMode,
    Position, Responsive, Visual,
};
use nativeview_tables::{BoxShape, CornerSpec, DimCoord, RowPatch, StylePatchExt};

use crate::css::values::mask_cutout::cutout_needs_wasm_mask;
use crate::css::write_store_node_css;
use crate::stylesheet::resolve_store_node_style;
use crate::table_system::WebTableRegistry;

fn node_css(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    write_store_node_css(store, id, false, &mut out);
    out
}

#[test]
fn cutout_circle_and_ellipse_emit_pure_css_radial_gradients() {
    register_core_tables();
    let mut store = NodeStore::new();
    let (single_id, clipped_id, multi_id, ellipse_id, zero_ell_id, neg_ell_id) = {
        let mut tx = store.tx();
        let single_id = tx.create();
        let clipped_id = tx.create();
        let multi_id = tx.create();
        let ellipse_id = tx.create();
        let zero_ell_id = tx.create();
        let neg_ell_id = tx.create();
        tx.set_children(
            NodeId::ROOT,
            &[single_id, clipped_id, multi_id, ellipse_id, zero_ell_id, neg_ell_id],
        );

        let avatar_hole =
            BoxShape::circle(DimCoord::pct(124.0), DimCoord::pct(50.0), DimCoord::px(22.0));
        let m_single = MaskImageRes(MaskImage::cutout_one(avatar_hole.clone()));
        tx.edit::<Visual>(single_id).mask_image(Some(&m_single));

        let m_clipped = MaskImageRes(MaskImage::cutout_clipped([avatar_hole.clone()]));
        tx.edit::<Visual>(clipped_id).mask_image(Some(&m_clipped));

        let badge_hole = BoxShape::circle(
            DimCoord::pct(100.0) - DimCoord::px(4.0),
            DimCoord::px(4.0),
            DimCoord::px(10.0),
        );
        let m_multi = MaskImageRes(MaskImage::cutout([avatar_hole, badge_hole]));
        tx.edit::<Visual>(multi_id).mask_image(Some(&m_multi));

        let ell = BoxShape::Ellipse {
            cx: DimCoord::pct(50.0),
            cy: DimCoord::pct(50.0),
            rx: DimCoord::new(0.4, 2.0),
            ry: DimCoord::px(14.0),
        };
        let m_ell = MaskImageRes(MaskImage::cutout_one(ell));
        tx.edit::<Visual>(ellipse_id).mask_image(Some(&m_ell));

        let zero_ell = BoxShape::Ellipse {
            cx: DimCoord::pct(50.0),
            cy: DimCoord::pct(50.0),
            rx: DimCoord::px(0.0),
            ry: DimCoord::px(14.0),
        };
        let m_zero = MaskImageRes(MaskImage::cutout_one(zero_ell));
        tx.edit::<Visual>(zero_ell_id).mask_image(Some(&m_zero));

        let neg_ell = BoxShape::Ellipse {
            cx: DimCoord::pct(50.0),
            cy: DimCoord::pct(50.0),
            rx: DimCoord::px(-5.0),
            ry: DimCoord::px(14.0),
        };
        let m_neg = MaskImageRes(MaskImage::cutout_one(neg_ell));
        tx.edit::<Visual>(neg_ell_id).mask_image(Some(&m_neg));
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (single_id, clipped_id, multi_id, ellipse_id, zero_ell_id, neg_ell_id)
    };

    // Single off-box circle cutout (`clip_to_box == false`): pure CSS, zero WASM needed, with
    // non-repeating 128px padded matte and exact padded-box center mapping.
    let single_css = node_css(&store, single_id);
    assert!(
        single_css.contains(
            "mask-image:radial-gradient(circle at calc(124% - 189.44px) 50%,transparent max(0px,calc(22px - 0.25px)),#000 calc(22px + 0.25px));"
        ),
        "single circle cutout css: {single_css}"
    );
    assert!(
        single_css.contains("-webkit-mask-image:radial-gradient(circle at calc(124% - 189.44px) 50%,"),
        "{single_css}"
    );
    assert!(
        single_css.contains(
            "mask-size:calc(100% + 256px) calc(100% + 256px);-webkit-mask-size:calc(100% + 256px) calc(100% + 256px);"
        ),
        "{single_css}"
    );
    assert!(
        single_css.contains("mask-position:-128px -128px;-webkit-mask-position:-128px -128px;"),
        "{single_css}"
    );
    assert!(
        single_css.contains("mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;"),
        "{single_css}"
    );
    assert!(single_css.contains("mask-clip:no-clip;"), "{single_css}");
    assert!(!single_css.contains("mask-composite:intersect"), "{single_css}");
    let single_rid = store.try_row::<Visual>(single_id).expect("vis").mask_image();
    assert!(!cutout_needs_wasm_mask(
        &store.resource::<MaskImageRes>(single_rid).expect("mask")
    ));

    // `clip_to_box == true` keeps unshifted box-aligned gradients and omits padded matte/no-clip.
    let clipped_css = node_css(&store, clipped_id);
    assert!(
        clipped_css.contains(
            "mask-image:radial-gradient(circle at 124% 50%,transparent max(0px,calc(22px - 0.25px)),#000 calc(22px + 0.25px));"
        ),
        "clipped circle cutout must keep unshifted box-aligned center: {clipped_css}"
    );
    assert!(!clipped_css.contains("calc(100% + 256px)"), "{clipped_css}");
    assert!(!clipped_css.contains("-128px -128px"), "{clipped_css}");
    assert!(!clipped_css.contains("mask-clip:no-clip"), "{clipped_css}");

    // Multi-shape cutout emits comma-separated layers + De Morgan `mask-composite:intersect`.
    let multi_css = node_css(&store, multi_id);
    assert!(multi_css.contains("radial-gradient(circle at calc(124% - 189.44px) 50%,"), "{multi_css}");
    assert!(multi_css.contains("radial-gradient(circle at calc(100% - 132px) 132px,"), "{multi_css}");
    assert!(multi_css.contains("mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;"), "{multi_css}");
    assert!(
        multi_css.contains("mask-composite:intersect;-webkit-mask-composite:source-in;"),
        "{multi_css}"
    );

    // Ellipse cutout supports mixed `calc(...)` radii purely in CSS (compensated for padded matte).
    let ell_css = node_css(&store, ellipse_id);
    assert!(
        ell_css.contains(
            "radial-gradient(ellipse max(0px,calc(40% - 100.4px)) 14px at 50% 50%,transparent max(0px,calc(100% - 0.25px)),#000 calc(100% + 0.25px))"
        ),
        "{ell_css}"
    );
    assert!(ell_css.contains("mask-repeat:no-repeat;"), "{ell_css}");
    let ell_rid = store.try_row::<Visual>(ellipse_id).expect("vis").mask_image();
    assert!(!cutout_needs_wasm_mask(
        &store.resource::<MaskImageRes>(ell_rid).expect("mask")
    ));

    // Zero px radius on Ellipse resolves to an opaque no-op layer rather than invalid gradient.
    let zero_css = node_css(&store, zero_ell_id);
    assert!(zero_css.contains("mask-image:linear-gradient(#000 0 0);"), "{zero_css}");
    assert!(!zero_css.contains("radial-gradient(ellipse"), "{zero_css}");

    // Negative px radius on Ellipse is rejected by BoxShapeRes validation and never emits a gradient.
    assert!(store.try_row::<Visual>(neg_ell_id).expect("vis").mask_image().is_none());
    let neg_css = node_css(&store, neg_ell_id);
    assert!(!neg_css.contains("radial-gradient(ellipse"), "{neg_css}");
}

#[test]
fn cutout_fast_path_unclipped_px_center_and_mixed_svg_layers_never_repeat() {
    register_core_tables();
    let mut store = NodeStore::new();
    let (px_unclipped, px_clipped, mixed_unclipped) = {
        let mut tx = store.tx();
        let px_unclipped = tx.create();
        let px_clipped = tx.create();
        let mixed_unclipped = tx.create();
        tx.set_children(NodeId::ROOT, &[px_unclipped, px_clipped, mixed_unclipped]);

        let px_circle = BoxShape::circle(DimCoord::px(4.0), DimCoord::px(8.0), DimCoord::px(6.0));
        let m_unclipped = MaskImageRes(MaskImage::cutout_one(px_circle.clone()));
        tx.edit::<Visual>(px_unclipped).mask_image(Some(&m_unclipped));

        let m_clipped = MaskImageRes(MaskImage::cutout_clipped([px_circle.clone()]));
        tx.edit::<Visual>(px_clipped).mask_image(Some(&m_clipped));

        let pct_inset = BoxShape::Inset {
            top: DimCoord::pct(10.0),
            right: DimCoord::pct(10.0),
            bottom: DimCoord::pct(60.0),
            left: DimCoord::pct(50.0),
            corners: [CornerSpec::SQUARE; 4],
        };
        let m_mixed = MaskImageRes(MaskImage::cutout([pct_inset, px_circle]));
        tx.edit::<Visual>(mixed_unclipped).mask_image(Some(&m_mixed));
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (px_unclipped, px_clipped, mixed_unclipped)
    };

    let u_css = node_css(&store, px_unclipped);
    assert!(u_css.contains("radial-gradient(circle at 132px 136px,"), "{u_css}");
    assert!(u_css.contains("mask-size:calc(100% + 256px) calc(100% + 256px);"), "{u_css}");
    assert!(u_css.contains("mask-position:-128px -128px;"), "{u_css}");
    assert!(u_css.contains("mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;"), "{u_css}");

    let c_css = node_css(&store, px_clipped);
    assert!(c_css.contains("radial-gradient(circle at 4px 8px,"), "{c_css}");
    assert!(!c_css.contains("calc(100% + 256px)"), "{c_css}");
    assert!(!c_css.contains("-128px -128px"), "{c_css}");

    let m_css = node_css(&store, mixed_unclipped);
    assert!(m_css.contains("mask-size:300% 300%,calc(100% + 256px) calc(100% + 256px);"), "{m_css}");
    assert!(m_css.contains("mask-position:50% 50%,-128px -128px;"), "{m_css}");
    assert!(m_css.contains("mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;"), "{m_css}");
    assert!(!m_css.contains("repeat,"), "must never tile mixed cutout layers: {m_css}");
}

#[test]
fn cutout_inset_shapes_support_ssr_percent_svg_and_flag_wasm_for_px_shapes() {
    register_core_tables();
    let mut store = NodeStore::new();
    let (pct_unclipped_id, pct_clipped_id, px_id) = {
        let mut tx = store.tx();
        let pct_unclipped_id = tx.create();
        let pct_clipped_id = tx.create();
        let px_id = tx.create();
        tx.set_children(NodeId::ROOT, &[pct_unclipped_id, pct_clipped_id, px_id]);

        let pct_inset = BoxShape::Inset {
            top: DimCoord::pct(10.0),
            right: DimCoord::pct(10.0),
            bottom: DimCoord::pct(60.0),
            left: DimCoord::pct(50.0),
            corners: [CornerSpec::SQUARE; 4],
        };
        let m_unclipped = MaskImageRes(MaskImage::cutout_one(pct_inset.clone()));
        tx.edit::<Visual>(pct_unclipped_id).mask_image(Some(&m_unclipped));

        let m_clipped = MaskImageRes(MaskImage::cutout_clipped([pct_inset]));
        tx.edit::<Visual>(pct_clipped_id).mask_image(Some(&m_clipped));

        let stadium_pill = BoxShape::Inset {
            top: DimCoord::px(-2.0),
            right: DimCoord::px(-2.0),
            bottom: DimCoord::pct(60.0),
            left: DimCoord::pct(55.0),
            corners: [CornerSpec::round(999.0); 4],
        };
        let m_px = MaskImageRes(MaskImage::cutout_one(stadium_pill));
        tx.edit::<Visual>(px_id).mask_image(Some(&m_px));
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (pct_unclipped_id, pct_clipped_id, px_id)
    };

    // Unclipped (`!clip_to_box`) pads the SVG viewBox to [-100, -100, 300, 300] so outer rings/shadows
    // outside [0, 100] are never clipped away.
    let unclipped_css = node_css(&store, pct_unclipped_id);
    assert!(unclipped_css.contains("url(\"data:image/svg+xml,"), "{unclipped_css}");
    assert!(
        unclipped_css.contains("viewBox='-100 -100 300 300' preserveAspectRatio='none'"),
        "{unclipped_css}"
    );
    assert!(unclipped_css.contains("fill-rule='evenodd'"), "{unclipped_css}");
    assert!(
        !unclipped_css.contains("<mask") && !unclipped_css.contains("%3Cmask"),
        "no global mask ids: {unclipped_css}"
    );
    assert!(unclipped_css.contains("mask-size:300% 300%;"), "{unclipped_css}");
    assert!(unclipped_css.contains("mask-position:50% 50%;"), "{unclipped_css}");
    assert!(unclipped_css.contains("mask-clip:no-clip;"), "{unclipped_css}");

    // Clipped (`clip_to_box: true`) uses an exact [0, 0, 100, 100] viewBox and 100% mask-size.
    let clipped_css = node_css(&store, pct_clipped_id);
    assert!(
        clipped_css.contains("viewBox='0 0 100 100' preserveAspectRatio='none'"),
        "{clipped_css}"
    );
    assert!(clipped_css.contains("mask-size:100% 100%;"), "{clipped_css}");
    assert!(!clipped_css.contains("mask-clip:no-clip"), "{clipped_css}");

    let px_rid = store.try_row::<Visual>(px_id).expect("vis").mask_image();
    assert!(cutout_needs_wasm_mask(
        &store.resource::<MaskImageRes>(px_rid).expect("mask")
    ));
    // Px-dependent cutout emits no broken mask in SSR (WASM hydrates exact pixel `data:` URI).
    let px_css = node_css(&store, px_id);
    assert!(!px_css.contains("mask-image:"), "{px_css}");
}

#[test]
fn cutout_state_patch_over_luminance_mask_resets_mask_mode_to_alpha() {
    register_core_tables();
    let mut store = NodeStore::new();
    let node_id = {
        let mut tx = store.tx();
        let node_id = tx.create();
        tx.set_children(NodeId::ROOT, &[node_id]);

        let base_mask = MaskImageRes(
            MaskImage::linear(
                180.0,
                vec![
                    GradientStop::new(0.0, ColorRgba::WHITE),
                    GradientStop::new(1.0, ColorRgba::TRANSPARENT),
                ],
            )
            .with_mode(MaskMode::Luminance),
        );
        tx.edit::<Visual>(node_id).mask_image(Some(&base_mask));

        let hover_cutout = MaskImageRes(MaskImage::cutout_one(BoxShape::circle(
            DimCoord::pct(50.0),
            DimCoord::pct(50.0),
            DimCoord::px(12.0),
        )));
        tx.with_temp_resources(|scope| {
            let rid = scope.intern(&hover_cutout);
            let mut hover_patch = RowPatch::new();
            hover_patch.set_res_id(Visual::MASK_IMAGE, rid);
            let rules = StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                hover_patch,
            )]);
            scope.tx().edit::<Responsive>(node_id).style_rules(Some(&rules));
        });
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        node_id
    };

    let base_css = node_css(&store, node_id);
    assert!(base_css.contains("mask-mode:luminance;"), "{base_css}");

    let reg = WebTableRegistry::default();
    let resolved = resolve_store_node_style(&store, node_id, &reg, true, |_| false);
    assert!(
        resolved
            .style_rules
            .iter()
            .any(|r| r.css_rule.contains("radial-gradient(circle at 50% 50%,")
                && r.css_rule.contains("mask-mode:alpha;")),
        "hover Cutout patch over Luminance base must emit mask-mode:alpha: {:?}",
        resolved.style_rules
    );
}

#[test]
fn custom_dash_pattern_routes_through_svg_border_var_and_preserves_patched_radius() {
    register_core_tables();
    let mut store = NodeStore::new();
    let (plain_id, squircle_id, per_side_id) = {
        let mut tx = store.tx();
        let plain_id = tx.create();
        let squircle_id = tx.create();
        let per_side_id = tx.create();
        tx.set_children(NodeId::ROOT, &[plain_id, squircle_id, per_side_id]);

        let mut bb = BoxBorders::EMPTY;
        bb.set_dash(DashPattern::rounded_even(6.0, 5.5));

        tx.edit::<Visual>(plain_id)
            .border_width(2.0)
            .border_style(BorderStyle::Dashed)
            .border_color(Rgba::new(0x11, 0x22, 0x33, 0xff))
            .border_radius(9999.0)
            .box_borders(Some(&bb));

        // Hover state rule recoloring border AND changing radius on a plain custom-dash node must
        // target `--nv-bs-bc` (never concrete `border-color:`) while STILL emitting `border-radius`.
        let hover_patch = RowPatch::new()
            .border_color(ColorRgba::rgba(0xaa, 0xbb, 0xcc, 0xff))
            .radius(12.0);
        let rules = StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, hover_patch)]);
        tx.edit::<Responsive>(plain_id).style_rules(Some(&rules));

        tx.edit::<Visual>(squircle_id)
            .border_width(2.0)
            .border_style(BorderStyle::Dashed)
            .border_color(Rgba::new(0x44, 0x55, 0x66, 0xff))
            .border_radius(16.0)
            .corner_curve(CornerCurve::Continuous)
            .box_borders(Some(&bb));

        // Per-side BoxBorders + DashPattern with scalar `border_width == 0`: must still suppress
        // concrete `border-*-color:` and publish `--nv-bs-bc` + `position:relative`.
        let mut per_side_bb = BoxBorders::EMPTY;
        per_side_bb.widths = [2.0; 4];
        per_side_bb.styles = [BorderStyle::Dashed; 4];
        per_side_bb.colors = [Rgba::new(0x12, 0x34, 0x56, 0xff); 4];
        per_side_bb.side_width_mask = nativeview_tables::tables::BorderSideMask::ALL;
        per_side_bb.side_style_mask = nativeview_tables::tables::BorderSideMask::ALL;
        per_side_bb.side_color_mask = nativeview_tables::tables::BorderSideMask::ALL;
        per_side_bb.set_dash(DashPattern::rounded_even(6.0, 5.5));
        tx.edit::<Visual>(per_side_id).box_borders(Some(&per_side_bb));

        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (plain_id, squircle_id, per_side_id)
    };

    let reg = WebTableRegistry::default();
    let plain_css = node_css(&store, plain_id);
    assert!(plain_css.contains("border:2px dashed transparent;"), "{plain_css}");
    assert!(plain_css.contains("--nv-bs-bc:#112233;"), "{plain_css}");
    assert!(plain_css.contains("position:relative;"), "{plain_css}");

    let plain_resolved = resolve_store_node_style(&store, plain_id, &reg, true, |_| false);
    assert!(
        plain_resolved.style_rules.iter().any(|r| {
            r.css_rule.contains("--nv-bs-bc:#aabbcc;")
                && r.css_rule.contains("border-radius:12px;")
                && !r.css_rule.contains("border-color:")
        }),
        "hover patch should update --nv-bs-bc AND keep border-radius without concrete border-color: {:?}",
        plain_resolved.style_rules
    );

    // Continuous corner + custom dash must NOT emit `--nv-bs-eff-bc:var(--nv-bs-bc)` or
    // `border-color:var(--nv-bs-bc)` inside `@supports`, otherwise Chrome 139+ would double-paint
    // CSS dashed border over the SVG stroke.
    let sq_resolved = resolve_store_node_style(&store, squircle_id, &reg, true, |_| false);
    for (_, css) in &sq_resolved.class_rules {
        if css.contains("@supports (corner-shape:scoop)") {
            assert!(
                !css.contains("border-color:var(--nv-bs-bc)") && !css.contains("--nv-bs-eff-bc:var(--nv-bs-bc)"),
                "unexpected native border restore: {css}"
            );
        }
    }

    let per_side_css = node_css(&store, per_side_id);
    assert!(per_side_css.contains("border-color:transparent;"), "{per_side_css}");
    assert!(per_side_css.contains("--nv-bs-bc:#123456;"), "{per_side_css}");
    assert!(per_side_css.contains("position:relative;"), "{per_side_css}");
    assert!(!per_side_css.contains("border-top-color:"), "{per_side_css}");
}

#[test]
fn concentric_corner_mode_emits_css_vars_chrome_hooks_and_fallback_calc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let (outer_id, inner_zero_id, inner_min_id, abs_bevel_id) = {
        let mut tx = store.tx();
        let outer_id = tx.create();
        let inner_zero_id = tx.create();
        let inner_min_id = tx.create();
        let abs_bevel_id = tx.create();
        tx.set_children(NodeId::ROOT, &[outer_id]);
        tx.set_children(outer_id, &[inner_zero_id, inner_min_id, abs_bevel_id]);

        tx.edit::<Visual>(outer_id)
            .border_radius(24.0)
            .border_width(2.0)
            .corner_curve(CornerCurve::Continuous);
        tx.edit::<Layout>(outer_id)
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));

        tx.edit::<Visual>(inner_zero_id).corner_radius_mode(CornerRadiusMode::Concentric);

        let inset_shadow = BoxShadows::new([BoxShadow {
            offset_x: 0.0,
            offset_y: 2.0,
            blur_radius: 6.0,
            spread_radius: 0.0,
            color: Rgba::new(0, 0, 0, 80),
            inset: true,
        }]);
        tx.edit::<Visual>(inner_min_id)
            .corner_radius_mode(CornerRadiusMode::Concentric)
            .border_radius(6.0)
            .border_width(2.0)
            .border_color(Rgba::new(0x11, 0x22, 0x33, 0xff))
            .corner_curve(CornerCurve::Continuous)
            .box_shadows(Some(&inset_shadow));
        tx.edit::<Layout>(inner_min_id)
            .margin_top(Length::points(4.0))
            .margin_right(Length::points(4.0))
            .margin_bottom(Length::points(4.0))
            .margin_left(Length::points(4.0));

        // Absolute concentric bevel: must NOT emit `position:relative;` over `position:absolute;`.
        tx.edit::<Layout>(abs_bevel_id).position(Position::Absolute);
        tx.edit::<Visual>(abs_bevel_id)
            .corner_radius_mode(CornerRadiusMode::Concentric)
            .corner_shape(CornerShapeKind::Bevel)
            .border_width(1.0)
            .border_color(Rgba::new(0x22, 0x33, 0x44, 0xff));

        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (outer_id, inner_zero_id, inner_min_id, abs_bevel_id)
    };

    let outer_css = node_css(&store, outer_id);
    assert!(outer_css.contains("--nv-cr-outer:24px;--nv-cr-inset:10px;"), "{outer_css}");

    let zero_css = node_css(&store, inner_zero_id);
    assert!(
        zero_css.contains(
            "border-radius:max(0px,calc(var(--nv-cr-outer,0px) - var(--nv-cr-inset,0px)));"
        ),
        "{zero_css}"
    );

    let min_css = node_css(&store, inner_min_id);
    assert!(
        min_css.contains(
            "border-radius:max(6px,calc(var(--nv-cr-outer,0px) - var(--nv-cr-inset,0px) - 4px));"
        ),
        "{min_css}"
    );
    assert!(min_css.contains("corner-shape:superellipse(1.7);"), "{min_css}");
    assert!(min_css.contains("border:2px solid var(--nv-bs-bc);"), "{min_css}");
    assert!(min_css.contains("--nv-bs-bc:#112233;"), "{min_css}");
    assert!(min_css.contains("position:relative;"), "{min_css}");
    assert!(!min_css.contains("border-radius:6px;"), "must not overwrite concentric calc: {min_css}");

    let reg = WebTableRegistry::default();
    let min_res = resolve_store_node_style(&store, inner_min_id, &reg, true, |_| false);
    let fb = min_res
        .class_rules
        .iter()
        .find(|(_, c)| c.contains("@supports not (corner-shape:scoop)"))
        .map(|(_, c)| c.as_str())
        .expect("missing @supports not (corner-shape:scoop) for concentric continuous corner");
    assert!(fb.contains("border-color:transparent;"), "{fb}");
    assert!(fb.contains("border-radius:0px;"), "{fb}");
    assert!(fb.contains("box-shadow:none;"), "{fb}");

    let abs_css = node_css(&store, abs_bevel_id);
    assert!(abs_css.contains("position:absolute;"), "{abs_css}");
    assert!(!abs_css.contains("position:relative;"), "must not clobber position:absolute: {abs_css}");
    assert!(abs_css.contains("--nv-bs-bc:#223344;"), "{abs_css}");

    // Patching `CornerRadiusMode::Concentric` emits concentric calc in state rules.
    let patch = RowPatch::new()
        .corner_radius_mode(CornerRadiusMode::Concentric)
        .radius(4.0);
    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let view = nativeview_store::RowPatchView::from_words(&words).expect("valid patch");
    let mut patch_css = String::new();
    crate::css::patch::write_row_patch_view_decls(view, Some(&store), &mut patch_css);
    assert!(
        patch_css.contains(
            "border-radius:max(4px,calc(var(--nv-cr-outer,0px) - var(--nv-cr-inset,0px)));"
        ),
        "{patch_css}"
    );
}

#[test]
fn safari_squircle_inset_shadow_suppresses_only_inset_layers_under_supports_not() {
    register_core_tables();
    let mut store = NodeStore::new();
    let (inset_only_id, mixed_id) = {
        let mut tx = store.tx();
        let inset_only_id = tx.create();
        let mixed_id = tx.create();
        tx.set_children(NodeId::ROOT, &[inset_only_id, mixed_id]);

        let inset_shadow = BoxShadow {
            offset_x: 0.0,
            offset_y: 2.0,
            blur_radius: 8.0,
            spread_radius: 0.0,
            color: Rgba::new(0, 0, 0, 80),
            inset: true,
        };
        let outer_shadow = BoxShadow {
            offset_x: 0.0,
            offset_y: 4.0,
            blur_radius: 12.0,
            spread_radius: 0.0,
            color: Rgba::new(0, 0, 0, 60),
            inset: false,
        };
        let sh_inset = BoxShadows::new([inset_shadow]);
        let sh_mixed = BoxShadows::new([outer_shadow, inset_shadow]);

        // Zero border width, inset shadow only: still needs `position:relative;` for SVG chrome.
        tx.edit::<Visual>(inset_only_id)
            .border_radius(20.0)
            .corner_curve(CornerCurve::Continuous)
            .box_shadows(Some(&sh_inset));

        tx.edit::<Visual>(mixed_id)
            .border_radius(20.0)
            .corner_curve(CornerCurve::Continuous)
            .box_shadows(Some(&sh_mixed));
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (inset_only_id, mixed_id)
    };

    let reg = WebTableRegistry::default();
    let inset_css = node_css(&store, inset_only_id);
    assert!(inset_css.contains("position:relative;"), "{inset_css}");

    let inset_res = resolve_store_node_style(&store, inset_only_id, &reg, true, |_| false);
    let fb_inset = inset_res
        .class_rules
        .iter()
        .find(|(_, c)| c.contains("@supports not (corner-shape:scoop)"))
        .map(|(_, c)| c.as_str())
        .expect("missing @supports not rule");
    assert!(fb_inset.contains("border-radius:0px;"), "{fb_inset}");
    assert!(fb_inset.contains("box-shadow:none;"), "{fb_inset}");

    let mixed_res = resolve_store_node_style(&store, mixed_id, &reg, true, |_| false);
    let fb_mixed = mixed_res
        .class_rules
        .iter()
        .find(|(_, c)| c.contains("@supports not (corner-shape:scoop)"))
        .map(|(_, c)| c.as_str())
        .expect("missing @supports not rule for mixed shadows");
    assert!(fb_mixed.contains("border-radius:0px;"), "{fb_mixed}");
    assert!(
        fb_mixed.contains("box-shadow:0 4px 12px "),
        "outer shadow must be preserved: {fb_mixed}"
    );
    assert!(
        !fb_mixed.contains("inset "),
        "inset shadow must be suppressed on fallback: {fb_mixed}"
    );
}

#[test]
fn continuous_pill_sentinel_collapses_to_circular_without_squircle_keyword() {
    register_core_tables();
    let mut store = NodeStore::new();
    let (pill_id, card_id) = {
        let mut tx = store.tx();
        let pill_id = tx.create();
        let card_id = tx.create();
        tx.set_children(NodeId::ROOT, &[pill_id, card_id]);
        tx.edit::<Visual>(pill_id).border_radius(999.0).corner_curve(CornerCurve::Continuous);
        tx.edit::<Visual>(card_id).border_radius(16.0).corner_curve(CornerCurve::Continuous);
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (pill_id, card_id)
    };
    let pill_css = node_css(&store, pill_id);
    assert!(pill_css.contains("border-radius:999px;"), "{pill_css}");
    assert!(!pill_css.contains("corner-shape:"), "pill must collapse to round: {pill_css}");
    let card_css = node_css(&store, card_id);
    assert!(card_css.contains("border-radius:24.459px;corner-shape:superellipse(1.7);"), "{card_css}");
}
