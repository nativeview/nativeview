//! CSS Conditional 5 / Containment 3 conformance of native `@container` resolution: per-feature
//! query container selection, `display: contents` gating, and out-of-flow cache keys.

use crate::cq_harness::{Harness, VIEWPORT, container, media_rules, querying_leaf};
use nativeview_engine::tracker::PointerKey;
use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_store::{Length, NodeId, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::{ContainerEnv, ContainerQuery};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, Display, FlexDirection, Layout, Position, Responsive,
    TextContent, Transform, Visibility, Visual,
};

fn vp(width: f32) -> Viewport {
    Viewport { width, ..VIEWPORT }
}

/// `inline-size` container (250px) inside a `size` container (900x300).
fn nested_inline_in_size(h: &mut Harness, leaf_position: Position) -> (NodeId, NodeId) {
    h.commit(|tx| {
        let outer = container(tx, ContainerType::Size, Length::points(900.0));
        tx.edit::<Layout>(outer).height(Length::points(300.0));
        let inner = container(tx, ContainerType::InlineSize, Length::points(250.0));
        tx.edit::<Layout>(inner).position(Position::Relative);
        let width_leaf = querying_leaf(tx, &[(ContainerQuery::max_width(299), 11.0)]);
        let height_leaf = querying_leaf(tx, &[(ContainerQuery::min_height(250), 22.0)]);
        // Width + height: both axes come from the nearest `size` container (900x300).
        tx.edit::<Responsive>(height_leaf).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::min_height(250)), RowPatch::new().width_px(22.0)),
            StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(800).and_min_height(250)),
                RowPatch::new().height_px(33.0),
            ),
            StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(299).and_min_height(250)),
                RowPatch::new().height_px(99.0),
            ),
        ])));
        tx.edit::<Layout>(height_leaf).position(leaf_position);
        tx.set_children(inner, &[width_leaf, height_leaf]);
        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[outer]);
        (width_leaf, height_leaf)
    })
}

#[test]
fn height_queries_skip_inline_size_containers_for_the_nearest_size_container() {
    for position in [Position::Static, Position::Absolute] {
        let mut h = Harness::default();
        let (width_leaf, height_leaf) = nested_inline_in_size(&mut h, position);
        let expected = ContainerEnv::size(900.0, 300.0).nested(ContainerType::InlineSize, 250.0, 0.0);
        assert_eq!(h.layout.resolved_container_env(height_leaf), expected, "{position:?}");
        // Width query: nearest container (inline, 250px).
        assert_eq!(h.width(width_leaf), 11.0);
        // Height query: nearest `size` container (300px tall), not the closer inline one.
        assert_eq!(h.width(height_leaf), 22.0, "{position:?}");
        // Width + height reads both axes from the `size` container (900 >= 800).
        assert_eq!(h.rect(height_leaf).height, 33.0, "{position:?}");
    }
}

#[test]
fn container_rules_never_switch_a_node_out_of_display_contents() {
    let mut h = Harness::default();
    let (contents, child) = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        tx.edit::<Layout>(c).flex_direction(FlexDirection::Row);
        let contents = tx.create();
        tx.edit::<Layout>(contents).display(Display::Contents);
        tx.edit::<Responsive>(contents).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(1)),
                RowPatch::new().display(Display::Flex).width_px(500.0),
            ),
        ])));
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(40.0))
            .height(Length::points(10.0));
        tx.set_children(contents, &[child]);
        tx.set_children(c, &[contents]);
        tx.set_children(NodeId::ROOT, &[c]);
        (contents, child)
    });
    // Still `contents`: no box of its own, the child flattens into the container.
    assert_eq!(h.width(contents), 0.0);
    assert_eq!(h.width(child), 40.0);
    assert_eq!(h.rect(child).x, h.rect(contents).x);
}

