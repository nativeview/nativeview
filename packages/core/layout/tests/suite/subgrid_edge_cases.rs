//! W3C CSS Grid Level 2 `subgrid` regression tests pinning all S6 review findings:
//! - Blocker 1: Explicit `gap: 0px` overrides parent gap while unset (`Length::AUTO`) inherits
//! - Blocker 2: Nested column-only subgrid measures wrapped text at adopted parent column width
//! - Blocker 3: Mixed LTR/RTL directions (LTR owner + RTL subgrid, RTL owner + LTR subgrid, RTL+RTL)
//! - Blocker 4: 2D auto-placement overflow advances across primary tracks; oversized spans never overlap
//! - Blocker 5: `position: relative` subgrid moves its children with it
//! - Important 6: Nested orthogonal subgrids (row-subgrid -> col-subgrid & col-subgrid -> row-subgrid)
//! - Important 7: Column rerun pass updates 2D & row-only subgrid descendant widths
//! - Important 8 & 9: Subgrid `min`/`max` + margin floors and percentage padding consistency
//! - Important 10: `@container` size queries registered on subgrid containers
//! - Important 12: OOF (`position: absolute`) explicit `grid-column`/`grid-row` static-position grid area
//! - Important 13: Column-only subgrid `repeat(auto-fill, ...)` independent rows expand under definite height
//! - Nit 18: `display: contents` inside subgrid, `grid-auto-flow: dense`, dynamic `subgrid` toggle

use nativeview_engine::Viewport;
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, GridLine, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    AlignItems, ContainerType, Direction, Display, FlexDirection, GridAutoFlow, GridItem,
    GridLayout, GridTracks, Layout, Position, Responsive, TextContent, core_realization_order,
};

const VP: Viewport = Viewport {
    width: 1000.0,
    height: 800.0,
    scale_factor: 1.0,
};

fn new_store() -> NodeStore {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    store
}

fn mount_under_root(tx: &mut Transaction<'_>, grids: &[NodeId]) {
    tx.set_children(NodeId::ROOT, grids);
    tx.edit::<Layout>(NodeId::ROOT)
        .display(Display::Flex)
        .flex_direction(FlexDirection::Column)
        .align_items(AlignItems::FlexStart);
}

fn approx(a: f32, b: f32, msg: &str) {
    assert!((a - b).abs() < 0.05, "{msg}: got {a}, expected {b}");
}

#[test]
fn blocker1_explicit_zero_gap_overrides_parent_gap_while_unset_inherits() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (a_items, b_items, sg_b) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg_a = tx.create(); // unset column_gap (Length::AUTO) -> inherits 24px
        let sg_b = tx.create(); // explicit column_gap(0px) -> overrides to 0px!
        let a_items: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        let b_items: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        tx.set_children(grid, &[sg_a, sg_b]);
        tx.set_children(sg_a, &a_items);
        tx.set_children(sg_b, &b_items);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .column_gap(Length::points(24.0))
            .row_gap(Length::points(10.0));
        tx.edit::<GridLayout>(grid).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::px(80.0),
            GridSingleTrack::px(80.0),
            GridSingleTrack::px(80.0),
        ])));

        let sub = GridTracks::subgrid();
        tx.edit::<Layout>(sg_a).display(Display::Grid);
        tx.edit::<GridLayout>(sg_a).template_columns(Some(&sub));
        tx.edit::<GridItem>(sg_a)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(1));

        tx.edit::<Layout>(sg_b)
            .display(Display::Grid)
            .column_gap(Length::points(0.0));
        tx.edit::<GridLayout>(sg_b).template_columns(Some(&sub));
        tx.edit::<GridItem>(sg_b)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(2));

        for &id in a_items.iter().chain(b_items.iter()) {
            tx.edit::<Layout>(id).height(Length::points(20.0));
        }
        tx.commit_into(&mut changes);
        (a_items, b_items, sg_b)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let gap_of = |layout: &TaffyStoreLayout, items: &[NodeId]| {
        let r0 = layout.layout_of(items[0]).unwrap();
        let r1 = layout.layout_of(items[1]).unwrap();
        let r2 = layout.layout_of(items[2]).unwrap();
        (r1.x - (r0.x + r0.width), r2.x - (r1.x + r1.width))
    };

    let (ga1, ga2) = gap_of(&layout, &a_items);
    approx(ga1, 24.0, "unset subgrid inherits parent 24px gap 1");
    approx(ga2, 24.0, "unset subgrid inherits parent 24px gap 2");

    let (gb1, gb2) = gap_of(&layout, &b_items);
    approx(gb1, 0.0, "explicit column-gap: 0px overrides parent gap 1 to 0");
    approx(gb2, 0.0, "explicit column-gap: 0px overrides parent gap 2 to 0");
    // Children touch seamlessly across parent's 24px gutters: [80+12=92, 80+24=104, 80+12=92]!
    approx(layout.layout_of(b_items[0]).unwrap().width, 92.0, "b[0] expanded into gutter");
    approx(layout.layout_of(b_items[1]).unwrap().width, 104.0, "b[1] expanded into both gutters");
    approx(layout.layout_of(b_items[2]).unwrap().width, 92.0, "b[2] expanded into gutter");

    // Resetting column_gap back to Length::AUTO resumes inheriting parent's 24px gap!
    let mut ch2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(sg_b).column_gap(Length::AUTO);
        tx.commit_into(&mut ch2);
    }
    layout.sync_changes(&store, &ch2);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    let (gb1_reset, gb2_reset) = gap_of(&layout, &b_items);
    approx(gb1_reset, 24.0, "reset to AUTO resumes inheriting 24px gap 1");
    approx(gb2_reset, 24.0, "reset to AUTO resumes inheriting 24px gap 2");
}

