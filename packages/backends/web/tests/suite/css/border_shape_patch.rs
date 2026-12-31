//! Web W2 `border_shape` cascade: `@supports` upgrade specificity, `--nv-bs-bc` border-color
//! plumbing through state/responsive patches, shape resets, and native `border-shape` gating.

use nativeview_backend_web::css::box_shape::native_border_supports_condition;
use nativeview_backend_web::WebCap;
use nativeview_backend_web::{WebBackend, write_css_border_shape, write_css_clip_shape};
use nativeview_engine::shape::{BoxShapeExt, Cutout};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, ResourceId, Rgba, RowPatch, ValidatedWords};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Layout, Position, Responsive, Visual, register_core_tables,
};
use nativeview_tables::{
    BoxShape, BoxShapeRes, Corner, CornerSpec,
    InteractionState, PolyVertex, ShapeCmd, pct, px,
};

fn with_view<R>(shape: BoxShape, f: impl FnOnce(nativeview_tables::BoxShapeView<'_>) -> R) -> R {
    let mut words = Vec::new();
    assert!(BoxShapeRes(shape).write_words(&mut words));
    f(BoxShapeRes::view(ValidatedWords::<BoxShapeRes>::try_new(&words).expect("valid box_shape words")))
}

fn border_shape_css(shape: BoxShape) -> String {
    let mut out = String::new();
    with_view(shape, |v| write_css_border_shape(v, &mut out));
    out
}

/// Builds nodes with `setup`, commits them, and returns the SSR stylesheet.
fn ssr_css(setup: impl FnOnce(&mut nativeview_store::Transaction<'_>) -> Vec<NodeId>) -> String {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let nodes = setup(&mut tx);
    tx.set_children(NodeId::ROOT, &nodes);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("web commit");
    web.render_ssr(&store).style_css
}

fn shaped(tx: &mut nativeview_store::Transaction<'_>, shape: BoxShape, border: Option<Rgba>) -> NodeId {
    let n = tx.create();
    let mut v = tx.edit::<Visual>(n);
    v = v.border_shape(Some(&BoxShapeRes(shape)));
    if let Some(c) = border { let _ = v.border_width(2.0).border_color(c); }
    n
}

/// Attaches a `:hover` rule built from `patch` (resources interned by `build`).
fn hover(tx: &mut nativeview_store::Transaction<'_>, node: NodeId, build: impl FnOnce(&mut nativeview_store::TempResources<'_>, &mut RowPatch)) {
    tx.with_temp_resources(|scope| {
        let mut patch = RowPatch::new();
        build(scope, &mut patch);
        scope.tx().edit::<Responsive>(node).style_rules(Some(&StyleRules::new(vec![
            StyleRule::state(InteractionState::HOVER, patch),
        ])));
    });
}

/// The declarations of the rule whose selector contains `needle`.
fn rule_after<'a>(css: &'a str, needle: &str) -> &'a str {
    assert!(css.contains(needle), "no `{needle}` in:\n{css}");
    let at = css.find(needle).expect("needle present");
    let body = &css[at..];
    let body = &body[..body.find('}').unwrap_or(body.len())];
    &body[body.rfind('{').map_or(0, |i| i + 1)..]
}

#[test]
fn supports_upgrade_doubles_its_class_on_every_shaped_node() {
    let css = ssr_css(|tx| {
        vec![
            shaped(tx, BoxShape::scoop(12.0), Some(Rgba::rgb(220, 38, 38))),
            shaped(tx, BoxShape::bevel(8.0), Some(Rgba::rgb(15, 23, 42))),
            shaped(tx, BoxShape::rect(8.0).cutout(Corner::TopLeft, Cutout::circle(24.0).hug_deg(180.0)), None),
        ]
    });
    let mut upgrades = 0;
    for chunk in css.split("@supports ").skip(1) {
        let sel = &chunk[chunk.find('{').unwrap() + 1..];
        let sel = &sel[..sel.find('{').unwrap()];
        let classes: Vec<&str> = sel.split('.').filter(|c| !c.is_empty()).collect();
        assert_eq!(classes.len(), 2, "doubled selector expected, got `{sel}` in:\n{css}");
        assert_eq!(classes[0], classes[1]);
        upgrades += 1;
    }
    // Scoop and bevel share one `(corner-shape:scoop)` upgrade class and one `not` fallback class
    // (square background under the clip); the heterogeneous cutout has no native equivalent and
    // relies on the WASM overlay.
    assert_eq!(upgrades, 2, "one upgrade and one fallback per distinct condition/decls pair:\n{css}");
    assert!(css.contains("@supports not (corner-shape:scoop){") && css.contains("{border-radius:0px;}"), "{css}");
    // The structural `.n*` rules (single class) appear before and after; specificity decides.
    assert!(css.contains("{--nv-bs-eff-bc:var(--nv-bs-bc);--nv-bs-eff-clip:none;}"), "{css}");
}

