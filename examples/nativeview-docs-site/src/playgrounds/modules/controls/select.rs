//! Interactive playgrounds for `select`, `segmented-control`, and `text-input`.

use nativeview_reactive::LocalSignal;
use nativeview_docs::{DemoPanel, DemoStat, demo_action};
use nativeview_ui::{Input, ListOption, NativeSegmentedControl, PresentationPolicy, Select};
use nativeview_view::{View, component, view};

use super::super::muted_text_style;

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

    let select = view! {
        Select(
            test_id: "pg-mod-select-input",
            options: options,
            value: move || selected.get(),
            placeholder: "Choose target platform",
            label: "Target platform",
            presentation: PresentationPolicy::NATIVE,
            on_change: move |v: String| selected.set(Some(v)),
        )
    };

    DemoPanel::new("pg-mod-select-root")
        .control(demo_action("pg-mod-select-clear", "Clear", move || selected.set(None)))
        .demo(select)
        .stat(DemoStat::new("pg-mod-select-readout", "Value", move || {
            selected.get().unwrap_or_else(|| "none".to_owned())
        }))
        .build()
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
        ListOption::new("year", "Year").disabled(true),
    ];

    let control = view! {
        NativeSegmentedControl(
            test_id: "pg-mod-segmented-input",
            options: options,
            value: move || Some(range.get()),
            accessibility_label: "Reporting window",
            on_change: move |v: String| range.set(v),
        )
    };
    let summary = view! {
        Text(
            move || match range.get().as_str() {
                "day" => "24 hourly buckets",
                "month" => "30 daily buckets",
                _ => "7 daily buckets",
            },
            test_id: "pg-mod-segmented-summary",
            style: muted_text_style,
        )
    };

    DemoPanel::new("pg-mod-segmented-root")
        .demo(control)
        .demo(summary)
        .stat(DemoStat::new("pg-mod-segmented-readout", "Value", move || range.get()))
        .build()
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

    let field = view! {
        Input(
            test_id: "pg-mod-text-input-field",
            label: "Surface label",
            placeholder: "Type a label...",
            value: move || text.get(),
            on_change: move |v: String| text.set(v),
        )
    };

    DemoPanel::new("pg-mod-text-input-root")
        .control(demo_action("pg-mod-text-input-clear", "Clear", move || text.set(String::new())))
        .demo(field)
        .fill()
        .stat(DemoStat::new("pg-mod-text-input-chars", "Characters", move || text.get().chars().count().to_string()))
        .stat(DemoStat::new("pg-mod-text-input-words", "Words", move || text.get().split_whitespace().count().to_string()))
        .build()
}