#[test]
fn blocker2_nested_column_only_subgrid_measures_wrapped_text_at_adopted_width() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, sg1, sg2, text_leaf, ref_leaf) = {
        let mut tx = store.tx();
        let grid = tx.create();
        let ref_box = tx.create();
        let ref_leaf = tx.create();
        mount_under_root(&mut tx, &[grid, ref_box]);

        let sg1 = tx.create();
        let sg2 = tx.create();
        let text_leaf = tx.create();
        tx.set_children(grid, &[sg1]);
        tx.set_children(sg1, &[sg2]);
        tx.set_children(sg2, &[text_leaf]);
        tx.set_children(ref_box, &[ref_leaf]);

        let paragraph = "Nested column-only subgrid wrapped text must receive the adopted 200px \
            column width from the outer grid during block sizing instead of zero width.";

        // Reference standalone box of width 200px with identical text to assert exact height!
        tx.edit::<Layout>(ref_box)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(200.0));
        tx.edit::<TextContent>(ref_leaf).text(paragraph);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .width(Length::points(400.0));
        tx.edit::<GridLayout>(grid).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::px(100.0),
            GridSingleTrack::px(200.0),
            GridSingleTrack::px(100.0),
        ])));

        let sub = GridTracks::subgrid();
        tx.edit::<Layout>(sg1).display(Display::Grid);
        tx.edit::<GridLayout>(sg1).template_columns(Some(&sub));
        tx.edit::<GridItem>(sg1)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4));

        // Nested column-only subgrid SG2 adopting only col 2 (200px wide), independent auto rows!
        tx.edit::<Layout>(sg2).display(Display::Grid);
        tx.edit::<GridLayout>(sg2).template_columns(Some(&sub));
        tx.edit::<GridItem>(sg2)
            .column_start(GridLine::Line(2))
            .column_end(GridLine::Line(3));
        tx.edit::<TextContent>(text_leaf).text(paragraph);

        tx.commit_into(&mut changes);
        (grid, sg1, sg2, text_leaf, ref_leaf)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let expected_h = layout.layout_of(ref_leaf).unwrap().height;
    assert!(expected_h > 30.0, "wrapped paragraph should be multi-line, got {expected_h}");

    let r_sg2 = layout.layout_of(sg2).unwrap();
    let r_leaf = layout.layout_of(text_leaf).unwrap();
    approx(r_sg2.width, 200.0, "SG2 adopts 200px middle column");
    approx(r_leaf.width, 200.0, "text_leaf spans 200px column");
    approx(r_leaf.height, expected_h, "text_leaf height matches 200px-wide reference");
    approx(r_sg2.height, expected_h, "SG2 height matches wrapped text");
    approx(layout.layout_of(sg1).unwrap().height, expected_h, "SG1 height matches SG2");
    approx(layout.layout_of(grid).unwrap().height, expected_h, "outer grid row height matches SG1");
}

