//! W3C CSS Grid Level 2 `subgrid` test suite (Style IR v2 Slice S6):
//! - Card-grid row subgrid alignment (including wrapped `TextContent` paragraphs!)
//! - 1D column subgrid with independent rows & 1D row subgrid with independent multi-column tracks
//! - 2D both-axes subgrid
//! - Multi-level nested subgrids with outer & interior padding
//! - Subgrid own margin + border + padding on first/last adopted tracks & empty edge tracks
//! - Gap inheritance vs explicit subgrid gap override (larger & smaller than parent gap)
//! - Non-grid parent & root fallback to `none`
//! - Clamped auto & explicit placement (never creating implicit tracks on subgridded axes)
//! - Combination with `repeat(auto-fill, ...)`, `fr`, `minmax(...)`, and `calc()`
//! - Out-of-flow (`position: absolute`) children in relative & static subgrids
//! - `CountingAlloc` strictly 0-alloc warm dirty relayout + `measure_root` dry-run parity

use nativeview_engine::Viewport;
use nativeview_layout::{SizeConstraints, TaffyStoreLayout};
use nativeview_store::{ChangeSet, GridLine, Length, NodeId, NodeStore};
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack, GridTrackUnit};
use nativeview_tables::tables::{
    AlignItems, AlignSelf, CalcExpr, CalcOp, CalcTable, Display, FlexDirection, GridItem,
    GridLayout, GridTracks, Layout, Position, TextContent, Visual, calc_field,
    core_realization_order,
};
use nativeview_test_support::count_allocs;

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

/// Mounts `grids` under a Flex-Column `FlexStart` `NodeId::ROOT` so each grid sizes naturally
/// rather than being forced to the viewport box (`1000×800`).
fn mount_under_root(tx: &mut nativeview_store::Transaction<'_>, grids: &[NodeId]) {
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
fn card_grid_row_subgrid_aligns_headers_bodies_and_footers_across_cards() {
    // 3 sibling cards in a 3-column parent grid (`repeat(3, 1fr)`, `gap: 16px`, width 932px ->
    // 3 cols of 300px + two 16px gaps). Each card is `grid-template-rows: subgrid; grid-row: span 3`
    // with varying header/body/footer heights (including a wrapped text paragraph in card 1's body).
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, cards, headers, bodies, footers) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let mut cards = [NodeId::ROOT; 3];
        let mut headers = [NodeId::ROOT; 3];
        let mut bodies = [NodeId::ROOT; 3];
        let mut footers = [NodeId::ROOT; 3];

        let h_heights = [56.0, 24.0, 36.0];
        let b_heights = [40.0, 140.0, 80.0];
        let f_heights = [32.0, 48.0, 72.0];

        let sub_rows = GridTracks::subgrid();
        for i in 0..3 {
            let card = tx.create();
            let h = tx.create();
            let b = tx.create();
            let f = tx.create();
            cards[i] = card;
            headers[i] = h;
            bodies[i] = b;
            footers[i] = f;
            tx.set_children(card, &[h, b, f]);

            tx.edit::<Layout>(card).display(Display::Grid);
            tx.edit::<GridLayout>(card).template_rows(Some(&sub_rows));
            tx.edit::<GridItem>(card)
                .row_start(GridLine::Line(1))
                .row_end(GridLine::Span(3));

            tx.edit::<Layout>(h).min_height(Length::points(h_heights[i]));
            tx.edit::<Layout>(b).min_height(Length::points(b_heights[i]));
            tx.edit::<Layout>(f).min_height(Length::points(f_heights[i]));
        }
        tx.set_children(grid, &cards);
        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .width(Length::points(932.0))
            .column_gap(Length::points(16.0))
            .row_gap(Length::points(16.0));
        let cols = GridTracks::new(vec![GridTrack::repeat_fr(3, 1.0)]);
        tx.edit::<GridLayout>(grid).template_columns(Some(&cols));
        tx.commit_into(&mut changes);
        (grid, cards, headers, bodies, footers)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let gr = layout.layout_of(grid).unwrap();
    approx(gr.width, 932.0, "grid width");
    approx(gr.height, 300.0, "grid height = 56 + 16 + 140 + 16 + 72");

    // Expected rows: max(56,24,36)=56, max(40,140,80)=140, max(32,48,72)=72; gaps = 16 each.
    for i in 0..3 {
        let cr = layout.layout_of(cards[i]).unwrap();
        approx(cr.x - gr.x, (i as f32) * 316.0, "card x");
        approx(cr.y - gr.y, 0.0, "card y");
        approx(cr.width, 300.0, "card width");
        approx(cr.height, 300.0, "card height");

        let hr = layout.layout_of(headers[i]).unwrap();
        let br = layout.layout_of(bodies[i]).unwrap();
        let fr = layout.layout_of(footers[i]).unwrap();
        approx(hr.y - cr.y, 0.0, "header y aligned");
        approx(hr.height, 56.0, "header height aligned");
        approx(br.y - cr.y, 72.0, "body y aligned (56 + 16)");
        approx(br.height, 140.0, "body height aligned");
        approx(fr.y - cr.y, 228.0, "footer y aligned (56 + 16 + 140 + 16)");
        approx(fr.height, 72.0, "footer height aligned");
    }

    // Also verify wrapped TextContent inside a subgrid body hoists its wrapped line height!
    changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(bodies[1]).min_height(Length::AUTO);
        tx.edit::<TextContent>(bodies[1]).text(
            "This is a long card body paragraph that must wrap across multiple lines at 300px width \
             and push the shared second row track down for every sibling card in the grid. Adding \
             even more words ensures it wraps well beyond eighty pixels tall at three hundred pixels.",
        );
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    let b0 = layout.layout_of(bodies[0]).unwrap();
    let b1 = layout.layout_of(bodies[1]).unwrap();
    let b2 = layout.layout_of(bodies[2]).unwrap();
    assert!(b1.height >= 80.0, "body height should accommodate wrapped text or sibling min 80");
    approx(b0.height, b1.height, "card 0 body matches wrapped text row");
    approx(b2.height, b1.height, "card 2 body matches wrapped text row");
    approx(
        layout.layout_of(footers[0]).unwrap().y,
        layout.layout_of(footers[1]).unwrap().y,
        "footers remain aligned after text update",
    );
}

