//! Interactive side-by-side showcase comparing the 7 native OS control primitives
//! (`NativeButton`, `NativeSwitch`, `NativeCheckbox`, `NativeSlider`, `NativeProgress`,
//! `NativeSelect`, `NativeDatePicker`) against their cross-platform styled `nativeview-ui`
//! counterparts (`Button`, `Switch`, `Checkbox`, `Slider`, composite styled progress bar,
//! `Select`, `DatePicker`). Both columns bind to the same reactive signals so interacting with
//! either side updates the other immediately.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_i18n::CalendarDate;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Overflow};
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Checkbox,
    CheckboxState, DatePicker, ListOption, NativeButton, NativeCheckbox, NativeDatePicker,
    NativeProgress, NativeSelect, NativeSlider, NativeSwitch, Orientation, Select, Separator,
    Slider, Switch,
};
use nativeview_view::{component, view, AnyView, AriaProps, Node, Prop, Text, TextProp, View};

use crate::i18n_copy::copy;
use crate::sections::{
    caption_muted_style, responsive_two_col, responsive_two_col_cell, title_text_style,
    ui_bold_style, ui_secondary_style, ui_text_style,
};
use crate::shell::AppHandle;
use crate::state::SHOWCASE_DATE;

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

fn format_date_iso(date: Option<CalendarDate>) -> String {
    match date {
        Some(d) => format!("{:04}-{:02}-{:02}", d.year, d.month, d.day),
        None => "none".to_owned(),
    }
}

fn checkbox_state_label(state: CheckboxState) -> &'static str {
    match state {
        CheckboxState::Checked => "checked",
        CheckboxState::Unchecked => "unchecked",
        CheckboxState::Indeterminate => "indeterminate",
    }
}

fn next_tri_state(current: CheckboxState) -> CheckboxState {
    match current {
        CheckboxState::Indeterminate => CheckboxState::Checked,
        CheckboxState::Checked => CheckboxState::Unchecked,
        CheckboxState::Unchecked => CheckboxState::Indeterminate,
    }
}

#[component]
fn ComparisonRow(
    title: TextProp,
    detail: TextProp,
    pseudo: Prop<bool>,
    native_col: AnyView,
    styled_col: AnyView,
) -> impl View {
    let pseudo = pseudo.into_copy();
    let header = view! {
        Node(
            style: TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0),
        ) {
            Text(title, style: ui_bold_style)
            Text(detail, style: caption_muted_style)
        }
    };
    let native_cell = Node::new()
        .style(move || {
            responsive_two_col_cell(use_theme().text_scale)
                .flex_col()
                .gap(6.0)
        })
        .child(Text(move || copy("Native OS Control", pseudo.get())).style(caption_muted_style))
        .child(native_col);
    let styled_cell = Node::new()
        .style(move || {
            responsive_two_col_cell(use_theme().text_scale)
                .flex_col()
                .gap(6.0)
        })
        .child(
            Text(move || copy("Styled Control (nativeview-ui)", pseudo.get()))
                .style(caption_muted_style),
        )
        .child(styled_col);
    let cols = Node::new()
        .style(move || responsive_two_col(use_theme().text_scale))
        .child(native_cell)
        .child(styled_cell);
    Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .gap(8.0)
                .padding(12.0)
                .radius(10.0)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.default)
        })
        .child(header)
        .child(cols)
}

