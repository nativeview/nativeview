//! Interactive `"native-controls"` playground mounting all 11 OS-native controls with live reactive
//! readouts: the labelled ones (`Switch`, `Checkbox`, `Slider`, `Select`, `DatePicker`) under
//! `PresentationPolicy::NATIVE`, which composes their visible label around the OS-native leaf, and
//! the `Native*` leaves (`NativeButton`, `NativeProgress`, `NativeStepper`,
//! `NativeSegmentedControl`, `NativeTimePicker`, `NativeColorPicker`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_i18n::{CalendarDate, CalendarTime};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Checkbox, CheckboxState, DatePicker,
    ListOption, NativeButton, NativeColorPicker, NativeProgress, NativeSegmentedControl,
    NativeStepper, NativeTimePicker, Orientation, PresentationPolicy, Select, Separator, Slider,
    Switch, use_theme,
};
use nativeview_view::{AnyView, Node, Text, View, component, view};

const INITIAL_DATE: CalendarDate = CalendarDate {
    year: 2026,
    month: 6,
    day: 15,
};
const MIN_DATE: CalendarDate = CalendarDate {
    year: 2026,
    month: 1,
    day: 1,
};
const MAX_DATE: CalendarDate = CalendarDate {
    year: 2026,
    month: 12,
    day: 31,
};

const INITIAL_TIME: CalendarTime = CalendarTime {
    hour: 9,
    minute: 30,
    second: 0,
};
const MIN_TIME: CalendarTime = CalendarTime {
    hour: 8,
    minute: 0,
    second: 0,
};
const MAX_TIME: CalendarTime = CalendarTime {
    hour: 18,
    minute: 0,
    second: 0,
};

const INITIAL_COLOR: ColorRgba = nativeview_ui::Theme::LIGHT.status.accent.text;
const INITIAL_SLIDER: f64 = 60.0;
const INITIAL_STEPPER: f64 = 3.0;

pub const NATIVE_CONTROLS_SOURCE: &str = r#"use nativeview_abi::ColorRgba;
use nativeview_i18n::{CalendarDate, CalendarTime};
use nativeview_reactive::LocalSignal;
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, View};

#[component]
pub fn NativeControlsPlayground() -> impl View {
    let presses = LocalSignal::new(0u32);
    let auto_sync = LocalSignal::new(true);
    let check_state = LocalSignal::new(CheckboxState::Indeterminate);
    let level = LocalSignal::new(60.0_f64);
    let retries = LocalSignal::new(3.0_f64);
    let wraps = LocalSignal::new(false);
    let target = LocalSignal::new(Some("web".to_owned()));
    let range = LocalSignal::new("week".to_owned());
    let date = LocalSignal::new(Some(CalendarDate { year: 2026, month: 6, day: 15 }));
    let time = LocalSignal::new(Some(CalendarTime { hour: 9, minute: 30, second: 0 }));
    let use_24h = LocalSignal::new(false);
    let accent = LocalSignal::new(ColorRgba::rgb(0x25, 0x63, 0xEB));

    view! {
        Col(gap: 12.0) {
            NativeButton(
                label: move || format!("Commit ({})", presses.get()),
                variant: ButtonVariant::Primary,
                on_press: move |()| presses.set(presses.peek().saturating_add(1)),
            )
            // Labelled controls under NATIVE show their label next to the OS-native leaf.
            Switch(checked: auto_sync, label: "Auto-sync", presentation: PresentationPolicy::NATIVE, on_change: move |v| auto_sync.set(v))
            Checkbox(checked: check_state, label: "Tri-state", presentation: PresentationPolicy::NATIVE, on_change: move |_| { /* cycle */ })
            Slider(value: level, min: 0.0, max: 100.0, step: 5.0, label: "Output level", presentation: PresentationPolicy::NATIVE, on_change: move |v| level.set(v))
            NativeProgress(value: move || level.get() as f32, total: 100.0)
            NativeStepper(value: retries, min: 0.0, max: 10.0, step: 1.0, wraps: wraps, on_change: move |v| retries.set(v))
            Select(options: vec![ListOption::new("web", "Web")], value: move || target.get(), label: "Target", presentation: PresentationPolicy::NATIVE, on_change: move |v| target.set(Some(v)))
            NativeSegmentedControl(options: vec![ListOption::new("day", "Day"), ListOption::new("week", "Week")], value: move || Some(range.get()), on_change: move |v| range.set(v))
            DatePicker(value: move || date.get(), label: "Release date", presentation: PresentationPolicy::NATIVE, on_change: move |v| date.set(v))
            NativeTimePicker(value: move || time.get(), use_24h: use_24h, on_change: move |v| time.set(v))
            NativeColorPicker(value: accent, on_change: move |c| accent.set(c))
        }
    }
}"#;

