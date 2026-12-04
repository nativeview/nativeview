//! Interactive `"ui-playground"` demo exercising `nativeview-ui` Button, Switch, Checkbox, Input,
//! Badge, Tabs, and Toast notifications inside `nativeview-docs`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Checkbox, CheckboxState, Input, Switch,
    TabList, TabPanel, TabTrigger, TabsRoot, ToastOptions, ToastProvider, ToastVariant, use_theme,
    use_toast,
};
use nativeview_view::{component, Node, Text, View};

pub const UI_PLAYGROUND_SOURCE: &str = r#"use nativeview_reactive::Signal;
use nativeview_ui::{
    Button, ButtonVariant, Checkbox, CheckboxState, Input, Switch, ToastOptions, use_toast,
};
use nativeview_view::{component, Text, View};

#[component]
pub fn UiPlaygroundDemo() -> impl View {
    let clicks = Signal::new(0u32);
    let high_perf = Signal::new(true);
    let direct_ffi = Signal::new(true);
    let name = Signal::new("Studio Surface".to_string());
    let toast = use_toast();

    (
        Button::new()
            .variant(ButtonVariant::Primary)
            .on_press(move |_| {
                let next = clicks.get() + 1;
                clicks.set(next);
                toast.push(ToastOptions::new(format!("Frame committed ({next})")));
            })
            .children(Text(move || format!("Primary ({})", clicks.get()))),
        Switch::new()
            .checked(move || high_perf.get())
            .label("Zero-Copy Pipeline")
            .on_change(move |v| high_perf.set(v)),
        Checkbox::new()
            .checked(move || if direct_ffi.get() { CheckboxState::Checked } else { CheckboxState::Unchecked })
            .label("Direct FFI")
            .on_change(move |v| direct_ffi.set(v)),
        Input::new().value(move || name.get()).on_change(move |v| { let _ = name.set_str(&v); }),
    )
}"#;

#[component]
pub fn UiPlaygroundDemo() -> impl View {
    ToastProvider::new()
        .max_visible(3)
        .test_id("pg-ui-toast-viewport")
        .children(UiPlaygroundInner::new())
}