/// Side-by-side card exercising all 7 native control modules alongside styled `nativeview-ui`
/// controls via shared reactive signals.
#[component]
pub fn NativeControlsCard(handle: AppHandle, pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let presses = LocalSignal::new(0u32);
    let switch_on = LocalSignal::new(true);
    let checkbox_state = LocalSignal::new(CheckboxState::Indeterminate);
    let slider_val = LocalSignal::new(40.0_f64);
    let slider_commits = LocalSignal::new(0u32);
    let selected_target = LocalSignal::new(Option::<String>::None);
    let picked_date = LocalSignal::new(Some(SHOWCASE_DATE));

    let target_options = vec![
        ListOption::new("macos", "macOS (AppKit)"),
        ListOption::new("linux", "Linux (GTK4 / Qt 6)"),
        ListOption::new("legacy", "Legacy X11 (disabled)").disabled(true),
        ListOption::new("windows", "Windows (Win32)"),
        ListOption::new("web", "Web (HTML DOM)"),
    ];

    let cycle_checkbox = move |_: bool| {
        checkbox_state.set(next_tri_state(checkbox_state.peek()));
    };

    view! {
        Card(
            test_id: "ks-native-controls-card",
            variant: CardVariant::Outlined,
            padding: 16.0,
            gap: 12.0,
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0),
            ) {
                Text(
                    move || copy("Native OS Controls vs. Styled Controls", pseudo.get()),
                    style: title_text_style,
                )
                Badge(
                    label: move || copy("7 Native Controls", pseudo.get()),
                    variant: BadgeVariant::Accent,
                )
            }
            Text(
                move || {
                    copy(
                        "Each row pairs a zero-child native control leaf with its styled nativeview-ui counterpart. Both columns read and write the same signal.",
                        pseudo.get(),
                    )
                },
                style: ui_secondary_style,
            )

            // 1. Button
            ComparisonRow(
                title: move || copy("1. Button (NativeButton vs. Button)", pseudo.get()),
                detail: move || format!("presses={}", presses.get()),
                pseudo: pseudo,
                native_col: AnyView::new(view! {
                    NativeButton(
                        test_id: "ks-native-button",
                        label: move || format!("{} ({})", copy("Native Action", pseudo.get()), presses.get()),
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Md,
                        on_press: move |()| presses.set(presses.peek().saturating_add(1)),
                    )
                }),
                styled_col: AnyView::new(view! {
                    Button(
                        test_id: "ks-styled-button",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Md,
                        on_press: move |()| presses.set(presses.peek().saturating_add(1)),
                    ) {
                        Text(move || format!("{} ({})", copy("Styled Action", pseudo.get()), presses.get()))
                    }
                }),
            )

            // 2. Switch
            ComparisonRow(
                title: move || copy("2. Switch (NativeSwitch vs. Switch)", pseudo.get()),
                detail: move || if switch_on.get() { "on" } else { "off" },
                pseudo: pseudo,
                native_col: AnyView::new(view! {
                    Node(
                        style: TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .gap(10.0),
                    ) {
                        NativeSwitch(
                            test_id: "ks-native-switch",
                            checked: switch_on,
                            label: move || Some(copy("Auto-sync", pseudo.get())),
                            on_change: move |v: bool| switch_on.set(v),
                            nv_style: TypedStyle::new().flex_shrink(0.0),
                        )
                        Text(
                            move || copy("Auto-sync", pseudo.get()),
                            style: ui_text_style,
                        )
                    }
                }),
                styled_col: AnyView::new(view! {
                    Switch(
                        test_id: "ks-styled-switch",
                        checked: switch_on,
                        label: move || Some(copy("Auto-sync", pseudo.get())),
                        on_change: move |v: bool| switch_on.set(v),
                    )
                }),
            )

            // 3. Checkbox (tri-state cycle: Indeterminate -> Checked -> Unchecked -> Indeterminate)
            ComparisonRow(
                title: move || copy("3. Checkbox (NativeCheckbox vs. Checkbox)", pseudo.get()),
                detail: move || format!("state={}", checkbox_state_label(checkbox_state.get())),
                pseudo: pseudo,
                native_col: AnyView::new(view! {
                    Node(
                        style: TypedStyle::new()
                            .width_pct(100.0)
                            .min_width_px(0.0)
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .gap(10.0),
                    ) {
                        NativeCheckbox(
                            test_id: "ks-native-checkbox",
                            checked: checkbox_state,
                            label: move || Some(copy("Tri-state selection", pseudo.get())),
                            on_change: cycle_checkbox,
                            nv_style: TypedStyle::new().flex_shrink(0.0),
                        )
                        Text(
                            move || {
                                format!(
                                    "{} ({})",
                                    copy("Tri-state selection", pseudo.get()),
                                    checkbox_state_label(checkbox_state.get()),
                                )
                            },
                            style: ui_text_style,
                        )
                    }
                }),
                styled_col: AnyView::new(view! {
                    Checkbox(
                        test_id: "ks-styled-checkbox",
                        checked: checkbox_state,
                        label: move || Some(copy("Tri-state selection", pseudo.get())),
                        on_change: cycle_checkbox,
                    )
                }),
            )

            // 4. Slider (horizontal + stepped)
            ComparisonRow(
                title: move || copy("4. Slider (NativeSlider vs. Slider)", pseudo.get()),
                detail: move || {
                    format!(
                        "value={} · commits={}",
                        slider_val.get().round() as i64,
                        slider_commits.get(),
                    )
                },
                pseudo: pseudo,
                native_col: AnyView::new(view! {
                    NativeSlider(
                        test_id: "ks-native-slider",
                        value: slider_val,
                        min: 0.0,
                        max: 100.0,
                        step: 5.0,
                        orientation: Orientation::Horizontal,
                        label: move || Some(copy("Output level (step 5)", pseudo.get())),
                        on_change: move |v: f64| slider_val.set(v),
                        on_commit: move |v: f64| {
                            slider_val.set(v);
                            slider_commits.set(slider_commits.peek().saturating_add(1));
                        },
                        nv_style: TypedStyle::new().width_pct(100.0),
                    )
                }),
                styled_col: AnyView::new(view! {
                    Slider(
                        test_id: "ks-styled-slider",
                        value: slider_val,
                        min: 0.0,
                        max: 100.0,
                        step: 5.0,
                        label: move || Some(copy("Output level (step 5)", pseudo.get())),
                        show_value: true,
                        on_change: move |v: f64| slider_val.set(v),
                    )
                }),
            )

            // 5. Progress (native nv.progress determinate + indeterminate vs. custom composite styled bar)
            ComparisonRow(
                title: move || copy("5. Progress (NativeProgress vs. Styled Bar)", pseudo.get()),
                detail: move || format!("{}% determinate + indeterminate", slider_val.get().round() as i64),
                pseudo: pseudo,
                native_col: AnyView::new(view! {
                    Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(8.0)) {
                        NativeProgress(
                            test_id: "ks-native-progress",
                            value: move || slider_val.get() as f32,
                            total: 100.0,
                            accessibility_label: move || Some(copy("Native determinate progress", pseudo.get())),
                        )
                        NativeProgress(
                            test_id: "ks-native-progress-indeterminate",
                            indeterminate: true,
                            accessibility_label: move || Some(copy("Native indeterminate progress", pseudo.get())),
                        )
                    }
                }),
                styled_col: AnyView::new(view! {
                    Node(style: TypedStyle::new().width_pct(100.0).flex_col().gap(8.0)) {
                        Node(
                            test_id: "ks-styled-progress",
                            aria: AriaProps::new()
                                .role(AriaRole::ProgressBar)
                                .label(move || Some(copy("Styled determinate progress", pseudo.get())))
                                .value_min(0.0)
                                .value_max(100.0)
                                .value_now(move || Some(slider_val.get() as f32)),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .height_px(10.0)
                                    .radius(5.0)
                                    .overflow_mode(Overflow::Hidden)
                                    .bg(theme.surface.raised)
                                    .border(1.0, theme.border.default)
                            },
                        ) {
                            Node(
                                test_id: "ks-styled-progress-fill",
                                style: move || {
                                    let theme = use_theme();
                                    let pct = slider_val.get().clamp(0.0, 100.0) as f32;
                                    TypedStyle::new()
                                        .width_pct(pct)
                                        .height_pct(100.0)
                                        .radius(4.0)
                                        .bg(theme.status.accent.solid)
                                },
                            )
                        }
                        Node(
                            test_id: "ks-styled-progress-indeterminate",
                            aria: AriaProps::new()
                                .role(AriaRole::ProgressBar)
                                .label(move || Some(copy("Styled indeterminate progress", pseudo.get()))),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .height_px(10.0)
                                    .radius(5.0)
                                    .overflow_mode(Overflow::Hidden)
                                    .flex_row()
                                    .justify_content(FlexJustify::Center)
                                    .bg(theme.surface.raised)
                                    .border(1.0, theme.border.default)
                            },
                        ) {
                            Node(
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .width_pct(35.0)
                                        .height_pct(100.0)
                                        .radius(4.0)
                                        .bg(theme.status.accent.solid)
                                },
                            )
                        }
                    }
                }),
            )

            // 6. Select (placeholder + disabled option)
            ComparisonRow(
                title: move || copy("6. Select (NativeSelect vs. Select)", pseudo.get()),
                detail: move || {
                    format!(
                        "selected={}",
                        selected_target.get().unwrap_or_else(|| "none".to_owned()),
                    )
                },
                pseudo: pseudo,
                native_col: AnyView::new(view! {
                    NativeSelect(
                        test_id: "ks-native-select",
                        options: target_options.clone(),
                        value: move || selected_target.get(),
                        placeholder: move || Some(copy("Choose target platform", pseudo.get())),
                        accessibility_label: move || Some(copy("Target platform", pseudo.get())),
                        on_change: move |v: String| selected_target.set(Some(v)),
                        nv_style: TypedStyle::new().width_pct(100.0),
                    )
                }),
                styled_col: AnyView::new(view! {
                    Select(
                        test_id: "ks-styled-select",
                        label: move || Some(copy("Target platform", pseudo.get())),
                        placeholder: move || copy("Choose target platform", pseudo.get()),
                        options: target_options.clone(),
                        value: move || selected_target.get(),
                        on_change: move |v: String| selected_target.set(Some(v)),
                    )
                }),
            )

            // 7. DatePicker (with min/max bounds 2026-01-01 ..= 2026-12-31)
            ComparisonRow(
                title: move || copy("7. DatePicker (NativeDatePicker vs. DatePicker)", pseudo.get()),
                detail: move || format!("2026-01-01..=2026-12-31 · {}", format_date_iso(picked_date.get())),
                pseudo: pseudo,
                native_col: AnyView::new(view! {
                    NativeDatePicker(
                        test_id: "ks-native-date-picker",
                        value: move || picked_date.get(),
                        min_date: MIN_DATE,
                        max_date: MAX_DATE,
                        placeholder: "YYYY-MM-DD",
                        accessibility_label: move || Some(copy("Release target date", pseudo.get())),
                        on_change: move |next: Option<CalendarDate>| picked_date.set(next),
                        nv_style: TypedStyle::new().width_pct(100.0),
                    )
                }),
                styled_col: AnyView::new(view! {
                    DatePicker(
                        test_id: "ks-styled-date-picker",
                        value: move || picked_date.get(),
                        locale: move || handle.read_state().locale.locale_id(),
                        today: Some(SHOWCASE_DATE),
                        min_date: MIN_DATE,
                        max_date: MAX_DATE,
                        label: move || Some(copy("Release target date", pseudo.get())),
                        on_change: move |next: Option<CalendarDate>| picked_date.set(next),
                    )
                }),
            )

            Separator()

            Text(
                move || {
                    let target = selected_target
                        .get()
                        .unwrap_or_else(|| "none".to_owned());
                    let date = format_date_iso(picked_date.get());
                    format!(
                        "presses={} switch={} checkbox={} slider={} commits={} progress={}% select={} date={}",
                        presses.get(),
                        if switch_on.get() { "on" } else { "off" },
                        checkbox_state_label(checkbox_state.get()),
                        slider_val.get().round() as i64,
                        slider_commits.get(),
                        slider_val.get().round() as i64,
                        target,
                        date,
                    )
                },
                test_id: "ks-native-controls-status",
                style: ui_secondary_style,
            )
        }
    }
}
