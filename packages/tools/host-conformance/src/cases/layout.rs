//! Layout and scroll conformance cases: flex columns/rows, padding/gap, flex-grow/percent deltas,
//! removal/hiding, and vertical + horizontal scroll clamping & overflow clipping.

use nativeview_store::Length;
use nativeview_tables::tables::{
    AlignItems, Display, FlexDirection, JustifyContent, Layout, Overflow, Scroll, ScrollAxes, Visual,
};

use super::{BG, BLUE, GREEN, H, RED, W, absolute, background, pad, sized};
use crate::builder::CaseBuilder;
use crate::model::CaseVector;

pub(super) fn cases() -> Vec<CaseVector> {
    vec![
        layout_column_padding_gap(),
        layout_row_justify_align(),
        layout_delta_resize_remove_hide(),
        layout_flex_grow_and_percent_delta(),
        scroll_vertical_offset_and_clip(),
        scroll_horizontal_offset_and_clip(),
    ]
}

fn layout_column_padding_gap() -> CaseVector {
    let mut c = CaseBuilder::new("layout/column_padding_gap", W, H);
    let n = c.frame(|tx| {
        let col = sized(tx, 300.0, 200.0);
        tx.edit::<Layout>(col)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .row_gap(Length::points(8.0));
        pad(tx, col, 10.0);
        let a = sized(tx, 100.0, 40.0);
        let b = sized(tx, 120.0, 30.0);
        let half = tx.create();
        tx.edit::<Layout>(half).width(Length::percent(50.0)).height(Length::points(20.0));
        tx.set_children(col, &[a, b, half]);
        background(tx, &[col]);
        [col, a, b, half]
    });
    c.expect_frames(&n);
    c.finish()
}

fn layout_row_justify_align() -> CaseVector {
    let mut c = CaseBuilder::new("layout/row_justify_align", W, H);
    let n = c.frame(|tx| {
        let row = sized(tx, 300.0, 100.0);
        tx.edit::<Layout>(row)
            .flex_direction(FlexDirection::Row)
            .justify_content(JustifyContent::SpaceBetween)
            .align_items(AlignItems::Center);
        let kids = [sized(tx, 60.0, 20.0), sized(tx, 80.0, 40.0), sized(tx, 40.0, 60.0)];
        tx.set_children(row, &kids);
        background(tx, &[row]);
        [row, kids[0], kids[1], kids[2]]
    });
    c.expect_frames(&n);
    c.finish()
}

fn layout_delta_resize_remove_hide() -> CaseVector {
    let mut c = CaseBuilder::new("layout/delta_resize_remove_hide", W, H);
    let [col, a, b, d] = c.frame(|tx| {
        let col = sized(tx, 300.0, 200.0);
        tx.edit::<Layout>(col).flex_direction(FlexDirection::Column).align_items(AlignItems::FlexStart);
        let kids = [sized(tx, 100.0, 30.0), sized(tx, 100.0, 30.0), sized(tx, 100.0, 30.0)];
        tx.set_children(col, &kids);
        background(tx, &[col]);
        [col, kids[0], kids[1], kids[2]]
    });
    c.expect_frames(&[a, b, d]);
    // Delta: `a` grows, `b` is removed, `d` is hidden, `e` is appended.
    let e = c.frame(|tx| {
        tx.edit::<Layout>(a).width(Length::points(200.0)).height(Length::points(50.0));
        tx.edit::<Layout>(d).display(Display::None);
        let e = sized(tx, 150.0, 25.0);
        tx.set_children(col, &[a, d, e]);
        tx.remove(b);
        e
    });
    c.expect_frames(&[a, e]).expect_absent(b).expect_absent(d);
    c.finish()
}

