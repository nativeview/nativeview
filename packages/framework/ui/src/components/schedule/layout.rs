//! Pure deterministic interval-graph layout engine for [`super::TimeGridScheduleView`]:
//! multi-day spanning bar lane packing, overnight event splitting, connected-component side-by-side
//! overlap partitioning with rightward column expansion, `+N more` overflow grouping, DST day
//! timelines, and scroll-clipped drag-to-move/resize with all-day ↔ timed conversion.

use nativeview_i18n::{CalendarDate, LocaleId};

use crate::components::date::grid::CalendarMonthGrid;
use crate::components::date::input::{add_days, days_from_civil};

use crate::components::schedule::types::{
    DEFAULT_MIN_DURATION_MINUTES, DayTimeline, ScheduleEvent,
};

/// One timed event segment laid out inside a single day's vertical time grid.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionedEventSegment {
    /// Source event identifier.
    pub event_id: String,
    /// Index into the caller's `events` slice.
    pub event_idx: usize,
    /// Civil date column containing this segment.
    pub day: CalendarDate,
    /// Clamped segment start minute within `day`.
    pub start_min: u16,
    /// Clamped segment end minute within `day`.
    pub end_min: u16,
    /// Visible start minute clamped to `[start_hour * 60, end_hour * 60]` matching `top_pct`.
    pub visible_start_min: u16,
    /// Visible end minute clamped to `[start_hour * 60, end_hour * 60]` matching `height_pct`.
    pub visible_end_min: u16,
    /// `true` when this segment is the continuation of an overnight event from the previous day.
    pub continues_before: bool,
    /// `true` when this segment continues overnight into the next day.
    pub continues_after: bool,
    /// Zero-based horizontal column index inside the overlap cluster.
    pub col_index: usize,
    /// Total number of columns in the overlap cluster (`>= 1`).
    pub col_count: usize,
    /// Number of adjacent columns spanned by this segment (`1..=col_count - col_index`).
    pub col_span: usize,
    /// Normalized vertical start offset in `[0.0, 100.0]` percent of the visible grid window.
    pub top_pct: f32,
    /// Normalized vertical height in `(0.0, 100.0]` percent of the visible grid window.
    pub height_pct: f32,
}

/// One multi-day or all-day horizontal spanning bar placed into a non-overlapping track lane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllDaySpanBar {
    /// Source event identifier.
    pub event_id: String,
    /// Index into the caller's `events` slice.
    pub event_idx: usize,
    /// Zero-based starting day column inside the visible range.
    pub start_col: usize,
    /// Number of consecutive columns spanned (`>= 1`).
    pub span_cols: usize,
    /// Zero-based vertical track lane (`0..max_visible_lanes`).
    pub lane: usize,
    /// `true` when the event began before the visible window.
    pub continues_before: bool,
    /// `true` when the event continues past the visible window.
    pub continues_after: bool,
}

/// Overflow bucket produced when more spanning bars land on `day` than `max_visible_lanes` allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayOverflow {
    /// Civil date whose cell displays `+N more`.
    pub day: CalendarDate,
    /// Ordered event indices hidden behind the `+N more` trigger on `day`.
    pub hidden_event_indices: Vec<usize>,
    /// Number of hidden events (`hidden_event_indices.len()`).
    pub hidden_count: usize,
}

/// Output of splitting raw [`ScheduleEvent`]s across a contiguous date window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SplitEventsResult {
    /// Multi-day / all-day bars placed in the all-day header strip.
    pub all_day_bars: Vec<AllDaySpanBar>,
    /// Per-day overflow buckets for all-day bars exceeding `max_all_day_lanes`.
    pub all_day_overflows: Vec<DayOverflow>,
    /// Per-day positioned timed segments (one `Vec` per day column in the range).
    pub timed_by_day: Vec<Vec<PositionedEventSegment>>,
}

/// One week row inside Month view with spanning bars and per-day `+N more` overflow buckets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthWeekLayout {
    /// Seven civil dates in locale weekday order.
    pub days: [CalendarDate; 7],
    /// Visible spanning bars laid out into lanes `0..max_visible_lanes`.
    pub bars: Vec<AllDaySpanBar>,
    /// Per-day overflow buckets for days with hidden events.
    pub overflows: Vec<DayOverflow>,
}

/// Chronological Agenda group for one civil date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgendaDayGroup {
    /// Civil date for this agenda section.
    pub day: CalendarDate,
    /// Sorted event indices occurring on `day` (all-day first, then chronological by `start_min`).
    pub event_indices: Vec<usize>,
}

