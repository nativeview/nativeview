//! Headless state machine and reactive [`ScheduleHandle`] for [`super::TimeGridScheduleView`].

#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_i18n::{CalendarDate, LocaleId, first_day_of_week};
use nativeview_reactive::LocalSignal;

#[cfg(not(target_arch = "wasm32"))]
use crate::components::date::input::civil_from_days;
use crate::components::date::input::{add_days, add_months_clamped, start_of_week};

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
#[wasm_bindgen::prelude::wasm_bindgen(
    inline_js = "export function nv_schedule_local_ymd() { const d = new Date(); return d.getFullYear() * 10000 + (d.getMonth() + 1) * 100 + d.getDate(); }"
)]
extern "C" {
    fn nv_schedule_local_ymd() -> i32;
}

/// Returns the host's current local civil calendar date when available (`None` on headless `wasm32`
/// builds without `web-dom`).
pub fn try_today_civil_date() -> Option<CalendarDate> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
        if secs > 0 {
            let tz = nativeview_i18n::system_time_zone()
                .unwrap_or_else(nativeview_i18n::TimeZoneId::utc);
            if let Ok(zdt) = nativeview_i18n::ZonedDateTime::from_epoch_seconds(secs, tz) {
                return Some(zdt.date());
            }
            return Some(civil_from_days(secs.div_euclid(86_400)));
        }
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    {
        let ymd = nv_schedule_local_ymd();
        let year = ymd / 10_000;
        let month = ((ymd / 100) % 100) as u8;
        let day = (ymd % 100) as u8;
        if let Ok(date) = CalendarDate::new(year, month, day) {
            return Some(date);
        }
    }
    None
}

/// Returns today's civil calendar date (falling back safely when the host clock is unavailable).
pub fn today_civil_date() -> CalendarDate {
    try_today_civil_date().unwrap_or(CalendarDate {
        year: 2026,
        month: 1,
        day: 1,
    })
}
use crate::components::schedule::drag::compute_drag_preview_for_timeline;
use crate::components::schedule::types::{
    DEFAULT_HOUR_HEIGHT_PX, DEFAULT_MIN_DURATION_MINUTES, DEFAULT_SNAP_MINUTES, DayTimeline,
    ScheduleAction, ScheduleAvailabilityBand, ScheduleDragMode, ScheduleDragSession, ScheduleEvent,
    ScheduleTimeSlot, ScheduleViewMode,
};

/// Headless state for [`super::TimeGridScheduleView`].
#[derive(Debug, Clone)]
pub struct ScheduleState {
    /// Active layout mode (`Month`, `Week`, `Day`, `Agenda`).
    pub mode: ScheduleViewMode,
    /// Anchor civil date controlling the visible month, week, day, or agenda window.
    pub anchor_date: CalendarDate,
    /// Highlighted "today" reference date.
    pub today: CalendarDate,
    /// Locale controlling weekday ordering (`first_day_of_week`).
    pub locale: LocaleId,
    /// All scheduled events.
    pub events: Vec<ScheduleEvent>,
    /// Availability shading bands overlaid beneath timed events.
    pub availability: Vec<ScheduleAvailabilityBand>,
    /// Optional per-date DST day timeline overrides (23h / 25h transition days).
    pub dst_overrides: Vec<DayTimeline>,
    /// Visible day-grid start hour (`0..23`, default `7`).
    pub start_hour: u8,
    /// Visible day-grid end hour (`1..=24`, default `21`).
    pub end_hour: u8,
    /// Vertical pixel height per hour row.
    pub hour_height_px: f32,
    /// Drag & slot-selection snap granularity in minutes.
    pub snap_minutes: u16,
    /// Default duration in minutes when converting an all-day event into a timed event.
    pub default_timed_duration_min: u16,
    /// Maximum spanning bar lanes shown before collapsing remaining items into `+N more`.
    pub max_visible_lanes: usize,
    /// Currently selected event identifier.
    pub selected_event_id: Option<String>,
    /// Currently selected empty time-slot range.
    pub selected_slot: Option<ScheduleTimeSlot>,
    /// Active drag-to-select slot anchor `(day, anchor_min)`.
    pub slot_drag_anchor: Option<(CalendarDate, u16)>,
    /// Day whose `+N more` overflow popover is currently open.
    pub overflow_popover_day: Option<CalendarDate>,
    /// Active drag-to-move / drag-to-resize session, if any.
    pub drag_session: Option<ScheduleDragSession>,
    /// Monotonic revision bumped whenever events, availability, locale, or settings mutate.
    pub content_version: u64,
    /// Most recent screen-reader live announcement.
    pub last_announcement: String,
}