#[test]
fn column_only_subgrid_adopts_parent_columns_with_independent_rows() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, top_mid, sg, sg_children) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let top_mid = tx.create();
        let sg = tx.create();
        let sg_children: Vec<NodeId> = (0..6).map(|_| tx.create()).collect();
        tx.set_children(grid, &[top_mid, sg]);
        tx.set_children(sg, &sg_children);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .width(Length::points(400.0))
            .column_gap(Length::points(10.0));
        let cols = GridTracks::from_single(&[
            GridSingleTrack::px(80.0),
            GridSingleTrack::auto(),
            GridSingleTrack::fr(1.0),
        ]);
        tx.edit::<GridLayout>(grid).template_columns(Some(&cols));

        // Normal item in row 1, col 2 (width 50px).
        tx.edit::<Layout>(top_mid)
            .width(Length::points(50.0))
            .height(Length::points(20.0));
        tx.edit::<GridItem>(top_mid)
            .column_start(GridLine::Line(2))
            .row_start(GridLine::Line(1));

        // Column-only subgrid in row 2 spanning cols 1..4 with 2 independent rows (30px, 45px).
        let sub_cols = GridTracks::subgrid();
        let sg_rows = GridTracks::from_single(&[
            GridSingleTrack::px(30.0),
            GridSingleTrack::px(45.0),
        ]);
        tx.edit::<Layout>(sg)
            .display(Display::Grid)
            .row_gap(Length::points(8.0));
        tx.edit::<GridLayout>(sg)
            .template_columns(Some(&sub_cols))
            .template_rows(Some(&sg_rows));
        tx.edit::<GridItem>(sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(2));

        // Subgrid child at row 0, col 1 has min_width 120px -> hoists into parent's col 2 (`auto`)!
        tx.edit::<Layout>(sg_children[1]).min_width(Length::points(120.0));

        tx.commit_into(&mut changes);
        (grid, top_mid, sg, sg_children)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let gr = layout.layout_of(grid).unwrap();
    // Parent cols: [80, 120, 180] with 10px gaps -> x = [0, 90, 220].
    let tm = layout.layout_of(top_mid).unwrap();
    approx(tm.x - gr.x, 90.0, "top_mid x in col 2");
    approx(tm.y - gr.y, 0.0, "top_mid y in row 1");

    let sgr = layout.layout_of(sg).unwrap();
    approx(sgr.x - gr.x, 0.0, "subgrid x");
    approx(sgr.y - gr.y, 20.0, "subgrid y below row 1");
    approx(sgr.width, 400.0, "subgrid spans full width");
    approx(sgr.height, 83.0, "subgrid height = 30 + 8 + 45");

    // Verify all 6 subgrid items align to parent cols [80, 120, 180] and independent rows [30, 45].
    let expected_x = [0.0, 90.0, 220.0];
    let expected_w = [80.0, 120.0, 180.0];
    let expected_y = [0.0, 38.0];
    let expected_h = [30.0, 45.0];
    for (i, &cid) in sg_children.iter().enumerate() {
        let r = layout.layout_of(cid).unwrap();
        let c = i % 3;
        let rw = i / 3;
        approx(r.x - sgr.x, expected_x[c], "col subgrid child x");
        approx(r.width, expected_w[c], "col subgrid child width");
        approx(r.y - sgr.y, expected_y[rw], "col subgrid child y");
        approx(r.height, expected_h[rw], "col subgrid child height");
    }
}

#[test]
fn row_only_subgrid_with_independent_multi_column_template() {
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

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .width(Length::points(300.0))
            .row_gap(Length::points(10.0));
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::from_single(&[GridSingleTrack::fr(1.0)])))
            .template_rows(Some(&GridTracks::from_single(&[
                GridSingleTrack::auto(),
                GridSingleTrack::auto(),
            ])));

        tx.edit::<Layout>(sg)
            .display(Display::Grid)
            .column_gap(Length::points(12.0));
        tx.edit::<GridLayout>(sg)
            .template_rows(Some(&GridTracks::subgrid()))
            .template_columns(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(60.0),
                GridSingleTrack::fr(1.0),
            ])));
        tx.edit::<GridItem>(sg).row_start(GridLine::Span(2));

        let heights = [25.0, 40.0, 55.0, 20.0];
        for (i, &id) in items.iter().enumerate() {
            tx.edit::<Layout>(id).min_height(Length::points(heights[i]));
        }
        tx.commit_into(&mut changes);
        (sg, items)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Independent cols: [60, 228] with 12px gap. Adopted rows: [40, 55] with 10px parent gap.
    let sgr = layout.layout_of(sg).unwrap();
    approx(sgr.height, 105.0, "sg height = 40 + 10 + 55");
    let r0 = layout.layout_of(items[0]).unwrap();
    let r1 = layout.layout_of(items[1]).unwrap();
    let r2 = layout.layout_of(items[2]).unwrap();
    let r3 = layout.layout_of(items[3]).unwrap();
    approx(r0.x - sgr.x, 0.0, "item0 x");
    approx(r0.width, 60.0, "item0 w");
    approx(r0.y - sgr.y, 0.0, "item0 y");
    approx(r0.height, 40.0, "item0 stretched to row 0");
    approx(r1.x - sgr.x, 72.0, "item1 x = 60 + 12");
    approx(r1.width, 228.0, "item1 w = 300 - 60 - 12");
    approx(r2.y - sgr.y, 50.0, "item2 y = 40 + 10");
    approx(r2.height, 55.0, "item2 h");
    approx(r3.x - sgr.x, 72.0, "item3 x");
    approx(r3.y - sgr.y, 50.0, "item3 y");
    approx(r3.height, 55.0, "item3 stretched to row 1");
}

