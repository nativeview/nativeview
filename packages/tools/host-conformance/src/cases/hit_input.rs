//! Hit-testing, overflow clipping, `display: contents`, pointer press, disabled propagation,
//! and keyboard dispatch conformance cases.

use nativeview_abi::InteractionEvent::{KeyDown, KeyUp, Press};
use nativeview_store::Length;
use nativeview_tables::tables::{Display, FlexDirection, Interaction, Layout, Overflow, Visual};

use super::{BG, BLUE, GREEN, H, RED, W, absolute, background, pad, pressable, sized};
use crate::builder::CaseBuilder;
use crate::model::CaseVector;

pub(super) fn cases() -> Vec<CaseVector> {
    vec![
        hit_nested_padding(),
        hit_overlap_later_sibling_wins(),
        hit_overflow_hidden_clip(),
        hit_display_contents_passthrough(),
        input_click_press(),
        input_disabled_press(),
        input_key_down_up(),
    ]
}

fn hit_nested_padding() -> CaseVector {
    let mut c = CaseBuilder::new("hit/nested_padding", W, H);
    let (bg, panel, child) = c.frame(|tx| {
        let panel = sized(tx, 200.0, 150.0);
        pad(tx, panel, 20.0);
        let child = sized(tx, 80.0, 40.0);
        tx.set_children(panel, &[child]);
        let bg = background(tx, &[panel]);
        (bg, panel, child)
    });
    c.expect_hit(60.0, 40.0, child) // inside the child (20..100, 20..60)
        .expect_hit(10.0, 10.0, panel) // the panel's padding
        .expect_hit(150.0, 100.0, panel) // the panel beside the child
        .expect_hit(260.0, 200.0, bg); // outside the panel
    c.finish()
}

fn hit_overlap_later_sibling_wins() -> CaseVector {
    let mut c = CaseBuilder::new("hit/overlap_later_sibling_wins", W, H);
    let (bg, a, b) = c.frame(|tx| {
        let (a, b) = (sized(tx, 100.0, 100.0), sized(tx, 100.0, 100.0));
        absolute(tx, a, 20.0, 20.0);
        absolute(tx, b, 60.0, 60.0);
        let bg = background(tx, &[a, b]);
        (bg, a, b)
    });
    c.expect_hit(30.0, 30.0, a).expect_hit(80.0, 80.0, b).expect_hit(150.0, 150.0, b).expect_hit(250.0, 30.0, bg);
    c.finish()
}

fn hit_overflow_hidden_clip() -> CaseVector {
    let mut c = CaseBuilder::new("hit/overflow_hidden_clip", W, H);
    let (bg, parent, child) = c.frame(|tx| {
        let parent = sized(tx, 140.0, 60.0);
        absolute(tx, parent, 20.0, 20.0);
        tx.edit::<Visual>(parent).background(BLUE).overflow_x(Overflow::Hidden).overflow_y(Overflow::Hidden);
        let child = pressable(tx, 50.0, 50.0);
        tx.edit::<Layout>(child).margin_left(Length::points(70.0));
        tx.edit::<Visual>(child).background(RED);
        tx.set_children(parent, &[child]);
        let bg = background(tx, &[parent]);
        (bg, parent, child)
    });
    // Wide `overflow: hidden` parent (20..160): child at (90..140, 20..70) is inside, painted + hittable.
    c.expect_pixel(115.0, 45.0, RED)
        .expect_hit(115.0, 45.0, child)
        .expect_hit(40.0, 40.0, parent)
        .click(115.0, 45.0)
        .expect_events(&[(child, Press)]);
    // Delta: shrink parent to `60x60` (20..80): `overflow: hidden` clips the overflowing child
    // from paint, hit-testing, and clicks.
    c.frame(|tx| {
        tx.edit::<Layout>(parent).width(Length::points(60.0));
    });
    c.expect_pixel(115.0, 45.0, BG)
        .expect_hit(115.0, 45.0, bg)
        .expect_hit(40.0, 40.0, parent)
        .click(115.0, 45.0)
        .expect_events(&[]);
    // Delta: grow parent back to `140x60`: child is unclipped, hittable, and pressable again.
    c.frame(|tx| {
        tx.edit::<Layout>(parent).width(Length::points(140.0));
    });
    c.expect_pixel(115.0, 45.0, RED)
        .expect_hit(115.0, 45.0, child)
        .click(115.0, 45.0)
        .expect_events(&[(child, Press)]);
    c.finish()
}

