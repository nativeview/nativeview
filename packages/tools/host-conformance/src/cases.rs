//! The conformance cases. Each case observes one family, so a host that cannot observe it skips
//! the whole case with a reason (`crate::SKIPS`) and keeps every other family. Every asserted node
//! is explicitly sized: hosts measure text with OS fonts, so intrinsic text sizes are never asserted.

use nativeview_abi::ColorRgba;
use nativeview_abi::InteractionEvent::{KeyDown, KeyUp, Press};
use nativeview_store::{Length, NodeId, Rgba, RowPatch, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::tables::{
    Accessibility, AlignItems, AriaRole, ContainerType, Display, FlexDirection, Interaction, JustifyContent, Layout,
    Overflow, Overlay, OverlayFlags, OverlayLayer, Position, Responsive, Scroll, ScrollAxes, StateRules, TextContent,
    Visual,
};
use nativeview_web_html::{ClosedBy, HtmlSemantics, PopoverMode, SemanticElement};

use crate::builder::CaseBuilder;
use crate::model::CaseVector;

const W: f32 = 320.0;
const H: f32 = 240.0;
const BG: Rgba = Rgba::rgb(240, 240, 240);
const RED: Rgba = Rgba::rgb(220, 38, 38);
const GREEN: Rgba = Rgba::rgb(22, 163, 74);
const BLUE: Rgba = Rgba::rgb(37, 99, 235);

/// Every case, in run order.
#[must_use]
pub fn cases() -> Vec<CaseVector> {
    vec![
        layout_column_padding_gap(),
        layout_row_justify_align(),
        layout_delta_resize_remove_hide(),
        hit_nested_padding(),
        hit_overlap_later_sibling_wins(),
        input_click_press(),
        input_disabled_press(),
        input_key_down_up(),
        a11y_roles_labels(),
        paint_solid_backgrounds(),
        top_layer_popover_light_dismiss(),
        top_layer_modal_escape_and_focus(),
        scroll_vertical_offset_and_clip(),
        responsive_container_query_visual_override(),
        state_focus_visual_override(),
    ]
}

fn sized(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id).width(Length::points(w)).height(Length::points(h)).flex_shrink(0.0);
    id
}

/// A full-viewport background container under `ROOT`, holding `kids`.
fn background(tx: &mut Transaction<'_>, kids: &[NodeId]) -> NodeId {
    let bg = tx.create();
    tx.edit::<Layout>(bg).width(Length::percent(100.0)).height(Length::percent(100.0)).align_items(AlignItems::FlexStart);
    tx.edit::<Visual>(bg).background(BG);
    tx.set_children(bg, kids);
    tx.set_children(NodeId::ROOT, &[bg]);
    bg
}

fn absolute(tx: &mut Transaction<'_>, id: NodeId, x: f32, y: f32) {
    tx.edit::<Layout>(id).position(Position::Absolute).inset_left(Length::points(x)).inset_top(Length::points(y));
}

fn pad(tx: &mut Transaction<'_>, id: NodeId, p: f32) {
    let p = Length::points(p);
    tx.edit::<Layout>(id).padding_top(p).padding_right(p).padding_bottom(p).padding_left(p);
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

fn pressable(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let id = sized(tx, w, h);
    tx.edit::<Interaction>(id).listen(Press);
    tx.edit::<Visual>(id).background(BLUE);
    id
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

fn a11y_roles_labels() -> CaseVector {
    let mut c = CaseBuilder::new("a11y/roles_labels", W, H);
    let n = c.frame(|tx| {
        let button = pressable(tx, 120.0, 40.0);
        tx.edit::<Accessibility>(button).role(Some(AriaRole::Button)).label("Submit");
        let heading = sized(tx, 200.0, 30.0);
        tx.edit::<TextContent>(heading).text("Settings");
        tx.edit::<Accessibility>(heading).role(Some(AriaRole::Heading)).label("Settings").level(Some(1));
        let check = sized(tx, 24.0, 24.0);
        tx.edit::<Interaction>(check).listen(Press);
        tx.edit::<Accessibility>(check).role(Some(AriaRole::Checkbox)).label("Agree");
        let image = sized(tx, 48.0, 48.0);
        tx.edit::<Accessibility>(image).role(Some(AriaRole::Image)).label("Logo");
        background(tx, &[heading, button, check, image]);
        (button, heading, check, image)
    });
    c.expect_a11y(n.0, AriaRole::Button, "Submit")
        .expect_a11y(n.1, AriaRole::Heading, "Settings")
        .expect_a11y(n.2, AriaRole::Checkbox, "Agree")
        .expect_a11y(n.3, AriaRole::Image, "Logo");
    // Relabel through a delta frame.
    c.frame(|tx| {
        tx.edit::<Accessibility>(n.0).label("Send");
    });
    c.expect_a11y(n.0, AriaRole::Button, "Send");
    c.finish()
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