#[test]
fn two_dimensional_subgrid_adopts_both_axes_with_sibling_alignment() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, sib0, sib1, sg, cells) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sib0 = tx.create();
        let sib1 = tx.create();
        let sg = tx.create();
        let cells: Vec<NodeId> = (0..4).map(|_| tx.create()).collect();
        tx.set_children(grid, &[sib0, sib1, sg]);
        tx.set_children(sg, &cells);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .column_gap(Length::points(10.0))
            .row_gap(Length::points(10.0));
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::from_single(&[
                GridSingleTrack::auto(),
                GridSingleTrack::auto(),
                GridSingleTrack::auto(),
            ])))
            .template_rows(Some(&GridTracks::from_single(&[
                GridSingleTrack::auto(),
                GridSingleTrack::auto(),
            ])));

        tx.edit::<Layout>(sib0).min_width(Length::points(50.0)).min_height(Length::points(20.0));
        tx.edit::<GridItem>(sib0).column_start(GridLine::Line(1)).row_start(GridLine::Line(1));

        tx.edit::<Layout>(sib1).min_width(Length::points(50.0)).min_height(Length::points(20.0));
        tx.edit::<GridItem>(sib1).column_start(GridLine::Line(1)).row_start(GridLine::Line(2));

        let sub = GridTracks::subgrid();
        tx.edit::<Layout>(sg).display(Display::Grid);
        tx.edit::<GridLayout>(sg)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<GridItem>(sg)
            .column_start(GridLine::Line(2))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(1))
            .row_end(GridLine::Line(3));

        // 2x2 subgrid cells: col 1 max=90, col 2 max=130; row 0 max=45, row 1 max=65.
        let dims = [(90.0, 45.0), (70.0, 30.0), (40.0, 65.0), (130.0, 25.0)];
        for (i, &(w, h)) in dims.iter().enumerate() {
            tx.edit::<Layout>(cells[i])
                .min_width(Length::points(w))
                .min_height(Length::points(h));
        }
        tx.commit_into(&mut changes);
        (grid, sib0, sib1, sg, cells)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let gr = layout.layout_of(grid).unwrap();
    // Sibling in col 1 row 1 stretches to row 0 height (45) and sibling in row 2 to row 1 height (65)!
    approx(layout.layout_of(sib0).unwrap().height, 45.0, "sib0 matches hoisted row 0");
    approx(layout.layout_of(sib1).unwrap().y - gr.y, 55.0, "sib1 y = 45 + 10");
    approx(layout.layout_of(sib1).unwrap().height, 65.0, "sib1 matches hoisted row 1");

    let sgr = layout.layout_of(sg).unwrap();
    approx(sgr.x - gr.x, 60.0, "sg x = 50 + 10");
    approx(sgr.y - gr.y, 0.0, "sg y");
    approx(sgr.width, 230.0, "sg width = 90 + 10 + 130");
    approx(sgr.height, 120.0, "sg height = 45 + 10 + 65");

    // Cell (1, 1) sits at local x = 90 + 10 = 100, local y = 45 + 10 = 55, size 130x65.
    let c3 = layout.layout_of(cells[3]).unwrap();
    approx(c3.x - sgr.x, 100.0, "cell[3] local x");
    approx(c3.y - sgr.y, 55.0, "cell[3] local y");
    approx(c3.width, 130.0, "cell[3] w");
    approx(c3.height, 65.0, "cell[3] h");
}

#[test]
fn nested_subgrids_two_levels_deep_accumulate_edge_paddings_accurately() {
    // Outer grid: 3x3 auto tracks, 10px gap.
    // L1 subgrid spans cols 1..4, rows 1..4 with 12px padding on all sides.
    // L2 subgrid inside L1 spans local cols 2..4, rows 2..4 (outer 2..4) with 6px padding.
    // Leaf A in L2 at (local 1, local 1) = outer (col 2, row 2) [interior of L1, start edge of L2].
    // Leaf B in L2 at (local 2, local 2) = outer (col 3, row 3) [end edge of BOTH L1 and L2].
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (l1, l2, leaf_a, leaf_b) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let l1 = tx.create();
        let l2 = tx.create();
        let leaf_a = tx.create();
        let leaf_b = tx.create();
        tx.set_children(grid, &[l1]);
        tx.set_children(l1, &[l2]);
        tx.set_children(l2, &[leaf_a, leaf_b]);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .column_gap(Length::points(10.0))
            .row_gap(Length::points(10.0));
        let three_auto = GridTracks::from_single(&[
            GridSingleTrack::auto(),
            GridSingleTrack::auto(),
            GridSingleTrack::auto(),
        ]);
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&three_auto))
            .template_rows(Some(&three_auto));

        let sub = GridTracks::subgrid();
        tx.edit::<Layout>(l1)
            .display(Display::Grid)
            .padding_left(Length::points(12.0))
            .padding_right(Length::points(12.0))
            .padding_top(Length::points(12.0))
            .padding_bottom(Length::points(12.0));
        tx.edit::<GridLayout>(l1)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<GridItem>(l1)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(1))
            .row_end(GridLine::Line(4));

        tx.edit::<Layout>(l2)
            .display(Display::Grid)
            .padding_left(Length::points(6.0))
            .padding_right(Length::points(6.0))
            .padding_top(Length::points(6.0))
            .padding_bottom(Length::points(6.0));
        tx.edit::<GridLayout>(l2)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<GridItem>(l2)
            .column_start(GridLine::Line(2))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(2))
            .row_end(GridLine::Line(4));

        tx.edit::<Layout>(leaf_a)
            .min_width(Length::points(40.0))
            .min_height(Length::points(30.0));
        tx.edit::<GridItem>(leaf_a)
            .column_start(GridLine::Line(1))
            .row_start(GridLine::Line(1));

        tx.edit::<Layout>(leaf_b)
            .min_width(Length::points(50.0))
            .min_height(Length::points(40.0));
        tx.edit::<GridItem>(leaf_b)
            .column_start(GridLine::Line(2))
            .row_start(GridLine::Line(2));

        tx.commit_into(&mut changes);
        (l1, l2, leaf_a, leaf_b)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Expected outer col tracks:
    // - col 0 (empty, L1 start edge floor): 12
    // - col 1 (leaf_a 40 + L2 start pad 6): 46
    // - col 2 (leaf_b 50 + L2 end pad 6 + L1 end pad 12): 68
    // Expected outer row tracks:
    // - row 0 (empty, L1 start edge floor): 12
    // - row 1 (leaf_a 30 + L2 start pad 6): 36
    // - row 2 (leaf_b 40 + L2 end pad 6 + L1 end pad 12): 58
    let r_l1 = layout.layout_of(l1).unwrap();
    let r_l2 = layout.layout_of(l2).unwrap();
    let r_a = layout.layout_of(leaf_a).unwrap();
    let r_b = layout.layout_of(leaf_b).unwrap();

    approx(r_l1.width, 12.0 + 10.0 + 46.0 + 10.0 + 68.0, "L1 total width = 146");
    approx(r_l1.height, 12.0 + 10.0 + 36.0 + 10.0 + 58.0, "L1 total height = 126");

    // L2 starts at outer col 1 (x = 12 + 10 = 22), ends at L1 content right (146 - 12 = 134 -> w = 112).
    approx(r_l2.x - r_l1.x, 22.0, "L2 x inside L1");
    approx(r_l2.y - r_l1.y, 22.0, "L2 y inside L1");
    approx(r_l2.width, 112.0, "L2 width = 46 + 10 + 56");
    approx(r_l2.height, 92.0, "L2 height = 36 + 10 + 46");

    // Leaf A sits at L2 local (6, 6) with size 40x30!
    approx(r_a.x - r_l2.x, 6.0, "leaf_a x = L2 padding-left");
    approx(r_a.y - r_l2.y, 6.0, "leaf_a y = L2 padding-top");
    approx(r_a.width, 40.0, "leaf_a width");
    approx(r_a.height, 30.0, "leaf_a height");

    // Leaf B sits at L2 local (46 + 10 = 56, 36 + 10 = 46) with size 50x40!
    // Right edge inside L2 = 56 + 50 = 106 = 112 - 6 (L2 right pad), and inside L1 = 128 = 146 - 18!
    approx(r_b.x - r_l2.x, 56.0, "leaf_b local x");
    approx(r_b.y - r_l2.y, 46.0, "leaf_b local y");
    approx(r_b.width, 50.0, "leaf_b width");
    approx(r_b.height, 40.0, "leaf_b height");
}

