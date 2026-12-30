//! Baseline side of the hot-reload equivalence fixtures. Every `pub fn` is one case; `after.rs`
//! holds the same items, each with exactly the edit its case exercises.

use super::Chip;
use nativeview_abi::ColorRgba;
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_view::prelude::*;

/// This file, as the places in it name it.
pub const FILE: &str = file!();

pub fn text_literal() -> impl View {
    view! {
        Node(test_id: "root") {
            Text("Hello")
            "Bare label"
        }
    }
}

pub fn attribute() -> impl View {
    view! {
        Node(test_id: "card", opacity: 0.5) {
            Text("Card")
        }
    }
}

pub fn style() -> impl View {
    view! {
        Node(style: TypedStyle::col().padding(8.0).gap(4.0).bg(ColorRgba::rgb(15, 23, 42))) {
            Text("Styled", style: TypedStyle::new().font_size(14.0))
        }
    }
}

pub fn text_and_style() -> impl View {
    view! {
        Node(test_id: "row", style: TypedStyle::row().gap(2.0)) {
            Text("Left")
            Node(opacity: 1.0) { "Right" }
        }
    }
}

#[component]
pub fn Badge() -> impl View {
    view! {
        Node(test_id: "badge", opacity: 0.5) {
            Text("Badge")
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
        Node(test_id: "counter", opacity: 0.5) {
            Text("Count: {count}")
            Text("Static caption")
        }
    }
}

pub fn comment_only() -> impl View {
    view! {
        Text("Same")
    }
}

pub fn add_child() -> impl View {
    view! {
        Node {
            Text("One")
        }
    }
}

pub fn remove_child() -> impl View {
    view! {
        Node {
            Text("One")
            Text("Two")
        }
    }
}

pub fn reorder_children() -> impl View {
    view! {
        Node {
            Text("One")
            Node { Text("Two") }
        }
    }
}

pub fn tag_change() -> impl View {
    view! {
        Node {
            Text("Tagged")
        }
    }
}

pub fn interpolation_change(count: Signal<i32>) -> impl View {
    view! {
        Text("Count: {count}")
    }
}

pub fn control_flow(count: Signal<i32>) -> impl View {
    view! {
        Node {
            if count.get() > 1 {
                Text("Many")
            }
        }
    }
}

pub fn logic_outside_view() -> impl View {
    let gap = 4.0;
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
        }
    }
}