#[test]
fn media_rules_switching_display_contents_rebuild_box_children() {
    let mut h = Harness::default();
    let (wrapper, child) = h.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper)
            .width(Length::points(300.0))
            .padding_left(Length::points(50.0));
        tx.edit::<Responsive>(wrapper).style_rules(media_rules(vec![(
            MediaQuery::max_width(799),
            RowPatch::new().display(Display::Contents),
        )]).as_ref());
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(40.0))
            .height(Length::points(10.0));
        tx.set_children(wrapper, &[child]);
        tx.set_children(NodeId::ROOT, &[wrapper]);
        (wrapper, child)
    });
    assert_eq!(h.rect(child).x, 50.0, "wrapper is a box at 1000px");
    assert!(h.relayout(vp(700.0)));
    assert_eq!(h.width(wrapper), 0.0, "wrapper is contents below 800px");
    assert_eq!(h.rect(child).x, 0.0);
    assert!(h.relayout(vp(1000.0)));
    assert_eq!(h.rect(child).x, 50.0);
}

#[test]
fn out_of_flow_typography_tracks_outer_container_through_fixed_inner_container() {
    // The abspos text's containing block (`positioned`) sits OUTSIDE both containers; its Taffy
    // input never changes, so only a cache key covering the full flat-tree container chain
    // notices the outer container resizing.
    let mut h = Harness::default();
    let text = h.commit(|tx| {
        let positioned = tx.create();
        tx.edit::<Layout>(positioned)
            .position(Position::Relative)
            .width(Length::percent(100.0));
        let outer = container(tx, ContainerType::InlineSize, Length::percent(50.0));
        let section = tx.create();
        tx.edit::<Responsive>(section).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::min_width(480)), RowPatch::new().font_size(30.0)),
        ])));
        let inner = container(tx, ContainerType::InlineSize, Length::points(300.0));
        let text = tx.create();
        tx.edit::<TextContent>(text).text("abspos inherited");
        tx.edit::<Layout>(text).position(Position::Absolute);
        tx.set_children(inner, &[text]);
        tx.set_children(section, &[inner]);
        tx.set_children(outer, &[section]);
        tx.set_children(positioned, &[outer]);
        tx.set_children(NodeId::ROOT, &[positioned]);
        text
    });
    let wide = h.rect(text).height;
    assert!(h.relayout(vp(800.0)));
    let narrow = h.rect(text).height;
    assert!(narrow < wide, "outer 400px must drop the 30px font: {narrow} vs {wide}");
    assert!(h.relayout(vp(1000.0)));
    assert_eq!(h.rect(text).height, wide);
}

/// Container > plain wrapper > `leaf` (positioned `position`, optionally an open top-layer
/// overlay). The wrapper is a fresh generation-0 node that must never read as a container.
fn container_wrapper_leaf(h: &mut Harness, position: Position, overlay: bool) -> NodeId {
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
    h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(300.0));
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper).width(Length::points(280.0));
        let leaf = querying_leaf(tx, &[(ContainerQuery::max_width(479), 77.0)]);
        tx.edit::<Layout>(leaf).position(position);
        if overlay {
            tx.edit::<Overlay>(leaf)
                .layer(OverlayLayer::Popover)
                .options(OverlayFlags::OPEN);
        }
        tx.set_children(wrapper, &[leaf]);
        tx.set_children(c, &[wrapper]);
        tx.set_children(NodeId::ROOT, &[c]);
        leaf
    })
}

#[test]
fn out_of_flow_and_hoisted_boxes_query_through_plain_wrappers() {
    for (position, overlay) in [
        (Position::Absolute, false),
        (Position::Fixed, false),
        (Position::Static, true),
    ] {
        let mut h = Harness::default();
        let leaf = container_wrapper_leaf(&mut h, position, overlay);
        assert_eq!(
            h.layout.resolved_container_env(leaf),
            ContainerEnv::inline_size(300.0),
            "{position:?} overlay={overlay}"
        );
        assert_eq!(h.width(leaf), 77.0, "{position:?} overlay={overlay}");
    }
}

#[test]
fn typography_ancestor_below_a_plain_wrapper_measures_and_paints_its_container_rule() {
    let mut h = Harness::default();
    let text = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        let wrapper = tx.create();
        let section = tx.create();
        tx.edit::<Responsive>(section).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::min_width(480)), RowPatch::new().font_size(30.0)),
        ])));
        let text = tx.create();
        tx.edit::<TextContent>(text).text("through a wrapper");
        tx.set_children(section, &[text]);
        tx.set_children(wrapper, &[section]);
        tx.set_children(c, &[wrapper]);
        tx.set_children(NodeId::ROOT, &[c]);
        text
    });
    // Measured (scratch compile) and committed (painted) runs agree on the container rule.
    assert_eq!(h.layout.paragraphs().paragraph_runs_slice(text)[0].font_size, 30.0);
    assert!(h.rect(text).height >= 30.0, "measured at 30px: {:?}", h.rect(text));
}