#[test]
fn blocker3_mixed_ltr_and_rtl_direction_between_owner_grid_and_subgrid() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (a_sg, a0, a1, b_sg, b0, b1, c_sg, c0, c1) = {
        let mut tx = store.tx();
        let g_ltr_rtl = tx.create();
        let g_rtl_ltr = tx.create();
        let g_rtl_rtl = tx.create();
        mount_under_root(&mut tx, &[g_ltr_rtl, g_rtl_ltr, g_rtl_rtl]);

        let cols = GridTracks::from_single(&[
            GridSingleTrack::px(100.0),
            GridSingleTrack::px(150.0),
        ]);
        let sub = GridTracks::subgrid();

        let build_case = |tx: &mut Transaction<'_>,
                          grid: NodeId,
                          owner_dir: Direction,
                          sg_dir: Direction| {
            let sg = tx.create();
            let c0 = tx.create();
            let c1 = tx.create();
            tx.set_children(grid, &[sg]);
            tx.set_children(sg, &[c0, c1]);
            tx.edit::<Layout>(grid)
                .display(Display::Grid)
                .direction(owner_dir)
                .column_gap(Length::points(10.0));
            tx.edit::<GridLayout>(grid).template_columns(Some(&cols));
            tx.edit::<Layout>(sg)
                .display(Display::Grid)
                .direction(sg_dir)
                .padding_left(Length::points(8.0))
                .padding_right(Length::points(12.0));
            tx.edit::<GridLayout>(sg).template_columns(Some(&sub));
            tx.edit::<GridItem>(sg)
                .column_start(GridLine::Line(1))
                .column_end(GridLine::Line(3));
            tx.edit::<Layout>(c0).height(Length::points(20.0));
            tx.edit::<Layout>(c1).height(Length::points(20.0));
            (sg, c0, c1)
        };

        let (a_sg, a0, a1) = build_case(&mut tx, g_ltr_rtl, Direction::Ltr, Direction::Rtl);
        let (b_sg, b0, b1) = build_case(&mut tx, g_rtl_ltr, Direction::Rtl, Direction::Ltr);
        let (c_sg, c0, c1) = build_case(&mut tx, g_rtl_rtl, Direction::Rtl, Direction::Rtl);
        tx.commit_into(&mut changes);
        (a_sg, a0, a1, b_sg, b0, b1, c_sg, c0, c1)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Case A: LTR owner (tracks [0..100], [110..260]), RTL subgrid (pad-left=8, pad-right=12).
    let r_asg = layout.layout_of(a_sg).unwrap();
    let r_a0 = layout.layout_of(a0).unwrap();
    let r_a1 = layout.layout_of(a1).unwrap();
    approx(r_a0.x - r_asg.x, 8.0, "LTR owner + RTL sg: c0 x = pad-left");
    approx(r_a0.width, 92.0, "LTR owner + RTL sg: c0 width = 100 - 8 (not 0!)");
    approx(r_a1.x - r_asg.x, 110.0, "LTR owner + RTL sg: c1 x = 100 + 10");
    approx(r_a1.width, 138.0, "LTR owner + RTL sg: c1 width = 150 - 12 (not 0!)");

    // Case B: RTL owner (track 0 = [160..260], track 1 = [0..150]), LTR subgrid (pad-left=8, pad-right=12).
    let r_bsg = layout.layout_of(b_sg).unwrap();
    let r_b0 = layout.layout_of(b0).unwrap();
    let r_b1 = layout.layout_of(b1).unwrap();
    approx(r_b0.x - r_bsg.x, 160.0, "RTL owner + LTR sg: c0 sits on right track [160..248]");
    approx(r_b0.width, 88.0, "RTL owner + LTR sg: c0 width = 100 - pad-right(12)");
    approx(r_b1.x - r_bsg.x, 8.0, "RTL owner + LTR sg: c1 sits on left track [8..150]");
    approx(r_b1.width, 142.0, "RTL owner + LTR sg: c1 width = 150 - pad-left(8)");

    // Case C: RTL owner + RTL subgrid.
    let r_csg = layout.layout_of(c_sg).unwrap();
    let r_c0 = layout.layout_of(c0).unwrap();
    let r_c1 = layout.layout_of(c1).unwrap();
    approx(r_c0.x - r_csg.x, 160.0, "RTL+RTL: c0 x");
    approx(r_c0.width, 88.0, "RTL+RTL: c0 width");
    approx(r_c1.x - r_csg.x, 8.0, "RTL+RTL: c1 x");
    approx(r_c1.width, 142.0, "RTL+RTL: c1 width");
}

