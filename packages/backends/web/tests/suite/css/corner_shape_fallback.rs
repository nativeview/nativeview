//! Browsers without `corner-shape`: every non-round corner (authored `border_shape` or a scalar
//! `CornerCurve::Continuous` radius) takes the `clip-path` + vector-overlay fallback, and the
//! `@supports` upgrade drops it exactly where `WebCaps` reports native support.

use nativeview_backend_web::css::box_shape::{
    BoxShapeWebTier, classify_box_shape_web, native_border_supports_condition,
    needs_wasm_box_shape_overlay, node_border_shape, web_corner_curves,
};
use nativeview_backend_web::{WebBackend, WebCap, WebCaps, write_css_border_shape, write_css_clip_shape};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, Rgba, ValidatedWords};
use nativeview_tables::tables::{CornerCurve, Layout, Visual, register_core_tables};
use nativeview_tables::{BoxShape, BoxShapeRes, BoxShapeView, CornerKind, CornerSpec};

fn words(shape: BoxShape) -> Vec<u32> {
    let mut w = Vec::new();
    assert!(BoxShapeRes(shape).write_words(&mut w));
    w
}

fn view(w: &[u32]) -> BoxShapeView<'_> {
    BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(w).expect("valid shape"))
}

#[test]
fn every_non_round_corner_kind_is_hybrid_with_one_supports_condition() {
    let cases = [
        (CornerKind::Squircle, WebCap::CornerShapeSquircle, "squircle"),
        (CornerKind::Bevel, WebCap::CornerShape, "bevel"),
        (CornerKind::Scoop, WebCap::CornerShape, "scoop"),
        (CornerKind::Notch, WebCap::CornerShape, "notch"),
        (CornerKind::Superellipse(3.0), WebCap::CornerShape, "superellipse(3)"),
        (CornerKind::Superellipse(1e9), WebCap::CornerShape, "square"),
        (CornerKind::Smooth(1.0), WebCap::CornerShapeSquircle, "squircle"),
    ];
    for (kind, cap, keyword) in cases {
        let w = words(BoxShape::Rect { corners: [CornerSpec::new(16.0, kind); 4] });
        let v = view(&w);
        assert_eq!(classify_box_shape_web(v), BoxShapeWebTier::CustomHybrid, "{kind:?}");
        assert_eq!(native_border_supports_condition(v), Some(cap), "{kind:?}");
        // The runtime overlay runs exactly where the static `@supports` upgrade does not apply.
        let caps_with = WebCaps::NONE.with(cap);
        assert!(!needs_wasm_box_shape_overlay(v, |c| caps_with.has(c)), "{kind:?} supported");
        assert!(needs_wasm_box_shape_overlay(v, |c| WebCaps::NONE.has(c)), "{kind:?} unsupported");
        let mut css = String::new();
        write_css_border_shape(v, &mut css);
        assert_eq!(css, format!("border-radius:16px;corner-shape:{keyword};"), "{kind:?}");
    }
    // A G2 blend between round and squircle is the superellipse between the two keywords.
    let w = words(BoxShape::Rect { corners: [CornerSpec::smooth(16.0, 0.5); 4] });
    let mut css = String::new();
    write_css_border_shape(view(&w), &mut css);
    assert_eq!(css, "border-radius:16px;corner-shape:superellipse(1.436);");
    assert_eq!(native_border_supports_condition(view(&w)), Some(WebCap::CornerShape));
    // Round corners stay on the CSS-only fast path with no fallback.
    let w = words(BoxShape::Rect { corners: [CornerSpec::round(16.0); 4] });
    assert_eq!(classify_box_shape_web(view(&w)), BoxShapeWebTier::NativeCssOnly);
    assert_eq!(native_border_supports_condition(view(&w)), None);
}