fn hit_display_contents_passthrough() -> CaseVector {
    let mut c = CaseBuilder::new("hit/display_contents_passthrough", W, H);
    let (wrapper, button, sibling) = c.frame(|tx| {
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper).display(Display::Contents);
        let button = pressable(tx, 120.0, 44.0);
        let sibling = sized(tx, 80.0, 44.0);
        tx.edit::<Visual>(sibling).background(GREEN);
        tx.set_children(wrapper, &[button, sibling]);
        background(tx, &[wrapper]);
        (wrapper, button, sibling)
    });
    let (bx, by) = c.rect(button).center();
    c.expect_absent(wrapper)
        .expect_frames(&[button, sibling])
        .expect_hit(bx, by, button)
        .expect_pixel(240.0, 40.0, BG)
        .expect_pixel_at(button, BLUE)
        .expect_pixel_at(sibling, GREEN)
        .click_node(button)
        .expect_events(&[(button, Press)]);
    // Delta: `wrapper` becomes a real Flex box (row, padded, RED); button moves and remains pressable.
    c.frame(|tx| {
        tx.edit::<Layout>(wrapper)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(260.0))
            .height(Length::points(80.0));
        pad(tx, wrapper, 12.0);
        tx.edit::<Visual>(wrapper).background(RED);
    });
    let (bx2, by2) = c.rect(button).center();
    c.expect_frames(&[wrapper, button, sibling])
        .expect_hit(bx2, by2, button)
        .expect_pixel(6.0, 40.0, RED)
        .expect_pixel(240.0, 40.0, RED)
        .click_node(button)
        .expect_events(&[(button, Press)]);
    // Delta: back to `display: contents`; wrapper box and RED paint disappear while children stay pressable.
    c.frame(|tx| {
        tx.edit::<Layout>(wrapper).display(Display::Contents);
    });
    let (bx3, by3) = c.rect(button).center();
    c.expect_absent(wrapper)
        .expect_frames(&[button, sibling])
        .expect_hit(bx3, by3, button)
        .expect_pixel(240.0, 40.0, BG)
        .click_node(button)
        .expect_events(&[(button, Press)]);
    c.finish()
}

fn input_click_press() -> CaseVector {
    let mut c = CaseBuilder::new("input/click_press", W, H);
    let (button, plain) = c.frame(|tx| {
        let button = pressable(tx, 120.0, 44.0);
        let plain = sized(tx, 120.0, 44.0);
        tx.edit::<Visual>(plain).background(GREEN);
        background(tx, &[button, plain]);
        (button, plain)
    });
    c.expect_pixel_at(button, BLUE).click(300.0, 220.0).expect_events(&[]);
    c.click_node(button).expect_events(&[(button, Press)]);
    // The app answers the press with a new frame: the host repaints the button.
    c.frame(|tx| {
        tx.edit::<Visual>(button).background(GREEN);
    });
    c.expect_pixel_at(button, GREEN);
    c.click_node(plain).expect_events(&[]);
    c.click_node(button).click_node(button).expect_events(&[(button, Press), (button, Press)]);
    c.finish()
}

fn input_disabled_press() -> CaseVector {
    let mut c = CaseBuilder::new("input/disabled_press", W, H);
    let (on, off, inner) = c.frame(|tx| {
        let off = pressable(tx, 120.0, 44.0);
        tx.edit::<Interaction>(off).disabled(true);
        let on = pressable(tx, 120.0, 44.0);
        // A disabled container disables its pressable content.
        let group = sized(tx, 120.0, 60.0);
        tx.edit::<Interaction>(group).disabled(true);
        pad(tx, group, 8.0);
        let inner = pressable(tx, 60.0, 30.0);
        tx.set_children(group, &[inner]);
        background(tx, &[off, on, group]);
        (on, off, inner)
    });
    c.click_node(off).click_node(inner).expect_events(&[]);
    c.click_node(on).expect_events(&[(on, Press)]);
    // Re-enabled by a delta frame: presses arrive again.
    c.frame(|tx| {
        tx.edit::<Interaction>(off).disabled(false);
    });
    c.click_node(off).expect_events(&[(off, Press)]);
    c.finish()
}

fn input_key_down_up() -> CaseVector {
    let mut c = CaseBuilder::new("input/key_down_up", W, H);
    let field = c.frame(|tx| {
        let field = sized(tx, 160.0, 40.0);
        tx.edit::<Interaction>(field).focusable(true).listen(KeyDown).listen(KeyUp);
        background(tx, &[field]);
        field
    });
    c.key(field, "a").expect_events(&[(field, KeyDown), (field, KeyUp)]);
    c.key(field, "ArrowDown").expect_events(&[(field, KeyDown), (field, KeyUp)]);
    c.finish()
}