#[test]
fn blocker4_auto_placement_2d_overflow_and_oversized_spans_do_not_overlap() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (ov_sg, ov_items, pri_sg, pri_0, pri_wide, sec_sg, sec_0, sec_tall) = {
        let mut tx = store.tx();
        let g1 = tx.create();
        let g2 = tx.create();
        let g3 = tx.create();
        mount_under_root(&mut tx, &[g1, g2, g3]);
        let sub = GridTracks::subgrid();

        // Case A: 2x2 2D subgrid with 6 auto-placed items -> items 4 & 5 advance across cols 0, 1!
        let ov_sg = tx.create();
        let ov_items: Vec<NodeId> = (0..6).map(|_| tx.create()).collect();
        tx.set_children(g1, &[ov_sg]);
        tx.set_children(ov_sg, &ov_items);
        tx.edit::<Layout>(g1).display(Display::Grid);
        tx.edit::<GridLayout>(g1)
            .template_columns(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(100.0),
                GridSingleTrack::px(100.0),
            ])))
            .template_rows(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(40.0),
                GridSingleTrack::px(40.0),
            ])));
        tx.edit::<Layout>(ov_sg).display(Display::Grid);
        tx.edit::<GridLayout>(ov_sg)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<GridItem>(ov_sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3))
            .row_start(GridLine::Line(1))
            .row_end(GridLine::Line(3));

        // Case B: Oversized primary span (`span 4` in 2-col subgrid) must NOT overlap item 0 on row 0!
        let pri_sg = tx.create();
        let pri_0 = tx.create();
        let pri_wide = tx.create();
        tx.set_children(g2, &[pri_sg]);
        tx.set_children(pri_sg, &[pri_0, pri_wide]);
        tx.edit::<Layout>(g2).display(Display::Grid);
        tx.edit::<GridLayout>(g2).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::px(100.0),
            GridSingleTrack::px(100.0),
        ])));
        tx.edit::<Layout>(pri_sg).display(Display::Grid);
        tx.edit::<GridLayout>(pri_sg)
            .template_columns(Some(&sub))
            .auto_rows(Some(&GridTracks::from_single(&[GridSingleTrack::px(30.0)])));
        tx.edit::<GridItem>(pri_sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3));
        tx.edit::<GridItem>(pri_wide).column_start(GridLine::Span(4));

        // Case C: Oversized secondary span (`span 3` in 3x2 2D subgrid) must NOT overlap item 0 at col 0!
        let sec_sg = tx.create();
        let sec_0 = tx.create();
        let sec_tall = tx.create();
        tx.set_children(g3, &[sec_sg]);
        tx.set_children(sec_sg, &[sec_0, sec_tall]);
        tx.edit::<Layout>(g3).display(Display::Grid);
        tx.edit::<GridLayout>(g3)
            .template_columns(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(80.0),
                GridSingleTrack::px(80.0),
                GridSingleTrack::px(80.0),
            ])))
            .template_rows(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(30.0),
                GridSingleTrack::px(30.0),
            ])));
        tx.edit::<Layout>(sec_sg).display(Display::Grid);
        tx.edit::<GridLayout>(sec_sg)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<GridItem>(sec_sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(1))
            .row_end(GridLine::Line(3));
        tx.edit::<GridItem>(sec_tall).row_start(GridLine::Span(3));

        tx.commit_into(&mut changes);
        (ov_sg, ov_items, pri_sg, pri_0, pri_wide, sec_sg, sec_0, sec_tall)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Case A: item 4 -> (col 0, row 1), item 5 -> (col 1, row 1)!
    let r_ov = layout.layout_of(ov_sg).unwrap();
    let r4 = layout.layout_of(ov_items[4]).unwrap();
    let r5 = layout.layout_of(ov_items[5]).unwrap();
    approx(r4.x - r_ov.x, 0.0, "2D overflow item 4 in col 0");
    approx(r4.y - r_ov.y, 40.0, "2D overflow item 4 clamped to row 1");
    approx(r5.x - r_ov.x, 100.0, "2D overflow item 5 advances to col 1 (not stacked in col 0!)");
    approx(r5.y - r_ov.y, 40.0, "2D overflow item 5 clamped to row 1");

    // Case B: oversized primary span moves to row 1 (y=30), spanning full 200px!
    let r_pri = layout.layout_of(pri_sg).unwrap();
    let r_p0 = layout.layout_of(pri_0).unwrap();
    let r_pw = layout.layout_of(pri_wide).unwrap();
    approx(r_p0.y - r_pri.y, 0.0, "pri_0 on row 0");
    approx(r_pw.y - r_pri.y, 30.0, "oversized primary span advances to row 1 without overlapping pri_0");
    approx(r_pw.width, 200.0, "oversized primary span clamped to 2 cols = 200px");

    // Case C: oversized secondary span moves to col 1 (x=80), spanning full 60px!
    let r_sec = layout.layout_of(sec_sg).unwrap();
    let r_s0 = layout.layout_of(sec_0).unwrap();
    let r_st = layout.layout_of(sec_tall).unwrap();
    approx(r_s0.x - r_sec.x, 0.0, "sec_0 in col 0");
    approx(r_st.x - r_sec.x, 80.0, "oversized secondary span advances to col 1 without overlapping sec_0");
    approx(r_st.height, 60.0, "oversized secondary span clamped to 2 rows = 60px");
}

#[test]
fn blocker5_relative_positioned_subgrid_moves_children_with_it() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, sg, child) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg = tx.create();
        let child = tx.create();
        tx.set_children(grid, &[sg]);
        tx.set_children(sg, &[child]);

        tx.edit::<Layout>(grid).display(Display::Grid);
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::from_single(&[GridSingleTrack::px(200.0)])))
            .template_rows(Some(&GridTracks::from_single(&[GridSingleTrack::px(100.0)])));

        let sub = GridTracks::subgrid();
        tx.edit::<Layout>(sg)
            .display(Display::Grid)
            .position(Position::Relative)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(30.0));
        tx.edit::<GridLayout>(sg)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<GridItem>(sg)
            .column_start(GridLine::Line(1))
            .row_start(GridLine::Line(1));

        tx.commit_into(&mut changes);
        (grid, sg, child)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let gr = layout.layout_of(grid).unwrap();
    let sgr = layout.layout_of(sg).unwrap();
    let cr = layout.layout_of(child).unwrap();
    approx(sgr.x - gr.x, 20.0, "relative subgrid shifted +20x");
    approx(sgr.y - gr.y, 30.0, "relative subgrid shifted +30y");
    approx(cr.x - gr.x, 20.0, "subgrid child moved +20x with relative subgrid");
    approx(cr.y - gr.y, 30.0, "subgrid child moved +30y with relative subgrid");
    approx(cr.width, 200.0, "subgrid child keeps full 200px width");
    approx(cr.height, 100.0, "subgrid child keeps full 100px height");
}