#[test]
fn subgrid_margin_border_padding_affects_outer_tracks_and_empty_edge_floor() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (sg, c0, c1, c2, sg_empty_first, ef_child) = {
        let mut tx = store.tx();
        let g1 = tx.create();
        let g2 = tx.create();
        mount_under_root(&mut tx, &[g1, g2]);

        // Case 1: margin=5, border=3, padding=7 (total MBP = 15 on start/end).
        let sg = tx.create();
        let c0 = tx.create();
        let c1 = tx.create();
        let c2 = tx.create();
        tx.set_children(g1, &[sg]);
        tx.set_children(sg, &[c0, c1, c2]);
        tx.edit::<Layout>(g1).display(Display::Grid);
        tx.edit::<GridLayout>(g1).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::auto(),
            GridSingleTrack::auto(),
            GridSingleTrack::auto(),
        ])));
        tx.edit::<Layout>(sg)
            .display(Display::Grid)
            .margin_left(Length::points(5.0))
            .margin_right(Length::points(5.0))
            .padding_left(Length::points(7.0))
            .padding_right(Length::points(7.0));
        tx.edit::<Visual>(sg).border_width(3.0);
        tx.edit::<GridLayout>(sg).template_columns(Some(&GridTracks::subgrid()));
        tx.edit::<GridItem>(sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4));

        tx.edit::<Layout>(c0).min_width(Length::points(40.0)).height(Length::points(20.0));
        tx.edit::<Layout>(c1).min_width(Length::points(60.0)).height(Length::points(20.0));
        tx.edit::<Layout>(c2).min_width(Length::points(30.0)).height(Length::points(20.0));

        // Case 2: empty first track still respects subgrid padding-left = 20px floor!
        let sg_empty_first = tx.create();
        let ef_child = tx.create();
        tx.set_children(g2, &[sg_empty_first]);
        tx.set_children(sg_empty_first, &[ef_child]);
        tx.edit::<Layout>(g2).display(Display::Grid);
        tx.edit::<GridLayout>(g2).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::auto(),
            GridSingleTrack::auto(),
        ])));
        tx.edit::<Layout>(sg_empty_first)
            .display(Display::Grid)
            .padding_left(Length::points(20.0));
        tx.edit::<GridLayout>(sg_empty_first).template_columns(Some(&GridTracks::subgrid()));
        tx.edit::<GridItem>(sg_empty_first)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3));
        tx.edit::<Layout>(ef_child)
            .min_width(Length::points(50.0))
            .height(Length::points(20.0));
        tx.edit::<GridItem>(ef_child).column_start(GridLine::Line(2));

        tx.commit_into(&mut changes);
        (sg, c0, c1, c2, sg_empty_first, ef_child)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Parent cols: [40+15=55, 60, 30+15=45], total = 160; sg box = 160 - 5 - 5 = 150 at x = 5.
    let sgr = layout.layout_of(sg).unwrap();
    approx(sgr.x, 5.0, "sg x = margin-left");
    approx(sgr.width, 150.0, "sg width = 160 - 10 margins");

    let r0 = layout.layout_of(c0).unwrap();
    let r1 = layout.layout_of(c1).unwrap();
    let r2 = layout.layout_of(c2).unwrap();
    approx(r0.x - sgr.x, 10.0, "c0 local x = border(3) + padding(7)");
    approx(r0.width, 40.0, "c0 width");
    approx(r1.x - sgr.x, 50.0, "c1 local x = track1(55) - sg.x(5)");
    approx(r1.width, 60.0, "c1 width");
    approx(r2.x - sgr.x, 110.0, "c2 local x = track2(115) - sg.x(5)");
    approx(r2.width, 30.0, "c2 width (right edge 140 = 150 - 3 - 7)");

    // Empty first track received the 20px padding floor -> ef_child starts at x = 20!
    let ef_sg = layout.layout_of(sg_empty_first).unwrap();
    approx(ef_sg.width, 70.0, "empty-first sg width = 20 + 50");
    approx(
        layout.layout_of(ef_child).unwrap().x - ef_sg.x,
        20.0,
        "ef_child pushed right by 20px track 0 floor",
    );
}

