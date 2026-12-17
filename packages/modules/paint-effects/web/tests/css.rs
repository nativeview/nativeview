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
fn restyle_clears_the_pattern_table() {
    use nativeview_engine::StoreBackend;
    use nativeview_paint_effects::{BackgroundPattern, TypedStylePaintExt};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_style::TypedStyle;

    let paint = Rgba::new(35, 92, 181, 255).into();
    let before = TypedStyle::new().pattern_dots(12.0, 2.0, paint);
    let after = TypedStyle::new().opacity(0.5);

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
    assert!(web.render_ssr(&store).style_css.contains("background-size:12px 12px;"));

    let mut tx = store.tx();
    before.clear_diff_from(Some(&after), &mut tx, node, None);
    after.apply_to_tx_with_prev(Some(&before), &mut tx, node, None);
    tx.commit_into(&mut changes);
    assert!(!store.has::<BackgroundPattern>(node));
}
