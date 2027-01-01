//! Native CSS `@container` size queries in `TaffyStoreLayout` (`[INV:container-query-cycle-free-single-pass]`).

use crate::cq_harness::{
    Harness, Leaves, VIEWPORT, build_card_grid, container, media_rules, querying_leaf,
    width_rules,
};
use nativeview_engine::Viewport;
use nativeview_store::{Length, NodeId, NvTable, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::{ContainerEnv, ContainerQuery};
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, Display, FlexDirection, GridLayout, GridTracks, Layout, Position, Responsive,
    TextContent, Typography, Visual,
};

const NARROW: ContainerQuery = ContainerQuery::max_width(479);
const WIDE: ContainerQuery = ContainerQuery::min_width(480);
const SWITCH: [(ContainerQuery, f32); 2] = [(NARROW, 40.0), (WIDE, 120.0)];

fn vp(width: f32) -> Viewport {
    Viewport { width, ..VIEWPORT }
}

#[test]
fn layout_table_stays_28_words() {
    assert_eq!(Layout::DESC.defaults.len(), nativeview_tables::tables::LAYOUT_WORDS);
    assert_eq!(Responsive::DESC.defaults.len(), 12);
}

#[test]
fn query_follows_container_resize_across_breakpoint() {
    let mut h = Harness::default();
    let (c, leaf) = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        let leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(c, &[leaf]);
        tx.set_children(NodeId::ROOT, &[c]);
        (c, leaf)
    });
    assert_eq!(h.width(leaf), 120.0);
    assert_eq!(h.layout.resolved_container_env(leaf), ContainerEnv::inline_size(600.0));

    // Half-open boundaries: 479.5 is narrow, 480.0 is wide.
    for (w, expect) in [(479.5, 40.0), (480.0, 120.0), (479.0, 40.0), (900.0, 120.0)] {
        h.commit(|tx| {
            tx.edit::<Layout>(c).width(Length::points(w));
        });
        assert_eq!(h.width(leaf), expect, "container width {w}");
    }
}

#[test]
fn content_box_excludes_padding_and_border() {
    let mut h = Harness::default();
    let leaf = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(500.0));
        tx.edit::<Layout>(c).padding_left(Length::points(10.0));
        tx.edit::<Visual>(c).border_width(6.0);
        let leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(c, &[leaf]);
        tx.set_children(NodeId::ROOT, &[c]);
        leaf
    });
    // 500 - 10 - 2 * 6 = 478 content px: narrow.
    assert_eq!(h.layout.resolved_container_env(leaf), ContainerEnv::inline_size(478.0));
    assert_eq!(h.width(leaf), 40.0);
}

#[test]
fn inline_size_container_has_zero_intrinsic_width() {
    let mut h = Harness::default();
    let (c, leaf) = h.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .align_items(nativeview_tables::tables::AlignItems::FlexStart);
        let c = tx.create();
        tx.edit::<Layout>(c)
            .container_type(ContainerType::InlineSize)
            .padding_left(Length::points(7.0))
            .padding_right(Length::points(3.0));
        let leaf = querying_leaf(tx, &SWITCH);
        tx.edit::<Layout>(leaf).width(Length::points(300.0));
        tx.set_children(c, &[leaf]);
        tx.set_children(NodeId::ROOT, &[c]);
        (c, leaf)
    });
    // Shrink-to-fit width ignores the 300px child: padding only (Chrome/Firefox/Safari agree).
    assert_eq!(h.width(c), 10.0);
    // Inline-size containment keeps the block axis content-sized.
    assert_eq!(h.rect(c).height, 10.0);
    assert_eq!(h.layout.resolved_container_env(leaf), ContainerEnv::inline_size(0.0));
}