fn checkbox_label(state: CheckboxState) -> &'static str {
    match state {
        CheckboxState::Unchecked => "Unchecked",
        CheckboxState::Checked => "Checked",
        CheckboxState::Indeterminate => "Indeterminate",
    }
}

fn next_checkbox_state(state: CheckboxState) -> CheckboxState {
    match state {
        CheckboxState::Indeterminate => CheckboxState::Checked,
        CheckboxState::Checked => CheckboxState::Unchecked,
        CheckboxState::Unchecked => CheckboxState::Indeterminate,
    }
}

fn format_date(date: Option<CalendarDate>) -> String {
    match date {
        Some(d) => format!("{:04}-{:02}-{:02}", d.year, d.month, d.day),
        None => "none".to_owned(),
    }
}

fn format_time(time: Option<CalendarTime>, use_24h: bool) -> String {
    let mode = if use_24h { "24h" } else { "12h" };
    match time {
        Some(t) => format!("{:02}:{:02} ({mode})", t.hour, t.minute),
        None => format!("none ({mode})"),
    }
}

fn format_hex(c: ColorRgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

fn section_heading(title: &'static str) -> impl View {
    Text(title).style(move || {
        let theme = use_theme();
        TypedStyle::new()
            .font_size(12.0)
            .font_weight(700)
            .color(theme.text.secondary)
    })
}

fn control_card(title: &'static str, readout: AnyView, body: AnyView) -> impl View {
    Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(8.0)
                .padding(12.0)
                .radius(8.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(Text(title).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(13.0)
                        .font_weight(600)
                        .color(theme.text.primary)
                }))
                .child(readout),
        )
        .child(body)
}

fn inline_row_style() -> TypedStyle {
    TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .gap(10.0)
}

fn label_text_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .font_size(13.0)
        .color(theme.text.primary)
}