#[test]
fn inline_span_display_toggles_under_container_and_media_queries() {
    let mut h = Harness::default();
    let (cont, para, outer_span, inner_span, sole_para) = h.commit(|tx| {
        let cont = container(tx, ContainerType::InlineSize, Length::points(500.0));

        // Paragraph with own text + outer inline span (hidden when container <= 300px)
        // + nested inner inline span that tries to un-hide itself (must stay hidden when outer is none).
        let para = tx.create();
        tx.edit::<TextContent>(para).text("Base");
        let outer_span = tx.create();
        tx.edit::<TextContent>(outer_span).text(" Extra");
        tx.edit::<Responsive>(outer_span).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::max_width(300)), RowPatch::new().display(Display::None)),
        ])));
        let inner_span = tx.create();
        tx.edit::<TextContent>(inner_span).text(" Deep");
        tx.edit::<Responsive>(inner_span).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::max_width(300)), RowPatch::new().display(Display::Flex)),
        ])));
        tx.set_children(outer_span, &[inner_span]);
        tx.set_children(para, &[outer_span]);

        // Paragraph whose ONLY text lives in an inline span with base `display: none` revealed by `@container`.
        let sole_para = tx.create();
        tx.edit::<TextContent>(sole_para).text("");
        let reveal_span = tx.create();
        tx.edit::<TextContent>(reveal_span).text("Revealed");
        tx.edit::<Layout>(reveal_span).display(Display::None);
        tx.edit::<Responsive>(reveal_span).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::min_width(400)), RowPatch::new().display(Display::Flex)),
        ])));
        tx.set_children(sole_para, &[reveal_span]);

        tx.set_children(cont, &[para, sole_para]);
        tx.set_children(NodeId::ROOT, &[cont]);
        (cont, para, outer_span, inner_span, sole_para)
    });

    // At 500px: outer+inner visible, reveal_span visible (transitions from base display:none -> visible).
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, para), Some("Base Extra Deep"));
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, sole_para), Some("Revealed"));
    let wide_w = h.width(para);
    let revealed_h = h.rect(sole_para).height;
    assert!(revealed_h > 0.0, "revealed sole inline span must measure non-zero height");

    // Shrink container to 250px: outer_span hides (taking inner_span with it), reveal_span hides -> empty paragraph measures 0.
    h.commit(|tx| {
        tx.edit::<Layout>(cont).width(Length::points(250.0));
    });
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, para), Some("Base"));
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, sole_para), Some(""));
    assert!(h.width(para) < wide_w, "hiding inline spans must shrink paragraph width");
    assert_eq!(h.rect(sole_para).height, 0.0, "all-hidden inline spans must measure zero height");
    // Hidden descendants still map to their owning paragraph root.
    assert_eq!(h.layout.paragraphs().owner_paragraph(outer_span), Some(para));
    assert_eq!(h.layout.paragraphs().owner_paragraph(inner_span), Some(para));

    // Grow container back to 500px: previously-empty sole_para must re-measure non-zero in the SAME pass!
    h.commit(|tx| {
        tx.edit::<Layout>(cont).width(Length::points(500.0));
    });
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, para), Some("Base Extra Deep"));
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, sole_para), Some("Revealed"));
    assert_eq!(h.rect(sole_para).height, revealed_h);
}

