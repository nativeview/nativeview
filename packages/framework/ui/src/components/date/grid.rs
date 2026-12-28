//! Shared calendar grid (`CalendarMonthGrid`, `CalendarCell`), date bounds/predicate
//! [`DateConstraints`] / [`DisabledDatePredicate`], and keyboard grid navigation with
//! disabled-date skipping.

use std::fmt;
use std::sync::Arc;

use nativeview_i18n::{
    CalendarDate, LocaleId, NameWidth, Weekday, month_name, ordered_weekdays, weekday_name,
};

use crate::components::date_picker_input::{DateRange, add_days};
#[cfg(feature = "overlays")]
use crate::components::date_picker_input::{
    add_months_clamped, add_years_clamped, end_of_week, start_of_week,
};

#[cfg(feature = "overlays")]
const MAX_DISABLED_SCAN_DAYS: i64 = 366;

/// Shared, `PartialEq`-compatible custom disabled-date predicate for calendar pickers.
#[derive(Clone)]
pub struct DisabledDatePredicate(Arc<dyn Fn(CalendarDate) -> bool + Send + Sync>);

impl DisabledDatePredicate {
    /// Wraps `pred` in a cheaply cloneable, `PartialEq`-compatible predicate handle.
    pub fn new(pred: impl Fn(CalendarDate) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(pred))
    }

    /// Returns `true` when `date` is disabled by this predicate.
    #[inline]
    pub fn is_disabled(&self, date: CalendarDate) -> bool {
        (self.0)(date)
    }
}

impl fmt::Debug for DisabledDatePredicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DisabledDatePredicate(..)")
    }
}

impl PartialEq for DisabledDatePredicate {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Date bounds (`min_date` / `max_date`) and optional custom disabled-date predicate.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DateConstraints {
    /// Inclusive lower selectable date bound, if any.
    pub min_date: Option<CalendarDate>,
    /// Inclusive upper selectable date bound, if any.
    pub max_date: Option<CalendarDate>,
    /// Optional custom predicate disabling individual dates.
    pub disabled_predicate: Option<DisabledDatePredicate>,
}

impl DateConstraints {
    /// Replaces `min_date` / `max_date` (keeping `disabled_predicate`); returns `true` when the
    /// bounds changed so the caller reconciles focus and selection.
    #[inline]
    pub fn set_bounds(
        &mut self,
        min_date: Option<CalendarDate>,
        max_date: Option<CalendarDate>,
    ) -> bool {
        let changed = self.min_date != min_date || self.max_date != max_date;
        self.min_date = min_date;
        self.max_date = max_date;
        changed
    }

    /// Returns `true` when `date` falls outside `[min_date, max_date]`.
    #[inline]
    pub fn is_out_of_bounds(&self, date: CalendarDate) -> bool {
        self.min_date.is_some_and(|min| date < min) || self.max_date.is_some_and(|max| date > max)
    }

    /// Returns `true` when `date` is out of bounds or rejected by `disabled_predicate`.
    #[inline]
    pub fn is_disabled(&self, date: CalendarDate) -> bool {
        self.is_out_of_bounds(date)
            || self
                .disabled_predicate
                .as_ref()
                .is_some_and(|pred| pred.is_disabled(date))
    }

    /// Clamps `date` into `[min_date, max_date]` when bounds are configured.
    #[inline]
    pub fn clamp_bounds(&self, mut date: CalendarDate) -> CalendarDate {
        if let Some(min) = self.min_date
            && date < min
        {
            date = min;
        }
        if let Some(max) = self.max_date
            && date > max
        {
            date = max;
        }
        date
    }

    /// Scans from `start` in `step` increments (`+1` or `-1`) for the first enabled date
    /// within `[min_date, max_date]` up to `limit` steps.
    #[cfg(feature = "overlays")]
    pub(crate) fn find_enabled_step(
        &self,
        start: CalendarDate,
        step: i64,
        limit: i64,
    ) -> Option<CalendarDate> {
        let mut cur = start;
        for _ in 0..=limit {
            if let Some(min) = self.min_date
                && cur < min
            {
                if step < 0 {
                    return None;
                }
                cur = min;
                continue;
            }
            if let Some(max) = self.max_date
                && cur > max
            {
                if step > 0 {
                    return None;
                }
                cur = max;
                continue;
            }
            if !self.is_disabled(cur) {
                return Some(cur);
            }
            cur = add_days(cur, step);
        }
        None
    }

    /// Finds the nearest enabled date starting from `target`, preferring `preferred_dir`
    /// (`+1` or `-1`) before checking the opposite direction within bounds.
    #[cfg(feature = "overlays")]
    pub(crate) fn find_nearest_enabled(
        &self,
        target: CalendarDate,
        preferred_dir: i64,
    ) -> Option<CalendarDate> {
        let clamped = self.clamp_bounds(target);
        if !self.is_disabled(clamped) {
            return Some(clamped);
        }
        let step = if preferred_dir >= 0 { 1 } else { -1 };
        self.find_enabled_step(add_days(clamped, step), step, MAX_DISABLED_SCAN_DAYS)
            .or_else(|| {
                self.find_enabled_step(add_days(clamped, -step), -step, MAX_DISABLED_SCAN_DAYS)
            })
    }
}

/// One day cell inside a 6×7 [`CalendarMonthGrid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarCell {
    /// Civil calendar date represented by this cell.
    pub date: CalendarDate,
    /// `true` when `date` belongs to the currently viewed month.
    pub in_current_month: bool,
    /// `true` when `date` matches the highlighted "today" reference date.
    pub is_today: bool,
    /// `true` when this cell is selected (or is a range endpoint).
    pub is_selected: bool,
    /// `true` when this cell lies within the active date range or preview.
    pub is_in_range: bool,
    /// `true` when this cell is the start endpoint of the active range.
    pub is_range_start: bool,
    /// `true` when this cell is the end endpoint of the active range.
    pub is_range_end: bool,
    /// `true` when keyboard focus currently rests on this cell.
    pub is_focused: bool,
    /// `true` when this date cannot be selected.
    pub is_disabled: bool,
}