#[test]
fn subgrid_gap_inheritance_and_explicit_larger_and_smaller_overrides() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (a_items, b_items, c_items) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg_a = tx.create(); // inherits parent 20px column-gap
        let sg_b = tx.create(); // overrides with 30px column-gap (+5px half diff)
        let sg_c = tx.create(); // overrides with 10px column-gap (-5px half diff)
        let a_items: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        let b_items: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        let c_items: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        tx.set_children(grid, &[sg_a, sg_b, sg_c]);
        tx.set_children(sg_a, &a_items);
        tx.set_children(sg_b, &b_items);
        tx.set_children(sg_c, &c_items);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .column_gap(Length::points(20.0))
            .row_gap(Length::points(10.0));
        tx.edit::<GridLayout>(grid).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::auto(),
            GridSingleTrack::auto(),
            GridSingleTrack::auto(),
        ])));

        let sub = GridTracks::subgrid();
        for (row_idx, (sg, gap_override)) in [(sg_a, None), (sg_b, Some(30.0)), (sg_c, Some(10.0))]
            .into_iter()
            .enumerate()
        {
            let mut ed = tx.edit::<Layout>(sg).display(Display::Grid);
            if let Some(g) = gap_override {
                ed = ed.column_gap(Length::points(g));
            }
            let _ = ed;
            tx.edit::<GridLayout>(sg).template_columns(Some(&sub));
            tx.edit::<GridItem>(sg)
                .column_start(GridLine::Line(1))
                .column_end(GridLine::Line(4))
                .row_start(GridLine::Line((row_idx + 1) as i16));
        }

        for &id in a_items.iter().chain(b_items.iter()).chain(c_items.iter()) {
            tx.edit::<Layout>(id)
                .min_width(Length::points(50.0))
                .height(Length::points(20.0));
        }
        tx.commit_into(&mut changes);
        (a_items, b_items, c_items)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Subgrid B (gap 30, half_diff = +5) hoists [55, 60, 55] into parent tracks!
    // Visual gap between adjacent children in each subgrid must match its effective gap!
    let gap_of = |items: &[NodeId]| {
        let r0 = layout.layout_of(items[0]).unwrap();
        let r1 = layout.layout_of(items[1]).unwrap();
        let r2 = layout.layout_of(items[2]).unwrap();
        (r1.x - (r0.x + r0.width), r2.x - (r1.x + r1.width))
    };

    let (ga1, ga2) = gap_of(&a_items);
    approx(ga1, 20.0, "sg_a inherited gap 1");
    approx(ga2, 20.0, "sg_a inherited gap 2");

    let (gb1, gb2) = gap_of(&b_items);
    approx(gb1, 30.0, "sg_b overridden larger gap 1");
    approx(gb2, 30.0, "sg_b overridden larger gap 2");
    approx(layout.layout_of(b_items[1]).unwrap().width, 50.0, "sg_b middle item fits 50px cleanly");

    let (gc1, gc2) = gap_of(&c_items);
    approx(gc1, 10.0, "sg_c overridden smaller gap 1");
    approx(gc2, 10.0, "sg_c overridden smaller gap 2");
}

#[test]
fn non_grid_parent_and_root_subgrid_fall_back_to_none() {
    // 1. Subgrid inside a Flex parent falls back to normal grid (`none`).
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (sg, c0, c1) = {
        let mut tx = store.tx();
        let sg = tx.create();
        let c0 = tx.create();
        let c1 = tx.create();
        mount_under_root(&mut tx, &[sg]);
        tx.set_children(sg, &[c0, c1]);

        let sub = GridTracks::subgrid();
        tx.edit::<Layout>(sg).display(Display::Grid).width(Length::points(200.0));
        tx.edit::<GridLayout>(sg)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<Layout>(c0)
            .min_width(Length::points(120.0))
            .height(Length::points(30.0));
        tx.edit::<Layout>(c1)
            .min_width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.commit_into(&mut changes);
        (sg, c0, c1)
    };
    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    approx(layout.layout_of(sg).unwrap().height, 70.0, "fallback grid stacks auto rows");
    approx(layout.layout_of(c0).unwrap().width, 120.0, "fallback c0 width sizes implicit auto col");
    approx(layout.layout_of(c1).unwrap().width, 120.0, "fallback c1 stretches to auto col width");
    approx(layout.layout_of(c1).unwrap().y, 30.0, "fallback c1 y");

    // 2. Root node itself with `subgrid` also falls back to normal grid (`none`).
    let mut store2 = new_store();
    let mut ch2 = ChangeSet::default();
    let item = {
        let mut tx = store2.tx();
        let item = tx.create();
        tx.set_children(NodeId::ROOT, &[item]);
        let sub = GridTracks::subgrid();
        tx.edit::<Layout>(NodeId::ROOT).display(Display::Grid);
        tx.edit::<GridLayout>(NodeId::ROOT).template_columns(Some(&sub));
        tx.edit::<Layout>(item)
            .min_width(Length::points(160.0))
            .height(Length::points(50.0));
        tx.commit_into(&mut ch2);
        item
    };
    let mut layout2 = TaffyStoreLayout::new();
    layout2.sync_changes(&store2, &ch2);
    assert!(layout2.compute_layout(&store2, NodeId::ROOT, VP));
    approx(layout2.layout_of(item).unwrap().width, 160.0, "root subgrid fallback item width");
    approx(layout2.layout_of(item).unwrap().height, 50.0, "root subgrid fallback item height");
}