#[test]
fn borderless_custom_shape_drops_fallback_clip_under_supports() {
    let css = ssr_css(|tx| vec![shaped(tx, BoxShape::scoop(16.0), None)]);
    assert!(css.contains("clip-path:var(--nv-bs-eff-clip,shape(from 16px 0px"), "fallback clip-path:\n{css}");
    assert_eq!(rule_after(&css, "@supports (corner-shape:scoop)"), "--nv-bs-eff-bc:var(--nv-bs-bc);--nv-bs-eff-clip:none;", "{css}");
    assert!(!css.contains("position:relative"), "borderless shapes need no overlay anchor:\n{css}");

    // An explicit clip_path is never cleared by the upgrade.
    let css = ssr_css(|tx| {
        let n = shaped(tx, BoxShape::scoop(16.0), None);
        let _ = tx.edit::<Visual>(n).clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))));
        vec![n]
    });
    assert_eq!(rule_after(&css, "@supports (corner-shape:scoop)"), "--nv-bs-eff-bc:var(--nv-bs-bc);", "{css}");
}

#[test]
fn native_border_shape_is_omitted_for_heterogeneous_or_smoothed_polygons() {
    let hetero = BoxShape::rect(8.0).cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0));
    assert_eq!(border_shape_css(hetero), "");
    let smoothed = BoxShape::RoundedPolygon(
        [
            PolyVertex::new(px(0.0), px(0.0)).with_radius(8.0).with_smoothing(1.0),
            PolyVertex::new(pct(100.0), px(0.0)).with_radius(8.0).with_smoothing(1.0),
            PolyVertex::new(pct(50.0), pct(100.0)).with_radius(8.0).with_smoothing(1.0),
        ]
        .into(),
    );
    assert_eq!(border_shape_css(smoothed.clone()), "");
    with_view(smoothed, |v| assert_eq!(native_border_supports_condition(v), None));

    let sharp_round = BoxShape::RoundedPolygon(
        [
            PolyVertex::new(px(0.0), px(0.0)).with_radius(6.0),
            PolyVertex::new(pct(100.0), px(0.0)).with_radius(6.0),
            PolyVertex::new(pct(50.0), pct(100.0)).with_radius(6.0),
        ]
        .into(),
    );
    assert_eq!(border_shape_css(sharp_round), "border-shape:polygon(round 6px, 0px 0px, 100% 0px, 50% 100%);");
}

#[test]
fn path_and_non_round_inset_shapes_use_shape_function_gating() {
    let path = BoxShape::path([
        ShapeCmd::MoveTo(px(0.0), px(0.0)),
        ShapeCmd::LineTo(pct(100.0), px(0.0)),
        ShapeCmd::LineTo(px(0.0), pct(100.0)),
        ShapeCmd::Close,
    ]);
    with_view(path, |v| assert_eq!(native_border_supports_condition(v), Some(WebCap::BorderShapePath)));

    let bevel_inset = BoxShape::Inset {
        top: px(4.0), right: px(4.0), bottom: px(4.0), left: px(4.0),
        corners: [CornerSpec::bevel(10.0); 4],
    };
    with_view(bevel_inset.clone(), |v| {
        assert_eq!(native_border_supports_condition(v), Some(WebCap::BorderShapePath));
        let mut clip = String::new();
        assert!(write_css_clip_shape(v, &mut clip));
        assert_eq!(
            clip,
            "shape(from 14px 4px, line to calc(100% - 14px) 4px, \
             curve to calc(100% - 9px) 9px with calc(100% - 14px) 4px / calc(100% - 11.761px) 6.239px, \
             curve to calc(100% - 4px) 14px with calc(100% - 6.239px) 11.761px / calc(100% - 4px) 14px, \
             line to calc(100% - 4px) calc(100% - 14px), \
             curve to calc(100% - 9px) calc(100% - 9px) with calc(100% - 4px) calc(100% - 14px) / calc(100% - 6.239px) calc(100% - 11.761px), \
             curve to calc(100% - 14px) calc(100% - 4px) with calc(100% - 11.761px) calc(100% - 6.239px) / calc(100% - 14px) calc(100% - 4px), \
             line to 14px calc(100% - 4px), \
             curve to 9px calc(100% - 9px) with 14px calc(100% - 4px) / 11.761px calc(100% - 6.239px), \
             curve to 4px calc(100% - 14px) with 6.239px calc(100% - 11.761px) / 4px calc(100% - 14px), \
             line to 4px 14px, \
             curve to 9px 9px with 4px 14px / 6.239px 11.761px, \
             curve to 14px 4px with 11.761px 6.239px / 14px 4px, close)",
            "a bevel is two straight cubics per corner, the structure every rect clip shares"
        );
    });
    assert!(border_shape_css(bevel_inset).starts_with("border-shape:shape(from 14px 4px,"));

    let round_inset = BoxShape::Inset {
        top: px(4.0), right: px(4.0), bottom: px(4.0), left: px(4.0),
        corners: [CornerSpec::round(10.0); 4],
    };
    assert_eq!(border_shape_css(round_inset), "border-shape:inset(4px 4px 4px 4px round 10px);");
}

