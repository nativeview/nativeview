//! Paint, visual fidelity, responsive `@container`, and `:focus` `StateRules` conformance cases.

use nativeview_abi::ColorRgba;
use nativeview_store::{Length, Rgba, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::tables::{
    ContainerType, FlexDirection, Interaction, Layout, Overflow, Responsive, StateRules, Visual,
};

use super::{BG, BLUE, GREEN, H, RED, W, WHITE, absolute, background, pad, sized};
use crate::builder::CaseBuilder;
use crate::model::CaseVector;

pub(super) fn cases() -> Vec<CaseVector> {
    vec![
        paint_solid_backgrounds(),
        paint_opacity_blending(),
        paint_border_and_child_stacking(),
        paint_rounded_overflow_clip(),
        responsive_container_query_visual_override(),
        responsive_container_query_layout_reflow(),
        state_focus_visual_override(),
    ]
}

fn paint_solid_backgrounds() -> CaseVector {
    let mut c = CaseBuilder::new("paint/solid_backgrounds", W, H);
    let (red, outer, inner) = c.frame(|tx| {
        let red = sized(tx, 80.0, 60.0);
        tx.edit::<Visual>(red).background(RED);
        let outer = sized(tx, 120.0, 100.0);
        tx.edit::<Visual>(outer).background(GREEN);
        pad(tx, outer, 30.0);
        let inner = sized(tx, 40.0, 30.0);
        tx.edit::<Visual>(inner).background(BLUE);
        tx.set_children(outer, &[inner]);
        background(tx, &[red, outer]);
        (red, outer, inner)
    });
    let o = c.rect(outer);
    c.expect_pixel_at(red, RED)
        .expect_pixel_at(inner, BLUE)
        .expect_pixel(o.x + 10.0, o.y + 10.0, GREEN)
        .expect_pixel(300.0, 220.0, BG);
    // Recolour through a delta frame.
    c.frame(|tx| {
        tx.edit::<Visual>(red).background(BLUE);
    });
    c.expect_pixel_at(red, BLUE);
    c.finish()
}

fn paint_opacity_blending() -> CaseVector {
    let mut c = CaseBuilder::new("paint/opacity_blending", W, H);
    const UNDER: Rgba = Rgba::rgb(0, 0, 200);
    const OVER: Rgba = Rgba::rgb(200, 0, 0);
    const BLENDED: Rgba = Rgba::rgb(100, 0, 100);
    let overlay = c.frame(|tx| {
        let base = sized(tx, 120.0, 120.0);
        absolute(tx, base, 40.0, 40.0);
        tx.edit::<Visual>(base).background(UNDER);
        let overlay = sized(tx, 80.0, 80.0);
        absolute(tx, overlay, 20.0, 20.0);
        tx.edit::<Visual>(overlay).background(OVER).opacity(0.5);
        tx.set_children(base, &[overlay]);
        background(tx, &[base]);
        overlay
    });
    // 50% red (200,0,0) composited over opaque blue (0,0,200) yields (100,0,100); base rim stays UNDER.
    c.expect_pixel(50.0, 50.0, UNDER).expect_pixel(100.0, 100.0, BLENDED);
    // Delta: full opacity -> solid OVER.
    c.frame(|tx| {
        tx.edit::<Visual>(overlay).opacity(1.0);
    });
    c.expect_pixel(100.0, 100.0, OVER);
    // Delta: zero opacity -> underlay shows through untouched.
    c.frame(|tx| {
        tx.edit::<Visual>(overlay).opacity(0.0);
    });
    c.expect_pixel(100.0, 100.0, UNDER);
    c.finish()
}

fn paint_border_and_child_stacking() -> CaseVector {
    let mut c = CaseBuilder::new("paint/border_and_child_stacking", W, H);
    let (card, a, b) = c.frame(|tx| {
        let card = sized(tx, 180.0, 140.0);
        absolute(tx, card, 20.0, 20.0);
        tx.edit::<Visual>(card).background(WHITE).border_width(10.0).border_color(RED);
        let a = sized(tx, 70.0, 60.0);
        absolute(tx, a, 20.0, 20.0);
        tx.edit::<Visual>(a).background(BLUE);
        let b = sized(tx, 70.0, 60.0);
        absolute(tx, b, 50.0, 40.0);
        tx.edit::<Visual>(b).background(GREEN);
        tx.set_children(card, &[a, b]);
        background(tx, &[card]);
        (card, a, b)
    });
    // Border midpoint at left (25, 90) and top (110, 25) is RED; interior outside children is WHITE.
    // Because `card` has a 10px border, `a` (`left: 20, top: 20` inside padding-box `(30, 30)`)
    // starts at `(50, 50)`: checking both `(45, 45)` WHITE and `(ar.x + 5, ar.y + 5)` = `(55, 55)`
    // BLUE catches both missing border inset and border double-offset!
    // Overlap of `a` (50..120, 50..110) and `b` (80..150, 70..130) at (90, 80) paints & hits `b` (GREEN).
    let ar = c.rect(a);
    c.expect_frames(&[card, a, b])
        .expect_pixel(25.0, 90.0, RED)
        .expect_pixel(110.0, 25.0, RED)
        .expect_pixel(170.0, 130.0, WHITE)
        .expect_pixel(45.0, 45.0, WHITE)
        .expect_pixel(ar.x + 5.0, ar.y + 5.0, BLUE)
        .expect_pixel(90.0, 80.0, GREEN)
        .expect_hit(90.0, 80.0, b);
    // Delta: swap child order to `[b, a]` so `a` (BLUE) now stacks above `b` (GREEN) in paint and hit-testing.
    c.frame(|tx| {
        tx.set_children(card, &[b, a]);
    });
    c.expect_frames(&[card, b, a])
        .expect_pixel(ar.x + 5.0, ar.y + 5.0, BLUE)
        .expect_pixel(90.0, 80.0, BLUE)
        .expect_hit(90.0, 80.0, a);
    c.finish()
}

fn paint_rounded_overflow_clip() -> CaseVector {
    let mut c = CaseBuilder::new("paint/rounded_overflow_clip", W, H);
    let box_node = c.frame(|tx| {
        let box_node = sized(tx, 120.0, 120.0);
        absolute(tx, box_node, 40.0, 40.0);
        tx.edit::<Visual>(box_node)
            .background(BLUE)
            .border_radius(40.0)
            .outline_color(GREEN)
            .outline_width(6.0)
            .outline_offset(8.0)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        // Oversized child extends 40px past right/bottom edges and fills the corner square.
        let child = sized(tx, 160.0, 160.0);
        tx.edit::<Visual>(child).background(RED);
        tx.set_children(box_node, &[child]);
        background(tx, &[box_node]);
        box_node
    });
    // Center is RED; right & bottom overflow outside (40..160, 40..160) are clipped to BG;
    // all 4 outer corners at distance ~43.8px from their r=40 arc centers (and ~4.2px clear of the
    // outline inner edge at r=48) are clipped to BG; outer focus outline (offset=8, width=6,
    // centerline 11px outside box) remains visible at (100, 29) and (29, 100).
    c.expect_pixel(100.0, 100.0, RED)
        .expect_pixel(180.0, 100.0, BG)
        .expect_pixel(100.0, 180.0, BG)
        .expect_pixel(49.0, 49.0, BG)
        .expect_pixel(151.0, 49.0, BG)
        .expect_pixel(49.0, 151.0, BG)
        .expect_pixel(151.0, 151.0, BG)
        .expect_pixel(100.0, 29.0, GREEN)
        .expect_pixel(29.0, 100.0, GREEN);
    // Delta: remove border_radius -> all 4 corners fill with RED while rectangular overflow stays
    // clipped to BG and outer focus outline remains visible.
    c.frame(|tx| {
        tx.edit::<Visual>(box_node).border_radius(0.0);
    });
    c.expect_pixel(49.0, 49.0, RED)
        .expect_pixel(151.0, 49.0, RED)
        .expect_pixel(49.0, 151.0, RED)
        .expect_pixel(151.0, 151.0, RED)
        .expect_pixel(180.0, 100.0, BG)
        .expect_pixel(100.0, 180.0, BG)
        .expect_pixel(100.0, 29.0, GREEN)
        .expect_pixel(29.0, 100.0, GREEN);
    c.finish()
}

fn responsive_container_query_visual_override() -> CaseVector {
    let mut c = CaseBuilder::new("responsive/container_query_visual_override", W, H);
    let (container, child) = c.frame(|tx| {
        let container = sized(tx, 240.0, 120.0);
        tx.edit::<Layout>(container).container_type(ContainerType::InlineSize);
        let child = sized(tx, 120.0, 60.0);
        tx.edit::<Visual>(child).background(BLUE);
        tx.edit::<Responsive>(child).container_rules(Some(&ContainerRules::new(vec![ContainerRule {
            name: None,
            query: ContainerQuery::max_width(160),
            patch: RowPatch::new().bg(ColorRgba::from(RED)),
        }])));
        tx.set_children(container, &[child]);
        background(tx, &[container]);
        (container, child)
    });
    // Wide container (240px > 160px): base BLUE stands.
    c.expect_pixel_at(child, BLUE);
    // Shrink container (140px <= 160px): @container visual override paints child RED.
    c.frame(|tx| {
        tx.edit::<Layout>(container).width(Length::points(140.0));
    });
    c.expect_pixel_at(child, RED);
    // Grow container back (240px > 160px): settles cleanly back to base BLUE.
    c.frame(|tx| {
        tx.edit::<Layout>(container).width(Length::points(240.0));
    });
    c.expect_pixel_at(child, BLUE);
    c.finish()
}

fn responsive_container_query_layout_reflow() -> CaseVector {
    let mut c = CaseBuilder::new("responsive/container_query_layout_reflow", W, H);
    let (container, stack, a, b) = c.frame(|tx| {
        let container = sized(tx, 240.0, 140.0);
        tx.edit::<Layout>(container).container_type(ContainerType::InlineSize);
        let stack = tx.create();
        tx.edit::<Layout>(stack)
            .width(Length::percent(100.0))
            .height(Length::percent(100.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Responsive>(stack).container_rules(Some(&ContainerRules::new(vec![ContainerRule {
            name: None,
            query: ContainerQuery::max_width(160),
            patch: RowPatch::new().flex_col(),
        }])));
        let a = sized(tx, 80.0, 40.0);
        tx.edit::<Visual>(a).background(BLUE);
        let b = sized(tx, 80.0, 40.0);
        tx.edit::<Visual>(b).background(GREEN);
        tx.set_children(stack, &[a, b]);
        tx.set_children(container, &[stack]);
        background(tx, &[container]);
        (container, stack, a, b)
    });
    // Wide container (240px > 160px): `a` and `b` sit side by side in a Row.
    c.expect_frames(&[stack, a, b]).expect_pixel_at(a, BLUE).expect_pixel_at(b, GREEN);
    // Shrink container (140px <= 160px): @container switches `stack` to Column (`b` stacks below `a`).
    c.frame(|tx| {
        tx.edit::<Layout>(container).width(Length::points(140.0));
    });
    c.expect_frames(&[stack, a, b]).expect_pixel_at(a, BLUE).expect_pixel_at(b, GREEN);
    // Grow container back (240px > 160px): `stack` returns to Row layout.
    c.frame(|tx| {
        tx.edit::<Layout>(container).width(Length::points(240.0));
    });
    c.expect_frames(&[stack, a, b]);
    c.finish()
}

fn state_focus_visual_override() -> CaseVector {
    let mut c = CaseBuilder::new("state/focus_visual_override", W, H);
    let (field, other) = c.frame(|tx| {
        let field = sized(tx, 120.0, 44.0);
        tx.edit::<Visual>(field).background(BLUE);
        tx.edit::<Interaction>(field).focusable(true);
        tx.set_resource(
            field,
            Interaction::STATE_RULES,
            Some(&StateRules::new(vec![StateStyleRule::new(
                InteractionState::FOCUS,
                RowPatch::new().bg(ColorRgba::from(GREEN)),
            )])),
        );
        let other = sized(tx, 120.0, 44.0);
        tx.edit::<Visual>(other).background(RED);
        tx.edit::<Interaction>(other).focusable(true);
        // Place `other` first so toolkits that auto-focus the first focusable widget on window
        // show leave `field` unfocused (`BLUE`) until explicitly focused below.
        background(tx, &[other, field]);
        (field, other)
    });
    // Unfocused: base BLUE + RED.
    c.expect_pixel_at(field, BLUE).expect_pixel_at(other, RED);
    // Focusing `field` activates its `:focus` StateRules visual override (GREEN).
    c.focus(field).expect_focus(field).expect_pixel_at(field, GREEN);
    // Moving focus to `other` blurs `field`, settling it cleanly back to base BLUE.
    c.focus(other).expect_focus(other).expect_pixel_at(field, BLUE);
    c.finish()
}