/// Days from `a` to `b` (negative when `b` is earlier).
#[inline]
pub(super) fn day_diff(a: CalendarDate, b: CalendarDate) -> i64 {
    days_from_civil(b) - days_from_civil(a)
}

/// Returns the effective inclusive end civil date for `ev`, excluding the artificial trailing
/// day when a timed overnight event ends cleanly at midnight (`end_min == 0` on `end_date > start_date`).
#[inline]
pub fn effective_event_end_date(ev: &ScheduleEvent) -> CalendarDate {
    if ev.end_date < ev.start_date {
        ev.start_date
    } else if !ev.all_day && ev.end_date > ev.start_date && ev.end_min == 0 {
        add_days(ev.end_date, -1)
    } else {
        ev.end_date
    }
}

/// Computes the visible `(win_start_min, win_end_min)` window for `timeline` respecting DST
/// `day_minutes` (1380 for 23h spring-forward, 1440 standard, 1500 for 25h fall-back).
#[inline]
pub fn timeline_window_bounds(timeline: DayTimeline, start_hour: u8, end_hour: u8) -> (u16, u16) {
    let day_cap = timeline.day_minutes.max(60);
    let win_start = (u16::from(start_hour.min(23)) * 60).min(day_cap.saturating_sub(60));
    let requested_end = if end_hour >= 24 { day_cap } else { u16::from(end_hour.max(1)) * 60 };
    let win_end = requested_end.clamp(win_start + 60, day_cap);
    (win_start, win_end)
}

/// Returns `true` when `ev` should render in the all-day spanning bar strip rather than timed grid
/// columns (explicit `all_day` flag, or spans >= 24 hours across multiple days).
#[inline]
pub fn is_spanning_header_event(ev: &ScheduleEvent) -> bool {
    if ev.all_day {
        return true;
    }
    let d = day_diff(ev.start_date, ev.end_date);
    if d <= 0 {
        return false;
    }
    if d >= 2 {
        return true;
    }
    // Single overnight boundary (`d == 1`): treat as timed overnight split if duration < 24h.
    let dur = (1440i32 - i32::from(ev.start_min)) + i32::from(ev.end_min);
    dur >= 1440
}

/// Greedy deterministic interval-lane packer for spanning bars over `range_days` columns starting
/// at `range_start`. Bars exceeding `max_visible_lanes` are collected into per-day [`DayOverflow`]s.
pub fn layout_spanning_bars(
    events: &[ScheduleEvent],
    event_indices: &[usize],
    range_start: CalendarDate,
    range_days: usize,
    max_visible_lanes: usize,
) -> (Vec<AllDaySpanBar>, Vec<DayOverflow>) {
    if range_days == 0 || event_indices.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let range_end = add_days(range_start, (range_days - 1) as i64);

    struct Candidate {
        event_idx: usize,
        start_col: usize,
        span_cols: usize,
        continues_before: bool,
        continues_after: bool,
    }

    let mut cands = Vec::new();
    for &idx in event_indices {
        let Some(ev) = events.get(idx) else { continue };
        let eff_end = effective_event_end_date(ev);
        if eff_end < range_start || ev.start_date > range_end {
            continue;
        }
        let continues_before = ev.start_date < range_start;
        let continues_after = eff_end > range_end;
        let clamped_start = if continues_before {
            range_start
        } else {
            ev.start_date
        };
        let clamped_end = if continues_after { range_end } else { eff_end };
        let start_col = day_diff(range_start, clamped_start).max(0) as usize;
        let end_col = day_diff(range_start, clamped_end)
            .clamp(start_col as i64, (range_days - 1) as i64) as usize;
        cands.push(Candidate {
            event_idx: idx,
            start_col,
            span_cols: end_col - start_col + 1,
            continues_before,
            continues_after,
        });
    }

    // Deterministic canonical order: earliest start, longest span first, then event id asc.
    cands.sort_by(|a, b| {
        a.start_col
            .cmp(&b.start_col)
            .then_with(|| b.span_cols.cmp(&a.span_cols))
            .then_with(|| events[a.event_idx].id.cmp(&events[b.event_idx].id))
            .then_with(|| a.event_idx.cmp(&b.event_idx))
    });

    // Track lane occupancy per column: lane_ends[lane] = first free column index.
    let mut lane_ends: Vec<usize> = Vec::new();
    let mut bars = Vec::new();
    let mut overflow_cols: Vec<Vec<usize>> = vec![Vec::new(); range_days];

    for c in cands {
        let lane = lane_ends
            .iter()
            .position(|&free_col| free_col <= c.start_col)
            .unwrap_or_else(|| {
                lane_ends.push(0);
                lane_ends.len() - 1
            });
        lane_ends[lane] = c.start_col + c.span_cols;

        if lane < max_visible_lanes {
            bars.push(AllDaySpanBar {
                event_id: events[c.event_idx].id.clone(),
                event_idx: c.event_idx,
                start_col: c.start_col,
                span_cols: c.span_cols,
                lane,
                continues_before: c.continues_before,
                continues_after: c.continues_after,
            });
        } else {
            for bucket in &mut overflow_cols[c.start_col..(c.start_col + c.span_cols).min(range_days)] {
                bucket.push(c.event_idx);
            }
        }
    }

    let mut overflows = Vec::new();
    for (col, hidden) in overflow_cols.into_iter().enumerate() {
        if !hidden.is_empty() {
            let count = hidden.len();
            overflows.push(DayOverflow {
                day: add_days(range_start, col as i64),
                hidden_event_indices: hidden,
                hidden_count: count,
            });
        }
    }
    (bars, overflows)
}