#[test]
fn size_container_answers_height_queries_inline_size_does_not() {
    let mut h = Harness::default();
    let tall = [(ContainerQuery::min_height(200), 77.0)];
    let (sized, inline, a, b) = h.commit(|tx| {
        let sized = container(tx, ContainerType::Size, Length::points(300.0));
        tx.edit::<Layout>(sized).height(Length::points(250.0));
        let inline = container(tx, ContainerType::InlineSize, Length::points(300.0));
        tx.edit::<Layout>(inline).height(Length::points(250.0));
        let a = querying_leaf(tx, &tall);
        let b = querying_leaf(tx, &tall);
        tx.set_children(sized, &[a]);
        tx.set_children(inline, &[b]);
        tx.set_children(NodeId::ROOT, &[sized, inline]);
        (sized, inline, a, b)
    });
    assert_eq!(h.width(a), 77.0);
    assert_eq!(h.width(b), 10.0);
    assert_eq!(h.layout.resolved_container_env(a), ContainerEnv::size(300.0, 250.0));
    // `size` containment: no explicit height means 0 block size regardless of children.
    h.commit(|tx| {
        tx.edit::<Layout>(sized).height(Length::AUTO);
        tx.edit::<Layout>(inline).height(Length::AUTO);
    });
    assert_eq!(h.rect(sized).height, 0.0);
    assert_eq!(h.rect(inline).height, 10.0);
    assert_eq!(h.width(a), 10.0);
}

#[test]
fn nearest_container_wins_and_outer_restores_after_pop() {
    let mut h = Harness::default();
    let (inner_leaf, outer_leaf) = h.commit(|tx| {
        let outer = container(tx, ContainerType::InlineSize, Length::points(800.0));
        let inner = container(tx, ContainerType::InlineSize, Length::points(320.0));
        let inner_leaf = querying_leaf(tx, &SWITCH);
        let outer_leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(inner, &[inner_leaf]);
        tx.set_children(outer, &[inner, outer_leaf]);
        tx.set_children(NodeId::ROOT, &[outer]);
        (inner_leaf, outer_leaf)
    });
    assert_eq!(h.width(inner_leaf), 40.0);
    assert_eq!(h.width(outer_leaf), 120.0);
}

#[test]
fn no_container_never_matches_and_never_falls_back_to_viewport() {
    let mut h = Harness::default();
    let leaf = h.commit(|tx| {
        let leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(NodeId::ROOT, &[leaf]);
        leaf
    });
    assert_eq!(h.width(leaf), 10.0);
    assert_eq!(h.layout.resolved_container_env(leaf), ContainerEnv::NONE);
}

#[test]
fn container_never_queries_itself() {
    let mut h = Harness::default();
    let (outer, inner) = h.commit(|tx| {
        let outer = container(tx, ContainerType::InlineSize, Length::points(300.0));
        // `inner` is a container whose own rule must evaluate against `outer` (300px), not
        // against itself: a self-query would read its own 600px and flip to `WIDE`.
        let inner = container(tx, ContainerType::InlineSize, Length::points(600.0));
        tx.edit::<Responsive>(inner).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(NARROW), RowPatch::new().height_px(33.0)),
            StyleRule::new(RulePredicate::container(WIDE), RowPatch::new().height_px(66.0)),
        ])));
        tx.set_children(outer, &[inner]);
        tx.set_children(NodeId::ROOT, &[outer]);
        (outer, inner)
    });
    assert_eq!(h.rect(inner).height, 33.0);
    // Detaching the outer container leaves `inner` without an ancestor container: no rule applies.
    h.commit(|tx| {
        tx.edit::<Layout>(outer).container_type(ContainerType::Normal);
    });
    assert_eq!(h.rect(inner).height, 0.0);
}

#[test]
fn display_none_and_contents_never_establish_containers() {
    let mut h = Harness::default();
    let (contents_leaf, outer_leaf) = h.commit(|tx| {
        let outer = container(tx, ContainerType::InlineSize, Length::points(300.0));
        let contents = tx.create();
        tx.edit::<Layout>(contents)
            .display(Display::Contents)
            .container_type(ContainerType::InlineSize)
            .width(Length::points(900.0));
        let contents_leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(contents, &[contents_leaf]);
        let outer_leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(outer, &[contents, outer_leaf]);
        tx.set_children(NodeId::ROOT, &[outer]);
        (contents_leaf, outer_leaf)
    });
    // The contents node is skipped: its child queries `outer` (300px).
    assert_eq!(h.width(contents_leaf), 40.0);
    assert_eq!(h.width(outer_leaf), 40.0);
}

