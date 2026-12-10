//! Interactive playgrounds for `select`, `segmented-control`, and `text-input`.

use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Input, ListOption,
    NativeSegmentedControl, NativeSelect,
};
use nativeview_view::{AnyView, View, component, view};

use super::{card_style, demo_root, header_row_style, muted_text_style};

// ---------------------------------------------------------------------------
// 6. module-select
// ---------------------------------------------------------------------------

pub const MODULE_SELECT_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::{ListOption, NativeSelect};
use nativeview_view::{component, view, View};

#[component]
pub fn SelectDemo() -> impl View {
    let target = LocalSignal::new(Some("web".to_owned()));
    let options = vec![
        ListOption::new("web", "Web (HTML DOM)"),
        ListOption::new("apple", "Apple (AppKit / UIKit)"),
        ListOption::new("android", "Android (Compose)"),
        ListOption::new("legacy", "Legacy X11 (disabled)").disabled(true),
    ];

    view! {
        NativeSelect(
            options: options,
            value: move || target.get(),
            placeholder: "Choose platform",
            on_change: move |v: String| target.set(Some(v)),
        )
    }
}"#;

#[component]
pub fn ModuleSelectDemo() -> impl View {
    let selected = LocalSignal::new(Some("web".to_owned()));
    let options = vec![
        ListOption::new("web", "Web (HTML DOM)"),
        ListOption::new("apple", "Apple (AppKit / UIKit)"),
        ListOption::new("linux", "Linux (GTK4 / Qt 6)"),
        ListOption::new("windows", "Windows (Win32)"),
        ListOption::new("android", "Android (Compose)"),
        ListOption::new("legacy", "Legacy X11 (disabled)").disabled(true),
    ];

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-select-readout",
                label: move || format!("Selected: {}", selected.get().unwrap_or_else(|| "none".to_owned())),
                variant: BadgeVariant::Accent,
            )
            Button(
                test_id: "pg-mod-select-clear",
                variant: ButtonVariant::Outline,
                size: ButtonSize::Sm,
                on_press: move |()| selected.set(None),
            ) { Text("Clear") }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            NativeSelect(
                test_id: "pg-mod-select-input",
                options: options,
                value: move || selected.get(),
                placeholder: "Choose target platform",
                accessibility_label: "Target platform",
                on_change: move |v: String| selected.set(Some(v)),
                nv_style: TypedStyle::new().width_pct(100.0),
            )
            Text("Disabled options remain visible in the native menu and cannot be selected.", style: muted_text_style)
        }
    });

    demo_root("pg-mod-select-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 7. module-segmented-control
// ---------------------------------------------------------------------------

pub const MODULE_SEGMENTED_CONTROL_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::{ListOption, NativeSegmentedControl};
use nativeview_view::{component, view, View};

#[component]
pub fn SegmentedControlDemo() -> impl View {
    let range = LocalSignal::new("week".to_owned());
    let options = vec![
        ListOption::new("day", "Day"),
        ListOption::new("week", "Week"),
        ListOption::new("month", "Month"),
    ];

    view! {
        NativeSegmentedControl(
            options: options,
            value: move || Some(range.get()),
            on_change: move |v: String| range.set(v),
        )
    }
}"#;

#[component]
pub fn ModuleSegmentedControlDemo() -> impl View {
    let range = LocalSignal::new("week".to_owned());
    let options = vec![
        ListOption::new("day", "Day"),
        ListOption::new("week", "Week"),
        ListOption::new("month", "Month"),
        ListOption::new("year", "Year (disabled)").disabled(true),
    ];

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-segmented-readout",
                label: move || format!("Active segment: {}", range.get()),
                variant: BadgeVariant::Accent,
            )
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            NativeSegmentedControl(
                test_id: "pg-mod-segmented-input",
                options: options,
                value: move || Some(range.get()),
                accessibility_label: "Reporting window",
                on_change: move |v: String| range.set(v),
                nv_style: TypedStyle::new().width_pct(100.0),
            )
            Text(
                move || match range.get().as_str() {
                    "day" => "Showing 24 hourly buckets (p95 frame time: 4.2 ms).",
                    "month" => "Showing 30 daily buckets (p95 frame time: 4.8 ms).",
                    _ => "Showing 7 daily buckets (p95 frame time: 4.5 ms).",
                },
                test_id: "pg-mod-segmented-summary",
                style: muted_text_style,
            )
        }
    });

    demo_root("pg-mod-segmented-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 8. module-text-input
// ---------------------------------------------------------------------------

pub const MODULE_TEXT_INPUT_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::Input;
use nativeview_view::{component, view, View};

#[component]
pub fn TextInputDemo() -> impl View {
    let text = LocalSignal::new("Native View Engine".to_owned());

    view! {
        Input(
            label: "Surface title",
            placeholder: "Enter text...",
            value: move || text.get(),
            on_change: move |v: String| text.set(v),
        )
    }
}"#;

#[component]
pub fn ModuleTextInputDemo() -> impl View {
    let text = LocalSignal::new("Native View Engine".to_owned());

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Node(style: TypedStyle::row().gap(6.0)) {
                Badge(
                    test_id: "pg-mod-text-input-chars",
                    label: move || format!("{} chars", text.get().chars().count()),
                    variant: BadgeVariant::Accent,
                )
                Badge(
                    test_id: "pg-mod-text-input-words",
                    label: move || format!("{} words", text.get().split_whitespace().count()),
                    variant: BadgeVariant::Neutral,
                )
            }
            Button(
                test_id: "pg-mod-text-input-clear",
                variant: ButtonVariant::Outline,
                size: ButtonSize::Sm,
                on_press: move |()| text.set(String::new()),
            ) { Text("Clear") }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            Input(
                test_id: "pg-mod-text-input-field",
                label: "Surface label",
                placeholder: "Type a label...",
                helper_text: "Controlled single-line text input backed by nv.text_input.",
                value: move || text.get(),
                on_change: move |v: String| text.set(v),
            )
        }
    });

    demo_root("pg-mod-text-input-root", vec![header, body])
}