#[test]
fn important6_nested_orthogonal_subgrids_both_orientations() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (pa_sg1, pa_items, pb_sg1, pb_sib_r1, pb_sib_r2, pb_items) = {
        let mut tx = store.tx();
        let g_a = tx.create();
        let g_b = tx.create();
        mount_under_root(&mut tx, &[g_a, g_b]);
        let sub = GridTracks::subgrid();

        // Pattern A: Outer row-only subgrid SG1 (owns cols `70px auto 1fr`, gap 10px) containing
        // inner column-only subgrid SG2 adopting SG1's independent columns!
        let pa_sg1 = tx.create();
        let pa_sg2 = tx.create();
        let pa_items: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        tx.set_children(g_a, &[pa_sg1]);
        tx.set_children(pa_sg1, &[pa_sg2]);
        tx.set_children(pa_sg2, &pa_items);

        tx.edit::<Layout>(g_a)
            .display(Display::Grid)
            .width(Length::points(300.0));
        tx.edit::<GridLayout>(g_a)
            .template_columns(Some(&GridTracks::from_single(&[GridSingleTrack::fr(1.0)])))
            .template_rows(Some(&GridTracks::from_single(&[
                GridSingleTrack::auto(),
                GridSingleTrack::auto(),
            ])));

        tx.edit::<Layout>(pa_sg1)
            .display(Display::Grid)
            .column_gap(Length::points(10.0));
        tx.edit::<GridLayout>(pa_sg1)
            .template_rows(Some(&sub))
            .template_columns(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(70.0),
                GridSingleTrack::auto(),
                GridSingleTrack::fr(1.0),
            ])));
        tx.edit::<GridItem>(pa_sg1)
            .row_start(GridLine::Line(1))
            .row_end(GridLine::Line(3));

        tx.edit::<Layout>(pa_sg2).display(Display::Grid);
        tx.edit::<GridLayout>(pa_sg2).template_columns(Some(&sub));
        tx.edit::<GridItem>(pa_sg2)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(1));
        tx.edit::<Layout>(pa_items[0]).height(Length::points(25.0));
        tx.edit::<Layout>(pa_items[1]).min_width(Length::points(110.0)).height(Length::points(25.0));
        tx.edit::<Layout>(pa_items[2]).height(Length::points(25.0));

        // Pattern B: Outer column-only subgrid SG1 (owns rows `auto auto`, gap 10px) containing
        // inner row-only subgrid SG2 adopting SG1's independent rows!
        let pb_sg1 = tx.create();
        let pb_sg2 = tx.create();
        let pb_sib_r1 = tx.create();
        let pb_sib_r2 = tx.create();
        let pb_items: Vec<NodeId> = (0..2).map(|_| tx.create()).collect();
        tx.set_children(g_b, &[pb_sg1]);
        tx.set_children(pb_sg1, &[pb_sg2, pb_sib_r1, pb_sib_r2]);
        tx.set_children(pb_sg2, &pb_items);

        tx.edit::<Layout>(g_b).display(Display::Grid);
        tx.edit::<GridLayout>(g_b).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::px(120.0),
            GridSingleTrack::px(120.0),
        ])));

        tx.edit::<Layout>(pb_sg1)
            .display(Display::Grid)
            .row_gap(Length::points(10.0));
        tx.edit::<GridLayout>(pb_sg1)
            .template_columns(Some(&sub))
            .template_rows(Some(&GridTracks::from_single(&[
                GridSingleTrack::auto(),
                GridSingleTrack::auto(),
            ])));
        tx.edit::<GridItem>(pb_sg1)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3));

        tx.edit::<Layout>(pb_sg2).display(Display::Grid);
        tx.edit::<GridLayout>(pb_sg2).template_rows(Some(&sub));
        tx.edit::<GridItem>(pb_sg2)
            .column_start(GridLine::Line(1))
            .row_start(GridLine::Line(1))
            .row_end(GridLine::Line(3));
        tx.edit::<Layout>(pb_items[0]).min_height(Length::points(35.0));
        tx.edit::<Layout>(pb_items[1]).min_height(Length::points(65.0));

        tx.edit::<GridItem>(pb_sib_r1).column_start(GridLine::Line(2)).row_start(GridLine::Line(1));
        tx.edit::<GridItem>(pb_sib_r2).column_start(GridLine::Line(2)).row_start(GridLine::Line(2));

        tx.commit_into(&mut changes);
        (pa_sg1, pa_items, pb_sg1, pb_sib_r1, pb_sib_r2, pb_items)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Pattern A: SG1 independent cols = [70, 110, 100] (300 - 20 gaps - 70 - 110 = 100)!
    let r_pa1 = layout.layout_of(pa_sg1).unwrap();
    approx(layout.layout_of(pa_items[0]).unwrap().width, 70.0, "Pattern A col 0 = 70");
    approx(layout.layout_of(pa_items[1]).unwrap().x - r_pa1.x, 80.0, "Pattern A col 1 x = 70 + 10");
    approx(layout.layout_of(pa_items[1]).unwrap().width, 110.0, "Pattern A col 1 hoisted 110");
    approx(layout.layout_of(pa_items[2]).unwrap().x - r_pa1.x, 200.0, "Pattern A col 2 x = 70 + 10 + 110 + 10");
    approx(layout.layout_of(pa_items[2]).unwrap().width, 100.0, "Pattern A col 2 = 1fr = 100");

    // Pattern B: SG1 independent rows = [35, 65] with 10px gap -> total 110px; col 2 siblings align!
    let r_pb1 = layout.layout_of(pb_sg1).unwrap();
    approx(r_pb1.height, 110.0, "Pattern B SG1 height = 35 + 10 + 65");
    approx(layout.layout_of(pb_sib_r1).unwrap().height, 35.0, "Pattern B sib_r1 matches hoisted row 0");
    approx(layout.layout_of(pb_sib_r2).unwrap().y - r_pb1.y, 45.0, "Pattern B sib_r2 y = 35 + 10");
    approx(layout.layout_of(pb_sib_r2).unwrap().height, 65.0, "Pattern B sib_r2 matches hoisted row 1");
    approx(layout.layout_of(pb_items[1]).unwrap().y - r_pb1.y, 45.0, "Pattern B SG2 item 1 y = 45");
}

