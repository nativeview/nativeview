//! `portal` and `anchor_id` of `Tooltip` and `HoverCard`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, LayoutEventInput, NV_POINTER_TYPE_MOUSE, PointerEventInput, SurfaceId,
    TimestampUs,
};
use nativeview_primitives::hover_intent::{
    HoverIntentController, HoverIntentGroupConfig, HoverIntentKind, provide_hover_intent_group_for,
    use_hover_intent_with_kind,
};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::Overlay;
use nativeview_ui::positioning::Rect;
use nativeview_ui::recipes::{HoverCardSlots, TooltipSlots};
use nativeview_ui::{Button, HoverCard, Tooltip, TooltipArrow};
use nativeview_view::{
    AnyView, ChildrenFn, Node, Portal, PortalKey, PortalShow, PortalTarget, Show, Text, View, component, view,
};

use crate::common::{TextScope, UiHarness, subtree_text};

const STATUS: PortalKey = PortalKey::new("test.status");

#[component]
fn App(has_bar: LocalSignal<bool>) -> impl View {
    view! {
        Node {
            Button(test_id: "other") { "Other" }
            Tooltip(test_id: "save", content: "Saves the page", portal: STATUS, open_delay_ms: 0u32) {
                Button(test_id: "save-button") { "Save" }
            }
            HoverCard(
                test_id: "who",
                trigger: AnyView::new(Text("Nora").test_id("who-name")),
                portal: STATUS,
                open_on_click: true,
            ) {
                Text("Nora Vance")
            }
            {Show::new(move || has_bar.get(), || {
                let bar = PortalTarget::new(STATUS).show(PortalShow::Newest).otherwise(Text("Ready"));
                Node::new().test_id("bar").child(bar)
            })}
        }
    }
}

fn mount(has_bar: bool) -> (UiHarness, LocalSignal<bool>) {
    let slot = std::rc::Rc::new(std::cell::Cell::new(None));
    let filled = std::rc::Rc::clone(&slot);
    let h = UiHarness::new(move || {
        let bar = LocalSignal::new(has_bar);
        filled.set(Some(bar));
        App::builder().has_bar(bar).build()
    });
    (h, slot.get().expect("mounted"))
}

fn bar(h: &UiHarness) -> String {
    subtree_text(h.surface.store(), h.find("bar"), TextScope::All)
}

fn floats(h: &UiHarness, id: &str) -> bool {
    h.surface.store().has::<Overlay>(h.find(id))
}

#[test]
fn a_tooltip_shows_its_text_in_the_place_and_describes_its_control_from_there() {
    let (mut h, _) = mount(true);
    assert_eq!(bar(&h), "Ready");
    h.focus("save-button");
    assert_eq!(bar(&h), "Saves the page");
    let bubble = h.find("save-bubble");
    assert_eq!(h.surface.store().parent(bubble), Some(h.find("bar")));
    assert!(!floats(&h, "save-bubble"));
    assert_eq!(h.raw_str(bubble, "accessibilityRole"), Some("tooltip"));
    assert_eq!(h.raw_str(h.find("save-button"), "ariaDescribedBy"), Some("save-bubble"));
    h.keydown("save-button", "Escape", false);
    h.advance_real_time(400);
    assert_eq!(bar(&h), "Ready");
}

#[test]
fn a_card_shows_its_children_in_the_place() {
    let (mut h, _) = mount(true);
    h.press("who-trigger");
    assert_eq!(bar(&h), "Nora Vance");
    assert!(!floats(&h, "who-content"));
    h.keydown("who-content", "Escape", false);
    h.advance_real_time(400);
    assert_eq!(bar(&h), "Ready");
}

#[test]
fn without_the_place_they_float_as_usual() {
    let (mut h, has_bar) = mount(false);
    h.focus("save-button");
    let bubble = h.find("save-bubble");
    for _ in 0..2 {
        assert!(floats(&h, "save-bubble"));
        h.surface.in_root_scope(|| has_bar.set(true));
        h.render();
        assert_eq!(bar(&h), "Saves the page", "the place came while the tooltip was open");
        assert!(!floats(&h, "save-bubble"));
        assert_eq!(h.find("save-bubble"), bubble, "it is the same one");
        h.surface.in_root_scope(|| has_bar.set(false));
        h.render();
    }
}

#[test]
fn a_tooltip_points_at_another_element() {
    let mut h = UiHarness::new(|| {
        view! {
            Node {
                Node(test_id: "cell", debug_id: "cell")
                Tooltip(test_id: "tip", content: "Too long", anchor_id: "cell") {
                    Button(test_id: "button") { "Check" }
                }
            }
        }
    });
    h.focus("button");
    let bubble = h.find("tip-bubble");
    assert_eq!(h.surface.store().try_row::<Overlay>(bubble).map(|o| o.anchor_id().to_owned()).as_deref(), Some("cell"));
}