#[component]
pub fn NativeControlsDemo() -> impl View {
    let disabled_all = LocalSignal::new(false);
    let presses = LocalSignal::new(0u32);
    let switch_on = LocalSignal::new(true);
    let checkbox_state = LocalSignal::new(CheckboxState::Indeterminate);
    let slider_val = LocalSignal::new(INITIAL_SLIDER);
    let slider_commits = LocalSignal::new(0u32);
    let stepper_val = LocalSignal::new(INITIAL_STEPPER);
    let stepper_commits = LocalSignal::new(0u32);
    let stepper_wraps = LocalSignal::new(false);
    let selected_target = LocalSignal::new(Some("web".to_owned()));
    let selected_range = LocalSignal::new("week".to_owned());
    let picked_date = LocalSignal::new(Some(INITIAL_DATE));
    let picked_time = LocalSignal::new(Some(INITIAL_TIME));
    let time_24h = LocalSignal::new(false);
    let picked_color = LocalSignal::new(INITIAL_COLOR);
    let color_commits = LocalSignal::new(0u32);

    let target_options = vec![
        ListOption::new("macos", "macOS (AppKit)"),
        ListOption::new("linux", "Linux (GTK4 / Qt 6)"),
        ListOption::new("legacy", "Legacy X11 (disabled)").disabled(true),
        ListOption::new("windows", "Windows (Win32)"),
        ListOption::new("web", "Web (HTML DOM)"),
    ];
    let range_options = vec![
        ListOption::new("day", "Day"),
        ListOption::new("week", "Week"),
        ListOption::new("month", "Month"),
        ListOption::new("year", "Year (disabled)").disabled(true),
    ];

    let toolbar = view! {
        Node(
            style: TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0),
        ) {
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(6.0)) {
                Badge(
                    test_id: "pg-nc-count-badge",
                    label: "11 Native Controls",
                    variant: BadgeVariant::Accent,
                )
                Badge(
                    test_id: "pg-nc-mode-badge",
                    label: move || {
                        if disabled_all.get() {
                            "State: Disabled"
                        } else {
                            "State: Interactive"
                        }
                    },
                    variant: move || {
                        if disabled_all.get() {
                            BadgeVariant::Warning
                        } else {
                            BadgeVariant::Success
                        }
                    },
                )
            }
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(6.0)) {
                Button(
                    test_id: "pg-nc-toggle-disabled",
                    variant: move || if disabled_all.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| disabled_all.set(!disabled_all.peek()),
                ) {
                    Text(move || if disabled_all.get() { "Disabled: On" } else { "Disabled: Off" })
                }
                Button(
                    test_id: "pg-nc-toggle-24h",
                    variant: move || if time_24h.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| time_24h.set(!time_24h.peek()),
                ) {
                    Text(move || if time_24h.get() { "Clock: 24h" } else { "Clock: 12h" })
                }
                Button(
                    test_id: "pg-nc-toggle-wraps",
                    variant: move || if stepper_wraps.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| stepper_wraps.set(!stepper_wraps.peek()),
                ) {
                    Text(move || if stepper_wraps.get() { "Wraps: On" } else { "Wraps: Off" })
                }
                Button(
                    test_id: "pg-nc-reset",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        disabled_all.set(false);
                        presses.set(0);
                        switch_on.set(true);
                        checkbox_state.set(CheckboxState::Indeterminate);
                        slider_val.set(INITIAL_SLIDER);
                        slider_commits.set(0);
                        stepper_val.set(INITIAL_STEPPER);
                        stepper_commits.set(0);
                        stepper_wraps.set(false);
                        selected_target.set(Some("web".to_owned()));
                        selected_range.set("week".to_owned());
                        picked_date.set(Some(INITIAL_DATE));
                        picked_time.set(Some(INITIAL_TIME));
                        time_24h.set(false);
                        picked_color.set(INITIAL_COLOR);
                        color_commits.set(0);
                    },
                ) {
                    Text("Reset")
                }
            }
        }
    };

    let button_card = control_card(
        "1. NativeButton",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-button-readout",
                label: move || format!("Presses: {}", presses.get()),
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            Node(style: inline_row_style()) {
                NativeButton(
                    test_id: "pg-nc-button",
                    label: move || format!("Trigger Action ({})", presses.get()),
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Md,
                    disabled: disabled_all,
                    on_press: move |()| presses.set(presses.peek().saturating_add(1)),
                )
            }
        }),
    );

    let switch_card = control_card(
        "2. Switch (native)",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-switch-readout",
                label: move || if switch_on.get() { "On" } else { "Off" },
                variant: move || if switch_on.get() { BadgeVariant::Success } else { BadgeVariant::Neutral },
            )
        }),
        AnyView::new(view! {
            Switch(
                test_id: "pg-nc-switch",
                checked: switch_on,
                disabled: disabled_all,
                label: "Auto-sync workspace",
                presentation: PresentationPolicy::NATIVE,
                on_change: move |v: bool| switch_on.set(v),
            )
        }),
    );

    let checkbox_card = control_card(
        "3. Checkbox (native)",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-checkbox-readout",
                label: move || checkbox_label(checkbox_state.get()),
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            Checkbox(
                test_id: "pg-nc-checkbox",
                checked: checkbox_state,
                disabled: disabled_all,
                label: "Tri-state selection (click to cycle)",
                presentation: PresentationPolicy::NATIVE,
                on_change: move |_: bool| checkbox_state.set(next_checkbox_state(checkbox_state.peek())),
            )
        }),
    );

    let slider_card = control_card(
        "4. Slider (native)",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-slider-readout",
                label: move || format!("{}% · {} commits", slider_val.get().round() as i64, slider_commits.get()),
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            Slider(
                test_id: "pg-nc-slider",
                value: slider_val,
                min: 0.0,
                max: 100.0,
                step: 5.0,
                orientation: Orientation::Horizontal,
                disabled: disabled_all,
                label: "Output level",
                presentation: PresentationPolicy::NATIVE,
                on_change: move |v: f64| slider_val.set(v),
                on_commit: move |v: f64| {
                    slider_val.set(v);
                    slider_commits.set(slider_commits.peek().saturating_add(1));
                },
                nv_style: TypedStyle::new().width_pct(100.0),
            )
        }),
    );

    let progress_card = control_card(
        "5. NativeProgress",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-progress-readout",
                label: move || format!("{}% determinate + indeterminate", slider_val.get().round() as i64),
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            Node(style: TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(8.0)) {
                NativeProgress(
                    test_id: "pg-nc-progress",
                    value: move || slider_val.get() as f32,
                    total: 100.0,
                    accessibility_label: "Determinate progress",
                )
                NativeProgress(
                    test_id: "pg-nc-progress-indeterminate",
                    indeterminate: true,
                    accessibility_label: "Indeterminate progress",
                )
            }
        }),
    );

    let stepper_card = control_card(
        "6. NativeStepper",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-stepper-readout",
                label: move || {
                    format!(
                        "{} / 10 · {} commits · wraps={}",
                        stepper_val.get().round() as i64,
                        stepper_commits.get(),
                        if stepper_wraps.get() { "on" } else { "off" },
                    )
                },
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            Node(style: inline_row_style()) {
                NativeStepper(
                    test_id: "pg-nc-stepper",
                    value: stepper_val,
                    min: 0.0,
                    max: 10.0,
                    step: 1.0,
                    wraps: stepper_wraps,
                    disabled: disabled_all,
                    label: "Retry limit",
                    on_change: move |v: f64| stepper_val.set(v),
                    on_commit: move |v: f64| {
                        stepper_val.set(v);
                        stepper_commits.set(stepper_commits.peek().saturating_add(1));
                    },
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                )
                Text("Retry limit (0..=10, step 1)", style: label_text_style)
            }
        }),
    );

    let select_card = control_card(
        "7. Select (native)",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-select-readout",
                label: move || selected_target.get().unwrap_or_else(|| "none".to_owned()),
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            Select(
                test_id: "pg-nc-select",
                options: target_options,
                value: move || selected_target.get(),
                placeholder: "Choose target platform",
                disabled: disabled_all,
                label: "Target platform",
                presentation: PresentationPolicy::NATIVE,
                on_change: move |v: String| selected_target.set(Some(v)),
                nv_style: TypedStyle::new().width_pct(100.0),
            )
        }),
    );

    let segmented_card = control_card(
        "8. NativeSegmentedControl",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-segmented-readout",
                label: move || selected_range.get(),
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            NativeSegmentedControl(
                test_id: "pg-nc-segmented",
                options: range_options,
                value: move || Some(selected_range.get()),
                disabled: disabled_all,
                accessibility_label: "Reporting range",
                on_change: move |v: String| selected_range.set(v),
                nv_style: TypedStyle::new().width_pct(100.0),
            )
        }),
    );

    let date_card = control_card(
        "9. DatePicker (native)",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-date-readout",
                label: move || format_date(picked_date.get()),
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            DatePicker(
                test_id: "pg-nc-date",
                value: move || picked_date.get(),
                min_date: MIN_DATE,
                max_date: MAX_DATE,
                disabled: disabled_all,
                label: "Release target date",
                presentation: PresentationPolicy::NATIVE,
                on_change: move |next: Option<CalendarDate>| picked_date.set(next),
                nv_style: TypedStyle::new().width_pct(100.0),
            )
        }),
    );

    let time_card = control_card(
        "10. NativeTimePicker",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-time-readout",
                label: move || format_time(picked_time.get(), time_24h.get()),
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            Node(style: inline_row_style()) {
                NativeTimePicker(
                    test_id: "pg-nc-time",
                    value: move || picked_time.get(),
                    min_time: MIN_TIME,
                    max_time: MAX_TIME,
                    step_seconds: 60,
                    use_24h: time_24h,
                    placeholder: "HH:MM",
                    disabled: disabled_all,
                    accessibility_label: "Daily standup time",
                    on_change: move |next: Option<CalendarTime>| picked_time.set(next),
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                )
                Text("Bounded 08:00..=18:00", style: label_text_style)
            }
        }),
    );

    let color_card = control_card(
        "11. NativeColorPicker",
        AnyView::new(view! {
            Badge(
                test_id: "pg-nc-color-readout",
                label: move || format!("{} · {} commits", format_hex(picked_color.get()), color_commits.get()),
                variant: BadgeVariant::Neutral,
            )
        }),
        AnyView::new(view! {
            Node(style: inline_row_style()) {
                NativeColorPicker(
                    test_id: "pg-nc-color",
                    value: picked_color,
                    disabled: disabled_all,
                    accessibility_label: "Accent color",
                    on_change: move |c: ColorRgba| picked_color.set(c),
                    on_commit: move |c: ColorRgba| {
                        picked_color.set(c);
                        color_commits.set(color_commits.peek().saturating_add(1));
                    },
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                )
                Text(move || format!("Selected: {}", format_hex(picked_color.get())), style: label_text_style)
            }
        }),
    );

    Node::new()
        .test_id("pg-native-controls-root")
        .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(12.0))
        .child(toolbar)
        .child(Separator::new())
        .child(section_heading("ACTIONS & BOOLEANS"))
        .child(button_card)
        .child(switch_card)
        .child(checkbox_card)
        .child(Separator::new())
        .child(section_heading("NUMERIC & PROGRESS"))
        .child(slider_card)
        .child(progress_card)
        .child(stepper_card)
        .child(Separator::new())
        .child(section_heading("SELECTION & PICKERS"))
        .child(select_card)
        .child(segmented_card)
        .child(date_card)
        .child(time_card)
        .child(color_card)
}