impl ScheduleState {
    /// Creates a new schedule state anchored on `anchor_date`.
    pub fn new(anchor_date: CalendarDate, events: Vec<ScheduleEvent>) -> Self {
        Self {
            mode: ScheduleViewMode::Week,
            anchor_date,
            today: anchor_date,
            locale: LocaleId::default(),
            events,
            availability: Vec::new(),
            dst_overrides: Vec::new(),
            start_hour: 7,
            end_hour: 21,
            hour_height_px: DEFAULT_HOUR_HEIGHT_PX,
            snap_minutes: DEFAULT_SNAP_MINUTES,
            default_timed_duration_min: 60,
            max_visible_lanes: 3,
            selected_event_id: None,
            selected_slot: None,
            slot_drag_anchor: None,
            overflow_popover_day: None,
            drag_session: None,
            content_version: 0,
            last_announcement: String::new(),
        }
    }

    /// Returns the ordered [`DayTimeline`] columns for the active `Week` (7 days), `Day` (1 day),
    /// or `Agenda` (14 days) window.
    pub fn visible_timelines(&self) -> Vec<DayTimeline> {
        let (start, count) = match self.mode {
            ScheduleViewMode::Day => (self.anchor_date, 1usize),
            ScheduleViewMode::Week => (
                start_of_week(self.anchor_date, first_day_of_week(&self.locale)),
                7usize,
            ),
            ScheduleViewMode::Agenda => (self.anchor_date, 14usize),
            ScheduleViewMode::Month => (
                CalendarDate {
                    year: self.anchor_date.year,
                    month: self.anchor_date.month,
                    day: 1,
                },
                7usize,
            ),
        };
        (0..count)
            .map(|i| {
                let d = add_days(start, i as i64);
                self.dst_overrides
                    .iter()
                    .copied()
                    .find(|tl| tl.date == d)
                    .unwrap_or_else(|| DayTimeline::standard(d))
            })
            .collect()
    }

    /// Switches layout mode and clears stale popovers.
    pub fn set_mode(&mut self, mode: ScheduleViewMode) -> ScheduleAction {
        if self.mode == mode {
            return ScheduleAction::None;
        }
        self.mode = mode;
        self.overflow_popover_day = None;
        self.last_announcement = format!("Switched schedule view to {}", mode.label());
        ScheduleAction::ModeChanged(mode)
    }

    /// Navigates by `delta` periods (`-1` previous, `+1` next) according to `self.mode`.
    pub fn step_period(&mut self, delta: i32) -> ScheduleAction {
        if delta == 0 {
            return ScheduleAction::None;
        }
        self.anchor_date = match self.mode {
            ScheduleViewMode::Month => add_months_clamped(self.anchor_date, delta),
            ScheduleViewMode::Week => add_days(self.anchor_date, i64::from(delta) * 7),
            ScheduleViewMode::Day => add_days(self.anchor_date, i64::from(delta)),
            ScheduleViewMode::Agenda => add_days(self.anchor_date, i64::from(delta) * 14),
        };
        self.overflow_popover_day = None;
        self.last_announcement = format!(
            "Navigated to {:04}-{:02}-{:02}",
            self.anchor_date.year, self.anchor_date.month, self.anchor_date.day
        );
        ScheduleAction::Navigated(self.anchor_date)
    }

    /// Jumps back to `self.today`.
    pub fn go_today(&mut self) -> ScheduleAction {
        self.anchor_date = self.today;
        self.overflow_popover_day = None;
        self.last_announcement = "Jumped to today".to_owned();
        ScheduleAction::Navigated(self.anchor_date)
    }

    /// Selects an event by identifier.
    pub fn select_event(&mut self, event_id: &str) -> ScheduleAction {
        if self.events.iter().any(|e| e.id == event_id) {
            self.selected_event_id = Some(event_id.to_owned());
            self.selected_slot = None;
            ScheduleAction::EventSelected(event_id.to_owned())
        } else {
            ScheduleAction::None
        }
    }