#[test]
fn a_view_of_the_app_can_stand_in_the_same_place() {
    let h = UiHarness::new(|| {
        Node::new()
            .child(Node::new().test_id("bar").child(PortalTarget::new(STATUS)))
            .child(Portal::new(STATUS, Text("3 errors")))
    });
    assert_eq!(bar(&h), "3 errors");
}

/// A card that says how often its children were made.
fn card(has_bar: bool, closes: bool, portal: bool) -> (UiHarness, LocalSignal<bool>, Rc<Cell<usize>>) {
    let slot = Rc::new(Cell::new(None));
    let made = Rc::new(Cell::new(0));
    let (filled, counted) = (Rc::clone(&slot), Rc::clone(&made));
    let h = UiHarness::new(move || {
        let bar = LocalSignal::new(has_bar);
        filled.set(Some(bar));
        let children = ChildrenFn::new(move || {
            counted.set(counted.get() + 1);
            AnyView::new(Text("Bio").test_id("bio"))
        });
        let card = HoverCard::builder()
            .test_id("who")
            .open_on_click(true)
            .close_on_escape(closes)
            .trigger(AnyView::new(Text("Nora").test_id("who-name")))
            .slots(HoverCardSlots { content: own(7.0), ..HoverCardSlots::default() })
            .children(children);
        let card = if portal { AnyView::new(card.portal(STATUS).build()) } else { AnyView::new(card.build()) };
        Node::new()
            .child(Text("Elsewhere").test_id("elsewhere"))
            .child(card)
            .child(Show::new(move || bar.get(), || Node::new().test_id("bar").child(PortalTarget::new(STATUS))))
    });
    (h, slot.get().expect("mounted"), made)
}

fn own(radius: f32) -> StyleSpec {
    StyleSpec::from_owned(TypedStyle::new().border_radius(radius))
}

fn is_open(h: &UiHarness, id: &str) -> bool {
    h.maybe_find(id).is_some()
}

fn escape(h: &mut UiHarness, on: &str) {
    h.keydown_with(on, "Escape", EventFlags::EMPTY);
    h.advance_real_time(400);
}

#[test]
fn escape_closes_a_hovered_tooltip_wherever_the_focus_is() {
    for has_bar in [true, false] {
        let (mut h, _) = mount(has_bar);
        h.pointer_event("save-trigger", InteractionEvent::PointerEnter, 5.0, 5.0, 0, false);
        h.advance_real_time(50);
        assert!(is_open(&h, "save-bubble"));
        escape(&mut h, "other");
        assert!(!is_open(&h, "save-bubble"), "with a place: {has_bar}");
    }
}

#[test]
fn a_card_closes_on_escape_only_if_it_should() {
    for (portal, closes) in [(true, true), (true, false), (false, true), (false, false)] {
        for on in ["elsewhere", "bio"] {
            let (mut h, _, _) = card(true, closes, portal);
            h.press("who-trigger");
            assert!(is_open(&h, "who-content"));
            escape(&mut h, on);
            assert_eq!(is_open(&h, "who-content"), !closes, "portal {portal}, closes {closes}, on {on}");
        }
    }
}

#[test]
fn the_content_is_made_once_and_has_one_id() {
    for has_bar in [true, false] {
        let (mut h, bar, made) = card(has_bar, true, true);
        let closed = h.live_node_count();
        h.press("who-trigger");
        let content = h.find("who-content");
        for there in [true, false, true] {
            h.surface.in_root_scope(|| bar.set(there));
            h.render();
            assert_eq!((h.find("who-content"), made.get()), (content, 1));
            assert_eq!(floats(&h, "who-content"), !there);
        }
        // The content, its text, and what takes the close request in a place. `bar` came or stayed.
        let bar = usize::from(!has_bar);
        assert!(h.live_node_count() - closed - bar <= 3, "{} nodes", h.live_node_count() - closed - bar);
    }
}

fn press_down(h: &mut UiHarness, on: &str) {
    h.pointer_event(on, InteractionEvent::PointerDown, 5.0, 5.0, 1, false);
    h.advance_real_time(400);
}

#[test]
fn a_press_outside_closes_a_card_in_a_place() {
    let (mut h, _, _) = card(true, true, true);
    h.press("who-trigger");
    press_down(&mut h, "bio");
    assert!(is_open(&h, "who-content"), "inside of it");
    press_down(&mut h, "who-name");
    assert!(is_open(&h, "who-content"), "the trigger decides itself");
    h.press("who-trigger");
    h.advance_real_time(400);
    assert!(!is_open(&h, "who-content"));
    h.press("who-trigger");
    press_down(&mut h, "elsewhere");
    assert!(!is_open(&h, "who-content"));
    h.press("who-trigger");
    assert!(is_open(&h, "who-content"), "and it opens again");
}

#[test]
fn a_card_in_a_place_can_be_focused_and_has_the_style_of_its_slot_only() {
    for has_bar in [true, false] {
        let (mut h, _, _) = card(has_bar, true, true);
        h.press("who-trigger");
        let content = h.find("who-content");
        assert_eq!(h.raw_str(content, "tabIndex"), Some("-1"));
        assert_eq!(h.raw_str(content, "accessibilityRole"), Some("dialog"));
        assert_eq!(h.border_radius(content), 7.0);
        assert_eq!(h.has_box_shadow(content), !has_bar, "a card in a place has no surface of its own");
    }
}

