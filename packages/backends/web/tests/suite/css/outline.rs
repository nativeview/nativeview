//! Web CSS and Option-5 SSR tests for layout-neutral `outline` + `outline-offset` emission
//! across base styles, `:focus-visible` / `:focus` state rules, `@media`, and `@container`.

use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::write_store_node_css;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{register_core_tables, Interaction, Responsive, Visual};
use nativeview_tables::StylePatchExt;

#[test]
fn base_outline_and_negative_offset_emit_css_and_ssr() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (pos_node, neg_node, zero_node) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.edit::<Visual>(a)
            .outline_width(2.0)
            .outline_color(Rgba::rgb(37, 99, 235))
            .outline_offset(2.0);
        tx.edit::<Visual>(b)
            .outline_width(3.0)
            .outline_color(Rgba::rgb(220, 38, 38))
            .outline_offset(-2.0);
        tx.edit::<Visual>(c)
            .outline_width(0.0)
            .outline_color(Rgba::rgb(37, 99, 235));
        tx.commit_into(&mut changes);
        (a, b, c)
    };

    let mut css = String::new();
    write_store_node_css(&store, pos_node, true, &mut css);
    assert!(css.contains("outline:2px solid #2563eb;"), "got: {css}");
    assert!(css.contains("outline-offset:2px;"), "got: {css}");

    css.clear();
    write_store_node_css(&store, neg_node, true, &mut css);
    assert!(css.contains("outline:3px solid #dc2626;"), "got: {css}");
    assert!(css.contains("outline-offset:-2px;"), "got: {css}");

    css.clear();
    write_store_node_css(&store, zero_node, true, &mut css);
    assert!(!css.contains("outline:"), "zero-width outline should not emit, got: {css}");

    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(ssr.style_css.contains("outline:2px solid #2563eb;"), "SSR CSS: {}", ssr.style_css);
    assert!(ssr.style_css.contains("outline-offset:2px;"), "SSR CSS: {}", ssr.style_css);
    assert!(ssr.style_css.contains("outline:3px solid #dc2626;"), "SSR CSS: {}", ssr.style_css);
    assert!(ssr.style_css.contains("outline-offset:-2px;"), "SSR CSS: {}", ssr.style_css);
}

#[test]
fn ssr_emits_focus_visible_media_and_container_outline_rules() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n)
            .border_width(1.0)
            .border_color(Rgba::rgb(200, 200, 200));
        let rules = StyleRules::new(vec![
            StyleRule::state(
                InteractionState::FOCUS_VISIBLE,
                RowPatch::new()
                    .outline(2.0, ColorRgba::rgb(59, 130, 246))
                    .outline_offset(2.0),
            ),
            StyleRule::state(
                InteractionState::FOCUS,
                RowPatch::new().outline_color(ColorRgba::rgb(16, 185, 129)),
            ),
            StyleRule::media(
                MediaQuery::compact(),
                RowPatch::new()
                    .outline(3.0, ColorRgba::rgb(245, 158, 11))
                    .outline_offset(-1.0),
            ),
            StyleRule::container(
                ContainerQuery::min_width(400),
                RowPatch::new().outline_width(0.0),
            ),
        ]);
        tx.edit::<Responsive>(n).style_rules(Some(&rules));
        tx.commit_into(&mut changes);
    }

    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains(":where(:focus-visible){outline:2px solid #3b82f6;outline-offset:2px;}"),
        "expected :focus-visible outline rule in SSR CSS, got:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(":where(:focus){outline-color:#10b981;}"),
        "expected :focus outline-color rule in SSR CSS, got:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("outline:3px solid #f59e0b;outline-offset:-1px;"),
        "expected @media outline rule in SSR CSS, got:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("outline:0;"),
        "expected @container outline:0 clear rule in SSR CSS, got:\n{}",
        ssr.style_css
    );
}