#[test]
fn important7_8_9_rerun_min_margin_floor_and_percentage_padding_consistency() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (g_pct, sg_pct, pct_child, g_floor, sg_floor) = {
        let mut tx = store.tx();
        let g_pct = tx.create();
        let g_floor = tx.create();
        mount_under_root(&mut tx, &[g_pct, g_floor]);
        let sub = GridTracks::subgrid();

        // 1. Indefinite-width parent with percentage cols (`40% 60%`) + subgrid with `padding_left: 10%`!
        let sg_pct = tx.create();
        let pct_child = tx.create();
        let sizer = tx.create();
        tx.set_children(g_pct, &[sizer, sg_pct]);
        tx.set_children(sg_pct, &[pct_child]);
        tx.edit::<Layout>(g_pct).display(Display::Grid);
        tx.edit::<GridLayout>(g_pct).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::percent(40.0),
            GridSingleTrack::percent(60.0),
        ])));
        // Sizer spans both cols -> parent auto width = 200px, then rerun resolves cols to [80, 120]!
        tx.edit::<Layout>(sizer)
            .min_width(Length::points(200.0))
            .height(Length::points(10.0));
        tx.edit::<GridItem>(sizer)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3))
            .row_start(GridLine::Line(1));

        tx.edit::<Layout>(sg_pct)
            .display(Display::Grid)
            .padding_left(Length::percent(10.0));
        tx.edit::<GridLayout>(sg_pct)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<GridItem>(sg_pct)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3))
            .row_start(GridLine::Line(2));
        tx.edit::<Layout>(pct_child).height(Length::points(20.0));

        // 2. Subgrid with `min_width: 120px` + `margin_left: 15px, margin_right: 15px` -> parent auto
        //    column must receive `120 + 30 = 150px` (margin NOT stripped from min_width floor!).
        let sg_floor = tx.create();
        let floor_child = tx.create();
        tx.set_children(g_floor, &[sg_floor]);
        tx.set_children(sg_floor, &[floor_child]);
        tx.edit::<Layout>(g_floor).display(Display::Grid);
        tx.edit::<GridLayout>(g_floor)
            .template_columns(Some(&GridTracks::from_single(&[GridSingleTrack::auto()])));
        tx.edit::<Layout>(sg_floor)
            .display(Display::Grid)
            .min_width(Length::points(120.0))
            .margin_left(Length::points(15.0))
            .margin_right(Length::points(15.0));
        tx.edit::<GridLayout>(sg_floor).template_columns(Some(&sub));
        tx.edit::<GridItem>(sg_floor).column_start(GridLine::Line(1));
        tx.edit::<Layout>(floor_child).height(Length::points(20.0));

        tx.commit_into(&mut changes);
        (g_pct, sg_pct, pct_child, g_floor, sg_floor)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Percentage padding (10% of 200px = 20px) aligns child inside sg_pct's padding box!
    let r_gp = layout.layout_of(g_pct).unwrap();
    let r_sgp = layout.layout_of(sg_pct).unwrap();
    let r_pc = layout.layout_of(pct_child).unwrap();
    approx(r_gp.width, 200.0, "auto parent width = 200");
    approx(r_pc.x - r_sgp.x, 20.0, "child x = 10% of 200px subgrid area");
    approx(r_pc.width, 60.0, "child width = 40% track (80) - 20px padding");

    // Margin + min_width floor = 120 + 15 + 15 = 150!
    approx(layout.layout_of(g_floor).unwrap().width, 150.0, "parent auto track = min_width(120) + margins(30)");
    approx(layout.layout_of(sg_floor).unwrap().width, 120.0, "sg_floor keeps full 120px border-box");
}

#[test]
fn important10_container_query_inside_subgrid_matches_subgrid_width() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, sg, cq_child, sib) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg = tx.create();
        let cq_child = tx.create();
        let sib = tx.create();
        tx.set_children(grid, &[sg, sib]);
        tx.set_children(sg, &[cq_child]);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .width(Length::points(420.0));
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(320.0),
                GridSingleTrack::px(100.0),
            ])))
            .template_rows(Some(&GridTracks::from_single(&[GridSingleTrack::auto()])));

        tx.edit::<Layout>(sg)
            .display(Display::Grid)
            .container_type(ContainerType::InlineSize);
        tx.edit::<GridLayout>(sg).template_rows(Some(&GridTracks::subgrid()));
        tx.edit::<GridItem>(sg)
            .column_start(GridLine::Line(1))
            .row_start(GridLine::Line(1));

        // Default height 20px, switches to 90px when `@container (min-width: 250px)` matches!
        tx.edit::<Layout>(cq_child).min_height(Length::points(20.0));
        let mut patch = RowPatch::new();
        patch.set(Layout::MIN_HEIGHT, Length::points(90.0));
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::container(ContainerQuery::min_width(250)),
            patch,
        )]);
        tx.edit::<Responsive>(cq_child).style_rules(Some(&rules));

        tx.edit::<GridItem>(sib)
            .column_start(GridLine::Line(2))
            .row_start(GridLine::Line(1));

        tx.commit_into(&mut changes);
        (grid, sg, cq_child, sib)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    approx(layout.layout_of(sg).unwrap().width, 320.0, "subgrid width = 320");
    approx(layout.layout_of(cq_child).unwrap().height, 90.0, "@container (min-width: 250px) matched inside subgrid");
    approx(layout.layout_of(sib).unwrap().height, 90.0, "sibling stretched to @container-hoisted row height");
    approx(layout.layout_of(grid).unwrap().height, 90.0, "grid row height = 90");
}

