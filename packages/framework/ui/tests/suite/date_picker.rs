//! Deep edge-case state machine and `HeadlessBackend` E2E tests for locale-aware
//! `DatePicker`, `DateRangePicker`, `CalendarMonthGrid`, `DateSegmentInput`, and `TimeOfDay`.

use crate::common;

use common::UiHarness;
use nativeview_i18n::{CalendarDate, DateStyle, LocaleId, NameWidth, Weekday};
use nativeview_reactive::LocalSignal;
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, Text, View};

fn d(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::new(year, month, day).expect("valid test date")
}

fn loc(tag: &str) -> LocaleId {
    LocaleId::parse(tag).expect("valid locale")
}

#[test]
fn civil_date_leap_years_century_rules_and_clamping() {
    assert!(CalendarDate::new(2024, 2, 29).is_ok());
    assert!(CalendarDate::new(2025, 2, 29).is_err());
    assert!(CalendarDate::new(2000, 2, 29).is_ok());
    assert!(CalendarDate::new(1900, 2, 29).is_err());

    assert_eq!(days_in_month(2024, 2), 29);
    assert_eq!(days_in_month(2025, 2), 28);
    assert_eq!(days_in_month(2000, 2), 29);
    assert_eq!(days_in_month(1900, 2), 28);

    assert_eq!(add_months_clamped(d(2024, 1, 31), 1), d(2024, 2, 29));
    assert_eq!(add_months_clamped(d(2025, 1, 31), 1), d(2025, 2, 28));
    assert_eq!(add_years_clamped(d(2024, 2, 29), 1), d(2025, 2, 28));
    assert_eq!(add_years_clamped(d(2024, 2, 29), 4), d(2028, 2, 29));
    assert_eq!(add_years_clamped(d(2000, 2, 29), -100), d(1900, 2, 28));
    assert_eq!(add_months_clamped(d(2024, 1, 15), -1), d(2023, 12, 15));
    assert_eq!(add_months_clamped(d(2024, 12, 31), 1), d(2025, 1, 31));

    let mut cur = d(1900, 2, 27);
    let expected_1900 = [d(1900, 2, 27), d(1900, 2, 28), d(1900, 3, 1)];
    for exp in expected_1900 {
        assert_eq!(cur, exp);
        assert_eq!(civil_from_days(days_from_civil(cur)), cur);
        cur = add_days(cur, 1);
    }
    assert_eq!(add_days(d(2024, 2, 28), 1), d(2024, 2, 29));
    assert_eq!(add_days(d(2024, 2, 29), 1), d(2024, 3, 1));
    assert_eq!(add_days(d(2024, 3, 10), 1), d(2024, 3, 11));
    assert_eq!(add_days(d(2024, 11, 3), 1), d(2024, 11, 4));
}