#[test]
fn base_border_color_travels_through_the_custom_property() {
    let css = ssr_css(|tx| {
        let static_node = shaped(tx, BoxShape::scoop(12.0), Some(Rgba::rgb(220, 38, 38)));
        let absolute = shaped(tx, BoxShape::bevel(12.0), Some(Rgba::rgb(15, 23, 42)));
        let _ = tx.edit::<Layout>(absolute).position(Position::Absolute);
        vec![static_node, absolute]
    });
    assert!(css.contains("border:2px solid var(--nv-bs-eff-bc,transparent);--nv-bs-bc:#dc2626;position:relative;"), "{css}");
    assert!(css.contains("border:2px solid var(--nv-bs-eff-bc,transparent);--nv-bs-bc:#0f172a;"), "{css}");
    assert_eq!(css.matches("position:relative").count(), 1, "absolute nodes keep their position:\n{css}");
}

#[test]
fn state_and_responsive_patches_recolor_custom_borders_via_the_variable() {
    let blue = Rgba::rgb(59, 130, 246);
    let css = ssr_css(|tx| {
        let n = shaped(tx, BoxShape::scoop(12.0), Some(Rgba::rgb(220, 38, 38)));
        let mut hover_patch = RowPatch::new();
        hover_patch.set(Visual::BORDER_COLOR, blue);
        hover_patch.set(Visual::BORDER_WIDTH, 3.0);
        let mut wide = RowPatch::new();
        wide.set(Visual::BORDER_COLOR, Rgba::rgb(16, 185, 129));
        let _ = tx.edit::<Responsive>(n).style_rules(Some(&StyleRules::new(vec![
            StyleRule::state(InteractionState::HOVER, hover_patch),
            StyleRule::media(MediaQuery::min_width(960), wide),
        ])));
        vec![n]
    });
    let hover_decls = rule_after(&css, ":hover");
    assert_eq!(hover_decls, "border-style:solid;border-width:3px;--nv-bs-bc:#3b82f6;", "{css}");
    let media_decls = rule_after(&css, "@layer nv-m");
    assert!(media_decls.contains("--nv-bs-bc:#10b981;") && !media_decls.contains("border-color"), "{css}");
}

#[test]
fn clearing_a_custom_shape_restores_the_border_and_keeps_explicit_clip_and_radius() {
    let css = ssr_css(|tx| {
        let n = shaped(tx, BoxShape::scoop(12.0), Some(Rgba::rgb(220, 38, 38)));
        let _ = tx.edit::<Visual>(n).clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))));
        hover(tx, n, |_, p| { p.set_res_id(Visual::BORDER_SHAPE, ResourceId::NONE); });
        let radius = tx.create();
        let _ = tx.edit::<Visual>(radius).border_shape(Some(&BoxShapeRes(BoxShape::bevel(8.0))));
        hover(tx, radius, |_, p| {
            p.set_res_id(Visual::BORDER_SHAPE, ResourceId::NONE);
            p.set(Visual::BORDER_RADIUS, 6.0);
        });
        vec![n, radius]
    });
    let hovers: Vec<&str> = css.match_indices(":hover").map(|(i, _)| rule_after(&css[i..], ":hover")).collect();
    assert!(
        hovers.contains(&"border-shape:none;corner-shape:round;border-radius:0px;border-color:var(--nv-bs-bc);"),
        "clip_path stays, rect border shows the base color again:\n{css}"
    );
    assert!(
        hovers.contains(&"border-radius:6px;border-shape:none;corner-shape:round;clip-path:none;border-color:var(--nv-bs-bc);"),
        "patched radius is not reset:\n{css}"
    );

    // A patched color on the cleared shape is a plain border color again.
    let css = ssr_css(|tx| {
        let n = shaped(tx, BoxShape::scoop(12.0), Some(Rgba::rgb(220, 38, 38)));
        hover(tx, n, |_, p| {
            p.set_res_id(Visual::BORDER_SHAPE, ResourceId::NONE);
            p.set(Visual::BORDER_COLOR, Rgba::rgb(59, 130, 246));
        });
        vec![n]
    });
    let h = rule_after(&css, ":hover");
    assert!(h.starts_with("border-color:#3b82f6;") && !h.contains("var(--nv-bs-bc)"), "{css}");
}
