//! Browser / Yoga CSS Flexbox conformance fixtures verifying tricky spec invariants on
//! `TaffyStoreLayout`:
//! - Min-size clamping & automatic minimum size (`min-width: auto` vs `0` vs `overflow: hidden`)
//! - `flex-basis: auto` vs `0%` vs explicit px with `flex-grow` / `flex-shrink`
//! - `gap` + `flex-wrap: wrap` + CSS `order`
//! - Baseline alignment with outside list markers
//! - RTL `row` and `row-reverse` mirroring
//! - `aspect-ratio` + `align-items: stretch` and transferred content sizing
//! - Definite vs indefinite percentage cross-size resolution
//! - `flex-grow < 1` fractional distribution and auto margins absorbing free space

use nativeview_engine::Viewport;
use nativeview_layout::{HeuristicTextMeasurer, TaffyStoreLayout, TextMeasurer, TextStyle};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AlignItems, AlignSelf, AriaRole, BoxSizing, Direction, FlexDirection, FlexWrap,
    GeneratedText, JustifyContent, Layout, ListStyleType, Overflow, TextContent, Typography,
    Visual,
};

const VP: Viewport = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };

fn run(store: &NodeStore, changes: &ChangeSet) -> TaffyStoreLayout {
    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(store, changes);
    layout.compute_layout(store, NodeId::ROOT, VP);
    layout
}

fn approx(a: f32, b: f32, label: &str) {
    assert!((a - b).abs() <= 1.0, "{label}: got {a}, expected {b}");
}

#[test]
fn flex_basis_auto_vs_zero_percent_and_min_size_clamping() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (a_auto, b_auto, a_zero, b_zero, clamped_min, clamped_max) = {
        let mut tx = store.tx();
        let row_auto = tx.create();
        let row_zero = tx.create();
        let row_clamp = tx.create();
        tx.set_children(NodeId::ROOT, &[row_auto, row_zero, row_clamp]);
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);

        // Row 1: `flex-basis: auto` distributes remaining space AFTER content sizes (100 + 200 -> +150 each).
        tx.edit::<Layout>(row_auto).flex_direction(FlexDirection::Row).width(Length::points(600.0));
        let [a_auto, b_auto] = [(); 2].map(|_| tx.create());
        tx.edit::<Layout>(a_auto).width(Length::points(100.0)).flex_grow(1.0).height(Length::points(20.0));
        tx.edit::<Layout>(b_auto).width(Length::points(200.0)).flex_grow(1.0).height(Length::points(20.0));
        tx.set_children(row_auto, &[a_auto, b_auto]);

        // Row 2: `flex-basis: 0%` distributes ALL 600px purely by flex-grow (1:1 -> 300 + 300).
        tx.edit::<Layout>(row_zero).flex_direction(FlexDirection::Row).width(Length::points(600.0));
        let [a_zero, b_zero] = [(); 2].map(|_| tx.create());
        tx.edit::<Layout>(a_zero)
            .width(Length::points(100.0))
            .flex_basis(Length::percent(0.0))
            .flex_grow(1.0)
            .height(Length::points(20.0));
        tx.edit::<Layout>(b_zero)
            .width(Length::points(200.0))
            .flex_basis(Length::percent(0.0))
            .flex_grow(1.0)
            .height(Length::points(20.0));
        tx.set_children(row_zero, &[a_zero, b_zero]);

        // Row 3: min-size & max-size clamping freeze loop (CSS Flexbox §9.7):
        // 300px row, item A min-width 180 + grow 1, item B max-width 80 + grow 1 -> A=220, B=80.
        tx.edit::<Layout>(row_clamp).flex_direction(FlexDirection::Row).width(Length::points(300.0));
        let [clamped_min, clamped_max] = [(); 2].map(|_| tx.create());
        tx.edit::<Layout>(clamped_min)
            .flex_basis(Length::points(0.0))
            .flex_grow(1.0)
            .min_width(Length::points(180.0))
            .height(Length::points(20.0));
        tx.edit::<Layout>(clamped_max)
            .flex_basis(Length::points(0.0))
            .flex_grow(1.0)
            .max_width(Length::points(80.0))
            .height(Length::points(20.0));
        tx.set_children(row_clamp, &[clamped_min, clamped_max]);

        tx.commit_into(&mut changes);
        (a_auto, b_auto, a_zero, b_zero, clamped_min, clamped_max)
    };

    let layout = run(&store, &changes);
    approx(layout.layout_of(a_auto).unwrap().width, 250.0, "flex-basis:auto item A");
    approx(layout.layout_of(b_auto).unwrap().width, 350.0, "flex-basis:auto item B");
    approx(layout.layout_of(a_zero).unwrap().width, 300.0, "flex-basis:0% item A");
    approx(layout.layout_of(b_zero).unwrap().width, 300.0, "flex-basis:0% item B");
    approx(layout.layout_of(clamped_min).unwrap().width, 220.0, "min-clamped absorbs remainder");
    approx(layout.layout_of(clamped_max).unwrap().width, 80.0, "max-clamped frozen at 80");
}