#[test]
fn fixed_width_wrapper_does_not_serve_stale_cache_on_container_resize() {
    let mut h = Harness::default();
    let leaf = h.commit(|tx| {
        // Container = 50% of the viewport; wrapper is a fixed 200px, so the leaf's Taffy input is
        // identical across viewport resizes and only the container env changes.
        let c = container(tx, ContainerType::InlineSize, Length::percent(50.0));
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper).width(Length::points(200.0));
        let leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(wrapper, &[leaf]);
        tx.set_children(c, &[wrapper]);
        tx.set_children(NodeId::ROOT, &[c]);
        leaf
    });
    assert_eq!(h.width(leaf), 120.0); // 500px container
    for (w, expect) in [(900.0, 40.0), (1000.0, 120.0), (959.0, 40.0), (960.0, 120.0)] {
        assert!(h.relayout(vp(w)));
        assert_eq!(h.width(leaf), expect, "viewport {w}");
    }
    // Clean frame: nothing changed, no pass.
    assert!(!h.relayout(vp(960.0)));
}

#[test]
fn out_of_flow_descendant_queries_its_dom_ancestor_container() {
    let mut h = Harness::default();
    let badge = h.commit(|tx| {
        // The containing block (`positioned`, 900px) sits OUTSIDE the 300px container: CSS
        // resolves `@container` against the flat-tree ancestor, never the containing block.
        let positioned = tx.create();
        tx.edit::<Layout>(positioned)
            .position(Position::Relative)
            .width(Length::points(900.0));
        let c = container(tx, ContainerType::InlineSize, Length::points(300.0));
        let badge = querying_leaf(tx, &SWITCH);
        tx.edit::<Layout>(badge).position(Position::Absolute);
        tx.set_children(c, &[badge]);
        tx.set_children(positioned, &[c]);
        tx.set_children(NodeId::ROOT, &[positioned]);
        badge
    });
    assert_eq!(h.width(badge), 40.0);
    assert_eq!(h.layout.resolved_container_env(badge), ContainerEnv::inline_size(300.0));
}

#[test]
fn container_query_switches_grid_template() {
    let mut h = Harness::default();
    // A hidden holder keeps the 3-column `GridTracks` resource alive so the rule can reference it.
    let holder = h.commit(|tx| {
        let holder = tx.create();
        tx.edit::<Layout>(holder).display(Display::None);
        tx.edit::<GridLayout>(holder)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_minmax_zero_fr(3)])));
        tx.set_children(NodeId::ROOT, &[holder]);
        holder
    });
    let three = h.store.row::<GridLayout>(holder).template_columns();
    let (c, cells) = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        let grid = tx.create();
        tx.edit::<Layout>(grid).display(Display::Grid);
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_minmax_zero_fr(1)])));
        tx.edit::<Responsive>(grid).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(WIDE), RowPatch::new().grid_cols_id(three)),
        ])));
        let cells: Vec<NodeId> = (0..3)
            .map(|_| {
                let cell = tx.create();
                tx.edit::<Layout>(cell).height(Length::points(10.0));
                cell
            })
            .collect();
        tx.set_children(grid, &cells);
        tx.set_children(c, &[grid]);
        tx.set_children(NodeId::ROOT, &[holder, c]);
        (c, cells)
    });
    assert_eq!(h.width(cells[0]), 200.0);
    assert_eq!(h.rect(cells[2]).y, h.rect(cells[0]).y);
    h.commit(|tx| {
        tx.edit::<Layout>(c).width(Length::points(400.0));
    });
    assert_eq!(h.width(cells[0]), 400.0);
    assert!(h.rect(cells[2]).y > h.rect(cells[0]).y);
}

#[test]
fn container_typography_changes_paragraph_measurement() {
    let mut h = Harness::default();
    let (c, text) = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        let text = tx.create();
        tx.edit::<TextContent>(text).text("responsive heading");
        tx.edit::<Typography>(text).font_size(16.0);
        tx.edit::<Responsive>(text).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(WIDE), RowPatch::new().font_size(32.0)),
        ])));
        tx.set_children(c, &[text]);
        tx.set_children(NodeId::ROOT, &[c]);
        (c, text)
    });
    let wide = h.rect(text).height;
    h.commit(|tx| {
        tx.edit::<Layout>(c).width(Length::points(400.0));
    });
    let narrow = h.rect(text).height;
    assert!(wide > narrow, "32px text ({wide}) must be taller than 16px text ({narrow})");
    h.commit(|tx| {
        tx.edit::<Layout>(c).width(Length::points(700.0));
    });
    assert_eq!(h.rect(text).height, wide);
}

