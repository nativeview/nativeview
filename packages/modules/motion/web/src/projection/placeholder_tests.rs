use super::*;
use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeStore, SemanticColorSlot};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{
    AttrMatch, NodeSelectors, RulePredicate, StyleRule, StyleRules,
};
use nativeview_tables::tables::{
    FontStyle, Layout, Responsive, TextAlign, TextTransform, Transform, Typography, Visual,
};
use nativeview_tables::{RowPatch, StylePatchExt};

#[test]
fn placeholder_layers_preserve_responsive_and_state_sizing_over_base_fallback() {
    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::percent(50.0)).flex_grow(1.0);
        let rules = StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::default().with_media(MediaQuery::min_width(768)),
                RowPatch::new().width_px(320.0),
            ),
            StyleRule::new(
                RulePredicate::default().with_attr(AttrMatch::equals("state", "open")),
                RowPatch::new().height_px(240.0),
            ),
        ]);
        let sels = NodeSelectors::default().with_data_attr("state", "open");
        let (sw, se) = Responsive::pack_media_query(MediaQuery::min_width(480));
        tx.edit::<Responsive>(n)
            .show_on_widths(sw)
            .show_on_env(se)
            .style_rules(Some(&rules))
            .selector_meta(Some(&sels));
        tx.commit_into(&mut ChangeSet::default());
        n
    };

    let spec = build_placeholder_spec(&store, node, 600.0, Some((600.0, 400.0)), None, (1024.0, 768.0));
    assert_eq!(spec.data_attrs, vec![("data-state".to_owned(), "open".to_owned())]);
    let rect = LayoutRect { x: 0.0, y: 0.0, width: 300.0, height: 120.0 };
    let css = spec.build_css("data-nv-proj-ph", "data-nv-proj-lift", 7, rect, false);
    assert!(css.contains("@layer nv-base{[data-nv-proj-ph=\"7\"]{width:300px;height:120px;box-sizing:border-box;min-width:0;min-height:0}}"));
    assert!(css.contains("@layer nv-s{[data-nv-proj-ph=\"7\"]{") && css.contains("width:50%;"));
    assert!(css.contains("@layer nv-m{@media (width < 480px){[data-nv-proj-ph=\"7\"]{display:none!important}}}"));
    assert!(css.contains("@media (768px <= width){[data-nv-proj-ph=\"7\"]{width:320px;}}"));
    assert!(css.contains("[data-nv-proj-ph=\"7\"]:where([data-state=\"open\"]){height:240px;}"));
    // Unlayered shield must never clobber responsive sizing or flex.
    let unlayered = css.rsplit_once("[data-nv-proj-ph=\"7\"]{visibility:hidden!important").unwrap().1;
    assert!(!unlayered.contains("width:") && !unlayered.contains("flex:"));
}

#[test]
fn lifted_padding_resolves_only_relative_sides_and_uses_size_container_for_cqh() {
    let mut store = NodeStore::new();
    let (inline_c, size_c, node) = {
        let mut tx = store.tx();
        let size_c = tx.create();
        let inline_c = tx.create();
        let parent = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[size_c]);
        tx.set_children(size_c, &[inline_c]);
        tx.set_children(inline_c, &[parent]);
        tx.set_children(parent, &[n]);
        tx.edit::<Layout>(size_c).container_type(ContainerType::Size);
        tx.edit::<Layout>(inline_c).container_type(ContainerType::InlineSize);
        tx.edit::<Layout>(parent).direction(Direction::Rtl);
        tx.edit::<Layout>(n)
            .padding_top(Length::percent(10.0))
            .padding_bottom(Length::cqh(5.0))
            .padding_left(Length::percent(5.0)) // inline-start -> right in RTL
            .padding_right(Length::points(8.0)) // inline-end -> left in RTL (non-relative -> None!)
            .padding_inline_logical(true);
        tx.commit_into(&mut ChangeSet::default());
        (inline_c, size_c, n)
    };
    assert_eq!(nearest_container_ancestor(&store, node, false), Some(inline_c));
    assert_eq!(nearest_container_ancestor(&store, node, true), Some(size_c));
    let spec = build_placeholder_spec(
        &store,
        node,
        200.0,
        Some((400.0, 100.0)),
        Some((500.0, 300.0)),
        (1000.0, 800.0),
    );
    assert_eq!(spec.resolved_padding, Some([Some(20.0), Some(10.0), Some(15.0), None]));

    // Genuine 0.0 container size is preserved instead of falling back to viewport.
    let zero_spec = build_placeholder_spec(
        &store,
        node,
        200.0,
        Some((0.0, 0.0)),
        Some((0.0, 0.0)),
        (1000.0, 800.0),
    );
    assert_eq!(zero_spec.resolved_padding, Some([Some(20.0), Some(10.0), Some(0.0), None]));

    // Without any Size container ancestor, `cqh` falls back to viewport height.
    let vp_spec = build_placeholder_spec(&store, node, 200.0, Some((400.0, 100.0)), None, (1000.0, 800.0));
    assert_eq!(vp_spec.resolved_padding, Some([Some(20.0), Some(10.0), Some(40.0), None]));
}