#[test]
fn fallback_clip_draws_the_superellipse_the_browser_would_paint() {
    // `squircle` falls back to `superellipse(2)` (not the native G2 curve), so browsers with and
    // without `corner-shape` show the same corner.
    let sq = words(BoxShape::squircle(20.0));
    let se = words(BoxShape::Rect { corners: [CornerSpec::superellipse(20.0, 2.0); 4] });
    let (mut a, mut b) = (String::new(), String::new());
    assert!(write_css_clip_shape(view(&sq), &mut a));
    assert!(write_css_clip_shape(view(&se), &mut b));
    assert_eq!(a, b);
    assert_eq!(a.matches("curve to").count(), 8, "two cubics per corner: {a}");
    // The overlay's pixel path maps G2 corners the same way.
    let g2 = BoxShape::Rect { corners: [CornerSpec::squircle(20.0), CornerSpec::smooth(8.0, 0.5), CornerSpec::bevel(4.0), CornerSpec::round(2.0)] };
    let BoxShape::Rect { corners } = web_corner_curves(g2) else { panic!("rect") };
    assert_eq!(corners[0].kind, CornerKind::Superellipse(2.0));
    assert!(matches!(corners[1].kind, CornerKind::Superellipse(k) if (k - 1.436).abs() < 1e-3));
    assert_eq!((corners[2].kind, corners[3].kind), (CornerKind::Bevel, CornerKind::Round));
    // Every kind and radius emits the same commands (4 edges, 2 cubics per corner), so CSS can
    // interpolate `clip-path` between any two corner shapes; a notch runs through the inner corner.
    let notch = words(BoxShape::Rect { corners: [CornerSpec::notch(6.0); 4] });
    let sharp = words(BoxShape::Rect { corners: [CornerSpec::round(0.0), CornerSpec::bevel(3.0), CornerSpec::scoop(9.0), CornerSpec::superellipse(4.0, 7.0)] });
    let (mut n, mut m) = (String::new(), String::new());
    write_css_clip_shape(view(&notch), &mut n);
    write_css_clip_shape(view(&sharp), &mut m);
    let commands = |s: &str| s.split(", ").filter_map(|c| c.split(' ').next().map(str::to_owned)).collect::<Vec<_>>();
    assert_eq!(commands(&n), commands(&m), "{n}\n{m}");
    assert_eq!(n.matches("curve to").count(), 8);
    assert!(n.contains("curve to calc(100% - 6px) 6px with"), "{n}");
}

fn ssr_css(build: impl FnOnce(&mut nativeview_store::Transaction<'_>) -> Vec<NodeId>) -> String {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let kids = build(&mut tx);
    tx.set_children(NodeId::ROOT, &kids);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    web.render_ssr(&store).style_css
}

#[test]
fn scalar_continuous_radius_takes_the_squircle_fallback() {
    let css = ssr_css(|tx| {
        let card = tx.create();
        tx.edit::<Layout>(card).width(Length::points(120.0)).height(Length::points(80.0));
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(240, 240, 255))
            .border_width(2.0)
            .border_color(Rgba::rgb(10, 20, 30))
            .border_radius(24.0)
            .corner_curve(CornerCurve::Continuous);
        let round = tx.create();
        tx.edit::<Visual>(round).border_radius(24.0);
        vec![card, round]
    });
    // Transparent rectangular border + color var, Apple G2-matched `superellipse(1.7)` clip &
    // scaled `border-radius`, and the `@supports (corner-shape:scoop)` upgrade restoring the
    // border and dropping the clip.
    assert!(css.contains("border:2px solid var(--nv-bs-eff-bc,transparent);--nv-bs-bc:#0a141e;position:relative;clip-path:var(--nv-bs-eff-clip,shape(from 36.688px 0px"), "{css}");
    assert!(css.contains("border-radius:36.688px;corner-shape:superellipse(1.7);}"), "{css}");
    assert!(css.contains("@supports (corner-shape:scoop){") && css.contains("{--nv-bs-eff-bc:var(--nv-bs-bc);--nv-bs-eff-clip:none;}"), "{css}");
    // Without `corner-shape` the clip is the shape: the background must not be rounded inside the
    // continuous corner.
    assert!(css.contains("@supports not (corner-shape:scoop){") && css.contains("{border-radius:0px;}"), "{css}");
    // Circular corners keep the plain CSS border radius.
    assert!(css.contains("{border-radius:24px;}"), "{css}");
}

