//! CSS Conditional 5 / Containment 3 conformance of native `@container` resolution: per-feature
//! query container selection, `display: contents` gating, and out-of-flow cache keys.

#[path = "support/cq_harness.rs"]
mod cq_harness;

use cq_harness::{Harness, VIEWPORT, container, media_rules, querying_leaf};
use nativeview_engine::Viewport;
use nativeview_store::{Length, NodeId, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::{ContainerEnv, ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    ContainerType, Display, FlexDirection, Layout, Position, Responsive, TextContent,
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
        tx.edit::<Responsive>(height_leaf).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::min_height(250), RowPatch::new().width_px(22.0)),
            ContainerRule::new(
                ContainerQuery::min_width(800).and_min_height(250),
                RowPatch::new().height_px(33.0),
            ),
            ContainerRule::new(
                ContainerQuery::max_width(299).and_min_height(250),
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
        tx.edit::<Responsive>(contents).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(
                ContainerQuery::min_width(1),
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
        tx.edit::<Responsive>(wrapper).rules(media_rules(vec![(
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
        tx.edit::<Responsive>(section).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::min_width(480), RowPatch::new().font_size(30.0)),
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
        tx.edit::<Responsive>(section).container_rules(Some(&ContainerRules::new(vec![
            ContainerRule::new(ContainerQuery::min_width(480), RowPatch::new().font_size(30.0)),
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
