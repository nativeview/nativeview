//! Rows 10–11 (`NativeTimePicker`, `NativeStepper`) for Kitchen Sink's
//! [`super::native_controls_card::NativeControlsCard`].

use nativeview_abi::FlexAlign;
use nativeview_i18n::CalendarTime;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, NativeStepper, NativeTimePicker,
};
use nativeview_view::{component, view, AnyView, AriaProps, Node, Prop, View};

use super::native_controls_rows::ComparisonRow;
use crate::i18n_copy::copy;

pub(super) const INITIAL_TIME: CalendarTime = CalendarTime {
    hour: 9,
    minute: 30,
    second: 0,
};

pub(super) const MIN_TIME: CalendarTime = CalendarTime {
    hour: 8,
    minute: 0,
    second: 0,
};

pub(super) const MAX_TIME: CalendarTime = CalendarTime {
    hour: 18,
    minute: 0,
    second: 0,
};

pub(super) const INITIAL_STEPPER_VALUE: f64 = 3.0;
pub(super) const STEPPER_MIN: f64 = 0.0;
pub(super) const STEPPER_MAX: f64 = 10.0;
pub(super) const STEPPER_STEP: f64 = 1.0;

const TIME_PRESETS: &[(&str, &str, CalendarTime)] = &[
    (
        "0800",
        "08:00",
        CalendarTime {
            hour: 8,
            minute: 0,
            second: 0,
        },
    ),
    (
        "1445",
        "14:45",
        CalendarTime {
            hour: 14,
            minute: 45,
            second: 0,
        },
    ),
    (
        "1800",
        "18:00",
        CalendarTime {
            hour: 18,
            minute: 0,
            second: 0,
        },
    ),
];

pub(super) fn format_time_hm(time: Option<CalendarTime>) -> String {
    match time {
        Some(t) => format!("{:02}:{:02}", t.hour, t.minute),
        None => "none".to_owned(),
    }
}

fn format_time_clock(time: Option<CalendarTime>, use_24h: bool) -> String {
    let Some(t) = time else {
        return "none".to_owned();
    };
    if use_24h {
        format!("{:02}:{:02}", t.hour, t.minute)
    } else {
        let suffix = if t.hour < 12 { "AM" } else { "PM" };
        let h12 = match t.hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{h12}:{:02} {suffix}", t.minute)
    }
}

#[component]
pub(super) fn TimePickerRow(
    time: LocalSignal<Option<CalendarTime>>,
    use_24h: LocalSignal<bool>,
    pseudo: Prop<bool>,
) -> impl View {
    let pseudo = pseudo.into_copy();

    let mut styled_row = Node::new()
        .test_id("ks-styled-time-controls")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(move || Some(copy("Standup time presets and format", pseudo.get()))),
        )
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(8.0),
        )
        .child(view! {
            Badge(
                test_id: "ks-styled-time-readout",
                label: move || format_time_clock(time.get(), use_24h.get()),
                subtle: true,
            )
        })
        .child(view! {
            Button(
                test_id: "ks-styled-time-24h-toggle",
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                on_press: move |()| use_24h.set(!use_24h.peek()),
            ) {
                Text(move || {
                    if use_24h.get() {
                        copy("24h", pseudo.get())
                    } else {
                        copy("12h", pseudo.get())
                    }
                })
            }
        });

    for &(slug, label, preset) in TIME_PRESETS {
        let tid = format!("ks-styled-time-preset-{slug}");
        styled_row = styled_row.child(view! {
            Button(
                test_id: tid,
                variant: move || {
                    if time.get() == Some(preset) {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    }
                },
                size: ButtonSize::Sm,
                on_press: move |()| time.set(Some(preset)),
            ) {
                Text(label)
            }
        });
    }

    view! {
        ComparisonRow(
            title: move || copy("10. TimePicker (NativeTimePicker vs. Styled Presets)", pseudo.get()),
            detail: move || {
                format!(
                    "08:00..=18:00 · {} · {}",
                    format_time_hm(time.get()),
                    if use_24h.get() { "24h" } else { "12h" },
                )
            },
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
                    NativeTimePicker(
                        test_id: "ks-native-time-picker",
                        value: move || time.get(),
                        min_time: MIN_TIME,
                        max_time: MAX_TIME,
                        step_seconds: 60,
                        use_24h: use_24h,
                        placeholder: "HH:MM",
                        accessibility_label: move || Some(copy("Daily standup time", pseudo.get())),
                        on_change: move |next: Option<CalendarTime>| time.set(next),
                        nv_style: TypedStyle::new().flex_shrink(0.0),
                    )
                    Badge(
                        test_id: "ks-native-time-readout",
                        label: move || format_time_hm(time.get()),
                        variant: BadgeVariant::Accent,
                        subtle: true,
                    )
                }
            }),
            styled_col: AnyView::new(styled_row),
        )
    }
}