#[test]
fn nested_overflow_hidden_allows_flex_shrink_below_intrinsic_min_content() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (visible_box, hidden_box, fixed_sib) = {
        let mut tx = store.tx();
        let row_vis = tx.create();
        let row_hid = tx.create();
        tx.set_children(NodeId::ROOT, &[row_vis, row_hid]);

        // Row A: default overflow:visible child with 200px inner block refuses to shrink below 200px.
        tx.edit::<Layout>(row_vis).flex_direction(FlexDirection::Row).width(Length::points(200.0));
        let visible_box = tx.create();
        let inner_vis = tx.create();
        tx.edit::<Layout>(inner_vis).width(Length::points(200.0)).height(Length::points(20.0));
        tx.edit::<Layout>(visible_box).flex_shrink(1.0);
        tx.set_children(visible_box, &[inner_vis]);
        let sib_a = tx.create();
        tx.edit::<Layout>(sib_a).width(Length::points(80.0)).flex_shrink(0.0).height(Length::points(20.0));
        tx.set_children(row_vis, &[visible_box, sib_a]);

        // Row B: overflow:hidden sets automatic minimum main size to 0 -> shrinks cleanly to 120px!
        tx.edit::<Layout>(row_hid).flex_direction(FlexDirection::Row).width(Length::points(200.0));
        let hidden_box = tx.create();
        let inner_hid = tx.create();
        tx.edit::<Layout>(inner_hid).width(Length::points(200.0)).height(Length::points(20.0));
        tx.edit::<Layout>(hidden_box).flex_shrink(1.0);
        tx.edit::<Visual>(hidden_box).overflow_x(Overflow::Hidden);
        tx.set_children(hidden_box, &[inner_hid]);
        let fixed_sib = tx.create();
        tx.edit::<Layout>(fixed_sib).width(Length::points(80.0)).flex_shrink(0.0).height(Length::points(20.0));
        tx.set_children(row_hid, &[hidden_box, fixed_sib]);

        tx.commit_into(&mut changes);
        (visible_box, hidden_box, fixed_sib)
    };

    let layout = run(&store, &changes);
    approx(layout.layout_of(visible_box).unwrap().width, 200.0, "overflow:visible keeps min-content 200");
    approx(layout.layout_of(hidden_box).unwrap().width, 120.0, "overflow:hidden shrinks to 120");
    approx(layout.layout_of(fixed_sib).unwrap().x, 120.0, "fixed sibling sits at x=120");
}

#[test]
fn gap_wrap_and_order_rearrange_items_across_lines() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (a, b, c, d) = {
        let mut tx = store.tx();
        let wrap = tx.create();
        tx.set_children(NodeId::ROOT, &[wrap]);
        tx.edit::<Layout>(wrap)
            .flex_direction(FlexDirection::Row)
            .flex_wrap(FlexWrap::Wrap)
            .width(Length::points(220.0))
            .column_gap(Length::points(10.0))
            .row_gap(Length::points(12.0));
        let [a, b, c, d] = [(); 4].map(|_| tx.create());
        // Visual order via CSS `order`: c (-1), a (0), d (1), b (2).
        tx.edit::<Layout>(a).width(Length::points(100.0)).height(Length::points(30.0)).order(0);
        tx.edit::<Layout>(b).width(Length::points(100.0)).height(Length::points(30.0)).order(2);
        tx.edit::<Layout>(c).width(Length::points(100.0)).height(Length::points(30.0)).order(-1);
        tx.edit::<Layout>(d).width(Length::points(100.0)).height(Length::points(30.0)).order(1);
        tx.set_children(wrap, &[a, b, c, d]);
        tx.commit_into(&mut changes);
        (a, b, c, d)
    };

    let layout = run(&store, &changes);
    let [ra, rb, rc, rd] = [a, b, c, d].map(|n| layout.layout_of(n).unwrap());
    // Line 1: c (0,0), a (110,0). Line 2: d (0,42), b (110,42).
    approx(rc.x, 0.0, "c x");
    approx(rc.y, 0.0, "c y");
    approx(ra.x, 110.0, "a x");
    approx(ra.y, 0.0, "a y");
    approx(rd.x, 0.0, "d x");
    approx(rd.y, 42.0, "d y");
    approx(rb.x, 110.0, "b x");
    approx(rb.y, 42.0, "b y");
}