    /// Opens the `+N more` overflow popover for `day`.
    pub fn open_overflow(&mut self, day: CalendarDate) -> ScheduleAction {
        self.overflow_popover_day = Some(day);
        self.last_announcement = format!(
            "Showing all events for {:04}-{:02}-{:02}",
            day.year, day.month, day.day
        );
        ScheduleAction::OverflowOpened(day)
    }

    /// Closes any open `+N more` overflow popover.
    pub fn close_overflow(&mut self) -> ScheduleAction {
        if self.overflow_popover_day.take().is_some() {
            ScheduleAction::OverflowClosed
        } else {
            ScheduleAction::None
        }
    }

    /// Resolves the active [`DayTimeline`] (standard 24h or DST 23h/25h override) for `day`.
    #[inline]
    pub fn timeline_for(&self, day: CalendarDate) -> DayTimeline {
        self.dst_overrides
            .iter()
            .copied()
            .find(|t| t.date == day)
            .unwrap_or_else(|| DayTimeline::standard(day))
    }

    /// Starts selecting an empty time slot on `day` at `start_min`.
    pub fn begin_slot_select(&mut self, day: CalendarDate, start_min: u16) {
        let (ws, we) =
            crate::components::schedule::layout::timeline_window_bounds(
                self.timeline_for(day),
                self.start_hour,
                self.end_hour,
            );
        let win_start = u32::from(ws);
        let win_end = u32::from(we).max(win_start + u32::from(DEFAULT_MIN_DURATION_MINUTES));
        let win_len = win_end - win_start;
        let step = u32::from(self.snap_minutes.max(DEFAULT_MIN_DURATION_MINUTES))
            .min(win_len)
            .max(1);
        let max_start = win_end.saturating_sub(step).max(win_start);
        let clamped = u32::from(start_min).clamp(win_start, max_start);
        let s = (win_start + ((clamped - win_start) / step) * step).min(max_start);
        let e = (s + step).min(win_end);
        self.slot_drag_anchor = Some((day, s as u16));
        self.selected_slot = Some(ScheduleTimeSlot {
            day,
            start_min: s as u16,
            end_min: e as u16,
        });
    }

    /// Extends the active empty time-slot selection to `current_min`.
    pub fn update_slot_select(&mut self, current_min: u16) {
        let Some((day, anchor_u16)) = self.slot_drag_anchor else {
            return;
        };
        let (ws, we) =
            crate::components::schedule::layout::timeline_window_bounds(
                self.timeline_for(day),
                self.start_hour,
                self.end_hour,
            );
        let win_start = u32::from(ws);
        let win_end = u32::from(we).max(win_start + u32::from(DEFAULT_MIN_DURATION_MINUTES));
        let win_len = win_end - win_start;
        let step = u32::from(self.snap_minutes.max(DEFAULT_MIN_DURATION_MINUTES))
            .min(win_len)
            .max(1);
        let max_start = win_end.saturating_sub(step).max(win_start);
        let anchor = u32::from(anchor_u16).clamp(win_start, max_start);
        let clamped = u32::from(current_min).clamp(win_start, max_start);
        let cur = (win_start + ((clamped - win_start) / step) * step).min(max_start);
        let (s, e) = if cur >= anchor {
            (anchor, (cur + step).min(win_end))
        } else {
            (cur, (anchor + step).min(win_end))
        };
        self.selected_slot = Some(ScheduleTimeSlot {
            day,
            start_min: s as u16,
            end_min: e as u16,
        });
    }

    /// Finishes the empty time-slot selection and emits [`ScheduleAction::SlotSelected`].
    /// Only emits when an active slot-selection gesture is in progress.
    pub fn commit_slot_select(&mut self) -> ScheduleAction {
        if self.slot_drag_anchor.take().is_none() {
            return ScheduleAction::None;
        }
        if let Some(slot) = self.selected_slot {
            self.last_announcement = format!(
                "Selected slot {:02}:{:02} to {:02}:{:02}",
                slot.start_min / 60,
                slot.start_min % 60,
                slot.end_min / 60,
                slot.end_min % 60
            );
            ScheduleAction::SlotSelected(slot)
        } else {
            ScheduleAction::None
        }
    }