#[component]
pub(super) fn StepperRow(
    value: LocalSignal<f64>,
    commits: LocalSignal<u32>,
    wraps: LocalSignal<bool>,
    pseudo: Prop<bool>,
) -> impl View {
    let pseudo = pseudo.into_copy();

    let step_delta = move |delta: f64| {
        let cur = value.peek();
        let next = if delta < 0.0 {
            if cur <= STEPPER_MIN {
                if wraps.peek() {
                    STEPPER_MAX
                } else {
                    STEPPER_MIN
                }
            } else {
                (cur - STEPPER_STEP).max(STEPPER_MIN)
            }
        } else if cur >= STEPPER_MAX {
            if wraps.peek() {
                STEPPER_MIN
            } else {
                STEPPER_MAX
            }
        } else {
            (cur + STEPPER_STEP).min(STEPPER_MAX)
        };
        if (next - cur).abs() > f64::EPSILON {
            value.set(next);
            commits.set(commits.peek().saturating_add(1));
        }
    };

    view! {
        ComparisonRow(
            title: move || copy("11. Stepper (NativeStepper vs. Styled Buttons)", pseudo.get()),
            detail: move || {
                format!(
                    "0..=10 step 1 · value={} · commits={} · wraps={}",
                    value.get().round() as i64,
                    commits.get(),
                    if wraps.get() { "on" } else { "off" },
                )
            },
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
                    NativeStepper(
                        test_id: "ks-native-stepper",
                        value: value,
                        min: STEPPER_MIN,
                        max: STEPPER_MAX,
                        step: STEPPER_STEP,
                        wraps: wraps,
                        label: move || Some(copy("Retry count", pseudo.get())),
                        on_change: move |v: f64| value.set(v),
                        on_commit: move |v: f64| {
                            value.set(v);
                            commits.set(commits.peek().saturating_add(1));
                        },
                        nv_style: TypedStyle::new().flex_shrink(0.0),
                    )
                    Badge(
                        test_id: "ks-native-stepper-readout",
                        label: move || format!("{}", value.get().round() as i64),
                        variant: BadgeVariant::Accent,
                        subtle: true,
                    )
                }
            }),
            styled_col: AnyView::new(view! {
                Node(
                    test_id: "ks-styled-stepper-controls",
                    aria: AriaProps::new()
                        .role(AriaRole::Group)
                        .label(move || Some(copy("Styled retry count controls", pseudo.get()))),
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                ) {
                    Button(
                        test_id: "ks-styled-stepper-dec",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        disabled: move || !wraps.get() && value.get() <= STEPPER_MIN,
                        on_press: move |()| step_delta(-1.0),
                    ) {
                        Text("\u{2212}")
                    }
                    Badge(
                        test_id: "ks-styled-stepper-readout",
                        label: move || format!("{} / 10", value.get().round() as i64),
                        subtle: true,
                    )
                    Button(
                        test_id: "ks-styled-stepper-inc",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        disabled: move || !wraps.get() && value.get() >= STEPPER_MAX,
                        on_press: move |()| step_delta(1.0),
                    ) {
                        Text("+")
                    }
                    Button(
                        test_id: "ks-styled-stepper-wraps-toggle",
                        variant: move || {
                            if wraps.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| wraps.set(!wraps.peek()),
                    ) {
                        Text(move || {
                            if wraps.get() {
                                copy("Wraps: On", pseudo.get())
                            } else {
                                copy("Wraps: Off", pseudo.get())
                            }
                        })
                    }
                }
            }),
        )
    }
}