#[test]
fn inline_span_nested_media_container_show_on_and_state_cascade() {
    let mut h = Harness::default();
    let (cont, para, cascade_span, gated_span, hover_span) = h.commit(|tx| {
        let cont = container(tx, ContainerType::InlineSize, Length::points(500.0));
        let para = tx.create();
        tx.edit::<TextContent>(para).text("P");

        // `@media (max-width: 799)` hides, `@container (min-width: 400)` overrides back to visible!
        let cascade_span = tx.create();
        tx.edit::<TextContent>(cascade_span).text(" C");
        tx.edit::<Responsive>(cascade_span)
            .style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(RulePredicate::media(MediaQuery::max_width(799)), RowPatch::new().display(Display::None)),
                StyleRule::new(RulePredicate::container(ContainerQuery::min_width(400)), RowPatch::new().display(Display::Flex)),
            ])));

        // `show_on (min-width: 800)` beats both `@media` and `@container`.
        let gated_span = tx.create();
        tx.edit::<TextContent>(gated_span).text(" G");
        let (show_w, show_e) = Responsive::pack_media_query(MediaQuery::min_width(800));
        tx.edit::<Responsive>(gated_span)
            .show_on_widths(show_w)
            .show_on_env(show_e)
            .style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(RulePredicate::container(ContainerQuery::min_width(1)), RowPatch::new().display(Display::Flex)),
            ])));

        // `:hover` state rule toggles inline span to `display: none`.
        let hover_span = tx.create();
        tx.edit::<TextContent>(hover_span).text(" H");
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::HOVER),
            RowPatch::new().display(Display::None),
        )]);
        tx.edit::<Responsive>(hover_span).style_rules(Some(&rules));

        tx.set_children(para, &[cascade_span, gated_span, hover_span]);
        tx.set_children(cont, &[para]);
        tx.set_children(NodeId::ROOT, &[cont]);
        (cont, para, cascade_span, gated_span, hover_span)
    });

    // At 1000px viewport + 500px container: all three visible.
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, para), Some("P C G H"));

    // Viewport shrinks to 700px (container still 500px):
    // - `gated_span` fails `show_on(min_width(800))` -> hidden despite `@container` display:flex.
    // - `cascade_span` matches `@media` display:none AND `@container` display:flex -> container wins -> visible!
    assert!(h.relayout(vp(700.0)));
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, para), Some("P C H"));

    // Shrink container to 300px while viewport is 700px: `@container` no longer matches -> `@media` display:none hides `cascade_span`.
    h.commit(|tx| {
        tx.edit::<Layout>(cont).width(Length::points(300.0));
    });
    assert!(h.relayout(vp(700.0)));
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, para), Some("P H"));

    // Hover `hover_span` via InteractionTracker: state rule hides it without a store commit.
    let mut tracker = InteractionTracker::default();
    let dirty = tracker
        .pointer_move_with(PointerKey::MOUSE, Some(hover_span), |id| h.store.parent(id))
        .to_vec();
    let _ = h.layout.sync_interaction_paragraphs(&h.store, &tracker, &dirty);
    assert_eq!(h.layout.paragraphs().paragraph_text_str(&h.store, para), Some("P"));
    let _ = (cascade_span, gated_span);
}

#[test]
fn transform_cb_walk_honors_responsive_display_position_and_transform() {
    let mut h = Harness::default();
    let (cont, cb, oof) = h.commit(|tx| {
        let cont = container(tx, ContainerType::InlineSize, Length::points(500.0));
        tx.edit::<Layout>(cont)
            .padding_left(Length::points(100.0))
            .padding_top(Length::points(50.0));

        // Ancestor at (100, 50) that will gain/lose a Transform.
        let cb = tx.create();
        tx.edit::<Layout>(cb)
            .width(Length::points(200.0))
            .height(Length::points(200.0));

        // Descendant has base `display: none` and `position: static`, but `@container (min-width: 400)`
        // turns it into a visible `position: fixed` box at (0, 0).
        let oof = tx.create();
        tx.edit::<Layout>(oof)
            .display(Display::None)
            .position(Position::Static)
            .width(Length::points(20.0))
            .height(Length::points(20.0))
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0));
        tx.edit::<Responsive>(oof).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(400)),
                RowPatch::new().display(Display::Flex).position(Position::Fixed),
            ),
        ])));

        tx.set_children(cb, &[oof]);
        tx.set_children(cont, &[cb]);
        tx.set_children(NodeId::ROOT, &[cont]);
        (cont, cb, oof)
    });

    // Initially `cb` has no transform -> `oof` (position: fixed) anchors to viewport (0, 0).
    assert_eq!((h.rect(oof).x, h.rect(oof).y), (0.0, 0.0));

    // Adding a non-identity Transform to `cb` must detect `oof` via resolved responsive display+position
    // and dirty layout so `oof` re-anchors to `cb` at (100, 50).
    h.commit(|tx| {
        tx.edit::<Transform>(cb).translate_x(10.0);
    });
    assert_eq!((h.rect(oof).x, h.rect(oof).y), (100.0, 50.0));

    // Removing the Transform re-anchors `oof` back to viewport (0, 0).
    h.commit(|tx| {
        tx.edit::<Transform>(cb).translate_x(0.0);
    });
    assert_eq!((h.rect(oof).x, h.rect(oof).y), (0.0, 0.0));

    // Shrink container to 250px so `oof` becomes `display: none`: toggling `cb`'s Transform must NOT dirty layout!
    h.commit(|tx| {
        tx.edit::<Layout>(cont).width(Length::points(250.0));
    });
    assert_eq!(h.width(oof), 0.0);
    {
        let mut tx = h.store.tx();
        tx.edit::<Transform>(cb).translate_x(10.0);
        tx.commit_into(&mut h.changes);
        h.layout.sync_changes(&h.store, &h.changes);
    }
    assert!(
        !h.relayout(VIEWPORT),
        "transform toggle with only display:none descendants must not dirty layout"
    );
}

