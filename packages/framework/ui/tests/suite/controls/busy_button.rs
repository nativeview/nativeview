//! A busy [`Button`] / [`IconButton`] keeps its size, so nothing next to it moves.

use crate::common::{subtree_text, TextScope, UiHarness};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, IconButton, PresentationPolicy, Theme, ThemeProvider};
use nativeview_view::{component, view, View};

const BUTTONS: [&str; 7] =
    ["children", "label", "narrow", "native", "native-narrow", "icon", "icon-child"];

#[component]
fn Toolbar(size: ButtonSize) -> impl View {
    let busy = LocalSignal::new(false);
    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Node(test_id: "toggle", on_press: move |_| busy.set(!busy.peek()))
            Node(test_id: "row", class: "flex flex-row items-start") {
                Button(test_id: "children", size: size, loading: busy) { Text("Save changes") }
                Button(
                    test_id: "label",
                    size: size,
                    label: "Send",
                    variant: ButtonVariant::Outline,
                    presentation: PresentationPolicy::CUSTOM,
                    loading: busy,
                )
                Button(test_id: "narrow", size: size, loading: busy) { Text("i") }
                Button(
                    test_id: "native",
                    size: size,
                    label: "Publish",
                    presentation: PresentationPolicy::NATIVE,
                    loading: busy,
                )
                Button(
                    test_id: "native-narrow",
                    size: size,
                    label: "i",
                    presentation: PresentationPolicy::NATIVE,
                    loading: busy,
                )
                IconButton(test_id: "icon", size: size, accessibility_label: "Close", icon: "x", loading: busy)
                IconButton(test_id: "icon-child", size: size, accessibility_label: "Star", loading: busy) {
                    Text("wide glyph")
                }
                Node(test_id: "after") { Text("after") }
            }
        }
    }
}

fn rects(h: &UiHarness) -> Vec<(&'static str, [f32; 4])> {
    BUTTONS
        .into_iter()
        .chain(["after"])
        .map(|id| {
            let r = h.backend.layout_of(h.find(id)).expect("laid out");
            (id, [r.x, r.y, r.width, r.height])
        })
        .collect()
}

/// The indicator overlay: the out-of-flow last child of a drawn busy button.
fn overlay(h: &UiHarness, id: &str) -> NodeId {
    *h.surface.store().children(h.find(id)).last().expect("overlay")
}

#[test]
fn loading_changes_neither_the_size_of_a_button_nor_what_is_next_to_it() {
    for size in [ButtonSize::Sm, ButtonSize::Md, ButtonSize::Lg] {
        let mut h = UiHarness::new(move || view! { Toolbar(size: size) });
        let idle = rects(&h);
        for _ in 0..2 {
            h.press("toggle");
            assert_eq!(rects(&h), idle, "busy, {size:?}");
            h.press("toggle");
            assert_eq!(rects(&h), idle, "idle again, {size:?}");
        }
    }
}

#[test]
fn the_busy_indicator_covers_the_button_and_the_label_stays_its_name() {
    let mut h = UiHarness::new(|| view! { Toolbar(size: ButtonSize::Md) });
    h.press("toggle");

    for (id, text) in [("children", "Save changes"), ("label", "Send"), ("icon", "x"), ("icon-child", "wide glyph")] {
        let store = h.surface.store();
        let content = store.children(h.find(id))[0];
        assert_eq!(subtree_text(store, content, TextScope::All), text, "{id} keeps its content");
        assert_eq!(h.opacity(content), 0.0, "{id} hides its content by opacity alone");

        let overlay = overlay(&h, id);
        assert_eq!(subtree_text(store, overlay, TextScope::All), "•••", "{id}");
        assert!(
            store
                .try_row::<nativeview_tables::tables::Accessibility>(overlay)
                .is_some_and(|a| a.hidden()),
            "{id}: the dots are not part of the name"
        );
        let (button, cover) =
            (h.backend.layout_of(h.find(id)).unwrap(), h.backend.layout_of(overlay).unwrap());
        assert!(
            (button.width - cover.width).abs() <= 2.0 && (button.height - cover.height).abs() <= 2.0,
            "{id}: {cover:?} must cover {button:?} up to its border"
        );
    }

    h.press("toggle");
    for id in ["children", "label", "icon", "icon-child"] {
        let store = h.surface.store();
        assert!(!subtree_text(store, h.find(id), TextScope::All).contains('•'), "{id}");
        assert_eq!(h.opacity(store.children(h.find(id))[0]), 1.0, "{id}");
    }
}