/// Raw unpartitioned timed segment input for [`partition_day_overlaps`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawTimedSegment {
    /// Source event identifier.
    pub event_id: String,
    /// Source index in `events`.
    pub event_idx: usize,
    /// Civil date of this segment.
    pub day: CalendarDate,
    /// Start minute within `day`.
    pub start_min: u16,
    /// End minute within `day`.
    pub end_min: u16,
    /// Whether the event started on the previous day.
    pub continues_before: bool,
    /// Whether the event continues onto the next day.
    pub continues_after: bool,
}

/// Pure deterministic interval-graph overlap partitioner for one day's timed segments.
///
/// 1. Sorts deterministically by `(start_min asc, end_min desc, event_id asc)`.
/// 2. Splits into connected overlap components (touching endpoints `a.end == b.start` never collide).
/// 3. Assigns columns greedily inside each connected component.
/// 4. Expands every segment rightward across consecutive unoccupied columns (`col_span`).
/// 5. Maps `[start_min, end_min]` into `[top_pct, height_pct]` for `[start_hour, end_hour]` on `timeline`.
pub fn partition_day_overlaps(
    raw: Vec<RawTimedSegment>,
    timeline: DayTimeline,
    start_hour: u8,
    end_hour: u8,
    min_visual_minutes: u16,
) -> Vec<PositionedEventSegment> {
    let (win_start, win_end) = timeline_window_bounds(timeline, start_hour, end_hour);
    let win_span = f32::from(win_end.saturating_sub(win_start)).max(1.0);
    partition_day_overlaps_in_span(raw, timeline, start_hour, end_hour, win_span, min_visual_minutes)
}