#[test]
fn subgrid_clamps_placement_and_never_creates_implicit_tracks() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, sg, items, oob) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg = tx.create();
        let items: Vec<NodeId> = (0..5).map(|_| tx.create()).collect();
        let oob = tx.create();
        let mut all = items.clone();
        all.push(oob);
        tx.set_children(grid, &[sg]);
        tx.set_children(sg, &all);

        tx.edit::<Layout>(grid).display(Display::Grid);
        tx.edit::<GridLayout>(grid).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::px(100.0),
            GridSingleTrack::px(100.0),
            GridSingleTrack::px(100.0),
        ])));

        // Subgrid adopts only 2 columns (1..3)!
        tx.edit::<Layout>(sg).display(Display::Grid);
        tx.edit::<GridLayout>(sg).template_columns(Some(&GridTracks::subgrid()));
        tx.edit::<GridItem>(sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3));

        for &id in &all {
            tx.edit::<Layout>(id).height(Length::points(20.0));
        }
        // Out-of-bounds explicit line 5..6 must clamp into [0, 2) -> last adopted col (1..2)!
        tx.edit::<GridItem>(oob)
            .column_start(GridLine::Line(5))
            .column_end(GridLine::Line(6));
        tx.commit_into(&mut changes);
        (grid, sg, items, oob)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Parent must remain 300px wide (no implicit cols created) and subgrid 200px wide.
    approx(layout.layout_of(grid).unwrap().width, 300.0, "parent has no implicit cols");
    let sgr = layout.layout_of(sg).unwrap();
    approx(sgr.width, 200.0, "subgrid stays 2 tracks = 200px");
    for &id in &items {
        let r = layout.layout_of(id).unwrap();
        let lx = r.x - sgr.x;
        assert!(lx == 0.0 || lx == 100.0, "auto item clamped to col 0 or 1, got lx={lx}");
        approx(r.width, 100.0, "clamped item width");
    }
    let ro = layout.layout_of(oob).unwrap();
    approx(ro.x - sgr.x, 100.0, "oob item clamped to last adopted col");
    approx(ro.width, 100.0, "oob item width");
}

#[test]
fn subgrid_combines_with_auto_fill_minmax_fr_and_calc_parent_tracks() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (af_items, calc_items) = {
        let mut tx = store.tx();
        let g_af = tx.create();
        let g_calc = tx.create();
        mount_under_root(&mut tx, &[g_af, g_calc]);

        // 1. Parent with `repeat(auto-fill, minmax(180px, 1fr))` across 632px with 16px gap ->
        // exact 3 columns of (632 - 32)/3 = 200px (zero rounding ambiguity!).
        let sg_af = tx.create();
        let af_items: Vec<NodeId> = (0..3).map(|_| tx.create()).collect();
        tx.set_children(g_af, &[sg_af]);
        tx.set_children(sg_af, &af_items);
        tx.edit::<Layout>(g_af)
            .display(Display::Grid)
            .width(Length::points(632.0))
            .column_gap(Length::points(16.0));
        let af_tracks = GridTracks::new(vec![GridTrack::repeat_auto_fill([
            GridSingleTrack::minmax(GridTrackUnit::Px(180.0), GridTrackUnit::Fr(1.0)),
        ])]);
        tx.edit::<GridLayout>(g_af).template_columns(Some(&af_tracks));
        tx.edit::<Layout>(sg_af).display(Display::Grid);
        tx.edit::<GridLayout>(sg_af).template_columns(Some(&GridTracks::subgrid()));
        tx.edit::<GridItem>(sg_af)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4));
        for &id in &af_items {
            tx.edit::<Layout>(id).height(Length::points(30.0));
        }

        // 2. Parent with dynamic calc `min(120px, 25%)` + `1fr` across 500px -> [120px, 380px]
        // and a subgrid child with `width: calc(50% + 10px)`!
        let sg_calc = tx.create();
        let calc_items: Vec<NodeId> = (0..2).map(|_| tx.create()).collect();
        tx.set_children(g_calc, &[sg_calc]);
        tx.set_children(sg_calc, &calc_items);
        let mut ct = CalcTable::new();
        ct.set(
            calc_field::WIDTH,
            CalcExpr::new([CalcOp::Pct(50.0), CalcOp::Px(10.0), CalcOp::Add]),
        );
        tx.edit::<Layout>(g_calc)
            .display(Display::Grid)
            .width(Length::points(500.0));
        tx.edit::<GridLayout>(g_calc).template_columns(Some(&GridTracks::from_single(&[
            GridSingleTrack::min(Length::points(120.0), Length::percent(25.0)),
            GridSingleTrack::fr(1.0),
        ])));
        tx.edit::<Layout>(sg_calc).display(Display::Grid);
        tx.edit::<GridLayout>(sg_calc).template_columns(Some(&GridTracks::subgrid()));
        tx.edit::<GridItem>(sg_calc)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3));
        tx.edit::<Layout>(calc_items[0]).height(Length::points(25.0));
        tx.edit::<Layout>(calc_items[1])
            .width(Length::calc(calc_field::WIDTH))
            .height(Length::points(25.0))
            .calc_exprs(Some(&ct));

        tx.commit_into(&mut changes);
        (af_items, calc_items)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    for (i, &id) in af_items.iter().enumerate() {
        let r = layout.layout_of(id).unwrap();
        approx(r.width, 200.0, "auto-fill subgrid col width");
        approx(r.x, (i as f32) * 216.0, "auto-fill subgrid col x");
    }

    // min(120px, 25% of 500px = 125px) = 120px; 1fr = 380px; child1 width = calc(50% of 380 + 10) = 200px!
    approx(layout.layout_of(calc_items[0]).unwrap().width, 120.0, "min(120px, 25%) track = 120");
    approx(layout.layout_of(calc_items[1]).unwrap().x, 120.0, "1fr track starts at 120");
    approx(layout.layout_of(calc_items[1]).unwrap().width, 200.0, "child calc(50% + 10px) = 200");
}

