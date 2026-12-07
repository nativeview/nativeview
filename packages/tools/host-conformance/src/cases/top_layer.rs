//! Top-layer overlay conformance cases: popover light-dismiss, stacked popover light-dismiss,
//! modal Escape close-request, and the full nested modal / popover / removed-opener focus contract.

use nativeview_store::{Length, NodeId};
use nativeview_tables::tables::{
    Accessibility, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Position, Visual,
};
use nativeview_web_html::{ClosedBy, HtmlSemantics, PopoverMode, SemanticElement};

use super::{BLUE, GREEN, H, RED, TRACK, W, WHITE, absolute, background, sized};
use crate::builder::CaseBuilder;
use crate::model::CaseVector;

pub(super) fn cases() -> Vec<CaseVector> {
    vec![
        top_layer_popover_light_dismiss(),
        top_layer_modal_escape_and_focus(),
        top_layer_nested_modal_focus_contract(),
        top_layer_stacked_popover_light_dismiss(),
    ]
}

fn top_layer_popover_light_dismiss() -> CaseVector {
    let mut c = CaseBuilder::new("top_layer/popover_light_dismiss", W, H);
    let (popover, pop_btn) = c.frame(|tx| {
        let outside = sized(tx, 80.0, 80.0);
        absolute(tx, outside, 10.0, 10.0);
        tx.edit::<Visual>(outside).background(RED);

        let popover = sized(tx, 120.0, 80.0);
        tx.edit::<Layout>(popover)
            .position(Position::Fixed)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(80.0));
        tx.edit::<Visual>(popover).background(BLUE);
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE);
        tx.edit::<HtmlSemantics>(popover).popover(Some(PopoverMode::Auto));

        let pop_btn = sized(tx, 80.0, 32.0);
        tx.edit::<Visual>(pop_btn).background(GREEN);
        tx.edit::<Interaction>(pop_btn).focusable(true);
        tx.set_children(popover, &[pop_btn]);
        background(tx, &[outside, popover]);
        (popover, pop_btn)
    });
    // Popover is visible above the viewport; clicking inside never dismisses; clicking outside does.
    c.expect_pixel(120.0, 96.0, GREEN)
        .expect_pixel(30.0, 30.0, RED)
        .click(120.0, 96.0)
        .expect_close_events(&[])
        .click(30.0, 30.0)
        .expect_close_events(&[popover]);
    // App responds to the close event by closing the popover: it disappears from the surface.
    c.frame(|tx| {
        tx.edit::<Overlay>(popover)
            .options(OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE);
    });
    c.expect_absent(popover).expect_absent(pop_btn);
    c.finish()
}

fn top_layer_modal_escape_and_focus() -> CaseVector {
    let mut c = CaseBuilder::new("top_layer/modal_escape_and_focus", W, H);
    let modal_closed = OverlayFlags::BACKDROP_SCRIM | OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE;
    let (opener, modal, modal_btn) = c.frame(|tx| {
        let opener = sized(tx, 100.0, 36.0);
        absolute(tx, opener, 10.0, 10.0);
        tx.edit::<Visual>(opener).background(GREEN);
        tx.edit::<Interaction>(opener).focusable(true);

        let modal = sized(tx, 180.0, 110.0);
        tx.edit::<Layout>(modal)
            .position(Position::Fixed)
            .inset_left(Length::points(70.0))
            .inset_top(Length::points(65.0));
        tx.edit::<Visual>(modal).background(BLUE);
        tx.edit::<Overlay>(modal).layer(OverlayLayer::Modal).options(modal_closed);
        tx.edit::<Accessibility>(modal).modal(true);
        tx.edit::<HtmlSemantics>(modal)
            .element(Some(SemanticElement::Dialog))
            .closed_by(Some(ClosedBy::Any));

        let modal_btn = sized(tx, 100.0, 36.0);
        tx.edit::<Visual>(modal_btn).background(RED);
        tx.edit::<Interaction>(modal_btn).focusable(true);
        tx.set_children(modal, &[modal_btn]);
        background(tx, &[opener, modal]);
        (opener, modal, modal_btn)
    });
    // Closed: modal absent, opener takes focus.
    c.expect_absent(modal).focus(opener).expect_focus(opener);
    // Open modal: traps focus into modal_btn; interior click never closes; Escape requests close.
    c.frame(|tx| {
        tx.edit::<Overlay>(modal).options(modal_closed | OverlayFlags::OPEN);
    });
    c.expect_focus(modal_btn)
        .click(100.0, 80.0)
        .expect_close_events(&[])
        .key(modal_btn, "Escape")
        .expect_close_events(&[modal]);
    // Close modal: disappears and restores focus to opener.
    c.frame(|tx| {
        tx.edit::<Overlay>(modal).options(modal_closed);
    });
    c.expect_absent(modal).expect_focus(opener);
    c.finish()
}