#[component]
fn UiPlaygroundInner() -> impl View {
    let press_count = Signal::new(0u32);
    let zero_copy = Signal::new(true);
    let direct_ffi = Signal::new(true);
    let surface_name = Signal::new("Aether Surface".to_string());
    let active_tab = Signal::new("controls".to_string());
    let toast = use_toast();

    Node::new()
        .test_id("pg-ui-root")
        .style(TypedStyle::col().width_pct(100.0).gap(14.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::row()
                                .align(FlexAlign::Center)
                                .gap(8.0)
                                .flex_wrap(FlexWrap::Wrap),
                        )
                        .child(
                            Badge::new(move || {
                                if zero_copy.get() && direct_ffi.get() {
                                    "Zero-Copy Active"
                                } else if zero_copy.get() || direct_ffi.get() {
                                    "Hybrid Mode"
                                } else {
                                    "Buffered Fallback"
                                }
                            })
                            .test_id("pg-ui-status-badge")
                            .variant(move || {
                                if zero_copy.get() && direct_ffi.get() {
                                    BadgeVariant::Success
                                } else if zero_copy.get() || direct_ffi.get() {
                                    BadgeVariant::Accent
                                } else {
                                    BadgeVariant::Warning
                                }
                            }),
                        )
                        .child(
                            Badge::new(move || format!("Actions: {}", press_count.get()))
                                .test_id("pg-ui-count-badge")
                                .variant(BadgeVariant::Neutral),
                        ),
                )
                .child(
                    Text(move || format!("Target: {}", surface_name.get()))
                        .test_id("pg-ui-surface-echo")
                        .style(move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .color(use_theme().text.secondary)
                        }),
                ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0)
                        .align(FlexAlign::Center),
                )
                .child(
                    Button::new()
                        .test_id("pg-ui-btn-primary")
                        .variant(ButtonVariant::Primary)
                        .size(ButtonSize::Sm)
                        .on_press(move |_| {
                            let next = press_count.get() + 1;
                            press_count.set(next);
                            toast.push(
                                ToastOptions::new(format!("Primary action #{next}"))
                                    .with_description(format!(
                                        "Dispatched to {}",
                                        surface_name.get()
                                    ))
                                    .with_variant(ToastVariant::Success),
                            );
                        })
                        .children(Text("Primary")),
                )
                .child(
                    Button::new()
                        .test_id("pg-ui-btn-secondary")
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm)
                        .on_press(move |_| press_count.update(|c| *c += 1))
                        .children(Text("Secondary")),
                )
                .child(
                    Button::new()
                        .test_id("pg-ui-btn-outline")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_press(move |_| press_count.update(|c| *c += 1))
                        .children(Text("Outline")),
                )
                .child(
                    Button::new()
                        .test_id("pg-ui-btn-ghost")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_press(move |_| press_count.update(|c| *c += 1))
                        .children(Text("Ghost")),
                )
                .child(
                    Button::new()
                        .test_id("pg-ui-btn-destructive")
                        .variant(ButtonVariant::Destructive)
                        .size(ButtonSize::Sm)
                        .on_press(move |_| {
                            press_count.set(0);
                            toast.push(
                                ToastOptions::new("Action counter reset")
                                    .with_variant(ToastVariant::Warning),
                            );
                        })
                        .children(Text("Reset")),
                ),
        )
        .child(
            TabsRoot::new()
                .test_id("pg-ui-tabs")
                .id_prefix("pg-ui")
                .value(move || Some(active_tab.get()))
                .default_value("controls")
                .on_change(move |v: String| {
                    let _ = active_tab.set_str(&v);
                })
                .children((
                    TabList::new()
                        .accessibility_label("UI Playground sections")
                        .children((
                            TabTrigger::new("controls")
                                .test_id("pg-ui-tab-controls")
                                .children(Text("Toggles & Input")),
                            TabTrigger::new("badges")
                                .test_id("pg-ui-tab-badges")
                                .children(Text("Semantic Badges")),
                            TabTrigger::new("toasts")
                                .test_id("pg-ui-tab-toasts")
                                .children(Text("Live Toasts")),
                        )),
                    TabPanel::new("controls")
                        .test_id("pg-ui-panel-controls")
                        .children(move || {
                            Node::new()
                                .style(TypedStyle::col().width_pct(100.0).gap(10.0))
                                .child(
                                    Node::new()
                                        .style(
                                            TypedStyle::row()
                                                .flex_wrap(FlexWrap::Wrap)
                                                .gap(16.0)
                                                .align(FlexAlign::Center),
                                        )
                                        .child(
                                            Switch::new()
                                                .test_id("pg-ui-switch")
                                                .checked(move || zero_copy.get())
                                                .label("Zero-Copy SceneView")
                                                .on_change(move |v: bool| zero_copy.set(v)),
                                        )
                                        .child(
                                            Checkbox::new()
                                                .test_id("pg-ui-checkbox")
                                                .checked(move || {
                                                    if direct_ffi.get() {
                                                        CheckboxState::Checked
                                                    } else {
                                                        CheckboxState::Unchecked
                                                    }
                                                })
                                                .label("Direct Event FFI")
                                                .on_change(move |v: bool| direct_ffi.set(v)),
                                        ),
                                )
                                .child(
                                    Input::new()
                                        .test_id("pg-ui-input")
                                        .label("Surface Label")
                                        .placeholder("Enter a surface name...")
                                        .helper_text(
                                            "Updates the live header telemetry across all backends.",
                                        )
                                        .value(move || surface_name.get())
                                        .on_change(move |v: String| {
                                            let _ = surface_name.set_str(&v);
                                        }),
                                )
                        }),
                    TabPanel::new("badges")
                        .test_id("pg-ui-panel-badges")
                        .children(move || {
                            Node::new()
                                .style(
                                    TypedStyle::row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(8.0)
                                        .align(FlexAlign::Center),
                                )
                                .child(Badge::new("Neutral").variant(BadgeVariant::Neutral))
                                .child(Badge::new("Accent").variant(BadgeVariant::Accent))
                                .child(Badge::new("Success").variant(BadgeVariant::Success))
                                .child(Badge::new("Warning").variant(BadgeVariant::Warning))
                                .child(Badge::new("Danger").variant(BadgeVariant::Danger))
                        }),
                    TabPanel::new("toasts")
                        .test_id("pg-ui-panel-toasts")
                        .children(move || {
                            Node::new()
                                .style(
                                    TypedStyle::row()
                                        .flex_wrap(FlexWrap::Wrap)
                                        .gap(8.0)
                                        .align(FlexAlign::Center),
                                )
                                .child(
                                    Button::new()
                                        .test_id("pg-ui-toast-success")
                                        .variant(ButtonVariant::Primary)
                                        .size(ButtonSize::Sm)
                                        .on_press(move |_| {
                                            toast.push(
                                                ToastOptions::new("Snapshot saved")
                                                    .with_description(
                                                        "Binary NV_SIG1 archive written in 0.12ms.",
                                                    )
                                                    .with_variant(ToastVariant::Success),
                                            );
                                        })
                                        .children(Text("Success Toast")),
                                )
                                .child(
                                    Button::new()
                                        .test_id("pg-ui-toast-danger")
                                        .variant(ButtonVariant::Destructive)
                                        .size(ButtonSize::Sm)
                                        .on_press(move |_| {
                                            toast.push(
                                                ToastOptions::new("Checksum mismatch rejected")
                                                    .with_description(
                                                        "Corrupt frame quarantined safely.",
                                                    )
                                                    .with_variant(ToastVariant::Danger),
                                            );
                                        })
                                        .children(Text("Assertive Alert")),
                                )
                        }),
                )),
        )
}