#[test]
fn important12_oof_child_with_explicit_grid_placement_uses_grid_area_static_position() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, sg, oof_root, oof_sg) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg = tx.create();
        let flow = tx.create();
        let oof_root = tx.create();
        let oof_sg = tx.create();
        tx.set_children(grid, &[sg, oof_root]);
        tx.set_children(sg, &[flow, oof_sg]);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .position(Position::Relative);
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(100.0),
                GridSingleTrack::px(100.0),
                GridSingleTrack::px(100.0),
            ])))
            .template_rows(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(50.0),
                GridSingleTrack::px(50.0),
            ])));

        // OOF child of root grid placed at col 3, row 2 (static position -> (200, 50))!
        tx.edit::<Layout>(oof_root)
            .position(Position::Absolute)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<GridItem>(oof_root)
            .column_start(GridLine::Line(3))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(2))
            .row_end(GridLine::Line(3));

        // Positioned 2D subgrid spanning cols 1..4, rows 1..3; OOF child placed at col 2, row 2!
        let sub = GridTracks::subgrid();
        tx.edit::<Layout>(sg)
            .display(Display::Grid)
            .position(Position::Relative);
        tx.edit::<GridLayout>(sg)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<GridItem>(sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(1))
            .row_end(GridLine::Line(3));

        tx.edit::<Layout>(oof_sg)
            .position(Position::Absolute)
            .width(Length::points(30.0))
            .height(Length::points(20.0));
        tx.edit::<GridItem>(oof_sg)
            .column_start(GridLine::Line(2))
            .column_end(GridLine::Line(3))
            .row_start(GridLine::Line(2))
            .row_end(GridLine::Line(3));

        tx.commit_into(&mut changes);
        (grid, sg, oof_root, oof_sg)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let gr = layout.layout_of(grid).unwrap();
    let r_or = layout.layout_of(oof_root).unwrap();
    approx(r_or.x - gr.x, 200.0, "root OOF static pos x in col 3");
    approx(r_or.y - gr.y, 50.0, "root OOF static pos y in row 2");

    let sgr = layout.layout_of(sg).unwrap();
    let r_os = layout.layout_of(oof_sg).unwrap();
    approx(r_os.x - sgr.x, 100.0, "subgrid OOF static pos x in col 2");
    approx(r_os.y - sgr.y, 50.0, "subgrid OOF static pos y in row 2");
}

#[test]
fn important13_col_only_subgrid_auto_fill_independent_rows_expand_under_definite_height() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (sg, items) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg = tx.create();
        let items: Vec<NodeId> = (0..4).map(|_| tx.create()).collect();
        tx.set_children(grid, &[sg]);
        tx.set_children(sg, &items);

        tx.edit::<Layout>(grid).display(Display::Grid);
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::from_single(&[GridSingleTrack::px(150.0)])))
            .template_rows(Some(&GridTracks::from_single(&[GridSingleTrack::px(300.0)])));

        // Column-only subgrid with `repeat(auto-fill, 60px)` rows inside 300px height -> 5 rows of 60px!
        let auto_fill_rows = GridTracks::new(vec![GridTrack::repeat_auto_fill([
            GridSingleTrack::px(60.0),
        ])]);
        tx.edit::<Layout>(sg).display(Display::Grid);
        tx.edit::<GridLayout>(sg)
            .template_columns(Some(&GridTracks::subgrid()))
            .template_rows(Some(&auto_fill_rows));
        tx.edit::<GridItem>(sg)
            .column_start(GridLine::Line(1))
            .row_start(GridLine::Line(1));

        tx.commit_into(&mut changes);
        (sg, items)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let sgr = layout.layout_of(sg).unwrap();
    approx(sgr.height, 300.0, "col-only subgrid height = 300");
    for (i, &id) in items.iter().enumerate() {
        let r = layout.layout_of(id).unwrap();
        approx(r.y - sgr.y, (i as f32) * 60.0, "auto-fill independent row y");
        approx(r.height, 60.0, "auto-fill independent row height = 60");
    }
}

