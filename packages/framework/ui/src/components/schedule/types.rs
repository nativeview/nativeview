//! Typed data structures for [`super::TimeGridScheduleView`] and [`super::ScheduleState`].

use nativeview_abi::ColorRgba;
use nativeview_i18n::CalendarDate;

use crate::theme::Theme;

/// Default vertical pixel height per hour row in Week/Day time grids.
pub const DEFAULT_HOUR_HEIGHT_PX: f32 = 56.0;
/// Default drag/selection snapping increment in minutes.
pub const DEFAULT_SNAP_MINUTES: u16 = 15;
/// Minimum duration of a resized or created timed event in minutes.
pub const DEFAULT_MIN_DURATION_MINUTES: u16 = 15;

/// Active calendar layout mode for [`super::TimeGridScheduleView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScheduleViewMode {
    /// 6×7 localized monthly calendar with multi-day spanning bars and `+N more` overflow popovers.
    Month,
    /// 7-day vertical time grid with all-day header strip and side-by-side overlap partitioning.
    #[default]
    Week,
    /// Single-day high-resolution time grid with availability shading and drag-to-move/resize.
    Day,
    /// Chronological grouped agenda list over the visible window.
    Agenda,
}

impl ScheduleViewMode {
    /// Human-readable short toolbar label.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Month => "Month",
            Self::Week => "Week",
            Self::Day => "Day",
            Self::Agenda => "Agenda",
        }
    }
}

/// Semantic visual tone for a [`ScheduleEvent`] derived strictly from [`Theme`] tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScheduleTone {
    /// Primary accent highlight.
    #[default]
    Accent,
    /// Positive / confirmed tone.
    Success,
    /// Caution / tentative tone.
    Warning,
    /// Critical / conflict tone.
    Danger,
    /// Neutral muted surface.
    Neutral,
}

impl ScheduleTone {
    /// Resolves `(background, border, foreground)` directly from `theme` (zero hardcoded colors).
    #[inline]
    pub fn colors(self, theme: &Theme) -> (ColorRgba, ColorRgba, ColorRgba) {
        match self {
            Self::Accent => (
                theme.status.accent.subtle,
                theme.status.accent.border,
                theme.text.primary,
            ),
            Self::Success => (
                theme.status.success.subtle,
                theme.status.success.border,
                theme.text.primary,
            ),
            Self::Warning => (
                theme.status.warning.subtle,
                theme.status.warning.border,
                theme.text.primary,
            ),
            Self::Danger => (
                theme.status.danger.subtle,
                theme.status.danger.border,
                theme.text.primary,
            ),
            Self::Neutral => (
                theme.surface.sunken,
                theme.border.strong,
                theme.text.primary,
            ),
        }
    }
}

/// Availability shading band category drawn behind scheduled events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AvailabilityKind {
    /// Open working / bookable hours.
    #[default]
    Available,
    /// Blocked / unavailable hours.
    Busy,
    /// Out-of-office / holiday band.
    OutOfOffice,
    /// Preferred focus / priority booking window.
    Preferred,
}

impl AvailabilityKind {
    /// Resolves subtle surface fill and accent stripe from `theme`.
    #[inline]
    pub fn colors(self, theme: &Theme) -> (ColorRgba, ColorRgba) {
        match self {
            Self::Available => (theme.status.success.subtle, theme.status.success.border),
            Self::Busy => (theme.surface.sunken, theme.border.subtle),
            Self::OutOfOffice => (theme.status.warning.subtle, theme.status.warning.border),
            Self::Preferred => (theme.status.accent.subtle, theme.status.accent.border),
        }
    }
}

/// One scheduled calendar event (all-day, multi-day spanning, timed, or overnight).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleEvent {
    /// Stable unique event identifier.
    pub id: String,
    /// Primary visible event title.
    pub title: String,
    /// Optional secondary subtitle (location, room, or attendees).
    pub subtitle: Option<String>,
    /// Inclusive start civil date.
    pub start_date: CalendarDate,
    /// Start minute of `start_date` (`0..=1500`; ignored when `all_day` is `true`).
    pub start_min: u16,
    /// Inclusive end civil date (may equal `start_date` or span later days).
    pub end_date: CalendarDate,
    /// End minute of `end_date` (`0..=1500`; ignored when `all_day` is `true`).
    pub end_min: u16,
    /// Whether this event lives in the all-day spanning header strip.
    pub all_day: bool,
    /// Semantic color tone.
    pub tone: ScheduleTone,
    /// Whether this event may be dragged to move or convert between all-day and timed.
    pub draggable: bool,
    /// Whether this event exposes start/end drag-to-resize handles.
    pub resizable: bool,
}

