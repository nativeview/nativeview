//! `portal` and `anchor_id` of `Tooltip` and `HoverCard`.

use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::Overlay;
use nativeview_ui::{Button, HoverCard, Tooltip};
use nativeview_view::{AnyView, Node, Portal, PortalKey, PortalShow, PortalTarget, Show, Text, View, component, view};

use crate::common::{TextScope, UiHarness, subtree_text};

const STATUS: PortalKey = PortalKey::new("test.status");

#[component]
fn App(has_bar: LocalSignal<bool>) -> impl View {
    view! {
        Node {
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
    assert!(floats(&h, "save-bubble"));
    h.surface.in_root_scope(|| has_bar.set(true));
    h.render();
    assert_eq!(bar(&h), "Saves the page", "the place came while the tooltip was open");
    assert!(!floats(&h, "save-bubble"));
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