#[test]
fn nit18_display_contents_dense_flow_and_dynamic_subgrid_toggle() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (dc_a, dc_b, dense_sg, d_backfill, card_a, card_b, h_a, h_b) = {
        let mut tx = store.tx();
        let g_dc = tx.create();
        let g_dense = tx.create();
        let g_toggle = tx.create();
        mount_under_root(&mut tx, &[g_dc, g_dense, g_toggle]);
        let sub = GridTracks::subgrid();

        // 1. `display: contents` wrapper inside a subgrid: children participate directly in tracks!
        let dc_sg = tx.create();
        let dc_wrap = tx.create();
        let dc_a = tx.create();
        let dc_b = tx.create();
        tx.set_children(g_dc, &[dc_sg]);
        tx.set_children(dc_sg, &[dc_wrap]);
        tx.set_children(dc_wrap, &[dc_a, dc_b]);
        tx.edit::<Layout>(g_dc).display(Display::Grid);
        tx.edit::<GridLayout>(g_dc).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::px(90.0),
            GridSingleTrack::px(110.0),
        ])));
        tx.edit::<Layout>(dc_sg).display(Display::Grid);
        tx.edit::<GridLayout>(dc_sg).template_columns(Some(&sub));
        tx.edit::<GridItem>(dc_sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3));
        tx.edit::<Layout>(dc_wrap).display(Display::Contents);
        tx.edit::<Layout>(dc_a).height(Length::points(20.0));
        tx.edit::<Layout>(dc_b).height(Length::points(20.0));

        // 2. `grid-auto-flow: row dense` inside subgrid backfills col 1!
        let dense_sg = tx.create();
        let d0 = tx.create();
        let d_span = tx.create();
        let d_backfill = tx.create();
        tx.set_children(g_dense, &[dense_sg]);
        tx.set_children(dense_sg, &[d0, d_span, d_backfill]);
        tx.edit::<Layout>(g_dense).display(Display::Grid);
        tx.edit::<GridLayout>(g_dense).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::px(100.0),
            GridSingleTrack::px(100.0),
            GridSingleTrack::px(100.0),
        ])));
        tx.edit::<Layout>(dense_sg).display(Display::Grid);
        tx.edit::<GridLayout>(dense_sg)
            .template_columns(Some(&sub))
            .auto_rows(Some(&GridTracks::from_single(&[GridSingleTrack::px(25.0)])))
            .auto_flow(GridAutoFlow::RowDense);
        tx.edit::<GridItem>(dense_sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4));
        tx.edit::<GridItem>(d0).column_start(GridLine::Line(2)).column_end(GridLine::Line(3));
        tx.edit::<GridItem>(d_span).column_start(GridLine::Span(2));

        // 3. Dynamic toggle of `template_rows` from non-subgrid -> `subgrid` -> non-subgrid!
        let card_a = tx.create();
        let card_b = tx.create();
        let h_a = tx.create();
        let b_a = tx.create();
        let h_b = tx.create();
        let b_b = tx.create();
        tx.set_children(g_toggle, &[card_a, card_b]);
        tx.set_children(card_a, &[h_a, b_a]);
        tx.set_children(card_b, &[h_b, b_b]);
        tx.edit::<Layout>(g_toggle).display(Display::Grid);
        tx.edit::<GridLayout>(g_toggle).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::px(100.0),
            GridSingleTrack::px(100.0),
        ])));
        for card in [card_a, card_b] {
            tx.edit::<Layout>(card).display(Display::Grid);
            tx.edit::<GridItem>(card)
                .row_start(GridLine::Line(1))
                .row_end(GridLine::Span(2));
        }
        tx.edit::<Layout>(h_a).min_height(Length::points(60.0));
        tx.edit::<Layout>(b_a).min_height(Length::points(20.0));
        tx.edit::<Layout>(h_b).min_height(Length::points(20.0));
        tx.edit::<Layout>(b_b).min_height(Length::points(40.0));

        tx.commit_into(&mut changes);
        (dc_a, dc_b, dense_sg, d_backfill, card_a, card_b, h_a, h_b)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // 1. display: contents children landed directly in cols [90, 110]!
    approx(layout.layout_of(dc_a).unwrap().width, 90.0, "display: contents child a in col 0");
    approx(layout.layout_of(dc_b).unwrap().width, 110.0, "display: contents child b in col 1");

    // 2. dense item backfilled col 0, row 0!
    let r_dsg = layout.layout_of(dense_sg).unwrap();
    let r_db = layout.layout_of(d_backfill).unwrap();
    approx(r_db.x - r_dsg.x, 0.0, "dense backfill x = 0");
    approx(r_db.y - r_dsg.y, 0.0, "dense backfill y = 0");

    // 3a. Before enabling subgrid: h_a = 60, h_b = 20 (NOT aligned across cards).
    approx(layout.layout_of(h_a).unwrap().height, 60.0, "before subgrid h_a = 60");
    assert!(layout.layout_of(h_b).unwrap().height < 60.0, "before subgrid h_b != 60");

    // 3b. Dynamically toggle BOTH cards to `grid-template-rows: subgrid` -> h_b aligns to 60!
    let mut ch2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        let sub = GridTracks::subgrid();
        tx.edit::<GridLayout>(card_a).template_rows(Some(&sub));
        tx.edit::<GridLayout>(card_b).template_rows(Some(&sub));
        tx.commit_into(&mut ch2);
    }
    layout.sync_changes(&store, &ch2);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    approx(layout.layout_of(h_b).unwrap().height, 60.0, "after enabling subgrid h_b aligns to 60");

    // 3c. Dynamically toggle back to non-subgrid (`None`) -> independent heights restored!
    let mut ch3 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<GridLayout>(card_a).template_rows(None);
        tx.edit::<GridLayout>(card_b).template_rows(None);
        tx.commit_into(&mut ch3);
    }
    layout.sync_changes(&store, &ch3);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert!(layout.layout_of(h_b).unwrap().height < 60.0, "after disabling subgrid h_b decouples");
}