    /// Begins a drag-to-move or drag-to-resize gesture for `event_id`.
    pub fn begin_drag(
        &mut self,
        event_id: &str,
        mode: ScheduleDragMode,
        grab_offset_min: i32,
    ) -> bool {
        self.begin_drag_with_day_offset(event_id, mode, grab_offset_min, 0)
    }

    /// Begins a drag gesture preserving the grabbed day index inside a multi-day spanning bar.
    pub fn begin_drag_with_day_offset(
        &mut self,
        event_id: &str,
        mode: ScheduleDragMode,
        grab_offset_min: i32,
        grab_day_offset: i64,
    ) -> bool {
        let Some(ev) = self.events.iter().find(|e| e.id == event_id).cloned() else {
            return false;
        };
        let allowed = match mode {
            ScheduleDragMode::Move => ev.draggable,
            ScheduleDragMode::ResizeStart | ScheduleDragMode::ResizeEnd => {
                ev.resizable && !ev.all_day
            }
        };
        if !allowed {
            return false;
        }
        self.drag_session = Some(ScheduleDragSession {
            event_id: ev.id.clone(),
            mode,
            preview_start_date: ev.start_date,
            preview_end_date: ev.end_date,
            preview_start_min: ev.start_min,
            preview_end_min: ev.end_min,
            preview_all_day: ev.all_day,
            origin: ev,
            grab_offset_min,
            grab_day_offset: grab_day_offset.max(0),
        });
        true
    }

    /// Updates the in-flight drag preview using scroll-clipped pointer coordinates and all-day zone hit.
    #[allow(clippy::too_many_arguments)]
    pub fn update_drag(
        &mut self,
        target_day: CalendarDate,
        pointer_y_px: f32,
        scroll_top_px: f32,
        viewport_height_px: f32,
        in_all_day_zone: bool,
    ) {
        let tl = self.timeline_for(target_day);
        let Some(session) = self.drag_session.as_mut() else {
            return;
        };
        let preview = compute_drag_preview_for_timeline(
            session,
            tl,
            pointer_y_px,
            scroll_top_px,
            viewport_height_px,
            self.hour_height_px,
            self.start_hour,
            self.end_hour,
            self.snap_minutes,
            in_all_day_zone,
            self.default_timed_duration_min,
        );
        session.preview_start_date = preview.start_date;
        session.preview_end_date = preview.end_date;
        session.preview_start_min = preview.start_min;
        session.preview_end_min = preview.end_min;
        session.preview_all_day = preview.all_day;
    }

    /// Commits the active drag preview back into `self.events`, handling Move, Resize, and
    /// all-day ↔ timed conversion cleanly.
    pub fn commit_drag(&mut self) -> ScheduleAction {
        let Some(session) = self.drag_session.take() else {
            return ScheduleAction::None;
        };
        let Some(ev) = self.events.iter_mut().find(|e| e.id == session.event_id) else {
            return ScheduleAction::None;
        };
        let unchanged = ev.start_date == session.preview_start_date
            && ev.end_date == session.preview_end_date
            && ev.start_min == session.preview_start_min
            && ev.end_min == session.preview_end_min
            && ev.all_day == session.preview_all_day;
        if unchanged {
            return ScheduleAction::None;
        }
        let was_all_day = ev.all_day;
        ev.start_date = session.preview_start_date;
        ev.end_date = session.preview_end_date;
        ev.start_min = session.preview_start_min;
        ev.end_min = session.preview_end_min;
        ev.all_day = session.preview_all_day;
        let updated = ev.clone();
        self.content_version = self.content_version.wrapping_add(1);

        if was_all_day != updated.all_day {
            self.last_announcement = format!(
                "Converted {} to {}",
                updated.title,
                if updated.all_day { "all-day" } else { "timed" }
            );
            ScheduleAction::EventConverted(updated)
        } else if session.mode == ScheduleDragMode::Move {
            self.last_announcement = format!("Moved {}", updated.title);
            ScheduleAction::EventMoved(updated)
        } else {
            self.last_announcement = format!("Resized {}", updated.title);
            ScheduleAction::EventResized(updated)
        }
    }

