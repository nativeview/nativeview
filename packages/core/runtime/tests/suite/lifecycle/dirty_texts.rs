//! A paragraph that looks different is in the frame, also if something else in the same frame lays texts out once more: the
//! focus that moves, or a pointer between two frames. [`Harness`] compares the texts of every frame with those before.

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_TYPE_MOUSE, NodeId, RawPointerInput, SurfaceId, TimestampUs,
};
use nativeview_store::{Length, Rgba, RowPatch, Transaction};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{Interaction, Layout, Responsive, TextContent, Typography};

use super::dirty_contract::{Frame, Harness};

const PLAIN: Rgba = Rgba::BLACK;
const LIT: Rgba = Rgba::rgb(37, 99, 235);

/// A paragraph with a text and what comes after it in the same line. Returns the paragraph and that.
fn line(tx: &mut Transaction<'_>, text: &str, after: &str) -> (NodeId, NodeId) {
    let [paragraph, before, last] = [tx.create(), tx.create(), tx.create()];
    tx.edit::<Layout>(paragraph).width(Length::points(200.0)).height(Length::points(20.0));
    tx.edit::<TextContent>(paragraph).text("");
    tx.edit::<TextContent>(before).text(text);
    tx.edit::<TextContent>(last).text(after);
    tx.edit::<Typography>(last).color(PLAIN);
    tx.set_children(paragraph, &[before, last]);
    (paragraph, last)
}

fn button(tx: &mut Transaction<'_>) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id).width(Length::points(80.0)).height(Length::points(30.0));
    tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0));
    id
}

/// `id` has another color in `state`.
fn light_up(tx: &mut Transaction<'_>, id: NodeId, state: InteractionState) {
    let mut patch = RowPatch::new();
    patch.set(Typography::COLOR, LIT);
    tx.set_resource(id, Responsive::STYLE_RULES, Some(&StyleRules::new(vec![StyleRule::new(RulePredicate::state(state), patch)])));
}

fn has(frame: &Frame, id: NodeId) -> bool {
    frame.dirty.contains(&(id.index() as u32))
}

impl Harness {
    /// The mouse goes there, and the next frame is checked.
    fn mouse_to(&mut self, x: f32, y: f32) -> Frame {
        let mut events = EventBatchBuf::default();
        events.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: TimestampUs(10),
            event: InteractionEvent::PointerMove,
            x,
            y,
            pointer_id: 1,
            buttons: 0,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: EventFlags::EMPTY,
        });
        let _ = self.rt.dispatch_events_with_outcome(events.as_validated()).expect("pointer");
        assert!(self.rt.tick(0.016).expect("tick"), "the mouse changes the color");
        self.next_frame()
    }
}

/// `[count, button]`: the count and the button. The button has the focus with `focused`.
fn count_and_button(focused: bool) -> (Harness, [NodeId; 3]) {
    let (harness, ids) = Harness::mount(move |tx| {
        let (count, number) = line(tx, "Records: ", "240");
        let button = button(tx);
        tx.edit::<Interaction>(button).autofocus(focused);
        tx.set_children(NodeId::ROOT, &[count, button]);
        vec![count, number, button]
    });
    let ids = [ids[0], ids[1], ids[2]];
    (harness, ids)
}

#[test]
fn a_text_changes_while_what_has_the_focus_goes_away() {
    let (mut h, [count, number, button]) = count_and_button(true);
    let frame = h.step(move |tx| {
        tx.edit::<TextContent>(number).text("241");
        tx.remove(button);
    });
    assert!(has(&frame, count));
    assert_eq!(frame.text(count), "Records: 241");
    let frame = h.step(move |tx| { tx.edit::<TextContent>(number).text("242"); });
    assert!(has(&frame, count), "the frame after that as well");
}

#[test]
fn a_text_changes_while_a_new_field_takes_the_focus() {
    for focused in [false, true] {
        let (mut h, [count, number, before]) = count_and_button(focused);
        let frame = h.step(move |tx| {
            tx.edit::<TextContent>(number).text("241");
            let field = button(tx);
            tx.edit::<Interaction>(field).autofocus(true);
            tx.set_children(NodeId::ROOT, &[count, before, field]);
        });
        assert!(has(&frame, count), "the button had the focus: {focused}");
        assert_eq!(frame.text(count), "Records: 241");
    }
}

#[test]
fn a_text_changes_while_another_lights_up_with_the_focus() {
    let (mut h, ids) = Harness::mount(|tx| {
        let (count, number) = line(tx, "Records: ", "240");
        let (label, word) = line(tx, "Open ", "deal");
        tx.edit::<Interaction>(word).focusable(true).tab_index(Some(0));
        light_up(tx, word, InteractionState::FOCUS);
        tx.set_children(NodeId::ROOT, &[count, label]);
        vec![count, number, label, word]
    });
    let [count, number, label, word] = ids[..] else { unreachable!() };
    let frame = h.step(move |tx| {
        tx.edit::<TextContent>(number).text("241");
        tx.edit::<Interaction>(word).autofocus(true);
    });
    assert!(has(&frame, count), "the text");
    assert!(has(&frame, label), "what has the focus now");
    assert_eq!(frame.color(label), LIT.0);
}

#[test]
fn a_word_lights_up_under_the_mouse_between_two_frames() {
    let (mut h, ids) = Harness::mount(|tx| {
        let (link, word) = line(tx, "", "Open deal");
        light_up(tx, word, InteractionState::HOVER);
        let (count, number) = line(tx, "Records: ", "240");
        tx.set_children(NodeId::ROOT, &[link, count]);
        vec![link, count, number]
    });
    let [link, count, number] = ids[..] else { unreachable!() };
    let frame = h.mouse_to(4.0, 8.0);
    assert!(has(&frame, link), "under the mouse");
    assert_eq!(frame.color(link), LIT.0);
    assert!(!has(&frame, count), "nothing else");
    let frame = h.step(move |tx| { tx.edit::<TextContent>(number).text("241"); });
    assert!(has(&frame, count) && !has(&frame, link), "only what is new since the last frame");
    let frame = h.mouse_to(300.0, 200.0);
    assert!(has(&frame, link), "the mouse has left");
    assert_eq!(frame.color(link), PLAIN.0);
}