#[test]
fn split_property_base_and_focus_visible_outline_and_zero_alpha_rgb_emit_valid_css() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (color_base, width_base, zero_alpha_rgb) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c]);

        // Base sets only `outline_color`; `:focus-visible` sets only `outline_width`.
        tx.edit::<Visual>(a).outline_color(Rgba::rgb(37, 99, 235));
        let rules_a = StyleRules::new(vec![StyleRule::state(
            InteractionState::FOCUS_VISIBLE,
            RowPatch::new().outline_width(2.0),
        )]);
        tx.edit::<Responsive>(a).style_rules(Some(&rules_a));

        // Base sets only `outline_width`; `:focus-visible` sets only `outline_color`.
        tx.edit::<Visual>(b).outline_width(2.0);
        let rules_b = StyleRules::new(vec![StyleRule::state(
            InteractionState::FOCUS_VISIBLE,
            RowPatch::new().outline_color(ColorRgba::rgb(16, 185, 129)),
        )]);
        tx.edit::<Responsive>(b).style_rules(Some(&rules_b));

        // Non-zero RGB with alpha == 0 must be treated as transparent (not emitted as color).
        tx.edit::<Visual>(c)
            .outline_width(0.0)
            .outline_color(Rgba::new(255, 0, 0, 0));

        tx.commit_into(&mut changes);
        (a, b, c)
    };

    let mut css = String::new();
    write_store_node_css(&store, color_base, true, &mut css);
    assert!(
        css.contains("outline-color:#2563eb;") && !css.contains("outline:"),
        "base outline_color without width must emit outline-color only: {css}"
    );

    css.clear();
    write_store_node_css(&store, width_base, true, &mut css);
    assert!(
        css.contains("outline:2px solid transparent;"),
        "base outline_width without color must establish transparent solid outline: {css}"
    );

    css.clear();
    write_store_node_css(&store, zero_alpha_rgb, true, &mut css);
    assert!(
        !css.contains("outline"),
        "zero-alpha RGB with zero width must emit no outline declarations: {css}"
    );

    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains(":where(:focus-visible){outline-style:solid;outline-width:2px;}"),
        "focus-visible width-only patch must emit outline-style:solid + outline-width:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(":where(:focus-visible){outline-color:#10b981;}"),
        "focus-visible color-only patch must emit outline-color:\n{}",
        ssr.style_css
    );
}

#[test]
fn hit_outset_emits_before_ring_vars_across_base_state_and_media_rules() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (base_node, hover_node, media_node, zero_node) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        let d = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c, d]);
        tx.edit::<Interaction>(a)
            .hit_outset_top(4)
            .hit_outset_right(8)
            .hit_outset_bottom(12)
            .hit_outset_left(16);
        let sr = StyleRules::new(vec![StyleRule::state(
            InteractionState::HOVER,
            RowPatch::new().hit_outset(6.0),
        )]);
        tx.edit::<Responsive>(b).style_rules(Some(&sr));
        let rr = StyleRules::new(vec![StyleRule::media(
            MediaQuery::compact(),
            RowPatch::new().hit_outset_x(10.0),
        )]);
        tx.edit::<Responsive>(c).style_rules(Some(&rr));
        tx.edit::<Interaction>(d).hit_outset_top(0);
        tx.commit_into(&mut changes);
        (a, b, c, d)
    };

    let mut css = String::new();
    write_store_node_css(&store, base_node, true, &mut css);
    assert!(
        css.contains("--nv-hot:4px;--nv-hor:8px;--nv-hob:12px;--nv-hol:16px;"),
        "base hit_outset vars missing: {css}"
    );
    css.clear();
    write_store_node_css(&store, zero_node, true, &mut css);
    assert!(!css.contains("--nv-ho"), "zero hit_outset must emit nothing: {css}");

    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(ssr.base_css.contains(":where(.nv-ho:not(.nv-mk))::before{"), "base reset rule missing:\n{}", ssr.base_css);
    assert!(
        ssr.style_css.contains(":where(:hover){--nv-hot:6px;--nv-hor:6px;--nv-hob:6px;--nv-hol:6px;}"),
        "hover hit_outset rule missing:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("--nv-hor:10px;--nv-hol:10px;"),
        "media hit_outset_x rule missing:\n{}",
        ssr.style_css
    );
    // Base, hover-only, and media-only nodes all get `.nv-ho`; the zero-outset node does not.
    let _ = (hover_node, media_node);
    assert_eq!(ssr.html.matches("nv-ho").count(), 3, "expected 3 .nv-ho elements in:\n{}", ssr.html);
}