#[test]
fn calendar_grid_respects_cldr_first_day_of_week_and_localized_labels() {
    let today = d(2024, 2, 15);
    let constraints = DateConstraints::default();

    let us = CalendarMonthGrid::build(
        2024,
        2,
        &loc("en-US"),
        Some(today),
        today,
        Some(today),
        None,
        &constraints,
    );
    assert_eq!(us.first_day_of_week, Weekday::Sunday);
    assert_eq!(us.cells.len(), 42);
    assert_eq!(us.cells[0].date, d(2024, 1, 28));
    assert!(!us.cells[0].in_current_month);
    assert_eq!(us.cells[4].date, d(2024, 2, 1));
    assert!(us.cells[4].in_current_month);
    assert_eq!(us.cells[4 + 28].date, d(2024, 2, 29));
    assert_eq!(us.cells[4 + 29].date, d(2024, 3, 1));
    assert!(!us.cells[4 + 29].in_current_month);
    assert_eq!(us.month_title(NameWidth::Wide), "February 2024");
    assert_eq!(us.weekday_labels(NameWidth::Abbreviated)[0], "Sun");
    assert_eq!(us.weekday_labels(NameWidth::Abbreviated)[6], "Sat");

    let de = CalendarMonthGrid::build(
        2024,
        2,
        &loc("de-DE"),
        Some(today),
        today,
        None,
        None,
        &constraints,
    );
    assert_eq!(de.first_day_of_week, Weekday::Monday);
    assert_eq!(de.cells[0].date, d(2024, 1, 29));
    assert_eq!(de.cells[3].date, d(2024, 2, 1));
    assert_eq!(de.month_title(NameWidth::Wide), "Februar 2024");
    assert_eq!(de.weekday_labels(NameWidth::Abbreviated)[0], "Mo.");
    assert_eq!(de.weekday_labels(NameWidth::Abbreviated)[6], "So.");

    let ar = CalendarMonthGrid::build(
        2024,
        2,
        &loc("ar-EG"),
        Some(today),
        today,
        None,
        None,
        &constraints,
    );
    assert_eq!(ar.first_day_of_week, Weekday::Saturday);
    assert_eq!(ar.cells[0].date, d(2024, 1, 27));
    assert_eq!(ar.cells[5].date, d(2024, 2, 1));
    assert_eq!(ar.month_title(NameWidth::Wide), "فبراير 2024");
    assert_eq!(ar.weekday_labels(NameWidth::Abbreviated)[0], "السبت");

    let ja = CalendarMonthGrid::build(
        2024,
        2,
        &loc("ja-JP"),
        Some(today),
        today,
        None,
        None,
        &constraints,
    );
    assert_eq!(ja.first_day_of_week, Weekday::Sunday);
    assert_eq!(ja.month_title(NameWidth::Wide), "2024年 2月");
}

#[test]
fn segment_order_and_keyboard_typing_with_leap_year_clamping() {
    assert_eq!(
        DateSegmentOrder::from_locale(&loc("en-US")),
        DateSegmentOrder::Mdy
    );
    assert_eq!(
        DateSegmentOrder::placeholder_for(&loc("en-US")),
        "MM/DD/YYYY"
    );

    for tag in ["de-DE", "fr-FR", "en-GB", "es", "it", "pt", "pl", "ru"] {
        assert_eq!(
            DateSegmentOrder::from_locale(&loc(tag)),
            DateSegmentOrder::Dmy,
            "expected Dmy for {tag}"
        );
    }
    assert_eq!(
        DateSegmentOrder::placeholder_for(&loc("de-DE")),
        "DD.MM.YYYY"
    );
    assert_eq!(
        DateSegmentOrder::placeholder_for(&loc("fr-FR")),
        "DD/MM/YYYY"
    );

    for tag in ["ja-JP", "zh-CN", "ko-KR", "sv-SE"] {
        assert_eq!(
            DateSegmentOrder::from_locale(&loc(tag)),
            DateSegmentOrder::Ymd,
            "expected Ymd for {tag}"
        );
    }
    assert_eq!(
        DateSegmentOrder::placeholder_for(&loc("ja-JP")),
        "YYYY-MM-DD"
    );
    assert_eq!(
        DateSegmentOrder::placeholder_for(&loc("sv-SE")),
        "YYYY-MM-DD"
    );

    let mut us = DateSegmentInput::new(loc("en-US"));
    assert_eq!(us.active_segment(), DateSegment::Month);
    for ch in ["0", "2", "2", "9", "2", "0", "2", "4"] {
        us.handle_key(ch, false);
    }
    assert_eq!(us.date(), Some(d(2024, 2, 29)));
    assert_eq!(us.formatted_value(), "02/29/2024");
    assert_eq!(us.active_segment(), DateSegment::Year);
    us.handle_key("ArrowUp", false);
    assert_eq!(us.date(), Some(d(2025, 2, 28)));
    assert_eq!(us.formatted_value(), "02/28/2025");

    let mut de_1900 = DateSegmentInput::new(loc("de-DE"));
    for ch in ["2", "9", "0", "2", "1", "9", "0", "0"] {
        de_1900.handle_key(ch, false);
    }
    assert_eq!(de_1900.date(), Some(d(1900, 2, 28)));
    assert_eq!(de_1900.formatted_value(), "28.02.1900");

    let mut de_2000 = DateSegmentInput::new(loc("de-DE"));
    for ch in ["2", "9", "0", "2", "2", "0", "0", "0"] {
        de_2000.handle_key(ch, false);
    }
    assert_eq!(de_2000.date(), Some(d(2000, 2, 29)));
    assert_eq!(de_2000.formatted_value(), "29.02.2000");

    let mut ja = DateSegmentInput::new(loc("ja-JP"));
    for ch in ["2", "0", "2", "5", "0", "2", "2", "9"] {
        ja.handle_key(ch, false);
    }
    assert_eq!(ja.date(), Some(d(2025, 2, 28)));
    assert_eq!(ja.formatted_value(), "2025-02-28");

    let mut nav = DateSegmentInput::new(loc("en-US")).with_date(Some(d(2024, 3, 31)));
    assert_eq!(nav.handle_key("Tab", true), SegmentKeyOutcome::FocusExitPrev);
    assert_eq!(
        nav.handle_key("ArrowDown", false),
        SegmentKeyOutcome::ValueUpdated(Some(d(2024, 2, 29)))
    );
    assert_eq!(
        nav.handle_key("Tab", false),
        SegmentKeyOutcome::SegmentMoved(DateSegment::Day)
    );
    assert_eq!(
        nav.handle_key("Tab", false),
        SegmentKeyOutcome::SegmentMoved(DateSegment::Year)
    );
    assert_eq!(
        nav.handle_key("Tab", false),
        SegmentKeyOutcome::FocusExitNext
    );
    assert_eq!(
        nav.handle_key("Backspace", false),
        SegmentKeyOutcome::ValueUpdated(None)
    );
    assert_eq!(nav.formatted_value(), "02/29/YYYY");
}

