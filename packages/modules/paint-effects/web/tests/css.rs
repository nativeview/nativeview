#[test]
fn drop_shadow_emits_filter_in_base_and_hover_and_omits_transparent() {
    use nativeview_engine::StoreBackend;
    use nativeview_paint_effects::{DropShadow, PaintEffectPatchExt};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, RowPatch};
    use nativeview_tables::interaction::{InteractionState, StateStyleRule};
    use nativeview_tables::tables::{Interaction, StateRules};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let visible = tx.create();
    let transparent = tx.create();
    tx.set_children(NodeId::ROOT, &[visible, transparent]);
    tx.edit::<DropShadow>(visible)
        .offset_x(-12.0)
        .offset_y(22.0)
        .blur_radius(18.0)
        .color(Rgba::new(175, 64, 18, 41));
    let hover = StateStyleRule::new(
        InteractionState::HOVER,
        RowPatch::new().drop_shadow(0.0, 28.0, 24.0, Rgba::new(175, 64, 18, 80)),
    );
    tx.edit::<Interaction>(visible)
        .state_rules(Some(&StateRules::new(vec![hover])));
    tx.edit::<DropShadow>(transparent)
        .offset_x(4.0)
        .offset_y(8.0)
        .blur_radius(10.0)
        .color(Rgba::TRANSPARENT);
    tx.commit_into(&mut changes);

    let mut web = nativeview_backend_web::WebBackend::new();
    nativeview_paint_effects_web::register_paint_effects_web(web.table_registry_mut());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css
            .contains("filter:drop-shadow(-12px 22px 18px rgba(175,64,18,"),
        "base CSS missing filter:drop-shadow: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css
            .contains("filter:drop-shadow(0 28px 24px rgba(175,64,18,"),
        "hover CSS missing filter:drop-shadow: {}",
        ssr.style_css
    );
    assert_eq!(
        ssr.style_css.matches("filter:drop-shadow(").count(),
        2,
        "transparent drop shadow should not emit filter: {}",
        ssr.style_css
    );
}

#[test]
fn background_patterns_and_mask_fade_emit_expected_css() {
    use nativeview_engine::StoreBackend;
    use nativeview_paint_effects::{BackgroundPattern, PatternKind, TypedStylePaintExt};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::{Scroll, ScrollAxes};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let dots = tx.create();
    let grid = tx.create();
    let stripes = tx.create();
    let rings = tx.create();
    let mask_only = tx.create();
    let noop = tx.create();
    tx.set_children(NodeId::ROOT, &[dots, grid, stripes, rings, mask_only, noop]);

    TypedStyle::new()
        .pattern_dots(20.0, 1.5, Rgba::new(255, 255, 255, 51).into())
        .mask_fade(180.0, 0.0, 0.75)
        .apply_to_tx(&mut tx, dots);
    tx.edit::<Scroll>(dots)
        .axes(ScrollAxes::Vertical)
        .fading_edge_length(8.0);

    tx.edit::<BackgroundPattern>(grid)
        .kind(PatternKind::Grid)
        .color(Rgba::new(15, 23, 42, 26))
        .spacing(24.0)
        .stroke(1.0);

    tx.edit::<BackgroundPattern>(stripes)
        .kind(PatternKind::Stripes)
        .color(Rgba::new(255, 255, 255, 38))
        .angle_deg(45.0)
        .spacing(16.0)
        .stroke(2.0);

    tx.edit::<BackgroundPattern>(rings)
        .kind(PatternKind::Rings)
        .color(Rgba::new(56, 189, 248, 51))
        .center_x(0.8)
        .center_y(0.2)
        .spacing(24.0)
        .stroke(1.0);

    tx.edit::<BackgroundPattern>(mask_only)
        .kind(PatternKind::None)
        .mask_angle_deg(90.0)
        .mask_start(0.1)
        .mask_end(0.9);

    tx.edit::<BackgroundPattern>(noop)
        .kind(PatternKind::Dots)
        .color(Rgba::TRANSPARENT)
        .spacing(20.0)
        .stroke(1.5);

    tx.commit_into(&mut changes);

    let mut web = nativeview_backend_web::WebBackend::new();
    nativeview_paint_effects_web::register_paint_effects_web(web.table_registry_mut());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;

    assert!(
        css.contains("background-image:radial-gradient(rgba(255,255,255,0.2) 1.5px,transparent 1.5px);background-size:20px 20px;"),
        "missing dots pattern: {css}"
    );
    assert!(
        css.contains("mask-image:linear-gradient(180deg,transparent 0%,#000 75%);-webkit-mask-image:linear-gradient(180deg,transparent 0%,#000 75%);"),
        "missing dots mask-image: {css}"
    );
    assert!(
        css.contains("background-image:linear-gradient(to right,rgba(15,23,42,0.102) 1px,transparent 1px),linear-gradient(to bottom,rgba(15,23,42,0.102) 1px,transparent 1px);background-size:24px 24px;"),
        "missing grid pattern: {css}"
    );
    assert!(
        css.contains("background-image:repeating-linear-gradient(45deg,rgba(255,255,255,0.149) 0,rgba(255,255,255,0.149) 2px,transparent 2px,transparent 16px);"),
        "missing stripes pattern: {css}"
    );
    assert!(
        css.contains("background-image:repeating-radial-gradient(circle at 80% 20%,transparent 0,transparent 23px,rgba(56,189,248,0.2) 23px,rgba(56,189,248,0.2) 24px);"),
        "missing rings pattern: {css}"
    );
    assert!(
        css.contains("mask-image:linear-gradient(90deg,transparent 10%,#000 90%);-webkit-mask-image:linear-gradient(90deg,transparent 10%,#000 90%);"),
        "missing mask-only linear-gradient: {css}"
    );
    let authored_mask = css
        .find("mask-image:linear-gradient(180deg")
        .expect("authored mask");
    let scroll_mask = css
        .find("mask-image:linear-gradient(to bottom")
        .expect("scroll mask");
    assert!(
        authored_mask < scroll_mask,
        "scroll fading must keep precedence: {css}"
    );
    assert_eq!(
        css.matches("background-image:").count(),
        4,
        "transparent/none patterns must not emit background-image: {css}"
    );
}

