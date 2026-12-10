//! Interactive playgrounds for `color-picker`, `date-picker`, and `time-picker`.

use nativeview_abi::ColorRgba;
use nativeview_i18n::{CalendarDate, CalendarTime};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, NativeColorPicker, NativeDatePicker,
    NativeTimePicker, use_theme,
};
use nativeview_view::{AnyView, View, component, view};

use super::{card_style, demo_root, header_row_style, muted_text_style, row_wrap_style};

const INITIAL_COLOR: ColorRgba = ColorRgba::rgb(0x25, 0x63, 0xEB);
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

fn format_hex(c: ColorRgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

fn format_date(date: Option<CalendarDate>) -> String {
    match date {
        Some(d) => format!("{:04}-{:02}-{:02}", d.year, d.month, d.day),
        None => "none".to_owned(),
    }
}

fn format_time(time: Option<CalendarTime>, use_24h: bool) -> String {
    match time {
        Some(t) if use_24h => format!("{:02}:{:02} (24h)", t.hour, t.minute),
        Some(t) => {
            let (hour12, suffix) = match t.hour {
                0 => (12, "AM"),
                1..=11 => (t.hour, "AM"),
                12 => (12, "PM"),
                h => (h - 12, "PM"),
            };
            format!("{hour12:02}:{:02} {suffix} (12h)", t.minute)
        }
        None => "none".to_owned(),
    }
}

// ---------------------------------------------------------------------------
// 9. module-color-picker
// ---------------------------------------------------------------------------

pub const MODULE_COLOR_PICKER_SOURCE: &str = r#"use nativeview_abi::ColorRgba;
use nativeview_reactive::LocalSignal;
use nativeview_ui::NativeColorPicker;
use nativeview_view::{component, view, View};

#[component]
pub fn ColorPickerDemo() -> impl View {
    let accent = LocalSignal::new(ColorRgba::rgb(0x25, 0x63, 0xEB));

    view! {
        NativeColorPicker(
            value: accent,
            accessibility_label: "Accent color",
            on_change: move |c: ColorRgba| accent.set(c),
        )
    }
}"#;

#[component]
pub fn ModuleColorPickerDemo() -> impl View {
    let color = LocalSignal::new(INITIAL_COLOR);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-color-readout",
                label: move || {
                    let c = color.get();
                    format!("{} · rgb({}, {}, {})", format_hex(c), c.r, c.g, c.b)
                },
                variant: BadgeVariant::Accent,
            )
            Node(style: TypedStyle::row().gap(6.0)) {
                Button(
                    test_id: "pg-mod-color-blue",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| color.set(ColorRgba::rgb(0x25, 0x63, 0xEB)),
                ) { Text("Blue") }
                Button(
                    test_id: "pg-mod-color-emerald",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| color.set(ColorRgba::rgb(0x10, 0xB9, 0x81)),
                ) { Text("Emerald") }
                Button(
                    test_id: "pg-mod-color-rose",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| color.set(ColorRgba::rgb(0xF4, 0x3F, 0x5E)),
                ) { Text("Rose") }
            }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            Node(style: row_wrap_style()) {
                NativeColorPicker(
                    test_id: "pg-mod-color-input",
                    value: color,
                    accessibility_label: "Accent color",
                    on_change: move |c: ColorRgba| color.set(c),
                    on_commit: move |c: ColorRgba| color.set(c),
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                )
                Node(
                    test_id: "pg-mod-color-swatch",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_px(72.0)
                            .height_px(32.0)
                            .radius(6.0)
                            .bg(color.get())
                            .border(1.0, theme.border.default)
                    },
                ) {}
                Text(
                    move || format_hex(color.get()),
                    style: move || {
                        TypedStyle::new()
                            .font_size(13.0)
                            .font_weight(600)
                            .color(use_theme().text.primary)
                    },
                )
            }
        }
    });

    demo_root("pg-mod-color-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 10. module-date-picker
// ---------------------------------------------------------------------------

pub const MODULE_DATE_PICKER_SOURCE: &str = r#"use nativeview_i18n::CalendarDate;
use nativeview_reactive::LocalSignal;
use nativeview_ui::NativeDatePicker;
use nativeview_view::{component, view, View};

#[component]
pub fn DatePickerDemo() -> impl View {
    let date = LocalSignal::new(Some(CalendarDate { year: 2026, month: 6, day: 15 }));

    view! {
        NativeDatePicker(
            value: move || date.get(),
            placeholder: "YYYY-MM-DD",
            on_change: move |next: Option<CalendarDate>| date.set(next),
        )
    }
}"#;

#[component]
pub fn ModuleDatePickerDemo() -> impl View {
    let date = LocalSignal::new(Some(INITIAL_DATE));

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-date-readout",
                label: move || format!("ISO-8601: {}", format_date(date.get())),
                variant: BadgeVariant::Accent,
            )
            Node(style: TypedStyle::row().gap(6.0)) {
                Button(
                    test_id: "pg-mod-date-q1",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| date.set(Some(CalendarDate { year: 2026, month: 3, day: 31 })),
                ) { Text("Q1 End") }
                Button(
                    test_id: "pg-mod-date-clear",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| date.set(None),
                ) { Text("Clear") }
            }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            NativeDatePicker(
                test_id: "pg-mod-date-input",
                value: move || date.get(),
                min_date: MIN_DATE,
                max_date: MAX_DATE,
                placeholder: "YYYY-MM-DD",
                accessibility_label: "Release target date",
                on_change: move |next: Option<CalendarDate>| date.set(next),
                nv_style: TypedStyle::new().width_pct(100.0),
            )
            Text("Bounded to 2026-01-01..=2026-12-31.", style: muted_text_style)
        }
    });

    demo_root("pg-mod-date-root", vec![header, body])
}