impl ScheduleEvent {
    /// Creates a timed single-day event on `date` from `start_min` to `end_min`.
    pub fn timed(
        id: impl Into<String>,
        title: impl Into<String>,
        date: CalendarDate,
        start_min: u16,
        end_min: u16,
    ) -> Self {
        let s = start_min.min(1440);
        let e = end_min.max(s).min(1500);
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            start_date: date,
            start_min: s,
            end_date: date,
            end_min: e,
            all_day: false,
            tone: ScheduleTone::Accent,
            draggable: true,
            resizable: true,
        }
    }

    /// Creates a timed event spanning across dates (e.g. an overnight shift).
    pub fn timed_span(
        id: impl Into<String>,
        title: impl Into<String>,
        start_date: CalendarDate,
        start_min: u16,
        end_date: CalendarDate,
        end_min: u16,
    ) -> Self {
        let end = if end_date < start_date {
            start_date
        } else {
            end_date
        };
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            start_date,
            start_min: start_min.min(1440),
            end_date: end,
            end_min: end_min.min(1440),
            all_day: false,
            tone: ScheduleTone::Accent,
            draggable: true,
            resizable: true,
        }
    }

    /// Creates an all-day event spanning `start_date..=end_date`.
    pub fn all_day_span(
        id: impl Into<String>,
        title: impl Into<String>,
        start_date: CalendarDate,
        end_date: CalendarDate,
    ) -> Self {
        let end = if end_date < start_date {
            start_date
        } else {
            end_date
        };
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            start_date,
            start_min: 0,
            end_date: end,
            end_min: 1440,
            all_day: true,
            tone: ScheduleTone::Accent,
            draggable: true,
            resizable: true,
        }
    }

    /// Sets the semantic color tone.
    pub fn tone(mut self, tone: ScheduleTone) -> Self {
        self.tone = tone;
        self
    }

    /// Attaches an optional subtitle (room, owner, or status).
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Configures drag-to-move and drag-to-resize permissions.
    pub fn editable(mut self, draggable: bool, resizable: bool) -> Self {
        self.draggable = draggable;
        self.resizable = resizable;
        self
    }
}

/// Availability shading band rendered beneath scheduled events on `day`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleAvailabilityBand {
    /// Target civil date.
    pub day: CalendarDate,
    /// Inclusive start minute (`0..1440`).
    pub start_min: u16,
    /// Exclusive end minute (`start_min..=1500`).
    pub end_min: u16,
    /// Semantic availability category.
    pub kind: AvailabilityKind,
    /// Optional short label rendered inside the shaded band.
    pub label: Option<String>,
}

/// Selected empty time-slot range created by pointer click/drag or keyboard selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduleTimeSlot {
    /// Target civil date.
    pub day: CalendarDate,
    /// Start minute of the selected range.
    pub start_min: u16,
    /// End minute of the selected range (`>= start_min`).
    pub end_min: u16,
}

/// Daylight-saving-aware per-day timeline descriptor (23h spring-forward, 24h standard, 25h fall-back).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayTimeline {
    /// Civil date for this column.
    pub date: CalendarDate,
    /// Total logical minutes in this day (`1380` for 23h DST, `1440` normal, `1500` for 25h DST).
    pub day_minutes: u16,
    /// Optional minute where a spring-forward skipped hour begins (e.g. `120` for 02:00).
    pub skipped_hour_start: Option<u16>,
    /// Optional minute where a fall-back repeated hour begins.
    pub repeated_hour_start: Option<u16>,
}

impl DayTimeline {
    /// Standard 24-hour (`1440`-minute) day timeline.
    #[inline]
    pub const fn standard(date: CalendarDate) -> Self {
        Self {
            date,
            day_minutes: 1440,
            skipped_hour_start: None,
            repeated_hour_start: None,
        }
    }

    /// Spring-forward 23-hour (`1380`-minute) DST transition day.
    #[inline]
    pub const fn spring_forward(date: CalendarDate, skipped_hour_start: u16) -> Self {
        Self {
            date,
            day_minutes: 1380,
            skipped_hour_start: Some(skipped_hour_start),
            repeated_hour_start: None,
        }
    }

    /// Fall-back 25-hour (`1500`-minute) DST transition day.
    #[inline]
    pub const fn fall_back(date: CalendarDate, repeated_hour_start: u16) -> Self {
        Self {
            date,
            day_minutes: 1500,
            skipped_hour_start: None,
            repeated_hour_start: Some(repeated_hour_start),
        }
    }
}

/// Active interactive drag gesture type on a [`ScheduleEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleDragMode {
    /// Moving the entire event (preserving duration or converting all-day ↔ timed).
    Move,
    /// Resizing the start edge of a timed event.
    ResizeStart,
    /// Resizing the end edge of a timed event.
    ResizeEnd,
}

/// In-flight drag session state for moving or resizing a scheduled event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleDragSession {
    /// Identifier of the event being dragged.
    pub event_id: String,
    /// Drag operation mode.
    pub mode: ScheduleDragMode,
    /// Snapshot of the original event before drag began (used on `Escape` cancel).
    pub origin: ScheduleEvent,
    /// Pointer offset from event start in minutes when dragging a timed event.
    pub grab_offset_min: i32,
    /// Day offset within a multi-day spanning bar when grabbing an interior day.
    pub grab_day_offset: i64,
    /// Current snapped preview start date.
    pub preview_start_date: CalendarDate,
    /// Current snapped preview end date.
    pub preview_end_date: CalendarDate,
    /// Current snapped preview start minute.
    pub preview_start_min: u16,
    /// Current snapped preview end minute.
    pub preview_end_min: u16,
    /// Whether the preview currently targets the all-day header zone.
    pub preview_all_day: bool,
}

/// Semantic outcome emitted by [`super::ScheduleState`] mutations and keyboard handlers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScheduleAction {
    /// No state transition occurred.
    None,
    /// Active layout mode changed.
    ModeChanged(ScheduleViewMode),
    /// Visible anchor date navigated.
    Navigated(CalendarDate),
    /// An event was selected or focused.
    EventSelected(String),
    /// A drag-to-move committed updated event dates/times.
    EventMoved(ScheduleEvent),
    /// A drag-to-resize committed updated event bounds.
    EventResized(ScheduleEvent),
    /// A drag converted an event between all-day and timed modes.
    EventConverted(ScheduleEvent),
    /// An empty time-slot range was selected.
    SlotSelected(ScheduleTimeSlot),
    /// `+N more` overflow popover opened for a day.
    OverflowOpened(CalendarDate),
    /// `+N more` overflow popover closed.
    OverflowClosed,
    /// In-flight drag was cancelled via `Escape`.
    DragCancelled,
}
