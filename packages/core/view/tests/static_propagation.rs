//! Compile-time automatic staticity propagation (`View::IS_STATIC`) tests for `nativeview-view`,
//! `view!`, and `#[component]`.

use std::borrow::Cow;
use std::mem::size_of;

use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_view::{
    component, view, AnyView, ChildrenFn, LeafNode, Node, Show, StaticTrue, TextProp,
    TextView, View, WithStatic,
};

const fn is_static_val<V: View>(_: &V) -> bool {
    V::IS_STATIC
}

#[component]
fn StaticBadge(label: String) -> impl View {
    view! {
        Node(class: "flex-row px-2 py-1", test_id: "badge") {
            Text(label, class: "text-xs")
        }
    }
}

#[component]
fn StaticArticle(title: String, body: String) -> impl View {
    view! {
        Node(class: "flex-col gap-4 p-6", debug_id: "article") {
            StaticBadge(label: title)
            Text(body, class: "text-sm")
            LeafNode(class: "w-full h-[1px]")
        }
    }
}

#[component]
fn ClickableButton(label: String) -> impl View {
    view! {
        Node(class: "px-3 py-2", on_press: move |_| {}) {
            Text(label)
        }
    }
}

#[component]
fn ReactiveTextCard(title: TextProp) -> impl View {
    view! {
        Node(class: "p-4") {
            Text(title)
        }
    }
}

#[component]
fn SignalHookCard() -> impl View {
    let _count = Signal::new(0i32);
    view! {
        Node(class: "p-4") {
            Text("Static markup but reactive hook in body")
        }
    }
}

#[component]
fn MixedPage(title: String) -> impl View {
    view! {
        Node(class: "flex-col gap-4") {
            StaticArticle(title: title, body: "Pure prose".to_string())
            ClickableButton(label: "Toggle".to_string())
        }
    }
}

#[component]
fn GenericBox<V: View + 'static>(child: V) -> impl View {
    view! {
        Node(class: "p-4") {
            { child }
        }
    }
}

#[test]
fn leaf_and_combinator_staticity() {
    const { assert!(<() as View>::IS_STATIC) };
    const { assert!(<&'static str as View>::IS_STATIC) };
    const { assert!(<String as View>::IS_STATIC) };
    const { assert!(<Cow<'static, str> as View>::IS_STATIC) };
    const { assert!(<Option<&'static str> as View>::IS_STATIC) };
    const { assert!(<Vec<String> as View>::IS_STATIC) };
    const { assert!(<(&'static str, String, ()) as View>::IS_STATIC) };

    const { assert!(!<AnyView as View>::IS_STATIC) };
    const { assert!(!<ChildrenFn as View>::IS_STATIC) };
    const { assert!(!<Node as View>::IS_STATIC) };
    const { assert!(!<LeafNode as View>::IS_STATIC) };
    const { assert!(!<TextView as View>::IS_STATIC) };
    const { assert!(!<Option<AnyView> as View>::IS_STATIC) };
    const { assert!(!<(&'static str, AnyView) as View>::IS_STATIC) };

    let show = Show::new(|| true, || "static");
    assert!(!is_static_val(&show));

    assert_eq!(size_of::<WithStatic<Node, StaticTrue>>(), size_of::<Node>());
}

#[test]
fn view_macro_propagates_staticity_automatically() {
    let pure_markup = view! {
        Node(class: "flex-col p-4", debug_id: "hero", style: TypedStyle::col().gap(8.0)) {
            "Bare static literal"
            Text("Explicit static text", class: "text-base")
            LeafNode(class: "w-full")
        }
    };
    assert!(is_static_val(&pure_markup));

    let multi_root_static = view! {
        Text("First")
        Text("Second")
    };
    assert!(is_static_val(&multi_root_static));

    let with_click = view! {
        Node(class: "p-4", on_press: move |_| {}) {
            Text("Interactive")
        }
    };
    assert!(!is_static_val(&with_click));

    let with_reactive_closure = view! {
        Node(class: "p-4") {
            Text(move || "dynamic")
        }
    };
    assert!(!is_static_val(&with_reactive_closure));

    let cond = true;
    let with_if = view! {
        Node(class: "p-4") {
            if cond {
                Text("Conditional")
            }
        }
    };
    assert!(!is_static_val(&with_if));

    let with_dynamic_child = view! {
        Node(class: "p-4") {
            Text("Static sibling")
            Node(on_press: move |_| {}) {
                Text("Dynamic child")
            }
        }
    };
    assert!(!is_static_val(&with_dynamic_child));
}

#[test]
fn component_macro_propagates_staticity_automatically() {
    const { assert!(<StaticBadge as View>::IS_STATIC) };
    const { assert!(<StaticArticle as View>::IS_STATIC) };

    const { assert!(!<ClickableButton as View>::IS_STATIC) };
    const { assert!(!<ReactiveTextCard as View>::IS_STATIC) };
    const { assert!(!<SignalHookCard as View>::IS_STATIC) };
    const { assert!(!<MixedPage as View>::IS_STATIC) };

    const { assert!(<GenericBox<StaticArticle> as View>::IS_STATIC) };
    const { assert!(!<GenericBox<ClickableButton> as View>::IS_STATIC) };
}