#[test]
fn rtl_row_and_row_reverse_mirror_main_axis_placement() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (r_a, r_b, rev_a, rev_b) = {
        let mut tx = store.tx();
        let row_rtl = tx.create();
        let row_rev_rtl = tx.create();
        tx.set_children(NodeId::ROOT, &[row_rtl, row_rev_rtl]);

        // RTL Row (width 300): child A (60) sits at right (x=240), child B (80) sits at x=160.
        tx.edit::<Layout>(row_rtl)
            .direction(Direction::Rtl)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(300.0));
        let [r_a, r_b] = [(); 2].map(|_| tx.create());
        tx.edit::<Layout>(r_a).width(Length::points(60.0)).height(Length::points(20.0));
        tx.edit::<Layout>(r_b).width(Length::points(80.0)).height(Length::points(20.0));
        tx.set_children(row_rtl, &[r_a, r_b]);

        // RTL RowReverse (width 300): flips back to left-to-right -> A at x=0, B at x=60.
        tx.edit::<Layout>(row_rev_rtl)
            .direction(Direction::Rtl)
            .flex_direction(FlexDirection::RowReverse)
            .width(Length::points(300.0));
        let [rev_a, rev_b] = [(); 2].map(|_| tx.create());
        tx.edit::<Layout>(rev_a).width(Length::points(60.0)).height(Length::points(20.0));
        tx.edit::<Layout>(rev_b).width(Length::points(80.0)).height(Length::points(20.0));
        tx.set_children(row_rev_rtl, &[rev_a, rev_b]);

        tx.commit_into(&mut changes);
        (r_a, r_b, rev_a, rev_b)
    };

    let layout = run(&store, &changes);
    approx(layout.layout_of(r_a).unwrap().x, 240.0, "RTL row A x");
    approx(layout.layout_of(r_b).unwrap().x, 160.0, "RTL row B x");
    approx(layout.layout_of(rev_a).unwrap().x, 0.0, "RTL row-reverse A x");
    approx(layout.layout_of(rev_b).unwrap().x, 60.0, "RTL row-reverse B x");
}

#[test]
fn aspect_ratio_stretch_percentage_cross_size_and_auto_margins() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (ratio_box, pct_child, auto_center, content_box) = {
        let mut tx = store.tx();
        let col = tx.create();
        let row_pct = tx.create();
        let row_margin = tx.create();
        tx.set_children(NodeId::ROOT, &[col, row_pct, row_margin]);

        // 1. Column (width 200, align-items: stretch) -> empty child with aspect-ratio 2.0 gets 200x100!
        tx.edit::<Layout>(col)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::Stretch)
            .width(Length::points(200.0));
        let ratio_box = tx.create();
        tx.edit::<Layout>(ratio_box).aspect_ratio(Some(2.0));
        tx.set_children(col, &[ratio_box]);

        // 2. Definite cross-size (height 120) resolves child `height: 50%` to 60px.
        tx.edit::<Layout>(row_pct)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(300.0))
            .height(Length::points(120.0));
        let pct_child = tx.create();
        tx.edit::<Layout>(pct_child).width(Length::points(80.0)).height(Length::percent(50.0));
        let content_box = tx.create();
        tx.edit::<Layout>(content_box)
            .box_sizing(BoxSizing::ContentBox)
            .width(Length::points(100.0))
            .height(Length::points(40.0))
            .padding_left(Length::points(10.0))
            .padding_right(Length::points(10.0));
        tx.set_children(row_pct, &[pct_child, content_box]);

        // 3. Auto margins center child horizontally in 300px row (width 100 -> x=100).
        tx.edit::<Layout>(row_margin)
            .flex_direction(FlexDirection::Row)
            .justify_content(JustifyContent::FlexStart)
            .width(Length::points(300.0))
            .height(Length::points(40.0));
        let auto_center = tx.create();
        tx.edit::<Layout>(auto_center)
            .width(Length::points(100.0))
            .height(Length::points(20.0))
            .margin_left(Length::AUTO)
            .margin_right(Length::AUTO)
            .align_self(AlignSelf::Center);
        tx.set_children(row_margin, &[auto_center]);

        tx.commit_into(&mut changes);
        (ratio_box, pct_child, auto_center, content_box)
    };

    let layout = run(&store, &changes);
    let rr = layout.layout_of(ratio_box).unwrap();
    approx(rr.width, 200.0, "stretched aspect-ratio width");
    approx(rr.height, 100.0, "stretched aspect-ratio height");
    approx(layout.layout_of(pct_child).unwrap().height, 60.0, "50% cross-size height");
    approx(layout.layout_of(content_box).unwrap().width, 120.0, "content-box adds horizontal padding");
    let ra = layout.layout_of(auto_center).unwrap();
    approx(ra.x, 100.0, "auto margin horizontal centering");
    approx(ra.y - layout.layout_of(store.parent(auto_center).unwrap()).unwrap().y, 10.0, "align-self center");
}