#[test]
fn reparent_fallback_inherits_scoped_palette_tokens_rtl_and_full_typography() {
    let mut store = NodeStore::new();
    let mut root_colors = [ColorRgba::rgba(0, 0, 0, 255); nativeview_store::SEMANTIC_COLOR_COUNT];
    root_colors[SemanticColor::Accent as usize] = ColorRgba::rgba(10, 20, 30, 255);
    let mut scoped_colors = root_colors;
    scoped_colors[SemanticColor::Accent as usize] = ColorRgba::rgba(255, 0, 128, 255);

    let (_anc, node) = {
        let mut tx = store.tx();
        let root_pid = tx.set_root_token_palette(root_colors);
        let pal_id = tx.alloc_scoped_token_palette(Some(root_pid), Some("brand"), scoped_colors);
        let a = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[a]);
        tx.set_children(a, &[n]);
        tx.bind_node_token_palette(a, pal_id);
        tx.edit::<Transform>(a).perspective(800.0);
        tx.edit::<Layout>(a).direction(Direction::Rtl);
        tx.edit::<Visual>(a).color_scheme(ColorSchemeHint::Dark);
        let ff = nativeview_store::TextRes::new("Inter, sans-serif");
        tx.edit::<Typography>(a)
            .font_size(18.0)
            .font_family(Some(&ff))
            .font_style(FontStyle::Italic)
            .text_align(TextAlign::Center)
            .white_space(WhiteSpace::NoWrap)
            .text_transform(TextTransform::Uppercase);
        tx.set_semantic_colors(
            a,
            nativeview_store::SemanticColorBindings {
                text_color: SemanticColorSlot::role(SemanticColor::Accent as u8),
                ..nativeview_store::SemanticColorBindings::EMPTY
            },
        );
        tx.commit_into(&mut ChangeSet::default());
        (a, n)
    };

    let spec = build_placeholder_spec(&store, node, 400.0, None, None, (1024.0, 768.0));
    assert!(spec.needs_reparent_fallback, "perspective ancestor must trigger reparent fallback");
    assert!(spec.inherited_css.contains("--nv-accent:#ff0080;"), "{}", spec.inherited_css);
    assert!(spec.inherited_css.contains("direction:rtl;--nv-rtl:1;"));
    assert!(spec.inherited_css.contains("color-scheme:dark;"));
    assert!(spec.inherited_css.contains("color:var(--nv-accent);"), "{}", spec.inherited_css);
    assert!(spec.inherited_css.contains("font-size:18px;"));
    assert!(spec.inherited_css.contains("font-family:Inter, sans-serif;"), "{}", spec.inherited_css);
    assert!(spec.inherited_css.contains("font-style:italic;"), "{}", spec.inherited_css);
    assert!(spec.inherited_css.contains("text-align:center;"), "{}", spec.inherited_css);
    assert!(spec.inherited_css.contains("white-space:nowrap;"), "{}", spec.inherited_css);
    assert!(spec.inherited_css.contains("text-transform:uppercase;"), "{}", spec.inherited_css);
    let css = spec.build_css("data-nv-proj-ph", "data-nv-proj-lift", 3, LayoutRect::default(), true);
    assert!(css.contains("[data-nv-proj-lift=\"3\"]{--nv-accent:#ff0080;"));
}
