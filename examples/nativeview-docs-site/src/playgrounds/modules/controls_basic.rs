//! Interactive playgrounds for `button`, `checkbox`, `toggle`, `slider`, and `stepper`.

use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_docs::{DemoPanel, DemoStat, demo_choice, demo_toggle};
use nativeview_ui::{
    ButtonSize, ButtonVariant, CheckboxState, NativeButton, NativeCheckbox, NativeSlider,
    NativeStepper, NativeSwitch, Orientation,
};
use nativeview_view::{View, component, view};

use super::{control_row_style, label_text_style, row_wrap_style};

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
    let press = move |variant: &'static str| {
        presses.set(presses.peek().saturating_add(1));
        last_variant.set(variant);
    };

    let buttons = view! {
        Node(style: row_wrap_style()) {
            NativeButton(
                test_id: "pg-mod-button-primary",
                label: "Primary",
                variant: ButtonVariant::Primary,
                size: ButtonSize::Md,
                disabled: disabled,
                loading: loading,
                on_press: move |()| press("Primary"),
            )
            NativeButton(
                test_id: "pg-mod-button-secondary",
                label: "Secondary",
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Md,
                disabled: disabled,
                loading: loading,
                on_press: move |()| press("Secondary"),
            )
            NativeButton(
                test_id: "pg-mod-button-outline",
                label: "Outline",
                variant: ButtonVariant::Outline,
                size: ButtonSize::Md,
                disabled: disabled,
                on_press: move |()| press("Outline"),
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
    };

    DemoPanel::new("pg-mod-button-root")
        .control(demo_toggle("pg-mod-button-toggle-disabled", "Disabled", disabled))
        .control(demo_toggle("pg-mod-button-toggle-loading", "Loading", loading))
        .demo(buttons)
        .stat(DemoStat::new("pg-mod-button-count", "Presses", move || presses.get().to_string()))
        .stat(DemoStat::new("pg-mod-button-last", "Last", move || last_variant.get().to_owned()))
        .build()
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

    let count = move || usize::from(item_web.get()) + usize::from(item_apple.get()) + usize::from(item_android.get());
    let parent_state = move || match count() {
        0 => CheckboxState::Unchecked,
        3 => CheckboxState::Checked,
        _ => CheckboxState::Indeterminate,
    };
    // `NativeCheckbox` is the bare OS leaf: its `label` is the accessible name, the visible
    // label is composed beside it.
    let item = move |test_id: &'static str, label: &'static str, signal: LocalSignal<bool>| {
        view! {
            Node(style: control_row_style()) {
                NativeCheckbox(
                    test_id: test_id,
                    checked: move || if signal.get() { CheckboxState::Checked } else { CheckboxState::Unchecked },
                    label: label,
                    on_change: move |v: bool| signal.set(v),
                )
                Text(label, style: label_text_style)
            }
        }
    };

    let tree = view! {
        Node(style: TypedStyle::col().gap(8.0)) {
            Node(style: control_row_style()) {
                NativeCheckbox(
                    test_id: "pg-mod-checkbox-all",
                    checked: parent_state,
                    label: "All targets",
                    on_change: move |_: bool| {
                        let next = parent_state() != CheckboxState::Checked;
                        item_web.set(next);
                        item_apple.set(next);
                        item_android.set(next);
                    },
                )
                Text("All targets", style: label_text_style)
            }
            Node(style: TypedStyle::col().gap(8.0).padding_left(22.0)) {
                {item("pg-mod-checkbox-web", "Web", item_web)}
                {item("pg-mod-checkbox-apple", "Apple", item_apple)}
                {item("pg-mod-checkbox-android", "Android", item_android)}
            }
        }
    };

    DemoPanel::new("pg-mod-checkbox-root")
        .demo(tree)
        .stat(DemoStat::new("pg-mod-checkbox-state", "Parent", move || {
            match parent_state() {
                CheckboxState::Unchecked => "Unchecked",
                CheckboxState::Indeterminate => "Indeterminate",
                CheckboxState::Checked => "Checked",
            }
            .to_owned()
        }))
        .stat(DemoStat::new("pg-mod-checkbox-count", "Selected", move || format!("{} / 3", count())))
        .build()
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
    let on_off = |on: bool| if on { "On" } else { "Off" }.to_owned();

    let switches = view! {
        Node(style: TypedStyle::col().gap(10.0)) {
            Node(style: control_row_style()) {
                NativeSwitch(
                    test_id: "pg-mod-toggle-sync",
                    checked: auto_sync,
                    disabled: disabled,
                    label: "Auto-sync workspace",
                    on_change: move |v: bool| auto_sync.set(v),
                )
                Text("Auto-sync workspace", style: label_text_style)
            }
            Node(style: control_row_style()) {
                NativeSwitch(
                    test_id: "pg-mod-toggle-motion",
                    checked: reduced_motion,
                    disabled: disabled,
                    label: "Reduce motion",
                    on_change: move |v: bool| reduced_motion.set(v),
                )
                Text("Reduce motion", style: label_text_style)
            }
        }
    };

    DemoPanel::new("pg-mod-toggle-root")
        .control(demo_toggle("pg-mod-toggle-disable", "Disabled", disabled))
        .demo(switches)
        .stat(DemoStat::new("pg-mod-toggle-sync-readout", "Sync", move || on_off(auto_sync.get())))
        .stat(DemoStat::new("pg-mod-toggle-motion-readout", "Reduce motion", move || on_off(reduced_motion.get())))
        .build()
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

    let slider = view! {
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
    };

    DemoPanel::new("pg-mod-slider-root")
        .control(demo_choice(
            "pg-mod-slider-step",
            "Step",
            &[(1.0, "1", "Step 1"), (5.0, "5", "Step 5"), (10.0, "10", "Step 10")],
            move || step.get(),
            move |v| step.set(v),
        ))
        .demo(slider)
        .fill()
        .stat(DemoStat::new("pg-mod-slider-readout", "Value", move || format!("{}%", value.get().round() as i64)))
        .stat(DemoStat::new("pg-mod-slider-commits", "Commits", move || commits.get().to_string()))
        .build()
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

    let stepper = view! {
        Node(style: control_row_style()) {
            Text("Retry limit", style: label_text_style)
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
            )
        }
    };

    DemoPanel::new("pg-mod-stepper-root")
        .control(demo_toggle("pg-mod-stepper-wraps", "Wrap at bounds", wraps))
        .demo(stepper)
        .stat(DemoStat::new("pg-mod-stepper-readout", "Value", move || format!("{} / 10", value.get().round() as i64)))
        .stat(DemoStat::new("pg-mod-stepper-commits", "Commits", move || commits.get().to_string()))
        .build()
}