/// Same as [`partition_day_overlaps`], scaling vertical percentages against a shared `grid_span_min`
/// (e.g. a 25-hour Week grid span) while clamping intervals to `timeline`'s own `[win_start, win_end]`.
pub fn partition_day_overlaps_in_span(
    mut raw: Vec<RawTimedSegment>,
    timeline: DayTimeline,
    start_hour: u8,
    end_hour: u8,
    grid_span_min: f32,
    min_visual_minutes: u16,
) -> Vec<PositionedEventSegment> {
    if raw.is_empty() {
        return Vec::new();
    }
    let day_cap = timeline.day_minutes.max(60);
    let (win_start, win_end) = timeline_window_bounds(timeline, start_hour, end_hour);
    let day_span = f32::from(win_end.saturating_sub(win_start)).max(1.0);
    let scale_span = if grid_span_min.is_finite() && grid_span_min >= day_span {
        grid_span_min
    } else {
        day_span
    };
    let max_day_pct = ((day_span / scale_span) * 100.0).min(100.0);
    let min_vis = min_visual_minutes.max(1);

    // Effective visual end for collision detection ensures zero-duration events don't vanish.
    let eff_end = |s: &RawTimedSegment| -> u16 {
        s.end_min
            .max(s.start_min.saturating_add(min_vis))
            .min(day_cap)
    };

    raw.sort_by(|a, b| {
        a.start_min
            .cmp(&b.start_min)
            .then_with(|| eff_end(b).cmp(&eff_end(a)))
            .then_with(|| a.event_id.cmp(&b.event_id))
            .then_with(|| a.event_idx.cmp(&b.event_idx))
    });

    // Partition into connected overlap components.
    let mut clusters: Vec<Vec<RawTimedSegment>> = Vec::new();
    let mut cur_cluster: Vec<RawTimedSegment> = Vec::new();
    let mut cluster_max_end: u16 = 0;

    for seg in raw {
        let seg_eff_end = eff_end(&seg);
        if cur_cluster.is_empty() {
            cluster_max_end = seg_eff_end;
            cur_cluster.push(seg);
        } else if seg.start_min < cluster_max_end {
            cluster_max_end = cluster_max_end.max(seg_eff_end);
            cur_cluster.push(seg);
        } else {
            clusters.push(std::mem::take(&mut cur_cluster));
            cluster_max_end = seg_eff_end;
            cur_cluster.push(seg);
        }
    }
    if !cur_cluster.is_empty() {
        clusters.push(cur_cluster);
    }

    let mut out = Vec::new();
    for cluster in clusters {
        let mut col_ends: Vec<u16> = Vec::new();
        let mut assigned: Vec<(RawTimedSegment, usize, u16)> = Vec::with_capacity(cluster.len());

        for seg in cluster {
            let e_end = eff_end(&seg);
            let col = col_ends
                .iter()
                .position(|&last_end| last_end <= seg.start_min)
                .unwrap_or_else(|| {
                    col_ends.push(0);
                    col_ends.len() - 1
                });
            col_ends[col] = e_end;
            assigned.push((seg, col, e_end));
        }

        let col_count = col_ends.len().max(1);

        // Expand each item rightward across adjacent columns that have no overlapping neighbor.
        for i in 0..assigned.len() {
            let (ref seg, col, seg_eff_end) = assigned[i];
            let mut span = 1usize;
            while col + span < col_count {
                let target_col = col + span;
                let blocked = assigned.iter().any(|(other, other_col, other_end)| {
                    *other_col == target_col
                        && seg.start_min < *other_end
                        && other.start_min < seg_eff_end
                });
                if blocked {
                    break;
                }
                span += 1;
            }

            let clamped_s = seg.start_min.clamp(win_start, win_end);
            let clamped_e = seg
                .end_min
                .max(seg.start_min.saturating_add(min_vis))
                .clamp(clamped_s, win_end);
            if clamped_e <= clamped_s {
                continue;
            }
            let raw_top = (f32::from(clamped_s - win_start) / scale_span) * 100.0;
            let height_pct = ((f32::from(clamped_e - clamped_s) / scale_span) * 100.0)
                .max(1.5)
                .min(max_day_pct);
            let top_pct = raw_top.min((max_day_pct - height_pct).max(0.0));

            out.push(PositionedEventSegment {
                event_id: seg.event_id.clone(),
                event_idx: seg.event_idx,
                day: seg.day,
                start_min: seg.start_min,
                end_min: seg.end_min,
                visible_start_min: clamped_s,
                visible_end_min: clamped_e,
                continues_before: seg.continues_before,
                continues_after: seg.continues_after,
                col_index: col,
                col_count,
                col_span: span,
                top_pct,
                height_pct,
            });
        }
    }
    out
}

