//! Pure scroll-clipped drag-to-move, drag-to-resize, and all-day ↔ timed conversion math
//! for [`crate::components::schedule::TimeGridScheduleView`].

use nativeview_i18n::CalendarDate;

use crate::components::date::input::{add_days, days_from_civil};
use crate::components::schedule::layout::{is_spanning_header_event, timeline_window_bounds};
use crate::components::schedule::types::{
    DEFAULT_MIN_DURATION_MINUTES, DayTimeline, ScheduleDragMode, ScheduleDragSession,
};

/// Pure output of [`compute_drag_preview`] for move, resize, and all-day ↔ timed conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduleDragPreview {
    /// Snapped preview start date.
    pub start_date: CalendarDate,
    /// Snapped preview end date.
    pub end_date: CalendarDate,
    /// Snapped preview start minute.
    pub start_min: u16,
    /// Snapped preview end minute.
    pub end_min: u16,
    /// `true` when the dragged event is currently over the all-day drop strip.
    pub all_day: bool,
}

#[inline]
fn day_diff(a: CalendarDate, b: CalendarDate) -> i64 {
    days_from_civil(b) - days_from_civil(a)
}

/// Snaps `minute` to the nearest `snap_minutes` increment inside `[min_m, max_m]`.
#[inline]
pub fn snap_minute(minute: i32, snap_minutes: u16, min_m: i32, max_m: i32) -> u16 {
    let step = i32::from(snap_minutes.max(1));
    let clamped = minute.clamp(min_m, max_m);
    let snapped = ((clamped + step / 2) / step) * step;
    snapped.clamp(min_m, max_m) as u16
}

/// Pure scroll-clipped drag preview calculator supporting Move, ResizeStart, ResizeEnd, and
/// all-day ↔ timed conversion on a standard 24-hour day.
#[allow(clippy::too_many_arguments)]
pub fn compute_drag_preview(
    session: &ScheduleDragSession,
    target_day: CalendarDate,
    pointer_y_px: f32,
    scroll_top_px: f32,
    viewport_height_px: f32,
    hour_height_px: f32,
    start_hour: u8,
    end_hour: u8,
    snap_minutes: u16,
    in_all_day_zone: bool,
    default_converted_duration_min: u16,
) -> ScheduleDragPreview {
    compute_drag_preview_for_timeline(
        session,
        DayTimeline::standard(target_day),
        pointer_y_px,
        scroll_top_px,
        viewport_height_px,
        hour_height_px,
        start_hour,
        end_hour,
        snap_minutes,
        in_all_day_zone,
        default_converted_duration_min,
    )
}

