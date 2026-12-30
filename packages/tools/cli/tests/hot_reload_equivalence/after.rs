//! Edited side of the hot-reload equivalence fixtures: the items of `before.rs`, each with the
//! single edit its case exercises.

use super::Chip;
use nativeview_abi::ColorRgba;
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_view::prelude::*;

pub fn text_literal() -> impl View {
    view! {
        Node(test_id: "root") {
            Text("Hello, world")
            "Relabeled"
        }
    }
}

pub fn attribute() -> impl View {
    view! {
        Node(test_id: "card", opacity: 0.25) {
            Text("Card")
        }
    }
}

pub fn style() -> impl View {
    view! {
        Node(style: TypedStyle::col().padding(12.5).gap(0.0).bg(ColorRgba::rgb(200, 16, 64))) {
            Text("Styled", style: TypedStyle::new().font_size(20.0))
        }
    }
}

pub fn text_and_style() -> impl View {
    view! {
        Node(test_id: "row", style: TypedStyle::row().gap(6.0)) {
            Text("Start")
            Node(opacity: 0.75) { "End" }
        }
    }
}

#[component]
pub fn Badge() -> impl View {
    view! {
        Node(test_id: "badge", opacity: 0.9) {
            Text("Badge v2")
        }
    }
}

pub fn nested_component() -> impl View {
    view! {
        Node(test_id: "outer") {
            Text("Outer")
            Badge()
        }
    }
}

pub fn signal_bound(count: Signal<i32>) -> impl View {
    view! {
        Node(test_id: "counter", opacity: 0.75) {
            Text("Count: {count}")
            Text("Live caption")
        }
    }
}

pub fn comment_only() -> impl View {
    view! {
        // A comment-only edit.
        Text("Same")
    }
}

pub fn add_child() -> impl View {
    view! {
        Node {
            Text("One")
            Text("Added")
        }
    }
}

pub fn remove_child() -> impl View {
    view! {
        Node {
            Text("One")
        }
    }
}

pub fn reorder_children() -> impl View {
    view! {
        Node {
            Node { Text("Two") }
            Text("One")
        }
    }
}

pub fn tag_change() -> impl View {
    view! {
        Node {
            Chip()
        }
    }
}

pub fn interpolation_change(count: Signal<i32>) -> impl View {
    view! {
        Text("Total: {count}")
    }
}

pub fn control_flow(count: Signal<i32>) -> impl View {
    view! {
        Node {
            if count.get() > 2 {
                Text("Many")
            }
        }
    }
}

pub fn logic_outside_view() -> impl View {
    let gap = 6.0;
    view! {
        Node(style: TypedStyle::col().gap(gap)) {
            Text("Logic")
        }
    }
}

pub fn composite_call_change() -> impl View {
    view! {
        Node {
            Chip()
            Chip()
        }
    }
}