#[test]
fn media_rule_can_establish_a_container() {
    let mut h = Harness::default();
    let leaf = h.commit(|tx| {
        let c = container(tx, ContainerType::Normal, Length::points(600.0));
        tx.edit::<Responsive>(c).style_rules(media_rules(vec![(
            MediaQuery::min_width(800),
            RowPatch::new().container_inline_size(),
        )]).as_ref());
        let leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(c, &[leaf]);
        tx.set_children(NodeId::ROOT, &[c]);
        leaf
    });
    assert_eq!(h.width(leaf), 120.0); // viewport 1000 >= 800: container on
    assert!(h.relayout(vp(700.0)));
    assert_eq!(h.width(leaf), 10.0); // container off: no ancestor container
}

#[test]
fn counters_return_to_zero_after_unmount() {
    let mut h = Harness::default();
    let grid = build_card_grid(&mut h, 4, 3, true, Leaves::Flipping);
    assert_eq!(h.layout.container_node_count(), 4);
    assert_eq!(h.layout.responsive_node_count(), 12);
    assert_eq!(h.width(grid.leaves[0]), 120.0);
    h.commit(|tx| {
        tx.remove(grid.column);
    });
    assert_eq!(h.layout.container_node_count(), 0);
    assert_eq!(h.layout.responsive_node_count(), 0);
}

#[test]
fn rule_edits_and_container_type_toggles_relayout() {
    let mut h = Harness::default();
    let (c, leaf) = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        let leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(c, &[leaf]);
        tx.set_children(NodeId::ROOT, &[c]);
        (c, leaf)
    });
    h.commit(|tx| {
        tx.edit::<Responsive>(leaf).style_rules(width_rules(&[(WIDE, 222.0)]).as_ref());
    });
    assert_eq!(h.width(leaf), 222.0);
    h.commit(|tx| {
        tx.edit::<Layout>(c).container_type(ContainerType::Normal);
    });
    assert_eq!(h.width(leaf), 10.0);
    h.commit(|tx| {
        tx.edit::<Layout>(c).container_type(ContainerType::Size);
    });
    assert_eq!(h.width(leaf), 222.0);
}

#[test]
fn dry_run_measure_matches_committed_layout_and_leaves_it_untouched() {
    let mut h = Harness::default();
    let grid = build_card_grid(&mut h, 2, 2, true, Leaves::Flipping);
    let before = h.rect(grid.leaves[0]);
    let m = h.layout.measure_root(
        &h.store,
        grid.cards[0],
        nativeview_layout::SizeConstraints {
            min_w: 0.0,
            min_h: 0.0,
            max_w: 300.0,
            max_h: f32::INFINITY,
        },
        false,
    );
    // Card is an inline-size container: its measured width is its definite constraint, height
    // follows the 2 narrow (300 < 480) 10px leaves.
    assert_eq!(m.height, 20.0);
    assert_eq!(h.rect(grid.leaves[0]), before);
    assert!(!h.relayout(VIEWPORT));
}

#[test]
fn single_pass_terminates_on_self_sizing_torture_tree() {
    // A leaf that would grow its container past the breakpoint if containment were missing:
    // narrow => 600px wide (> 480), wide => 40px. Without size containment an auto-width
    // container would oscillate; with it the container width never depends on the leaf.
    let mut h = Harness::default();
    let (c, leaf) = h.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .align_items(nativeview_tables::tables::AlignItems::FlexStart);
        let c = tx.create();
        tx.edit::<Layout>(c).container_type(ContainerType::InlineSize);
        let leaf = querying_leaf(tx, &[(NARROW, 600.0), (WIDE, 40.0)]);
        tx.set_children(c, &[leaf]);
        tx.set_children(NodeId::ROOT, &[c]);
        (c, leaf)
    });
    assert_eq!(h.width(c), 0.0);
    assert_eq!(h.width(leaf), 600.0);
    assert!(!h.relayout(VIEWPORT), "a converged tree needs no second pass");
}