#[test]
fn transformed_cb_flipping_contents_or_none_and_responsive_transform() {
    let mut h = Harness::default();
    let (cont, cb, fixed_child) = h.commit(|tx| {
        let cont = container(tx, ContainerType::InlineSize, Length::points(500.0));
        tx.edit::<Layout>(cont)
            .padding_left(Length::points(100.0))
            .padding_top(Length::points(50.0));

        // Transformed box at (100, 50):
        // - `@media (max-width: 799)` flips it to `display: contents` (drops CB claim)
        // - `@container (max-width: 250)` flips it to `display: none` (hides subtree)
        // Note: `@container` display is forbidden on nodes that may become `display: contents`,
        // so test `@media` contents and `@container` none on separate nodes below!
        let cb = tx.create();
        tx.edit::<Layout>(cb)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Transform>(cb).translate_x(10.0);
        tx.edit::<Responsive>(cb).style_rules(media_rules(vec![(
            MediaQuery::max_width(799),
            RowPatch::new().display(Display::Contents),
        )]).as_ref());

        let fixed_child = tx.create();
        tx.edit::<Layout>(fixed_child)
            .position(Position::Fixed)
            .width(Length::points(20.0))
            .height(Length::points(20.0))
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0));

        tx.set_children(cb, &[fixed_child]);
        tx.set_children(cont, &[cb]);
        tx.set_children(NodeId::ROOT, &[cont]);
        (cont, cb, fixed_child)
    });

    // At 1000px viewport: `cb` is a transformed box -> `fixed_child` anchors at (100, 50).
    assert_eq!((h.rect(fixed_child).x, h.rect(fixed_child).y), (100.0, 50.0));

    // At 700px viewport: `cb` becomes `display: contents` -> drops CB -> `fixed_child` jumps to (0, 0).
    assert!(h.relayout(vp(700.0)));
    assert_eq!((h.rect(fixed_child).x, h.rect(fixed_child).y), (0.0, 0.0));

    // Back to 1000px: `cb` regains CB -> `fixed_child` returns to (100, 50).
    assert!(h.relayout(vp(1000.0)));
    assert_eq!((h.rect(fixed_child).x, h.rect(fixed_child).y), (100.0, 50.0));

    // Second check: transformed CB with `@container` cancelling `translate_x` back to 0 (identity),
    // then base `Transform` adds `translate_y: 5` -> effective transform flips identity -> non-identity.
    let (cb2, fixed2) = h.commit(|tx| {
        let cb2 = tx.create();
        tx.edit::<Layout>(cb2)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Transform>(cb2).translate_x(10.0);
        let mut zero_tx = RowPatch::new();
        zero_tx.set(Transform::TRANSLATE_X, 0.0);
        tx.edit::<Responsive>(cb2).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(ContainerQuery::min_width(400)), zero_tx),
            StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(250)),
                RowPatch::new().display(Display::None),
            ),
        ])));
        let fixed2 = tx.create();
        tx.edit::<Layout>(fixed2)
            .position(Position::Fixed)
            .width(Length::points(20.0))
            .height(Length::points(20.0))
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0));
        tx.set_children(cb2, &[fixed2]);
        tx.set_children(cont, &[cb, cb2]);
        (cb2, fixed2)
    });

    // Container is 500px -> `@container` cancels translate_x to 0 -> effective transform is identity -> (0, 0).
    assert_eq!((h.rect(fixed2).x, h.rect(fixed2).y), (0.0, 0.0));

    // Mutating base `translate_y: 5` keeps `has_store_transform == true` (was true, still true),
    // but EFFECTIVE transform flips identity -> non-identity -> must dirty and re-anchor `fixed2` to `cb2`!
    h.commit(|tx| {
        tx.edit::<Transform>(cb2).translate_y(5.0);
    });
    assert_eq!(
        (h.rect(fixed2).x, h.rect(fixed2).y),
        (h.rect(cb2).x, h.rect(cb2).y),
        "effective transform flip under @container must dirty and re-anchor fixed descendant"
    );

    // Shrink container to 200px -> `@container (max-width: 250)` hides `cb2` and `fixed2`.
    h.commit(|tx| {
        tx.edit::<Layout>(cont).width(Length::points(200.0));
    });
    assert_eq!(h.width(cb2), 0.0);
    assert_eq!(h.width(fixed2), 0.0);
}