fn layout_flex_grow_and_percent_delta() -> CaseVector {
    let mut c = CaseBuilder::new("layout/flex_grow_and_percent_delta", W, H);
    let [row, fixed, grow1, nested, grow2] = c.frame(|tx| {
        let row = sized(tx, 300.0, 120.0);
        tx.edit::<Layout>(row)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Stretch)
            .column_gap(Length::points(10.0));
        pad(tx, row, 10.0);
        // Inner width = 280, gaps = 20, available = 260; fixed = 50 -> remaining 210 split 1:2 (70 / 140).
        let fixed = sized(tx, 50.0, 100.0);
        let grow1 = tx.create();
        tx.edit::<Layout>(grow1)
            .flex_grow(1.0)
            .flex_basis(Length::points(0.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        let nested = tx.create();
        tx.edit::<Layout>(nested).width(Length::percent(100.0)).height(Length::percent(50.0));
        tx.set_children(grow1, &[nested]);
        let grow2 = tx.create();
        tx.edit::<Layout>(grow2).flex_grow(2.0).flex_basis(Length::points(0.0)).height(Length::points(100.0));
        tx.set_children(row, &[fixed, grow1, grow2]);
        background(tx, &[row]);
        [row, fixed, grow1, nested, grow2]
    });
    c.expect_frames(&[row, fixed, grow1, nested, grow2]);
    // Delta: shrink row width to 240 and pin `grow1` to a fixed 40px so `grow2` absorbs the rest.
    c.frame(|tx| {
        tx.edit::<Layout>(row).width(Length::points(240.0)).height(Length::points(80.0));
        tx.edit::<Layout>(grow1)
            .flex_grow(0.0)
            .flex_basis(Length::AUTO)
            .width(Length::points(40.0))
            .height(Length::points(60.0));
        tx.edit::<Layout>(grow2).height(Length::points(60.0));
    });
    c.expect_frames(&[row, fixed, grow1, nested, grow2]);
    c.finish()
}

fn scroll_vertical_offset_and_clip() -> CaseVector {
    let mut c = CaseBuilder::new("scroll/vertical_offset_and_clip", W, H);
    let scroller = c.frame(|tx| {
        let scroller = sized(tx, 200.0, 100.0);
        absolute(tx, scroller, 20.0, 20.0);
        tx.edit::<Layout>(scroller).flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroller).overflow_x(Overflow::Hidden).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);

        let top = sized(tx, 200.0, 100.0);
        tx.edit::<Visual>(top).background(RED);
        let mid = sized(tx, 200.0, 100.0);
        tx.edit::<Visual>(mid).background(GREEN);
        let bot = sized(tx, 200.0, 100.0);
        tx.edit::<Visual>(bot).background(BLUE);
        tx.set_children(scroller, &[top, mid, bot]);
        background(tx, &[scroller]);
        scroller
    });
    // Initial: offset (0, 0), top row visible inside (20..220, 20..120), overflow below clipped to BG.
    c.expect_scroll_offset(scroller, 0.0, 0.0)
        .expect_pixel(120.0, 70.0, RED)
        .expect_pixel(120.0, 160.0, BG);
    // Scroll down 100 DIPs: mid row (GREEN) scrolls into view, overflow below stays clipped.
    c.scroll(scroller, 0.0, 100.0)
        .expect_scroll_offset(scroller, 0.0, 100.0)
        .expect_pixel(120.0, 70.0, GREEN)
        .expect_pixel(120.0, 160.0, BG);
    // Overshoot past content extent (300 - 100 = 200): clamps to 200, bot row (BLUE) visible.
    c.scroll(scroller, 0.0, 500.0)
        .expect_scroll_offset(scroller, 0.0, 200.0)
        .expect_pixel(120.0, 70.0, BLUE)
        .expect_pixel(120.0, 160.0, BG);
    // Overshoot back above top: clamps to 0, top row (RED) visible again.
    c.scroll(scroller, 0.0, -500.0)
        .expect_scroll_offset(scroller, 0.0, 0.0)
        .expect_pixel(120.0, 70.0, RED);
    c.finish()
}

fn scroll_horizontal_offset_and_clip() -> CaseVector {
    let mut c = CaseBuilder::new("scroll/horizontal_offset_and_clip", W, H);
    let scroller = c.frame(|tx| {
        let scroller = sized(tx, 100.0, 100.0);
        absolute(tx, scroller, 20.0, 20.0);
        tx.edit::<Layout>(scroller).flex_direction(FlexDirection::Row);
        tx.edit::<Visual>(scroller).overflow_x(Overflow::Scroll).overflow_y(Overflow::Hidden);
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Horizontal);

        let left = sized(tx, 100.0, 100.0);
        tx.edit::<Visual>(left).background(RED);
        let mid = sized(tx, 100.0, 100.0);
        tx.edit::<Visual>(mid).background(GREEN);
        let right = sized(tx, 100.0, 100.0);
        tx.edit::<Visual>(right).background(BLUE);
        tx.set_children(scroller, &[left, mid, right]);
        background(tx, &[scroller]);
        scroller
    });
    // Initial: offset (0, 0), left tile visible inside (20..120, 20..120), overflow right clipped to BG.
    c.expect_scroll_offset(scroller, 0.0, 0.0)
        .expect_pixel(70.0, 70.0, RED)
        .expect_pixel(170.0, 70.0, BG);
    // Scroll right 100 DIPs: mid tile (GREEN) scrolls into view, overflow right stays clipped.
    c.scroll(scroller, 100.0, 0.0)
        .expect_scroll_offset(scroller, 100.0, 0.0)
        .expect_pixel(70.0, 70.0, GREEN)
        .expect_pixel(170.0, 70.0, BG);
    // Overshoot past content extent (300 - 100 = 200): clamps to 200, right tile (BLUE) visible.
    c.scroll(scroller, 500.0, 0.0)
        .expect_scroll_offset(scroller, 200.0, 0.0)
        .expect_pixel(70.0, 70.0, BLUE)
        .expect_pixel(170.0, 70.0, BG);
    // Overshoot back past left edge: clamps to 0, left tile (RED) visible again.
    c.scroll(scroller, -500.0, 0.0)
        .expect_scroll_offset(scroller, 0.0, 0.0)
        .expect_pixel(70.0, 70.0, RED);
    c.finish()
}