#[test]
fn subgrid_absolute_positioned_children_in_relative_and_static_subgrids() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, sg_rel, badge_rel, badge_static) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg_rel = tx.create();
        let flow_a = tx.create();
        let badge_rel = tx.create();
        let sg_static = tx.create();
        let flow_b = tx.create();
        let badge_static = tx.create();

        tx.set_children(grid, &[sg_rel, sg_static]);
        tx.set_children(sg_rel, &[flow_a, badge_rel]);
        tx.set_children(sg_static, &[flow_b, badge_static]);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .position(Position::Relative)
            .width(Length::points(400.0))
            .height(Length::points(200.0));
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::from_single(&[
                GridSingleTrack::px(200.0),
                GridSingleTrack::px(200.0),
            ])))
            .template_rows(Some(&GridTracks::from_single(&[GridSingleTrack::px(100.0)])));

        // Positioned subgrid in col 1: badge positions against sg_rel!
        tx.edit::<Layout>(sg_rel)
            .display(Display::Grid)
            .position(Position::Relative);
        tx.edit::<GridLayout>(sg_rel).template_columns(Some(&GridTracks::subgrid()));
        tx.edit::<GridItem>(sg_rel).column_start(GridLine::Line(1)).row_start(GridLine::Line(1));
        tx.edit::<Layout>(flow_a).height(Length::points(100.0));
        tx.edit::<Layout>(badge_rel)
            .position(Position::Absolute)
            .inset_top(Length::points(8.0))
            .inset_right(Length::points(12.0))
            .width(Length::points(24.0))
            .height(Length::points(24.0));

        // Static subgrid in col 2: badge bubbles to positioned `grid` (400×200)!
        tx.edit::<Layout>(sg_static).display(Display::Grid);
        tx.edit::<GridLayout>(sg_static).template_columns(Some(&GridTracks::subgrid()));
        tx.edit::<GridItem>(sg_static).column_start(GridLine::Line(2)).row_start(GridLine::Line(1));
        tx.edit::<Layout>(flow_b).height(Length::points(100.0));
        tx.edit::<Layout>(badge_static)
            .position(Position::Absolute)
            .inset_bottom(Length::points(10.0))
            .inset_right(Length::points(10.0))
            .width(Length::points(20.0))
            .height(Length::points(20.0));

        tx.commit_into(&mut changes);
        (grid, sg_rel, badge_rel, badge_static)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let gr = layout.layout_of(grid).unwrap();
    let sgr = layout.layout_of(sg_rel).unwrap();
    let br = layout.layout_of(badge_rel).unwrap();
    approx(br.x - sgr.x, sgr.width - 12.0 - 24.0, "relative subgrid badge right-aligned");
    approx(br.y - sgr.y, 8.0, "relative subgrid badge top=8");

    // Static subgrid badge bubbled to `grid` (400×200) -> root-relative (370, 170)!
    let bs = layout.layout_of(badge_static).unwrap();
    approx(bs.x - gr.x, 370.0, "static subgrid badge bubbled to grid right=10");
    approx(bs.y - gr.y, 170.0, "static subgrid badge bubbled to grid bottom=10");
}

#[test]
fn dirty_warm_subgrid_relayout_is_strictly_zero_alloc_and_dry_run_matches() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, bodies, cards) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let mut cards = [NodeId::ROOT; 3];
        let mut bodies = [NodeId::ROOT; 3];
        let sub_rows = GridTracks::subgrid();
        for i in 0..3 {
            let card = tx.create();
            let h = tx.create();
            let b = tx.create();
            let f = tx.create();
            cards[i] = card;
            bodies[i] = b;
            tx.set_children(card, &[h, b, f]);
            tx.edit::<Layout>(card).display(Display::Grid);
            tx.edit::<GridLayout>(card).template_rows(Some(&sub_rows));
            tx.edit::<GridItem>(card)
                .row_start(GridLine::Line(1))
                .row_end(GridLine::Span(3));
            tx.edit::<Layout>(h).min_height(Length::points(30.0));
            tx.edit::<Layout>(b).min_height(Length::points(60.0));
            tx.edit::<Layout>(f).min_height(Length::points(20.0));
        }
        tx.set_children(grid, &cards);
        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .width(Length::points(620.0))
            .column_gap(Length::points(10.0))
            .row_gap(Length::points(10.0));
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_fr(3, 1.0)])));
        tx.commit_into(&mut changes);
        (grid, bodies, cards)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // Warm up caches & scratch buffers across both heights.
    for &h in &[150.0, 80.0, 150.0, 80.0] {
        changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(bodies[1]).min_height(Length::points(h));
            tx.commit_into(&mut changes);
        }
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    }

    // Warm dry-run scratch once & verify `measure_root` on the subgrid subtree matches!
    let constraints = SizeConstraints {
        min_w: 0.0,
        min_h: 0.0,
        max_w: VP.width,
        max_h: VP.height,
    };
    let dry_size = layout.measure_root(&store, grid, constraints, false);
    let grid_rect = layout.layout_of(grid).unwrap();
    approx(dry_size.width, grid_rect.width, "dry_run grid width matches");
    approx(dry_size.height, grid_rect.height, "dry_run grid height matches");

    // 40 dirty frames alternating card 1's body height between 180 and 80 must allocate ZERO times!
    for frame in 0..40 {
        let next_h = if frame % 2 == 0 { 180.0 } else { 80.0 };
        changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(bodies[1]).min_height(Length::points(next_h));
            tx.commit_into(&mut changes);
        }
        let (changed, allocs) = count_allocs(|| {
            layout.sync_changes(&store, &changes);
            layout.compute_layout(&store, NodeId::ROOT, VP)
        });
        assert!(changed, "dirty subgrid descendant must trigger relayout on frame {frame}");
        assert_eq!(allocs, 0, "warm dirty subgrid relayout frame {frame} must be 0 allocs");
        // Verify sibling cards actually synced to the new body height!
        approx(layout.layout_of(bodies[0]).unwrap().height, next_h, "card 0 body tracks mutation");
        approx(layout.layout_of(bodies[2]).unwrap().height, next_h, "card 2 body tracks mutation");
        approx(
            layout.layout_of(cards[0]).unwrap().height,
            30.0 + 10.0 + next_h + 10.0 + 20.0,
            "card height tracks mutation",
        );
    }

    let (_, dry_allocs) = count_allocs(|| layout.measure_root(&store, grid, constraints, false));
    assert_eq!(dry_allocs, 0, "warm dry-run measure_root on subgrid must be 0 allocs");
}