/// Complete 6×7 (42-cell) calendar grid ordered by `locale`'s CLDR `first_day_of_week`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarMonthGrid {
    /// Displayed calendar year.
    pub year: i32,
    /// Displayed calendar month (`1..=12`).
    pub month: u8,
    /// Locale used for weekday order and formatting.
    pub locale: LocaleId,
    /// First weekday column of the grid according to `locale`.
    pub first_day_of_week: Weekday,
    /// Seven weekdays in left-to-right column order.
    pub weekdays: [Weekday; 7],
    /// Forty-two cells covering 6 full calendar weeks.
    pub cells: [CalendarCell; 42],
}

impl CalendarMonthGrid {
    /// Builds a 6×7 calendar month grid with localized weekday order and full cell metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        year: i32,
        month: u8,
        locale: &LocaleId,
        today: Option<CalendarDate>,
        focused: CalendarDate,
        selected: Option<CalendarDate>,
        range: Option<DateRange>,
        constraints: &DateConstraints,
    ) -> Self {
        let month = month.clamp(1, 12);
        let weekdays = ordered_weekdays(locale);
        let first_day_of_week = weekdays[0];
        let first_of_month = CalendarDate {
            year,
            month,
            day: 1,
        };
        let leading = (first_of_month.weekday().index_from_sunday() + 7
            - first_day_of_week.index_from_sunday())
            % 7;
        let grid_start = add_days(first_of_month, -(leading as i64));
        let norm_range = range.map(DateRange::normalized);

        let cells = std::array::from_fn(|i| {
            let date = add_days(grid_start, i as i64);
            let is_range_start = norm_range.is_some_and(|r| r.start == date);
            let is_range_end = norm_range.is_some_and(|r| r.end == date);
            let is_in_range = norm_range.is_some_and(|r| r.contains(date));
            let is_selected = selected == Some(date) || is_range_start || is_range_end;
            CalendarCell {
                date,
                in_current_month: date.year == year && date.month == month,
                is_today: today == Some(date),
                is_selected,
                is_in_range,
                is_range_start,
                is_range_end,
                is_focused: focused == date,
                is_disabled: constraints.is_disabled(date),
            }
        });

        Self {
            year,
            month,
            locale: locale.clone(),
            first_day_of_week,
            weekdays,
            cells,
        }
    }

    /// Iterates over the 6 calendar rows of 7 cells each.
    #[inline]
    pub fn weeks(&self) -> impl Iterator<Item = &[CalendarCell; 7]> {
        self.cells.as_chunks::<7>().0.iter()
    }

    /// Returns the localized month + year heading (e.g. `"February 2024"`, `"Februar 2024"`,
    /// `"2024年 2月"`).
    pub fn month_title(&self, width: NameWidth) -> String {
        let m = month_name(&self.locale, self.month, width);
        match self.locale.language() {
            "ja" | "zh" => format!("{}年 {m}", self.year),
            "ko" => format!("{}년 {m}", self.year),
            _ => format!("{m} {}", self.year),
        }
    }

    /// Returns the 7 localized weekday column headers ordered by `first_day_of_week`.
    pub fn weekday_labels(&self, width: NameWidth) -> [&'static str; 7] {
        std::array::from_fn(|i| weekday_name(&self.locale, self.weekdays[i], width))
    }
}

/// Shared keyboard grid navigation helper returning the next enabled focused date.
#[cfg(feature = "overlays")]
pub(crate) fn navigate_grid_date(
    focused: CalendarDate,
    first_dow: Weekday,
    constraints: &DateConstraints,
    key: &str,
    shift: bool,
) -> Option<CalendarDate> {
    match key {
        "ArrowLeft" => {
            constraints.find_enabled_step(add_days(focused, -1), -1, MAX_DISABLED_SCAN_DAYS)
        }
        "ArrowRight" => {
            constraints.find_enabled_step(add_days(focused, 1), 1, MAX_DISABLED_SCAN_DAYS)
        }
        "ArrowUp" => {
            let target = add_days(focused, -7);
            if let Some(min) = constraints.min_date
                && target < min
            {
                constraints.find_enabled_step(min, 1, 7)
            } else {
                constraints.find_enabled_step(target, -1, MAX_DISABLED_SCAN_DAYS)
            }
        }
        "ArrowDown" => {
            let target = add_days(focused, 7);
            if let Some(max) = constraints.max_date
                && target > max
            {
                constraints.find_enabled_step(max, -1, 7)
            } else {
                constraints.find_enabled_step(target, 1, MAX_DISABLED_SCAN_DAYS)
            }
        }
        "Home" => {
            let start = constraints.clamp_bounds(start_of_week(focused, first_dow));
            constraints.find_enabled_step(start, 1, 6)
        }
        "End" => {
            let end = constraints.clamp_bounds(end_of_week(focused, first_dow));
            constraints.find_enabled_step(end, -1, 6)
        }
        "PageUp" => {
            let target = if shift {
                add_years_clamped(focused, -1)
            } else {
                add_months_clamped(focused, -1)
            };
            constraints.find_nearest_enabled(target, -1)
        }
        "PageDown" => {
            let target = if shift {
                add_years_clamped(focused, 1)
            } else {
                add_months_clamped(focused, 1)
            };
            constraints.find_nearest_enabled(target, 1)
        }
        _ => None,
    }
}