#[test]
fn hidden_by_visual_border_rule_updates_env() {
    // `@media` patching the container's border feeds its committed content-box env.
    let mut h = Harness::default();
    let leaf = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(484.0));
        tx.edit::<Responsive>(c).style_rules(media_rules(vec![(
            MediaQuery::min_width(900),
            RowPatch::new().border_width(4.0),
        )]).as_ref());
        let leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(c, &[leaf]);
        tx.set_children(NodeId::ROOT, &[c]);
        leaf
    });
    assert_eq!(h.layout.resolved_container_env(leaf), ContainerEnv::inline_size(476.0));
    assert_eq!(h.width(leaf), 40.0);
    assert!(h.relayout(vp(800.0)));
    assert_eq!(h.layout.resolved_container_env(leaf), ContainerEnv::inline_size(484.0));
    assert_eq!(h.width(leaf), 120.0);
}

#[test]
fn inherited_container_typography_tracks_outer_resize_through_fixed_inner_container() {
    // `section` (inside the 50%-wide outer container) sets font-size by `@container`; the text
    // sits in a fixed 300px inner container, so its own env and Taffy input never change.
    let mut h = Harness::default();
    let text = h.commit(|tx| {
        let outer = container(tx, ContainerType::InlineSize, Length::percent(50.0));
        let section = tx.create();
        tx.edit::<Responsive>(section).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(WIDE), RowPatch::new().font_size(30.0).line_height_px(44.0)),
        ])));
        let inner = container(tx, ContainerType::InlineSize, Length::points(300.0));
        let text = tx.create();
        tx.edit::<TextContent>(text).text("inherited");
        tx.set_children(inner, &[text]);
        tx.set_children(section, &[inner]);
        tx.set_children(outer, &[section]);
        tx.set_children(NodeId::ROOT, &[outer]);
        text
    });
    let font_size = |h: &Harness| h.layout.paragraphs().paragraph_runs_slice(text)[0].font_size;
    let line_height = |h: &Harness| h.layout.paragraphs().paragraph_runs_slice(text)[0].line_height;
    let wide = h.rect(text).height;
    assert_eq!((font_size(&h), line_height(&h), wide), (30.0, 44.0, 44.0));
    assert!(h.relayout(vp(800.0))); // outer 400px: narrow
    assert!(h.rect(text).height < wide);
    assert_eq!(font_size(&h), nativeview_layout::ResolvedTextStyle::default().font_size);
    assert_eq!(line_height(&h), 0.0, "the height of the font");
    assert!(h.relayout(vp(1000.0)));
    assert_eq!(h.rect(text).height, wide);
    assert_eq!(font_size(&h), 30.0);
}

#[test]
fn committed_runs_keep_container_typography_across_unrelated_edits() {
    let mut h = Harness::default();
    let (text, other) = h.commit(|tx| {
        let c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        let text = tx.create();
        tx.edit::<TextContent>(text).text("sticky size");
        tx.edit::<Responsive>(text).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::container(WIDE), RowPatch::new().font_size(24.0)),
        ])));
        let other = tx.create();
        tx.set_children(c, &[text, other]);
        tx.set_children(NodeId::ROOT, &[c]);
        (text, other)
    });
    let runs = |h: &Harness| h.layout.paragraphs().paragraph_runs_slice(text)[0].font_size;
    assert_eq!(runs(&h), 24.0);
    // A paint-only edit elsewhere, then a text edit recompiling the paragraph before layout:
    // the committed runs must keep the container typography.
    h.commit(|tx| {
        tx.edit::<Visual>(other).opacity(0.5);
    });
    assert_eq!(runs(&h), 24.0);
    h.commit(|tx| {
        tx.edit::<TextContent>(text).text("sticky size!");
    });
    assert_eq!(runs(&h), 24.0);
}

#[test]
fn percent_padding_resolves_against_the_containing_block_content_width() {
    let mut h = Harness::default();
    let leaf = h.commit(|tx| {
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .width(Length::points(1000.0))
            .padding_left(Length::points(100.0));
        // Taffy resolves the 10% against the parent's 900px content box: 90px, not 100px.
        let c = container(tx, ContainerType::InlineSize, Length::points(600.0));
        tx.edit::<Layout>(c).padding_left(Length::percent(10.0));
        let leaf = querying_leaf(tx, &SWITCH);
        tx.set_children(c, &[leaf]);
        tx.set_children(parent, &[c]);
        tx.set_children(NodeId::ROOT, &[parent]);
        leaf
    });
    assert_eq!(h.layout.resolved_container_env(leaf), ContainerEnv::inline_size(510.0));
    assert_eq!(h.width(leaf), 120.0);
}