/// DST-aware scroll-clipped drag preview calculator aligned with [`DayTimeline::day_minutes`].
#[allow(clippy::too_many_arguments)]
pub fn compute_drag_preview_for_timeline(
    session: &ScheduleDragSession,
    timeline: DayTimeline,
    pointer_y_px: f32,
    scroll_top_px: f32,
    viewport_height_px: f32,
    hour_height_px: f32,
    start_hour: u8,
    end_hour: u8,
    snap_minutes: u16,
    in_all_day_zone: bool,
    default_converted_duration_min: u16,
) -> ScheduleDragPreview {
    let target_day = timeline.date;
    let origin = &session.origin;
    let span_days = day_diff(origin.start_date, origin.end_date).max(0);
    let eff_day = add_days(target_day, -session.grab_day_offset);

    // Timed -> All-day conversion (or preserving timed >= 24h spanning events) in the all-day strip.
    if session.mode == ScheduleDragMode::Move && in_all_day_zone {
        if !origin.all_day && is_spanning_header_event(origin) {
            return ScheduleDragPreview {
                start_date: eff_day,
                end_date: add_days(eff_day, span_days),
                start_min: origin.start_min,
                end_min: origin.end_min,
                all_day: false,
            };
        }
        let end_date = if origin.all_day {
            add_days(eff_day, span_days)
        } else {
            eff_day
        };
        return ScheduleDragPreview {
            start_date: eff_day,
            end_date,
            start_min: 0,
            end_min: 1440,
            all_day: true,
        };
    }

    // Clamp pointer Y into the visible scroll viewport so drags never run away off-screen.
    let vp_lo = if scroll_top_px.is_finite() {
        scroll_top_px.max(0.0)
    } else {
        0.0
    };
    let vp_hi = if viewport_height_px.is_finite() && viewport_height_px > 1.0 {
        vp_lo + viewport_height_px
    } else {
        f32::MAX
    };
    let clipped_y = if pointer_y_px.is_finite() {
        pointer_y_px.clamp(vp_lo, vp_hi)
    } else {
        vp_lo
    };

    let hh = if hour_height_px.is_finite() && hour_height_px > 1.0 {
        hour_height_px
    } else {
        56.0
    };
    let (win_start_u16, win_end_u16) = timeline_window_bounds(timeline, start_hour, end_hour);
    let win_start = i32::from(win_start_u16);
    let win_end = i32::from(win_end_u16);
    let day_cap = i32::from(timeline.day_minutes.max(60));
    let raw_min = win_start + ((clipped_y / hh) * 60.0).round() as i32;
    let min_dur = i32::from(DEFAULT_MIN_DURATION_MINUTES.max(snap_minutes.min(30)));

    match session.mode {
        ScheduleDragMode::Move => {
            let is_overnight =
                !origin.all_day && (span_days > 0 || origin.end_min <= origin.start_min);
            let duration = if origin.all_day {
                i32::from(default_converted_duration_min.max(DEFAULT_MIN_DURATION_MINUTES))
            } else {
                let d = (span_days as i32) * 1440 + i32::from(origin.end_min)
                    - i32::from(origin.start_min);
                d.max(min_dur)
            };
            let max_start = if is_overnight || duration >= (win_end - win_start) {
                (win_end - min_dur).max(win_start)
            } else {
                (win_end - duration).max(win_start)
            };
            let min_start = if is_overnight || session.grab_offset_min > 0 {
                0
            } else {
                win_start
            };
            let desired_start = raw_min - session.grab_offset_min;
            let (start_date, start_m) = if desired_start < 0 {
                let shift_days = i64::from(desired_start.div_euclid(1440));
                let mod_min = desired_start.rem_euclid(1440);
                let step = i32::from(snap_minutes.max(1));
                let snapped =
                    (((mod_min + step / 2) / step) * step).clamp(0, 1440 - min_dur) as u16;
                (add_days(eff_day, shift_days), snapped)
            } else {
                let start_m = snap_minute(desired_start, snap_minutes, min_start, max_start);
                (eff_day, start_m)
            };
            let total_end = i32::from(start_m) + duration;
            let (extra_days, end_m) = if total_end > day_cap {
                (i64::from(total_end / day_cap), (total_end % day_cap) as u16)
            } else {
                (0, total_end as u16)
            };
            ScheduleDragPreview {
                start_date,
                end_date: add_days(start_date, extra_days),
                start_min: start_m,
                end_min: end_m,
                all_day: false,
            }
        }
        ScheduleDragMode::ResizeStart => {
            let orig_end = i32::from(origin.end_min);
            let max_start = if origin.start_date == origin.end_date {
                (orig_end - min_dur).clamp(win_start, win_end)
            } else {
                (1440 - min_dur).min(win_end)
            };
            let start_m = snap_minute(raw_min, snap_minutes, win_start, max_start);
            ScheduleDragPreview {
                start_date: origin.start_date,
                end_date: origin.end_date,
                start_min: start_m,
                end_min: origin.end_min,
                all_day: false,
            }
        }
        ScheduleDragMode::ResizeEnd => {
            let orig_start = i32::from(origin.start_min);
            // Overnight event ending cleanly at midnight (`end_min == 0` on `start_date + 1`)
            // renders only an opening fragment on `start_date`, so its end-resize operates on
            // `start_date` in `[orig_start + min_dur, 1440]` and resolves `end_date` accordingly.
            let ends_at_midnight_next = origin.end_min == 0 && span_days == 1;
            let same_or_midnight = origin.start_date == origin.end_date || ends_at_midnight_next;
            let min_end = if same_or_midnight {
                (orig_start + min_dur).clamp(win_start, win_end)
            } else {
                win_start + min_dur
            };
            let end_m = snap_minute(raw_min, snap_minutes, min_end, win_end);
            let (end_date, resolved_end_min) = if ends_at_midnight_next {
                if end_m >= 1440 {
                    (origin.end_date, 0)
                } else {
                    (origin.start_date, end_m)
                }
            } else {
                (origin.end_date, end_m)
            };
            ScheduleDragPreview {
                start_date: origin.start_date,
                end_date,
                start_min: origin.start_min,
                end_min: resolved_end_min,
                all_day: false,
            }
        }
    }
}