/// Splits `events` across `timelines` into all-day spanning bars + per-day partitioned timed
/// segments (handling overnight events cleanly across day boundaries).
pub fn split_events_for_range(
    events: &[ScheduleEvent],
    timelines: &[DayTimeline],
    start_hour: u8,
    end_hour: u8,
    max_all_day_lanes: usize,
) -> SplitEventsResult {
    if timelines.is_empty() {
        return SplitEventsResult::default();
    }
    let range_start = timelines[0].date;
    let range_days = timelines.len();
    let range_end = timelines[range_days - 1].date;

    let mut header_indices = Vec::new();
    let mut raw_by_day: Vec<Vec<RawTimedSegment>> = vec![Vec::new(); range_days];

    for (idx, ev) in events.iter().enumerate() {
        if is_spanning_header_event(ev) {
            header_indices.push(idx);
            continue;
        }
        let eff_end_date = if ev.end_date < ev.start_date {
            ev.start_date
        } else {
            ev.end_date
        };
        if eff_end_date < range_start || ev.start_date > range_end {
            continue;
        }

        if ev.start_date == eff_end_date {
            let col = day_diff(range_start, ev.start_date);
            if col >= 0 && (col as usize) < range_days {
                let cap = timelines[col as usize].day_minutes;
                let s = ev.start_min.min(cap);
                let e = ev.end_min.max(s).min(cap);
                raw_by_day[col as usize].push(RawTimedSegment {
                    event_id: ev.id.clone(),
                    event_idx: idx,
                    day: ev.start_date,
                    start_min: s,
                    end_min: e,
                    continues_before: false,
                    continues_after: false,
                });
            }
        } else {
            // Overnight timed split across `start_date` -> `eff_end_date`.
            // If `ev.end_min == 0`, the event ends cleanly at midnight and no closing segment is
            // emitted on `eff_end_date`, so the opening segment owns the end-resize handle.
            let has_closing_seg = ev.end_min > 0;
            let col0 = day_diff(range_start, ev.start_date);
            if col0 >= 0 && (col0 as usize) < range_days {
                let cap = timelines[col0 as usize].day_minutes;
                raw_by_day[col0 as usize].push(RawTimedSegment {
                    event_id: ev.id.clone(),
                    event_idx: idx,
                    day: ev.start_date,
                    start_min: ev.start_min.min(cap),
                    end_min: cap,
                    continues_before: false,
                    continues_after: has_closing_seg,
                });
            }
            let col1 = day_diff(range_start, eff_end_date);
            if col1 >= 0 && (col1 as usize) < range_days && has_closing_seg {
                let cap = timelines[col1 as usize].day_minutes;
                raw_by_day[col1 as usize].push(RawTimedSegment {
                    event_id: ev.id.clone(),
                    event_idx: idx,
                    day: eff_end_date,
                    start_min: 0,
                    end_min: ev.end_min.min(cap),
                    continues_before: true,
                    continues_after: false,
                });
            }
        }
    }

    let (all_day_bars, all_day_overflows) = layout_spanning_bars(
        events,
        &header_indices,
        range_start,
        range_days,
        max_all_day_lanes,
    );

    let shared_start = u16::from(start_hour.min(23)) * 60;
    let max_end = timelines
        .iter()
        .map(|&tl| timeline_window_bounds(tl, start_hour, end_hour).1)
        .max()
        .unwrap_or(u16::from(end_hour.clamp(1, 24)) * 60);
    let total_slots = ((max_end.saturating_sub(shared_start)) / 60).max(1);
    let shared_span_min = f32::from(total_slots * 60).max(60.0);

    let timed_by_day = raw_by_day
        .into_iter()
        .zip(timelines)
        .map(|(segs, &tl)| {
            partition_day_overlaps_in_span(
                segs,
                tl,
                start_hour,
                end_hour,
                shared_span_min,
                DEFAULT_MIN_DURATION_MINUTES,
            )
        })
        .collect();

    SplitEventsResult {
        all_day_bars,
        all_day_overflows,
        timed_by_day,
    }
}

/// Computes the 6-week localized Month layout with multi-day spanning bars and `+N more` overflows.
pub fn layout_month_weeks(
    year: i32,
    month: u8,
    locale: &LocaleId,
    events: &[ScheduleEvent],
    max_visible_lanes: usize,
) -> Vec<MonthWeekLayout> {
    let grid = CalendarMonthGrid::build(
        year,
        month,
        locale,
        None,
        CalendarDate {
            year,
            month,
            day: 1,
        },
        None,
        None,
        &Default::default(),
    );
    let all_indices: Vec<usize> = (0..events.len()).collect();
    let mut weeks = Vec::with_capacity(6);
    for w in 0..6 {
        let mut days = [CalendarDate {
            year,
            month,
            day: 1,
        }; 7];
        for d in 0..7 {
            days[d] = grid.cells[w * 7 + d].date;
        }
        let (bars, overflows) =
            layout_spanning_bars(events, &all_indices, days[0], 7, max_visible_lanes);
        weeks.push(MonthWeekLayout {
            days,
            bars,
            overflows,
        });
    }
    weeks
}

/// Groups all events intersecting `[range_start, range_start + range_days)` chronologically by day.
pub fn layout_agenda(
    range_start: CalendarDate,
    range_days: usize,
    events: &[ScheduleEvent],
) -> Vec<AgendaDayGroup> {
    let mut groups = Vec::new();
    for offset in 0..range_days {
        let day = add_days(range_start, offset as i64);
        let mut idxs: Vec<usize> = events
            .iter()
            .enumerate()
            .filter_map(|(i, ev)| {
                let end = effective_event_end_date(ev);
                (ev.start_date <= day && day <= end).then_some(i)
            })
            .collect();
        if idxs.is_empty() {
            continue;
        }
        idxs.sort_by(|&a, &b| {
            events[b]
                .all_day
                .cmp(&events[a].all_day)
                .then_with(|| events[a].start_min.cmp(&events[b].start_min))
                .then_with(|| events[a].id.cmp(&events[b].id))
        });
        groups.push(AgendaDayGroup {
            day,
            event_indices: idxs,
        });
    }
    groups
}