#[test]
fn the_slots_of_a_tooltip_apply_in_a_place_and_its_arrow_does_not_show() {
    let mut h = UiHarness::new(|| {
        let tooltip = |id: &'static str, rich: bool| {
            let tooltip = Tooltip::builder()
                .test_id(id)
                .content("Text")
                .portal(STATUS)
                .slots(TooltipSlots { bubble: own(7.0), label: own(3.0), ..TooltipSlots::default() })
                .children(AnyView::new(Button::builder().test_id(format!("{id}-button")).children(AnyView::new(Text(id))).build()));
            let arrow = || AnyView::new(TooltipArrow::builder().test_id("arrow").build());
            if rich { AnyView::new(tooltip.content_view(ChildrenFn::new(arrow)).build()) } else { AnyView::new(tooltip.build()) }
        };
        Node::new()
            .child(tooltip("plain", false))
            .child(tooltip("rich", true))
            .child(Node::new().test_id("bar").child(PortalTarget::new(STATUS)))
    });
    h.focus("plain-button");
    let bubble = h.find("plain-bubble");
    assert_eq!(h.border_radius(bubble), 7.0);
    assert_eq!(h.border_radius(h.children_of(bubble)[0]), 3.0);
    h.blur("plain-button");
    h.focus("rich-button");
    let arrow = h.find("arrow");
    assert_eq!(
        h.surface.store().try_row::<nativeview_tables::tables::Layout>(arrow).map(|row| row.display()),
        Some(nativeview_tables::tables::Display::None)
    );
}

#[test]
fn the_pointer_reaches_a_place_that_came_while_the_tooltip_was_open() {
    for there_at_first in [true, false] {
        let (mut h, has_bar) = mount(there_at_first);
        h.pointer_event("save-trigger", InteractionEvent::PointerEnter, 30.0, 15.0, 0, false);
        h.advance_real_time(30);
        h.surface.in_root_scope(|| has_bar.set(true));
        h.render();
        for (id, x, y, width, height) in [("save-trigger", 10.0, 10.0, 60.0, 20.0), ("save-bubble", 0.0, 300.0, 400.0, 30.0)] {
            let (node, timestamp) = (h.find(id), TimestampUs(h.next_ts()));
            let mut batch = EventBatchBuf::new();
            batch.push_layout(LayoutEventInput { surface: SurfaceId::ROOT, node, timestamp, x, y, width, height });
            let _ = h.dispatch_events(batch.as_validated());
            h.render();
        }
        h.pointer_event("save-trigger", InteractionEvent::PointerLeave, 30.0, 31.0, 0, false);
        // Slower than the time in which it would close.
        for step in 1..8 {
            let (node, timestamp) = (h.find("bar"), TimestampUs(h.next_ts()));
            let mut batch = EventBatchBuf::new();
            let y = 31.0 + 33.0 * step as f32;
            batch.push_pointer(PointerEventInput {
                pointer_id: 1,
                pointer_type: NV_POINTER_TYPE_MOUSE,
                ..PointerEventInput::at(SurfaceId::ROOT, node, timestamp, InteractionEvent::PointerMove, 30.0, y)
            });
            let _ = h.dispatch_events(batch.as_validated());
            h.render();
            h.advance_real_time(40);
            assert!(is_open(&h, "save-bubble"), "at {y}, there at first: {there_at_first}");
        }
    }
}

#[test]
fn a_warm_tooltip_glides_from_the_element_that_the_last_one_pointed_at() {
    let slot: Rc<Cell<Option<HoverIntentController>>> = Rc::default();
    let filled = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let config = HoverIntentGroupConfig { open_delay_ms: Some(0), close_delay_ms: Some(0), warm_window_ms: Some(400) };
        let _ = provide_hover_intent_group_for(HoverIntentKind::Tooltip, config);
        let [a, b] = [0.0, 120.0].map(|x| {
            let open = LocalSignal::new(false);
            let set = Callback::new(move |next| open.set(next));
            let intent = use_hover_intent_with_kind(HoverIntentKind::Tooltip, move || open.get(), || (0, 0), set);
            intent.set_origin(move || Some(Rect::new(x, 50.0, 40.0, 20.0)));
            intent
        });
        filled.set(Some(b));
        Node::new()
            .child(a.bind_trigger(Node::new().test_id("a")))
            .child(b.bind_trigger(Node::new().test_id("b")))
    });
    for id in ["a", "b"] {
        h.pointer_event(id, InteractionEvent::PointerEnter, 5.0, 5.0, 0, false);
    }
    let b = slot.get().expect("mounted");
    assert_eq!(h.surface.run_in_runtime(|| b.morph_delta()), Some((-120.0, 0.0)));
}