#[test]
fn keyboard_grid_navigation_crosses_boundaries_skips_disabled_and_clamps_bounds() {
    let mut state = DatePickerState::new(loc("de-DE"), d(2024, 2, 29))
        .with_min_date(d(2024, 2, 1))
        .with_max_date(d(2025, 3, 10))
        .with_disabled_predicate(|date| {
            matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday)
        })
        .with_open(true);

    assert_eq!(
        state.handle_grid_key("ArrowRight", false),
        DatePickerAction::Focused(d(2024, 3, 1))
    );
    assert_eq!((state.view_year(), state.view_month()), (2024, 3));
    assert_eq!(
        state.handle_grid_key("ArrowRight", false),
        DatePickerAction::Focused(d(2024, 3, 4))
    );
    assert_eq!(
        state.handle_grid_key("ArrowLeft", false),
        DatePickerAction::Focused(d(2024, 3, 1))
    );
    assert_eq!(
        state.handle_grid_key("Home", false),
        DatePickerAction::Focused(d(2024, 2, 26))
    );
    assert_eq!(
        state.handle_grid_key("End", false),
        DatePickerAction::Focused(d(2024, 3, 1))
    );
    assert_eq!(
        state.handle_grid_key("ArrowLeft", false),
        DatePickerAction::Focused(d(2024, 2, 29))
    );
    assert_eq!(
        state.handle_grid_key("PageDown", true),
        DatePickerAction::Focused(d(2025, 2, 28))
    );
    assert_eq!(
        state.handle_grid_key("PageDown", false),
        DatePickerAction::Focused(d(2025, 3, 10))
    );
    assert_eq!(
        state.handle_grid_key("ArrowRight", false),
        DatePickerAction::None
    );
    assert_eq!(state.focused(), d(2025, 3, 10));
    assert_eq!(state.select_date(d(2024, 3, 2)), DatePickerAction::None);
    assert_eq!(state.selected(), None);
    assert_eq!(
        state.handle_grid_key("Enter", false),
        DatePickerAction::Selected(d(2025, 3, 10))
    );
    assert!(!state.is_open());
    state.open();
    assert_eq!(state.handle_grid_key("Escape", false), DatePickerAction::None);
    assert_eq!(state.close(), DatePickerAction::Closed);
    assert!(!state.is_open());
}