#[test]
fn inline_span_responsive_visibility_inherit_resolves_against_parent() {
    use nativeview_abi::TextRunFlags;

    let mut h = Harness::default();
    let (cont, para_vis, span_vis, para_hid, span_hid) = h.commit(|tx| {
        let cont = container(tx, ContainerType::InlineSize, Length::points(500.0));

        // Case 1: visible parent, span base `visibility: hidden`, `@container (max-width: 300)`
        // overrides with `visibility: inherit` -> must resolve to visible (parent's visibility),
        // not the span's own base `hidden`!
        let para_vis = tx.create();
        tx.edit::<TextContent>(para_vis).text("P1 ");
        let span_vis = tx.create();
        tx.edit::<TextContent>(span_vis).text("S1");
        tx.edit::<Visual>(span_vis).visibility(Visibility::Hidden);
        let mut inherit_patch = RowPatch::new();
        inherit_patch.set(Visual::VISIBILITY, Visibility::Inherit);
        tx.edit::<Responsive>(span_vis)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(300)),
                inherit_patch.clone(),
            )])));
        tx.set_children(para_vis, &[span_vis]);

        // Case 2: hidden parent, span base `visibility: visible`, `@container (max-width: 300)`
        // overrides with `visibility: inherit` -> must resolve to hidden (parent's visibility)!
        let para_hid = tx.create();
        tx.edit::<TextContent>(para_hid).text("P2 ");
        tx.edit::<Visual>(para_hid).visibility(Visibility::Hidden);
        let span_hid = tx.create();
        tx.edit::<TextContent>(span_hid).text("S2");
        tx.edit::<Visual>(span_hid).visibility(Visibility::Visible);
        tx.edit::<Responsive>(span_hid)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(300)),
                inherit_patch,
            )])));
        tx.set_children(para_hid, &[span_hid]);

        tx.set_children(cont, &[para_vis, para_hid]);
        tx.set_children(NodeId::ROOT, &[cont]);
        (cont, para_vis, span_vis, para_hid, span_hid)
    });

    let run_hidden = |h: &Harness, para: NodeId, span: NodeId| -> bool {
        h.layout
            .paragraphs()
            .paragraph_runs_slice(para)
            .iter()
            .find(|r| r.node_id == span)
            .expect("span run compiled")
            .run_flags
            .contains(TextRunFlags::HIDDEN)
    };

    // Container at 500px: base visibilities apply.
    assert!(run_hidden(&h, para_vis, span_vis), "base visibility:hidden hides S1");
    assert!(!run_hidden(&h, para_hid, span_hid), "base visibility:visible overrides hidden parent on S2");

    // Shrink container to 250px: `@container` `visibility: inherit` resolves against each parent.
    h.commit(|tx| {
        tx.edit::<Layout>(cont).width(Length::points(250.0));
    });
    assert!(!run_hidden(&h, para_vis, span_vis), "visibility:inherit must resolve against visible parent");
    assert!(run_hidden(&h, para_hid, span_hid), "visibility:inherit must resolve against hidden parent");
}