fn top_layer_nested_modal_focus_contract() -> CaseVector {
    let mut c = CaseBuilder::new("top_layer/nested_modal_focus_contract", W, H);
    let modal_closed = OverlayFlags::BACKDROP_SCRIM | OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE;
    let pop_closed = OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE;
    let (bg, opener, outer, outer_btn, outer_btn2, inner, inner_btn, pop, pop_btn) = c.frame(|tx| {
        let opener = sized(tx, 90.0, 32.0);
        absolute(tx, opener, 10.0, 10.0);
        tx.edit::<Visual>(opener).background(GREEN);
        tx.edit::<Interaction>(opener).focusable(true);

        let outer = sized(tx, 260.0, 180.0);
        tx.edit::<Layout>(outer)
            .position(Position::Fixed)
            .inset_left(Length::points(30.0))
            .inset_top(Length::points(30.0));
        tx.edit::<Visual>(outer).background(BLUE);
        tx.edit::<Overlay>(outer).layer(OverlayLayer::Modal).options(modal_closed);
        tx.edit::<Accessibility>(outer).modal(true);
        tx.edit::<HtmlSemantics>(outer).element(Some(SemanticElement::Dialog)).closed_by(Some(ClosedBy::Any));

        let outer_btn = sized(tx, 80.0, 32.0);
        tx.edit::<Visual>(outer_btn).background(RED);
        tx.edit::<Interaction>(outer_btn).focusable(true);

        let outer_btn2 = sized(tx, 80.0, 32.0);
        tx.edit::<Visual>(outer_btn2).background(WHITE);
        tx.edit::<Interaction>(outer_btn2).focusable(true);

        let inner = sized(tx, 180.0, 100.0);
        tx.edit::<Layout>(inner)
            .position(Position::Fixed)
            .inset_left(Length::points(70.0))
            .inset_top(Length::points(70.0));
        tx.edit::<Visual>(inner).background(GREEN);
        tx.edit::<Overlay>(inner).layer(OverlayLayer::Modal).options(modal_closed);
        tx.edit::<Accessibility>(inner).modal(true);
        tx.edit::<HtmlSemantics>(inner).element(Some(SemanticElement::Dialog)).closed_by(Some(ClosedBy::Any));

        let inner_btn = sized(tx, 80.0, 32.0);
        tx.edit::<Visual>(inner_btn).background(WHITE);
        tx.edit::<Interaction>(inner_btn).focusable(true);
        tx.set_children(inner, &[inner_btn]);

        let pop = sized(tx, 110.0, 60.0);
        tx.edit::<Layout>(pop)
            .position(Position::Fixed)
            .inset_left(Length::points(150.0))
            .inset_top(Length::points(50.0));
        tx.edit::<Visual>(pop).background(TRACK);
        tx.edit::<Overlay>(pop).layer(OverlayLayer::Popover).options(pop_closed);
        tx.edit::<HtmlSemantics>(pop).popover(Some(PopoverMode::Auto));

        let pop_btn = sized(tx, 80.0, 32.0);
        tx.edit::<Visual>(pop_btn).background(WHITE);
        tx.edit::<Interaction>(pop_btn).focusable(true);
        tx.set_children(pop, &[pop_btn]);

        tx.set_children(outer, &[outer_btn, outer_btn2, inner, pop]);
        let bg = background(tx, &[opener, outer]);
        (bg, opener, outer, outer_btn, outer_btn2, inner, inner_btn, pop, pop_btn)
    });

    // 1. All closed: focus background opener.
    c.expect_absent(outer).focus(opener).expect_focus(opener);
    // 2. Open outer modal -> traps into outer_btn, then Tab traverses to second child outer_btn2.
    c.frame(|tx| {
        tx.edit::<Overlay>(outer).options(modal_closed | OverlayFlags::OPEN);
    });
    c.expect_focus(outer_btn).key(outer_btn, "Tab").expect_focus(outer_btn2);
    // 3. Open nested inner modal -> traps into inner_btn; Escape targets strictly inner (LIFO);
    //    closing inner restores exact opener outer_btn2.
    c.frame(|tx| {
        tx.edit::<Overlay>(inner).options(modal_closed | OverlayFlags::OPEN);
    });
    c.expect_focus(inner_btn).key(inner_btn, "Escape").expect_close_events(&[inner]);
    c.frame(|tx| {
        tx.edit::<Overlay>(inner).options(modal_closed);
    });
    c.expect_absent(inner).expect_focus(outer_btn2);
    // 4. Open popover inside outer modal -> focus pop_btn; Escape targets strictly pop (LIFO);
    //    closing popover restores outer_btn2.
    c.frame(|tx| {
        tx.edit::<Overlay>(pop).options(pop_closed | OverlayFlags::OPEN);
    });
    c.focus(pop_btn).expect_focus(pop_btn).key(pop_btn, "Escape").expect_close_events(&[pop]);
    c.frame(|tx| {
        tx.edit::<Overlay>(pop).options(pop_closed);
    });
    c.expect_absent(pop).expect_focus(outer_btn2);
    // 5. Escape now targets outer (LIFO); closing outer modal restores background opener.
    c.key(outer_btn2, "Escape").expect_close_events(&[outer]);
    c.frame(|tx| {
        tx.edit::<Overlay>(outer).options(modal_closed);
    });
    c.expect_absent(outer).expect_focus(opener);
    // 6. Reopen outer modal, remove background opener, then close outer modal -> blurs cleanly.
    c.frame(|tx| {
        tx.edit::<Overlay>(outer).options(modal_closed | OverlayFlags::OPEN);
    });
    c.expect_focus(outer_btn);
    c.frame(|tx| {
        tx.edit::<Overlay>(outer).options(modal_closed);
        tx.set_children(bg, &[outer]);
        tx.remove(opener);
    });
    c.expect_absent(opener).expect_absent(outer).expect_focus(NodeId::NULL);
    c.finish()
}

