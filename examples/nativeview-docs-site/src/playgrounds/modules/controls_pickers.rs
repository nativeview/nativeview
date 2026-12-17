//! Interactive playgrounds for `color-picker`, `date-picker`, and `time-picker`.

use nativeview_abi::ColorRgba;
use nativeview_i18n::{CalendarDate, CalendarTime};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_docs::{DemoPanel, DemoStat, demo_action, demo_choice};
use nativeview_ui::{NativeColorPicker, NativeDatePicker, NativeTimePicker, use_theme};
use nativeview_view::{View, component, view};

use super::row_wrap_style;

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
        Some(t) if use_24h => format!("{:02}:{:02}", t.hour, t.minute),
        Some(t) => {
            let (hour12, suffix) = match t.hour {
                0 => (12, "AM"),
                1..=11 => (t.hour, "AM"),
                12 => (12, "PM"),
                h => (h - 12, "PM"),
            };
            format!("{hour12}:{:02} {suffix}", t.minute)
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

    let picker = view! {
        Node(style: row_wrap_style()) {
            NativeColorPicker(
                test_id: "pg-mod-color-input",
                value: color,
                accessibility_label: "Accent color",
                on_change: move |c: ColorRgba| color.set(c),
                on_commit: move |c: ColorRgba| color.set(c),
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
        }
    };

    DemoPanel::new("pg-mod-color-root")
        .control(demo_action("pg-mod-color-blue", "Blue", move || color.set(ColorRgba::rgb(0x25, 0x63, 0xEB))))
        .control(demo_action("pg-mod-color-emerald", "Emerald", move || color.set(ColorRgba::rgb(0x10, 0xB9, 0x81))))
        .control(demo_action("pg-mod-color-rose", "Rose", move || color.set(ColorRgba::rgb(0xF4, 0x3F, 0x5E))))
        .demo(picker)
        .stat(DemoStat::new("pg-mod-color-readout", "Hex", move || format_hex(color.get())))
        .stat(DemoStat::new("pg-mod-color-rgb", "RGB", move || {
            let c = color.get();
            format!("{}, {}, {}", c.r, c.g, c.b)
        }))
        .build()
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

    let picker = view! {
        NativeDatePicker(
            test_id: "pg-mod-date-input",
            value: move || date.get(),
            min_date: MIN_DATE,
            max_date: MAX_DATE,
            placeholder: "YYYY-MM-DD",
            accessibility_label: "Release target date",
            on_change: move |next: Option<CalendarDate>| date.set(next),
        )
    };

    DemoPanel::new("pg-mod-date-root")
        .control(demo_action("pg-mod-date-q1", "Q1 end", move || date.set(Some(CalendarDate { year: 2026, month: 3, day: 31 }))))
        .control(demo_action("pg-mod-date-clear", "Clear", move || date.set(None)))
        .demo(picker)
        .stat(DemoStat::new("pg-mod-date-readout", "ISO-8601", move || format_date(date.get())))
        .stat(DemoStat::new("pg-mod-date-range", "Range", || "2026-01-01 – 2026-12-31".to_owned()))
        .build()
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

    let picker = view! {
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
        )
    };

    DemoPanel::new("pg-mod-time-root")
        .control(demo_choice(
            "pg-mod-time-clock",
            "Clock",
            &[(false, "12h", "12-hour"), (true, "24h", "24-hour")],
            move || use_24h.get(),
            move |v| use_24h.set(v),
        ))
        .control(demo_action("pg-mod-time-afternoon", "15:45", move || {
            time.set(Some(CalendarTime { hour: 15, minute: 45, second: 0 }));
        }))
        .demo(picker)
        .stat(DemoStat::new("pg-mod-time-readout", "Time", move || format_time(time.get(), use_24h.get())))
        .stat(DemoStat::new("pg-mod-time-range", "Range", || "08:00 – 18:00".to_owned()))
        .build()
}