#[test]
fn scalar_squircle_view_matches_the_authored_uniform_squircle() {
    use nativeview_engine::shape::squircle::CONTINUOUS_CORNER_EXTENSION;

    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let (a, zero, circ) = (tx.create(), tx.create(), tx.create());
    tx.edit::<Visual>(a).border_radius(12.0).corner_curve(CornerCurve::Continuous);
    tx.edit::<Visual>(zero).corner_curve(CornerCurve::Continuous);
    tx.edit::<Visual>(circ).border_radius(12.0);
    tx.set_children(NodeId::ROOT, &[a, zero, circ]);
    tx.commit_into(&mut ChangeSet::default());
    let shape_of = |id| node_border_shape(&store, store.try_row::<Visual>(id).unwrap()).map(BoxShapeView::to_owned);
    assert_eq!(
        shape_of(a),
        Some(BoxShape::Rect {
            corners: [CornerSpec::superellipse(12.0 * CONTINUOUS_CORNER_EXTENSION, 1.7); 4]
        })
    );
    assert_eq!(shape_of(zero), None, "no radius, no shape");
    assert_eq!(shape_of(circ), None, "circular radius stays on border-radius");
}

#[test]
fn continuous_icon_tile_emits_apple_g2_and_finite_circle_collapses_to_round() {
    let tile_css = ssr_css(|tx| {
        let tile = tx.create();
        tx.edit::<Layout>(tile).width(Length::points(48.0)).height(Length::points(48.0));
        tx.edit::<Visual>(tile)
            .border_radius(13.92)
            .corner_curve(CornerCurve::Continuous);
        vec![tile]
    });
    assert!(
        tile_css.contains("border-radius:21.279px;corner-shape:superellipse(1.7);"),
        "48x48 IconTile r=13.92 must emit exact Apple G2 continuous superellipse:\n{tile_css}"
    );

    let circle_css = ssr_css(|tx| {
        let circle = tx.create();
        tx.edit::<Layout>(circle).width(Length::points(44.0)).height(Length::points(44.0));
        tx.edit::<Visual>(circle)
            .border_radius(22.0)
            .corner_curve(CornerCurve::Continuous);
        vec![circle]
    });
    assert!(
        circle_css.contains("border-radius:22px;"),
        "44x44 finite circle r=22 must keep border-radius:22px:\n{circle_css}"
    );
    assert!(
        !circle_css.contains("corner-shape:"),
        "44x44 finite circle r=22 must collapse to pure border-radius without corner-shape:\n{circle_css}"
    );
}

#[test]
fn continuous_partial_patches_collapse_pills_and_circles_to_round() {
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;
    use nativeview_tables::{RowPatch, StylePatchExt};

    // 1. Existing continuous card patched to BORDER_RADIUS = 999.0 -> collapses to round.
    let cont_to_pill_css = ssr_css(|tx| {
        let n = tx.create();
        tx.edit::<Visual>(n)
            .border_radius(16.0)
            .corner_curve(CornerCurve::Continuous);
        let p_pill = RowPatch::new().radius(999.0);
        tx.edit::<Responsive>(n)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, p_pill)])));
        vec![n]
    });
    assert!(
        cont_to_pill_css.contains(":where(:hover){border-radius:999px;corner-shape:round;}"),
        "patching BORDER_RADIUS=999 on continuous node must collapse cleanly without duplicate border-radius:\n{cont_to_pill_css}"
    );

    // 2. Existing 999.0 circular pill patched with CORNER_CURVE = Continuous -> stays round.
    let pill_to_cont_css = ssr_css(|tx| {
        let n = tx.create();
        tx.edit::<Visual>(n).border_radius(999.0);
        let mut p_cont = RowPatch::new();
        p_cont.set(Visual::CORNER_CURVE, CornerCurve::Continuous);
        tx.edit::<Responsive>(n)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, p_cont)])));
        vec![n]
    });
    assert!(
        pill_to_cont_css.contains(":where(:hover){corner-shape:round;}"),
        "patching CORNER_CURVE=Continuous on 999px pill node must emit corner-shape:round:\n{pill_to_cont_css}"
    );

    // 3. Existing 44x44 r=22.0 circular button patched with CORNER_CURVE = Continuous -> stays round.
    let circle_to_cont_css = ssr_css(|tx| {
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(44.0)).height(Length::points(44.0));
        tx.edit::<Visual>(n).border_radius(22.0);
        let mut p_cont = RowPatch::new();
        p_cont.set(Visual::CORNER_CURVE, CornerCurve::Continuous);
        tx.edit::<Responsive>(n)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, p_cont)])));
        vec![n]
    });
    assert!(
        circle_to_cont_css.contains(":where(:hover){corner-shape:round;}"),
        "patching CORNER_CURVE=Continuous on 44x44 r=22 circle node must emit corner-shape:round:\n{circle_to_cont_css}"
    );
}