    /// Cancels an in-flight drag gesture without mutating `self.events`.
    pub fn cancel_drag(&mut self) -> ScheduleAction {
        if self.drag_session.take().is_some() {
            self.last_announcement = "Cancelled drag".to_owned();
            ScheduleAction::DragCancelled
        } else {
            ScheduleAction::None
        }
    }

    /// RTL-aware keyboard handler (`ArrowLeft`/`ArrowRight`, `PageUp`/`PageDown`, `Escape`, `t`/`m`/`w`/`d`/`a`).
    pub fn handle_key(&mut self, key: &str, is_rtl: bool) -> ScheduleAction {
        match key {
            "Escape" => {
                let had_slot = self.slot_drag_anchor.take().is_some();
                if self.drag_session.is_some() {
                    return self.cancel_drag();
                }
                if had_slot {
                    self.selected_slot = None;
                    self.last_announcement = "Cancelled selection".to_owned();
                    return ScheduleAction::DragCancelled;
                }
                ScheduleAction::None
            }
            "ArrowLeft" => self.step_period(if is_rtl { 1 } else { -1 }),
            "ArrowRight" => self.step_period(if is_rtl { -1 } else { 1 }),
            "PageUp" => self.step_period(-1),
            "PageDown" => self.step_period(1),
            "t" | "T" => self.go_today(),
            "m" | "M" => self.set_mode(ScheduleViewMode::Month),
            "w" | "W" => self.set_mode(ScheduleViewMode::Week),
            "d" | "D" => self.set_mode(ScheduleViewMode::Day),
            "a" | "A" => self.set_mode(ScheduleViewMode::Agenda),
            _ => ScheduleAction::None,
        }
    }
}

/// Reactive handle returned by [`use_schedule_state`].
#[derive(Clone, Copy)]
pub struct ScheduleHandle {
    state: LocalSignal<ScheduleState>,
}

impl ScheduleHandle {
    /// Reads a projection of the schedule state reactively.
    pub fn with_state<R>(&self, f: impl FnOnce(&ScheduleState) -> R) -> R {
        self.state.with(f)
    }

    /// Mutates the schedule state in place and returns its result.
    pub fn update<R>(&self, f: impl FnOnce(&mut ScheduleState) -> R) -> R {
        self.state.with_mut(f)
    }

    /// Replaces the event list.
    pub fn set_events(&self, events: Vec<ScheduleEvent>) {
        self.state.with_mut(|s| {
            s.events = events;
            s.content_version = s.content_version.wrapping_add(1);
        });
    }

    /// Replaces availability shading bands.
    pub fn set_availability(&self, bands: Vec<ScheduleAvailabilityBand>) {
        self.state.with_mut(|s| {
            s.availability = bands;
            s.content_version = s.content_version.wrapping_add(1);
        });
    }

    /// Returns the active [`ScheduleViewMode`].
    pub fn mode(&self) -> ScheduleViewMode {
        self.state.with(|s| s.mode)
    }

    /// Switches layout mode.
    pub fn set_mode(&self, mode: ScheduleViewMode) -> ScheduleAction {
        self.update(|s| s.set_mode(mode))
    }

    /// Steps by `delta` periods.
    pub fn step_period(&self, delta: i32) -> ScheduleAction {
        self.update(|s| s.step_period(delta))
    }

    /// Jumps to `today`.
    pub fn go_today(&self) -> ScheduleAction {
        self.update(ScheduleState::go_today)
    }

    /// Selects an event by id.
    pub fn select_event(&self, id: &str) -> ScheduleAction {
        self.update(|s| s.select_event(id))
    }

    /// Handles a keyboard event with RTL awareness.
    pub fn handle_key(&self, key: &str, is_rtl: bool) -> ScheduleAction {
        self.update(|s| s.handle_key(key, is_rtl))
    }
}

/// Creates a reactive [`ScheduleHandle`] anchored on `anchor_date`.
pub fn use_schedule_state(anchor_date: CalendarDate, events: Vec<ScheduleEvent>) -> ScheduleHandle {
    ScheduleHandle {
        state: LocalSignal::new(ScheduleState::new(anchor_date, events)),
    }
}