#[test]
fn date_range_reversed_normalization_hover_preview_and_keyboard_selection() {
    let norm = DateRange::new(d(2024, 3, 10), d(2024, 3, 2));
    assert_eq!(norm.start, d(2024, 3, 2));
    assert_eq!(norm.end, d(2024, 3, 10));
    assert_eq!(norm.len_days(), 9);
    assert!(norm.contains(d(2024, 3, 5)));
    assert!(!norm.contains(d(2024, 3, 11)));

    let mut range = DateRangePickerState::new(loc("en-US"), d(2024, 3, 15)).with_open(true);
    assert_eq!(
        range.select_date(d(2024, 3, 15)),
        DateRangeAction::AnchorSet(d(2024, 3, 15))
    );
    assert!(range.is_open());
    assert_eq!(range.selected(), None);

    assert_eq!(
        range.hover_date(Some(d(2024, 3, 10))),
        DateRangeAction::Hovered(Some(d(2024, 3, 10)))
    );
    assert_eq!(
        range.preview_range(),
        Some(DateRange::new(d(2024, 3, 10), d(2024, 3, 15)))
    );
    let grid = range.grid();
    let cell_10 = grid.cells.iter().find(|c| c.date == d(2024, 3, 10)).unwrap();
    let cell_12 = grid.cells.iter().find(|c| c.date == d(2024, 3, 12)).unwrap();
    let cell_15 = grid.cells.iter().find(|c| c.date == d(2024, 3, 15)).unwrap();
    assert!(cell_10.is_range_start && cell_10.is_in_range && cell_10.is_selected);
    assert!(cell_12.is_in_range && !cell_12.is_range_start && !cell_12.is_range_end);
    assert!(cell_15.is_range_end && cell_15.is_in_range && cell_15.is_selected);

    assert_eq!(
        range.select_date(d(2024, 3, 10)),
        DateRangeAction::Selected(DateRange {
            start: d(2024, 3, 10),
            end: d(2024, 3, 15),
        })
    );
    assert!(!range.is_open());
    assert_eq!(range.anchor(), None);
    let expected_short = format!(
        "{} – {}",
        nativeview_i18n::format_date(&loc("en-US"), d(2024, 3, 10), DateStyle::Short),
        nativeview_i18n::format_date(&loc("en-US"), d(2024, 3, 15), DateStyle::Short),
    );
    assert_eq!(
        range.formatted_selected(DateStyle::Short).as_deref(),
        Some(expected_short.as_str())
    );
    assert_eq!(
        range.formatted_selected(DateStyle::Medium).as_deref(),
        Some("Mar 10, 2024 – Mar 15, 2024")
    );

    range.open();
    assert_eq!(
        range.handle_grid_key("Enter", false),
        DateRangeAction::AnchorSet(d(2024, 3, 10))
    );
    assert_eq!(
        range.handle_grid_key("ArrowRight", false),
        DateRangeAction::Focused(d(2024, 3, 11))
    );
    assert_eq!(
        range.preview_range(),
        Some(DateRange::new(d(2024, 3, 10), d(2024, 3, 11)))
    );
    assert_eq!(
        range.handle_grid_key("Escape", false),
        DateRangeAction::None
    );
    assert_eq!(range.close(), DateRangeAction::Closed);
    assert_eq!(range.anchor(), None);
    assert_eq!(
        range.selected(),
        Some(DateRange::new(d(2024, 3, 10), d(2024, 3, 15)))
    );

    let mut seg_range = DateRangePickerState::new(loc("sv-SE"), d(2024, 6, 1));
    for ch in ["2", "0", "2", "4", "0", "6", "2", "0"] {
        seg_range.handle_segment_key(RangeEndpoint::Start, ch, false);
    }
    let mut last = DateRangeAction::None;
    for ch in ["2", "0", "2", "4", "0", "6", "0", "5"] {
        last = seg_range.handle_segment_key(RangeEndpoint::End, ch, false);
    }
    assert_eq!(
        last,
        DateRangeAction::Selected(DateRange::new(d(2024, 6, 5), d(2024, 6, 20)))
    );
}