#[test]
fn subgrid_spanning_item_with_gap_override_and_self_alignment() {
    // Parent: 3 auto cols, column-gap 20px, single 80px row.
    // Subgrid spans cols 1..4 with overridden column-gap 30px (half_gap_diff = +5px):
    // - Item A spans local cols 1..3 (span 2) with min-width 215px -> hoists 215 + 5 = 220px
    //   across [col0, gutter(20), col1] -> col0 = 100, col1 = 100; Item A width = 100 + 20 + 100 - 5 = 215!
    // - Item B in col 3 (min-width 60 -> col2 = 65) has align-self: center, height 20px, margin-inline: auto
    //   with width 40px -> centered vertically at y = 30 and horizontally inside its 60px cell!
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (sg, item_a, item_b) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg = tx.create();
        let item_a = tx.create();
        let item_b = tx.create();
        let col3_sizer = tx.create();
        tx.set_children(grid, &[sg]);
        tx.set_children(sg, &[item_a, item_b, col3_sizer]);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .column_gap(Length::points(20.0));
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::from_single(&[
                GridSingleTrack::auto(),
                GridSingleTrack::auto(),
                GridSingleTrack::auto(),
            ])))
            .template_rows(Some(&GridTracks::from_single(&[GridSingleTrack::px(80.0)])));

        let sub = GridTracks::subgrid();
        tx.edit::<Layout>(sg)
            .display(Display::Grid)
            .column_gap(Length::points(30.0));
        tx.edit::<GridLayout>(sg)
            .template_columns(Some(&sub))
            .template_rows(Some(&sub));
        tx.edit::<GridItem>(sg)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(4))
            .row_start(GridLine::Line(1))
            .row_end(GridLine::Line(2));

        tx.edit::<Layout>(item_a).min_width(Length::points(215.0));
        tx.edit::<GridItem>(item_a)
            .column_start(GridLine::Line(1))
            .column_end(GridLine::Line(3))
            .row_start(GridLine::Line(1));

        // Col 3 sizer makes track 2 = 60 + 5 = 65 -> col 3 cell width inside sg = 60.
        tx.edit::<Layout>(col3_sizer)
            .min_width(Length::points(60.0))
            .height(Length::points(1.0));
        tx.edit::<GridItem>(col3_sizer)
            .column_start(GridLine::Line(3))
            .row_start(GridLine::Line(1));

        tx.edit::<Layout>(item_b)
            .width(Length::points(40.0))
            .height(Length::points(20.0))
            .align_self(AlignSelf::Center)
            .margin_left(Length::AUTO)
            .margin_right(Length::AUTO);
        tx.edit::<GridItem>(item_b)
            .column_start(GridLine::Line(3))
            .row_start(GridLine::Line(1));

        tx.commit_into(&mut changes);
        (sg, item_a, item_b)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let sgr = layout.layout_of(sg).unwrap();
    let ra = layout.layout_of(item_a).unwrap();
    let rb = layout.layout_of(item_b).unwrap();

    // Parent tracks: [100, 100, 65] with 20px gaps -> total width = 305.
    approx(sgr.width, 305.0, "sg width = 100 + 20 + 100 + 20 + 65");
    approx(ra.x - sgr.x, 0.0, "spanning item_a starts at 0");
    approx(ra.width, 215.0, "spanning item_a width = 100 + 20 + 100 - 5");
    approx(ra.height, 80.0, "spanning item_a stretches to 80px row");

    // Col 3 cell inside sg starts at 100 + 20 + 100 + 20 + 5 = 245, width = 60.
    // Visual gap between item_a (ends at 215) and col 3 cell (starts at 245) is 30px!
    // Item B (40×20) centered in 60×80 cell -> x = 245 + 10 = 255, y = 30!
    approx(rb.x - sgr.x, 255.0, "item_b centered horizontally with auto margins in col 3");
    approx(rb.y - sgr.y, 30.0, "item_b centered vertically via align-self: center");
    approx(rb.width, 40.0, "item_b width");
    approx(rb.height, 20.0, "item_b height");
}

#[test]
fn subgrid_auto_placed_without_explicit_span_adopts_single_track() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let (grid, sg, a, b) = {
        let mut tx = store.tx();
        let grid = tx.create();
        mount_under_root(&mut tx, &[grid]);

        let sg = tx.create();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(grid, &[sg]);
        tx.set_children(sg, &[a, b]);

        tx.edit::<Layout>(grid)
            .display(Display::Grid)
            .width(Length::points(200.0));
        tx.edit::<GridLayout>(grid)
            .template_columns(Some(&GridTracks::from_single(&[GridSingleTrack::fr(1.0)])))
            .template_rows(Some(&GridTracks::from_single(&[
                GridSingleTrack::auto(),
                GridSingleTrack::px(50.0),
            ])));

        // No explicit grid-row span -> CSS Grid Level 2 adopts 1 track; both children clamp to row 0!
        tx.edit::<Layout>(sg).display(Display::Grid);
        tx.edit::<GridLayout>(sg).template_rows(Some(&GridTracks::subgrid()));
        tx.edit::<Layout>(a).min_height(Length::points(30.0));
        tx.edit::<Layout>(b).min_height(Length::points(45.0));

        tx.commit_into(&mut changes);
        (grid, sg, a, b)
    };

    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    let sgr = layout.layout_of(sg).unwrap();
    // Row 0 hoists max(30, 45) = 45; Row 1 stays 50 -> total grid height = 95.
    approx(sgr.height, 45.0, "auto-placed subgrid adopts 1 row = 45px");
    approx(layout.layout_of(grid).unwrap().height, 95.0, "parent has rows [45, 50]");
    approx(layout.layout_of(a).unwrap().y - sgr.y, 0.0, "child a clamped to row 0");
    approx(layout.layout_of(b).unwrap().y - sgr.y, 0.0, "child b clamped to row 0");
    approx(layout.layout_of(a).unwrap().height, 45.0, "child a stretched to row 0");
}