#[test]
fn backdrop_filter_hover_box_shadow_and_responsive_grid_span_emit_css() {
    use nativeview_engine::StoreBackend;
    use nativeview_paint_effects::{BackdropFilter, PaintEffectPatchExt};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, RowPatch};
    use nativeview_style::TypedStyle;
    use nativeview_tables::StylePatchExt;
    use nativeview_tables::interaction::{InteractionState, StateStyleRule};
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::tables::{BoxShadow, BoxShadows, Interaction, StateRules, Visual};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let card = tx.create();
    tx.set_children(NodeId::ROOT, &[card]);

    tx.edit::<BackdropFilter>(card)
        .blur_radius(14.0)
        .saturate(1.8);
    tx.with_temp_resources(|scope| {
        let shadow_id = scope.intern(&BoxShadows::new(vec![BoxShadow {
            offset_x: 0.0,
            offset_y: 12.0,
            blur_radius: 28.0,
            spread_radius: 0.0,
            color: Rgba::new(15, 23, 42, 32),
            inset: false,
        }]));
        let mut hover_patch = RowPatch::new().backdrop_blur(0.0);
        hover_patch.set_res_id(Visual::BOX_SHADOWS, shadow_id);
        let hover_rule = StateStyleRule::new(InteractionState::HOVER, hover_patch);
        scope
            .tx()
            .edit::<Interaction>(card)
            .state_rules(Some(&StateRules::new(vec![hover_rule])));
    });
    TypedStyle::new()
        .at_with(MediaQuery::max_width(720), |patch| {
            patch
                .grid_column_span(12)
                .drop_shadow(-2.0, 4.0, 6.0, Rgba::new(1, 2, 3, 255))
        })
        .apply_to_tx(&mut tx, card);
    tx.commit_into(&mut changes);

    let mut web = nativeview_backend_web::WebBackend::new();
    nativeview_paint_effects_web::register_paint_effects_web(web.table_registry_mut());
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;

    assert!(
        css.contains("backdrop-filter:blur(14px) saturate(180%);-webkit-backdrop-filter:blur(14px) saturate(180%);"),
        "missing base backdrop-filter: {css}"
    );
    assert!(
        css.contains("box-shadow:0 12px 28px rgba(15,23,42,"),
        "missing hover box-shadow: {css}"
    );
    assert!(
        css.contains("backdrop-filter:none;-webkit-backdrop-filter:none;"),
        "missing hover backdrop-filter clear: {css}"
    );
    assert!(
        css.contains("grid-column:span 12;"),
        "missing responsive grid-column span 12: {css}"
    );
    assert!(
        css.contains("filter:drop-shadow(-2px 4px 6px #010203);"),
        "missing responsive-only shadow: {css}"
    );
}

#[test]
fn merged_styles_clear_independent_effect_tables_on_restyle() {
    use nativeview_engine::StoreBackend;
    use nativeview_paint_effects::{
        BackdropFilter, BackgroundPattern, DropShadow, TypedStylePaintExt,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_style::TypedStyle;

    let paint = Rgba::new(35, 92, 181, 255).into();
    let before = TypedStyle::new()
        .pattern_dots(12.0, 2.0, paint)
        .drop_shadow(f32::NAN, -5.0, -3.0, paint)
        .merged(&TypedStyle::new().backdrop_blur(24.0));
    let after = TypedStyle::new().backdrop_filter(0.0, 0.0);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    before.apply_to_tx(&mut tx, node);
    tx.commit_into(&mut changes);

    let mut web = nativeview_backend_web::WebBackend::new();
    nativeview_paint_effects_web::register_paint_effects_web(web.table_registry_mut());
    web.commit(&store, &changes).expect("commit");
    let css = web.render_ssr(&store).style_css;
    assert!(
        css.contains("filter:drop-shadow(0 -5px 0 #235cb5);"),
        "{css}"
    );
    assert!(css.contains("background-size:12px 12px;"), "{css}");
    assert!(css.contains("backdrop-filter:blur(24px);"), "{css}");

    let mut tx = store.tx();
    before.clear_diff_from(Some(&after), &mut tx, node, None);
    after.apply_to_tx_with_prev(Some(&before), &mut tx, node, None);
    tx.commit_into(&mut changes);

    assert!(!store.has::<DropShadow>(node));
    assert!(!store.has::<BackgroundPattern>(node));
    assert_eq!(store.row::<BackdropFilter>(node).saturate(), 0.0);

    web.commit(&store, &changes).expect("restyle");
    let resolved = nativeview_backend_web::stylesheet::resolve_store_node_style(
        &store,
        node,
        web.table_registry(),
        true,
        |_| false,
    );
    let (_, css) = resolved.structural_rule.expect("new structural style");
    assert_eq!(
        css,
        "backdrop-filter:saturate(0%);-webkit-backdrop-filter:saturate(0%);"
    );
}