#[test]
fn time_of_day_locale_12h_vs_24h_and_wrapping() {
    assert!(TimeOfDay::new(24, 0, 0).is_none());
    assert!(TimeOfDay::new(12, 60, 0).is_none());
    assert!(TimeOfDay::new(12, 0, 60).is_none());

    let midnight = TimeOfDay::new(0, 5, 9).unwrap();
    let afternoon = TimeOfDay::new(14, 30, 5).unwrap();
    let noon = TimeOfDay::new(12, 0, 0).unwrap();

    assert_eq!(HourCycle::from_locale(&loc("en-US")), HourCycle::H12);
    assert_eq!(HourCycle::from_locale(&loc("de-DE")), HourCycle::H24);
    assert_eq!(HourCycle::from_locale(&loc("ja-JP")), HourCycle::H24);

    assert_eq!(midnight.format_for_locale(&loc("en-US"), false), "12:05 AM");
    assert_eq!(noon.format_for_locale(&loc("en-US"), false), "12:00 PM");
    assert_eq!(
        afternoon.format_for_locale(&loc("en-US"), true),
        "2:30:05 PM"
    );
    assert_eq!(afternoon.format_for_locale(&loc("de-DE"), false), "14:30");
    assert_eq!(afternoon.format_for_locale(&loc("ja-JP"), true), "14:30:05");

    assert_eq!(
        midnight.add_minutes(-10),
        TimeOfDay::new(23, 55, 9).unwrap()
    );
    let mut toggled = afternoon;
    toggled.toggle_meridiem();
    assert_eq!(toggled, TimeOfDay::new(2, 30, 5).unwrap());
}

#[component]
fn DatePickerE2eApp() -> impl View {
    let single_val = LocalSignal::new(Option::<CalendarDate>::None);
    let range_val = LocalSignal::new(Option::<DateRange>::None);
    let no_weekends = DisabledDatePredicate::new(|date| {
        matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday)
    });
    let vp = Viewport::new(800.0, 600.0);
    let bottom_right_anchor = Rect::new(620.0, 520.0, 160.0, 38.0);

    let out_single = Text(move || {
        single_val
            .get()
            .map(|dt| format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day))
            .unwrap_or_default()
    })
    .test_id("out-single");
    let out_range = Text(move || {
        range_val
            .get()
            .map(|r| {
                format!(
                    "{:04}-{:02}-{:02}..{:04}-{:02}-{:02}",
                    r.start.year, r.start.month, r.start.day, r.end.year, r.end.month, r.end.day
                )
            })
            .unwrap_or_default()
    })
    .test_id("out-range");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col(padding: 12.0, gap: 12.0) {
                {out_single}
                {out_range}
                DatePicker(
                    test_id: "dp",
                    label: "Termin",
                    locale: loc("de-DE"),
                    today: d(2024, 2, 29),
                    min_date: d(2024, 2, 1),
                    max_date: d(2024, 3, 31),
                    disabled_dates: no_weekends,
                    anchor_rect: bottom_right_anchor,
                    overlay_size: Size::new(300.0, 320.0),
                    viewport: vp,
                    on_change: move |v: Option<CalendarDate>| single_val.set(v),
                )
                DateRangePicker(
                    test_id: "drp",
                    label: "الفترة",
                    locale: loc("ar-EG"),
                    today: d(2024, 2, 15),
                    on_change: move |v: Option<DateRange>| range_val.set(v),
                )
            }
        }
    }
}

