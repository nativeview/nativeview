//! Scheduling calendar and time-grid primitive (`TimeGridScheduleView`): Month, Week, Day, and
//! Agenda layouts, deterministic interval-graph overlap partitioning, multi-day spanning bars,
//! overnight event splitting, `+N more` overflow popovers, scroll-clipped drag-to-move / resize
//! with all-day ↔ timed conversion, time-slot selection, and availability shading overlays.

pub mod all_day;
pub mod drag;
pub mod layout;
pub mod state;
pub mod time_grid;
pub mod time_grid_column;
pub mod types;
pub mod view;
pub mod views_extra;

#[cfg(test)]
mod dst_regressions;
#[cfg(test)]
mod tests;

pub use drag::{ScheduleDragPreview, compute_drag_preview, snap_minute};
pub use layout::{
    AgendaDayGroup, AllDaySpanBar, DayOverflow, MonthWeekLayout, PositionedEventSegment,
    SplitEventsResult, layout_agenda, layout_month_weeks, layout_spanning_bars,
    partition_day_overlaps, split_events_for_range,
};
pub use state::{ScheduleHandle, ScheduleState, use_schedule_state};
pub use types::{
    AvailabilityKind, DEFAULT_HOUR_HEIGHT_PX, DEFAULT_MIN_DURATION_MINUTES, DEFAULT_SNAP_MINUTES,
    DayTimeline, ScheduleAction, ScheduleAvailabilityBand, ScheduleDragMode, ScheduleDragSession,
    ScheduleEvent, ScheduleTimeSlot, ScheduleTone, ScheduleViewMode,
};
pub use view::{ScheduleEventRenderContext, TimeGridScheduleView};