#[test]
fn baseline_alignment_with_outside_list_markers_in_row_item() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (marker, small_txt, big_txt) = {
        let mut tx = store.tx();
        let list = tx.create();
        let li = tx.create();
        let marker = tx.create();
        let small_txt = tx.create();
        let big_txt = tx.create();
        tx.set_children(NodeId::ROOT, &[list]);
        tx.set_children(list, &[li]);
        tx.set_children(li, &[marker, small_txt, big_txt]);
        tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
        tx.edit::<Typography>(list).list_style_type(ListStyleType::Decimal);
        tx.edit::<Layout>(list).padding_left(Length::points(40.0)).width(Length::points(360.0));
        tx.edit::<Accessibility>(li).role(Some(AriaRole::ListItem));
        tx.edit::<Layout>(li)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Baseline)
            .column_gap(Length::points(8.0));
        tx.edit::<TextContent>(marker).generated(GeneratedText::ListMarker);
        tx.edit::<Accessibility>(marker).hidden(true);
        tx.edit::<Typography>(marker).font_size(14.0);
        tx.edit::<TextContent>(small_txt).text("Lead");
        tx.edit::<Typography>(small_txt).font_size(14.0);
        tx.edit::<TextContent>(big_txt).text("Display Title");
        tx.edit::<Typography>(big_txt).font_size(32.0);
        tx.commit_into(&mut changes);
        (marker, small_txt, big_txt)
    };

    let layout = run(&store, &changes);
    let b = |fs: f32| HeuristicTextMeasurer.measure_metrics("Ag", &TextStyle::sized(fs), None).first_baseline;
    let rm = layout.layout_of(marker).unwrap();
    let rs = layout.layout_of(small_txt).unwrap();
    let rb = layout.layout_of(big_txt).unwrap();
    let small_base = rs.y + b(14.0);
    let big_base = rb.y + b(32.0);
    let marker_base = rm.y + b(14.0);
    approx(small_base, big_base, "row baseline-aligned texts share baseline");
    approx(marker_base, big_base, "outside list marker shares row baseline");
}

#[test]
fn fractional_flex_grow_sum_below_one_consumes_proportional_free_space() {
    // CSS Flexbox §9.7: when sum(flex-grow) < 1.0, items grow by `flex_grow * initial_free_space`
    // rather than consuming 100% of remaining free space.
    // Container 240px, two 40px items with flex_grow = 0.25 each -> free space 160px,
    // each grows by 0.25 * 160 = 40px -> width 80px each (80px left unused).
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (a, b) = {
        let mut tx = store.tx();
        let row = tx.create();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[row]);
        tx.set_children(row, &[a, b]);
        tx.edit::<Layout>(row)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(240.0))
            .height(Length::points(40.0));
        tx.edit::<Layout>(a).width(Length::points(40.0)).flex_grow(0.25);
        tx.edit::<Layout>(b).width(Length::points(40.0)).flex_grow(0.25);
        tx.commit_into(&mut changes);
        (a, b)
    };
    let layout = run(&store, &changes);
    approx(layout.layout_of(a).unwrap().width, 80.0, "fractional grow 0.25 -> 80px");
    approx(layout.layout_of(b).unwrap().width, 80.0, "fractional grow 0.25 -> 80px");
}