fn top_layer_stacked_popover_light_dismiss() -> CaseVector {
    let mut c = CaseBuilder::new("top_layer/stacked_popover_light_dismiss", W, H);
    let pop_open = OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE;
    let pop_closed = OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE;
    let (pop_a, pop_b) = c.frame(|tx| {
        let outside = sized(tx, 60.0, 60.0);
        absolute(tx, outside, 10.0, 10.0);
        tx.edit::<Visual>(outside).background(RED);

        let pop_a = sized(tx, 180.0, 140.0);
        tx.edit::<Layout>(pop_a)
            .position(Position::Fixed)
            .inset_left(Length::points(90.0))
            .inset_top(Length::points(30.0));
        tx.edit::<Visual>(pop_a).background(BLUE);
        tx.edit::<Overlay>(pop_a).layer(OverlayLayer::Popover).options(pop_open);
        tx.edit::<HtmlSemantics>(pop_a).popover(Some(PopoverMode::Auto));

        let pop_b = sized(tx, 100.0, 60.0);
        tx.edit::<Layout>(pop_b)
            .position(Position::Fixed)
            .inset_left(Length::points(150.0))
            .inset_top(Length::points(90.0));
        tx.edit::<Visual>(pop_b).background(GREEN);
        tx.edit::<Overlay>(pop_b).layer(OverlayLayer::Popover).options(pop_open);
        tx.edit::<HtmlSemantics>(pop_b).popover(Some(PopoverMode::Auto));

        tx.set_children(pop_a, &[pop_b]);
        background(tx, &[outside, pop_a]);
        (pop_a, pop_b)
    });
    // Both stacked popovers visible: clicking inside top popover dismisses nothing;
    // clicking inside outer popover (outside top popover) dismisses only `pop_b`.
    c.expect_pixel(200.0, 120.0, GREEN)
        .expect_pixel(110.0, 50.0, BLUE)
        .expect_pixel(30.0, 30.0, RED)
        .click(200.0, 120.0)
        .expect_close_events(&[])
        .click(110.0, 50.0)
        .expect_close_events(&[pop_b]);
    // App closes `pop_b`: `pop_a` stays open.
    c.frame(|tx| {
        tx.edit::<Overlay>(pop_b).options(pop_closed);
    });
    c.expect_absent(pop_b).expect_pixel(110.0, 50.0, BLUE);
    // App reopens `pop_b`, then user clicks outside both popovers: front-to-back dismiss `[pop_b, pop_a]`.
    c.frame(|tx| {
        tx.edit::<Overlay>(pop_b).options(pop_open);
    });
    c.expect_pixel(200.0, 120.0, GREEN).click(30.0, 30.0).expect_close_events(&[pop_b, pop_a]);
    c.frame(|tx| {
        tx.edit::<Overlay>(pop_b).options(pop_closed);
        tx.edit::<Overlay>(pop_a).options(pop_closed);
    });
    c.expect_absent(pop_a).expect_absent(pop_b);
    c.finish()
}
