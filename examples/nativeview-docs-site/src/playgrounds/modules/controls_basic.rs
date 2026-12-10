//! Interactive playgrounds for `button`, `checkbox`, `toggle`, `slider`, and `stepper`.

use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, CheckboxState, NativeButton,
    NativeCheckbox, NativeSlider, NativeStepper, NativeSwitch, Orientation,
};
use nativeview_view::{AnyView, View, component, view};

use super::{
    card_style, demo_root, header_row_style, label_text_style, muted_text_style, row_wrap_style,
};

// ---------------------------------------------------------------------------
// 1. module-button
// ---------------------------------------------------------------------------

pub const MODULE_BUTTON_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::{ButtonSize, ButtonVariant, NativeButton};
use nativeview_view::{component, view, View};

#[component]
pub fn ButtonDemo() -> impl View {
    let presses = LocalSignal::new(0u32);
    let loading = LocalSignal::new(false);

    view! {
        NativeButton(
            label: move || format!("Primary ({})", presses.get()),
            variant: ButtonVariant::Primary,
            size: ButtonSize::Md,
            loading: loading,
            on_press: move |()| presses.set(presses.peek().saturating_add(1)),
        )
    }
}"#;

#[component]
pub fn ModuleButtonDemo() -> impl View {
    let presses = LocalSignal::new(0u32);
    let last_variant = LocalSignal::new("None");
    let disabled = LocalSignal::new(false);
    let loading = LocalSignal::new(false);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Node(style: TypedStyle::row().gap(6.0)) {
                Badge(
                    test_id: "pg-mod-button-count",
                    label: move || format!("Presses: {}", presses.get()),
                    variant: BadgeVariant::Accent,
                )
                Badge(
                    test_id: "pg-mod-button-last",
                    label: move || format!("Last: {}", last_variant.get()),
                    variant: BadgeVariant::Neutral,
                )
            }
            Node(style: TypedStyle::row().gap(6.0)) {
                Button(
                    test_id: "pg-mod-button-toggle-disabled",
                    variant: move || if disabled.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| disabled.set(!disabled.peek()),
                ) {
                    Text(move || if disabled.get() { "Disabled: On" } else { "Disabled: Off" })
                }
                Button(
                    test_id: "pg-mod-button-toggle-loading",
                    variant: move || if loading.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| loading.set(!loading.peek()),
                ) {
                    Text(move || if loading.get() { "Loading: On" } else { "Loading: Off" })
                }
            }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            Node(style: row_wrap_style()) {
                NativeButton(
                    test_id: "pg-mod-button-primary",
                    label: "Primary",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Md,
                    disabled: disabled,
                    loading: loading,
                    on_press: move |()| {
                        presses.set(presses.peek().saturating_add(1));
                        last_variant.set("Primary");
                    },
                )
                NativeButton(
                    test_id: "pg-mod-button-secondary",
                    label: "Secondary",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Md,
                    disabled: disabled,
                    loading: loading,
                    on_press: move |()| {
                        presses.set(presses.peek().saturating_add(1));
                        last_variant.set("Secondary");
                    },
                )
                NativeButton(
                    test_id: "pg-mod-button-outline",
                    label: "Outline",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Md,
                    disabled: disabled,
                    on_press: move |()| {
                        presses.set(presses.peek().saturating_add(1));
                        last_variant.set("Outline");
                    },
                )
                NativeButton(
                    test_id: "pg-mod-button-destructive",
                    label: "Reset",
                    variant: ButtonVariant::Destructive,
                    size: ButtonSize::Md,
                    disabled: disabled,
                    on_press: move |()| {
                        presses.set(0);
                        last_variant.set("Reset");
                    },
                )
            }
        }
    });

    demo_root("pg-mod-button-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 2. module-checkbox
// ---------------------------------------------------------------------------

pub const MODULE_CHECKBOX_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::{CheckboxState, NativeCheckbox};
use nativeview_view::{component, view, View};

#[component]
pub fn CheckboxDemo() -> impl View {
    let a = LocalSignal::new(true);
    let b = LocalSignal::new(false);
    let parent_state = move || match (a.get(), b.get()) {
        (true, true) => CheckboxState::Checked,
        (false, false) => CheckboxState::Unchecked,
        _ => CheckboxState::Indeterminate,
    };

    view! {
        NativeCheckbox(
            checked: parent_state,
            label: "Select all",
            on_change: move |next: bool| { a.set(next); b.set(next); },
        )
    }
}"#;

#[component]
pub fn ModuleCheckboxDemo() -> impl View {
    let item_web = LocalSignal::new(true);
    let item_apple = LocalSignal::new(true);
    let item_android = LocalSignal::new(false);

    let parent_state = move || {
        let count = usize::from(item_web.get())
            + usize::from(item_apple.get())
            + usize::from(item_android.get());
        match count {
            0 => CheckboxState::Unchecked,
            3 => CheckboxState::Checked,
            _ => CheckboxState::Indeterminate,
        }
    };

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-checkbox-state",
                label: move || match parent_state() {
                    CheckboxState::Unchecked => "Parent: Unchecked",
                    CheckboxState::Indeterminate => "Parent: Indeterminate",
                    CheckboxState::Checked => "Parent: Checked",
                },
                variant: move || match parent_state() {
                    CheckboxState::Checked => BadgeVariant::Success,
                    CheckboxState::Indeterminate => BadgeVariant::Accent,
                    CheckboxState::Unchecked => BadgeVariant::Neutral,
                },
            )
            Badge(
                test_id: "pg-mod-checkbox-count",
                label: move || {
                    let n = usize::from(item_web.get())
                        + usize::from(item_apple.get())
                        + usize::from(item_android.get());
                    format!("{n} / 3 selected")
                },
                variant: BadgeVariant::Neutral,
            )
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            Node(style: row_wrap_style()) {
                NativeCheckbox(
                    test_id: "pg-mod-checkbox-all",
                    checked: parent_state,
                    label: "Select all targets",
                    on_change: move |_: bool| {
                        let next = parent_state() != CheckboxState::Checked;
                        item_web.set(next);
                        item_apple.set(next);
                        item_android.set(next);
                    },
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                )
                Text("Select all targets", style: label_text_style)
            }
            Node(style: TypedStyle::col().gap(8.0).padding_left(20.0)) {
                Node(style: row_wrap_style()) {
                    NativeCheckbox(
                        test_id: "pg-mod-checkbox-web",
                        checked: move || if item_web.get() { CheckboxState::Checked } else { CheckboxState::Unchecked },
                        label: "Web",
                        on_change: move |v: bool| item_web.set(v),
                        nv_style: TypedStyle::new().flex_shrink(0.0),
                    )
                    Text("Web (HTML DOM)", style: label_text_style)
                }
                Node(style: row_wrap_style()) {
                    NativeCheckbox(
                        test_id: "pg-mod-checkbox-apple",
                        checked: move || if item_apple.get() { CheckboxState::Checked } else { CheckboxState::Unchecked },
                        label: "Apple",
                        on_change: move |v: bool| item_apple.set(v),
                        nv_style: TypedStyle::new().flex_shrink(0.0),
                    )
                    Text("Apple (AppKit / UIKit)", style: label_text_style)
                }
                Node(style: row_wrap_style()) {
                    NativeCheckbox(
                        test_id: "pg-mod-checkbox-android",
                        checked: move || if item_android.get() { CheckboxState::Checked } else { CheckboxState::Unchecked },
                        label: "Android",
                        on_change: move |v: bool| item_android.set(v),
                        nv_style: TypedStyle::new().flex_shrink(0.0),
                    )
                    Text("Android (Compose)", style: label_text_style)
                }
            }
        }
    });

    demo_root("pg-mod-checkbox-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 3. module-toggle
// ---------------------------------------------------------------------------

pub const MODULE_TOGGLE_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::NativeSwitch;
use nativeview_view::{component, view, View};

#[component]
pub fn ToggleDemo() -> impl View {
    let auto_sync = LocalSignal::new(true);

    view! {
        NativeSwitch(
            checked: auto_sync,
            label: "Auto-sync workspace",
            on_change: move |v: bool| auto_sync.set(v),
        )
    }
}"#;

#[component]
pub fn ModuleToggleDemo() -> impl View {
    let auto_sync = LocalSignal::new(true);
    let reduced_motion = LocalSignal::new(false);
    let disabled = LocalSignal::new(false);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Node(style: TypedStyle::row().gap(6.0)) {
                Badge(
                    test_id: "pg-mod-toggle-sync-readout",
                    label: move || if auto_sync.get() { "Sync: On" } else { "Sync: Off" },
                    variant: move || if auto_sync.get() { BadgeVariant::Success } else { BadgeVariant::Neutral },
                )
                Badge(
                    test_id: "pg-mod-toggle-motion-readout",
                    label: move || if reduced_motion.get() { "Reduced Motion: On" } else { "Reduced Motion: Off" },
                    variant: BadgeVariant::Neutral,
                )
            }
            Button(
                test_id: "pg-mod-toggle-disable",
                variant: move || if disabled.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                size: ButtonSize::Sm,
                on_press: move |()| disabled.set(!disabled.peek()),
            ) {
                Text(move || if disabled.get() { "Disabled: On" } else { "Disabled: Off" })
            }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            Node(style: row_wrap_style()) {
                NativeSwitch(
                    test_id: "pg-mod-toggle-sync",
                    checked: auto_sync,
                    disabled: disabled,
                    label: "Auto-sync",
                    on_change: move |v: bool| auto_sync.set(v),
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                )
                Text("Auto-sync workspace changes", style: label_text_style)
            }
            Node(style: row_wrap_style()) {
                NativeSwitch(
                    test_id: "pg-mod-toggle-motion",
                    checked: reduced_motion,
                    disabled: disabled,
                    label: "Reduced motion",
                    on_change: move |v: bool| reduced_motion.set(v),
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                )
                Text("Prefer reduced motion", style: label_text_style)
            }
        }
    });

    demo_root("pg-mod-toggle-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 4. module-slider
// ---------------------------------------------------------------------------

pub const MODULE_SLIDER_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::{NativeSlider, Orientation};
use nativeview_view::{component, view, View};

#[component]
pub fn SliderDemo() -> impl View {
    let volume = LocalSignal::new(65.0_f64);

    view! {
        NativeSlider(
            value: volume,
            min: 0.0,
            max: 100.0,
            step: 5.0,
            orientation: Orientation::Horizontal,
            label: "Output level",
            on_change: move |v: f64| volume.set(v),
        )
    }
}"#;

#[component]
pub fn ModuleSliderDemo() -> impl View {
    let value = LocalSignal::new(65.0_f64);
    let step = LocalSignal::new(5.0_f64);
    let commits = LocalSignal::new(0u32);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-slider-readout",
                label: move || format!("Value: {}% · {} commits", value.get().round() as i64, commits.get()),
                variant: BadgeVariant::Accent,
            )
            Node(style: TypedStyle::row().gap(6.0)) {
                Button(
                    test_id: "pg-mod-slider-step-1",
                    variant: move || if (step.get() - 1.0).abs() < 0.01 { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| step.set(1.0),
                ) { Text("Step 1") }
                Button(
                    test_id: "pg-mod-slider-step-5",
                    variant: move || if (step.get() - 5.0).abs() < 0.01 { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| step.set(5.0),
                ) { Text("Step 5") }
                Button(
                    test_id: "pg-mod-slider-step-10",
                    variant: move || if (step.get() - 10.0).abs() < 0.01 { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| step.set(10.0),
                ) { Text("Step 10") }
            }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            NativeSlider(
                test_id: "pg-mod-slider-input",
                value: value,
                min: 0.0,
                max: 100.0,
                step: step,
                orientation: Orientation::Horizontal,
                label: "Output level",
                on_change: move |v: f64| value.set(v),
                on_commit: move |v: f64| {
                    value.set(v);
                    commits.set(commits.peek().saturating_add(1));
                },
                nv_style: TypedStyle::new().width_pct(100.0),
            )
            Text("Range: 0..=100. Drag or use arrow keys to adjust.", style: muted_text_style)
        }
    });

    demo_root("pg-mod-slider-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 5. module-stepper
// ---------------------------------------------------------------------------

pub const MODULE_STEPPER_SOURCE: &str = r#"use nativeview_reactive::LocalSignal;
use nativeview_ui::NativeStepper;
use nativeview_view::{component, view, View};

#[component]
pub fn StepperDemo() -> impl View {
    let retries = LocalSignal::new(3.0_f64);
    let wraps = LocalSignal::new(false);

    view! {
        NativeStepper(
            value: retries,
            min: 0.0,
            max: 10.0,
            step: 1.0,
            wraps: wraps,
            label: "Retry limit",
            on_change: move |v: f64| retries.set(v),
        )
    }
}"#;

#[component]
pub fn ModuleStepperDemo() -> impl View {
    let value = LocalSignal::new(3.0_f64);
    let wraps = LocalSignal::new(false);
    let commits = LocalSignal::new(0u32);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-stepper-readout",
                label: move || format!(
                    "Value: {} / 10 · wraps={} · {} commits",
                    value.get().round() as i64,
                    if wraps.get() { "on" } else { "off" },
                    commits.get()
                ),
                variant: BadgeVariant::Accent,
            )
            Button(
                test_id: "pg-mod-stepper-wraps",
                variant: move || if wraps.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                size: ButtonSize::Sm,
                on_press: move |()| wraps.set(!wraps.peek()),
            ) {
                Text(move || if wraps.get() { "Wraps: On" } else { "Wraps: Off" })
            }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            Node(style: row_wrap_style()) {
                NativeStepper(
                    test_id: "pg-mod-stepper-input",
                    value: value,
                    min: 0.0,
                    max: 10.0,
                    step: 1.0,
                    wraps: wraps,
                    label: "Retry limit",
                    on_change: move |v: f64| value.set(v),
                    on_commit: move |v: f64| {
                        value.set(v);
                        commits.set(commits.peek().saturating_add(1));
                    },
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                )
                Text("Retry limit (min 0, max 10, step 1)", style: label_text_style)
            }
        }
    });

    demo_root("pg-mod-stepper-root", vec![header, body])
}