// ---------------------------------------------------------------------------
// 11. module-time-picker
// ---------------------------------------------------------------------------

pub const MODULE_TIME_PICKER_SOURCE: &str = r#"use nativeview_i18n::CalendarTime;
use nativeview_reactive::LocalSignal;
use nativeview_ui::NativeTimePicker;
use nativeview_view::{component, view, View};

#[component]
pub fn TimePickerDemo() -> impl View {
    let time = LocalSignal::new(Some(CalendarTime { hour: 9, minute: 30, second: 0 }));
    let use_24h = LocalSignal::new(false);

    view! {
        NativeTimePicker(
            value: move || time.get(),
            use_24h: use_24h,
            step_seconds: 60,
            on_change: move |next: Option<CalendarTime>| time.set(next),
        )
    }
}"#;

#[component]
pub fn ModuleTimePickerDemo() -> impl View {
    let time = LocalSignal::new(Some(INITIAL_TIME));
    let use_24h = LocalSignal::new(false);

    let header = AnyView::new(view! {
        Node(style: header_row_style()) {
            Badge(
                test_id: "pg-mod-time-readout",
                label: move || format_time(time.get(), use_24h.get()),
                variant: BadgeVariant::Accent,
            )
            Node(style: TypedStyle::row().gap(6.0)) {
                Button(
                    test_id: "pg-mod-time-24h",
                    variant: move || if use_24h.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| use_24h.set(!use_24h.peek()),
                ) {
                    Text(move || if use_24h.get() { "Clock: 24h" } else { "Clock: 12h" })
                }
                Button(
                    test_id: "pg-mod-time-afternoon",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| time.set(Some(CalendarTime { hour: 15, minute: 45, second: 0 })),
                ) { Text("15:45") }
            }
        }
    });

    let body = AnyView::new(view! {
        Node(style: card_style) {
            Node(style: row_wrap_style()) {
                NativeTimePicker(
                    test_id: "pg-mod-time-input",
                    value: move || time.get(),
                    min_time: MIN_TIME,
                    max_time: MAX_TIME,
                    step_seconds: 60,
                    use_24h: use_24h,
                    placeholder: "HH:MM",
                    accessibility_label: "Daily standup time",
                    on_change: move |next: Option<CalendarTime>| time.set(next),
                    nv_style: TypedStyle::new().flex_shrink(0.0),
                )
                Text("Bounded to business hours 08:00..=18:00.", style: muted_text_style)
            }
        }
    });

    demo_root("pg-mod-time-root", vec![header, body])
}