#[test]
fn headless_e2e_date_picker_aria_locale_collision_flip_and_range_selection() {
    let mut h = UiHarness::new(|| DatePickerE2eApp::builder().build());

    let trigger = h.find("dp-trigger");
    assert_eq!(h.raw_str(trigger, "ariaExpanded"), Some("false"));
    assert_eq!(h.raw_str(trigger, "ariaControls"), Some("dp-dialog"));
    assert_eq!(h.text_of("dp-value"), "DD.MM.YYYY");
    assert!(h.maybe_find("dp-dialog").is_none());

    h.press("dp-trigger");
    let dialog = h.find("dp-dialog");
    assert_eq!(h.raw_str(dialog, "accessibilityRole"), Some("dialog"));
    assert_eq!(h.raw_str(dialog, "data-placement"), Some("top-end"));
    assert_eq!(h.raw_str(dialog, "data-flipped"), Some("true"));
    assert_eq!(h.text_of("dp-month-label"), "Februar 2024");
    assert_eq!(h.text_of("dp-weekday-0"), "Mo.");
    assert_eq!(h.text_of("dp-weekday-6"), "So.");

    let grid = h.find("dp-grid");
    assert_eq!(h.raw_str(grid, "accessibilityRole"), Some("grid"));
    assert_eq!(h.raw_str(grid, "ariaLabelledBy"), Some("dp-month-label"));

    let leap = h.find("dp-cell-2024-02-29");
    assert_eq!(h.raw_str(leap, "accessibilityRole"), Some("gridcell"));
    assert_eq!(h.raw_str(leap, "ariaDisabled"), Some("false"));
    assert_eq!(h.raw_str(leap, "data-today"), Some("true"));
    assert_eq!(h.raw_str(leap, "data-focused"), Some("true"));

    let sat = h.find("dp-cell-2024-03-02");
    assert_eq!(h.raw_str(sat, "ariaDisabled"), Some("true"));
    assert_eq!(h.raw_bool(sat, "disabled"), Some(true));

    h.press("dp-cell-2024-03-02");
    assert_eq!(h.text_of("out-single"), "");
    assert!(h.maybe_find("dp-dialog").is_some());

    h.keydown("dp-grid", "ArrowRight", false);
    h.keydown("dp-grid", "ArrowRight", false);
    assert_eq!(h.text_of("dp-month-label"), "März 2024");
    assert_eq!(
        h.raw_str(h.find("dp-cell-2024-03-04"), "data-focused"),
        Some("true")
    );
    h.keydown("dp-grid", "Enter", false);
    assert_eq!(h.text_of("out-single"), "2024-03-04");
    assert!(h.maybe_find("dp-dialog").is_none());

    h.press("dp-trigger");
    assert_eq!(
        h.raw_str(h.find("dp-cell-2024-03-04"), "ariaSelected"),
        Some("true")
    );
    h.press("dp-prev-month");
    assert_eq!(h.text_of("dp-month-label"), "Februar 2024");
    h.keydown("dp-grid", "Escape", false);
    assert!(h.maybe_find("dp-dialog").is_none());

    h.press("drp-trigger");
    assert_eq!(h.text_of("drp-month-label"), "فبراير 2024");
    assert_eq!(h.text_of("drp-weekday-0"), "السبت");

    h.press("drp-cell-2024-02-20");
    assert!(h.maybe_find("drp-dialog").is_some());
    assert_eq!(
        h.raw_str(h.find("drp-cell-2024-02-20"), "data-range-start"),
        Some("true")
    );

    h.press("drp-cell-2024-02-12");
    assert_eq!(h.text_of("out-range"), "2024-02-12..2024-02-20");
    assert!(h.maybe_find("drp-dialog").is_none());

    h.press("drp-trigger");
    assert_eq!(
        h.raw_str(h.find("drp-cell-2024-02-12"), "ariaSelected"),
        Some("true")
    );
    assert_eq!(
        h.raw_str(h.find("drp-cell-2024-02-12"), "data-range-start"),
        Some("true")
    );
    assert_eq!(
        h.raw_str(h.find("drp-cell-2024-02-16"), "data-in-range"),
        Some("true")
    );
    assert_eq!(
        h.raw_str(h.find("drp-cell-2024-02-20"), "ariaSelected"),
        Some("true")
    );
    assert_eq!(
        h.raw_str(h.find("drp-cell-2024-02-20"), "data-range-end"),
        Some("true")
    );
}
