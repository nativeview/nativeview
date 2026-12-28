//! Cross-cutting UI craft policies:
//! - Cap-height / `text-box-trim` alignment math ([`compute_text_box_trim`], [`text_box_trim_style`])
//! - App-overridable [`CursorPolicy`] theme default (pointer cursor for navigation links, default
//!   cursor for in-place controls)
//! - Repeat-submit flight guard ([`SubmitFlightGuard`], [`use_submit_flight_guard`]) dropping
//!   duplicate clicks while an async press is in flight.

use nativeview_reactive::{LocalSignal, provide_context, try_use_context};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;

// ---------------------------------------------------------------------------
// 1. Cap-height / `text-box-trim` optical alignment helper
// ---------------------------------------------------------------------------

/// Vertical font-metric ratios relative to `1em` (`font_size_px`) used for cap-height / baseline
/// box trimming across all backends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontCapMetrics {
    /// Capital letter height above the baseline as a fraction of `font_size` (typically `0.70–0.73`).
    pub cap_height_ratio: f32,
    /// Typographic ascender above the baseline as a fraction of `font_size` (typically `0.88–0.92`).
    pub ascent_ratio: f32,
    /// Typographic descender below the baseline as a fraction of `font_size` (typically `0.20–0.25`).
    pub descent_ratio: f32,
}

impl Default for FontCapMetrics {
    #[inline]
    fn default() -> Self {
        Self::SYSTEM_SANS
    }
}

impl FontCapMetrics {
    /// Cross-platform system UI sans-serif average (SF Pro / Segoe UI / Roboto).
    pub const SYSTEM_SANS: Self = Self {
        cap_height_ratio: 0.72,
        ascent_ratio: 0.88,
        descent_ratio: 0.22,
    };

    /// Inter metrics (`capHeight = 727/1000`).
    pub const INTER: Self = Self {
        cap_height_ratio: 0.727,
        ascent_ratio: 0.90,
        descent_ratio: 0.22,
    };

    /// Apple SF Pro Text metrics.
    pub const SF_PRO: Self = Self {
        cap_height_ratio: 0.705,
        ascent_ratio: 0.88,
        descent_ratio: 0.22,
    };

    /// Editorial serif metrics (Georgia / Charter / Iowan Old Style).
    pub const EDITORIAL_SERIF: Self = Self {
        cap_height_ratio: 0.68,
        ascent_ratio: 0.89,
        descent_ratio: 0.24,
    };

    /// Monospace code font metrics (JetBrains Mono / SF Mono).
    pub const MONOSPACE: Self = Self {
        cap_height_ratio: 0.70,
        ascent_ratio: 0.88,
        descent_ratio: 0.22,
    };
}

/// Which half-leading edges [`compute_text_box_trim`] removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextBoxTrimMode {
    /// Trim both the leading above cap-height and below the alphabetic baseline.
    #[default]
    Both,
    /// Trim only above cap-height.
    Start,
    /// Trim only below the alphabetic baseline.
    End,
    /// Disable trimming (`0.0` adjustment).
    None,
}

/// Computed negative margin trims and resulting optical vertical shift in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextBoxTrimAdjustment {
    /// Negative top margin (`<= 0.0`) removing extra leading above the cap line.
    pub margin_top_px: f32,
    /// Negative bottom margin (`<= 0.0`) removing descender/leading below the alphabetic baseline.
    pub margin_bottom_px: f32,
    /// Net vertical centering shift (`(trim_bottom - trim_top) * 0.5`).
    pub optical_y_shift_px: f32,
}

/// Computes exact cap-height and alphabetic-baseline leading trim offsets in logical pixels with
/// **zero heap allocations**. Safe on `NaN`, infinite, negative, or inverted font metrics.
pub fn compute_text_box_trim(
    font_size_px: f32,
    line_height_ratio: f32,
    metrics: FontCapMetrics,
    mode: TextBoxTrimMode,
) -> TextBoxTrimAdjustment {
    if mode == TextBoxTrimMode::None
        || !font_size_px.is_finite()
        || font_size_px <= 0.0
        || !line_height_ratio.is_finite()
        || line_height_ratio <= 0.0
    {
        return TextBoxTrimAdjustment::default();
    }

    let ascent = if metrics.ascent_ratio.is_finite() {
        metrics.ascent_ratio.clamp(0.5, 1.3)
    } else {
        FontCapMetrics::SYSTEM_SANS.ascent_ratio
    };
    let descent = if metrics.descent_ratio.is_finite() {
        metrics.descent_ratio.clamp(0.0, 0.6)
    } else {
        FontCapMetrics::SYSTEM_SANS.descent_ratio
    };
    let cap_hi = ascent.max(0.4);
    let cap = if metrics.cap_height_ratio.is_finite() {
        metrics.cap_height_ratio.clamp(0.4, cap_hi)
    } else {
        FontCapMetrics::SYSTEM_SANS.cap_height_ratio.min(cap_hi)
    };
    let content_ratio = ascent + descent;
    let half_leading_ratio = ((line_height_ratio - content_ratio) * 0.5).max(0.0);

    let trim_top = (half_leading_ratio + (ascent - cap)).max(0.0) * font_size_px;
    let trim_bottom = (half_leading_ratio + descent).max(0.0) * font_size_px;

    let (margin_top_px, margin_bottom_px) = match mode {
        TextBoxTrimMode::Both => (-trim_top, -trim_bottom),
        TextBoxTrimMode::Start => (-trim_top, 0.0),
        TextBoxTrimMode::End => (0.0, -trim_bottom),
        TextBoxTrimMode::None => (0.0, 0.0),
    };

    TextBoxTrimAdjustment {
        margin_top_px,
        margin_bottom_px,
        optical_y_shift_px: (trim_bottom - trim_top) * 0.5,
    }
}

/// Builds a [`TypedStyle`] applying cap-height / alphabetic-baseline trimming via negative margins
/// so labels, buttons, and icon+text rows optically center across every rendering backend.
#[inline]
pub fn text_box_trim_style(
    font_size_px: f32,
    line_height_ratio: f32,
    metrics: FontCapMetrics,
    mode: TextBoxTrimMode,
) -> TypedStyle {
    let adj = compute_text_box_trim(font_size_px, line_height_ratio, metrics, mode);
    let mut style = TypedStyle::new();
    if adj.margin_top_px != 0.0 {
        style = style.margin_top(adj.margin_top_px);
    }
    if adj.margin_bottom_px != 0.0 {
        style = style.margin_bottom(adj.margin_bottom_px);
    }
    style
}

// ---------------------------------------------------------------------------
// 2. CursorPolicy (navigation link = pointer, in-place control = default)
// ---------------------------------------------------------------------------

/// Semantic interaction role queried against [`CursorPolicy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlCursorRole {
    /// Navigation link opening another route, page, or external destination.
    NavigationLink,
    /// In-place UI control (button, checkbox, switch, tab, segmented item, disclosure).
    InPlaceControl,
    /// Editable text input or selectable document field.
    TextInput,
    /// Draggable handle or pannable surface.
    GrabHandle,
    /// Disabled / non-interactive control.
    Disabled,
}

/// Theme-level cursor convention: pointer hand for navigation links, platform default arrow for
/// in-place controls, and app-overridable via [`provide_cursor_policy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CursorPolicy {
    /// Cursor for navigation links (default [`CursorKind::Pointer`]).
    pub navigation_link: CursorKind,
    /// Cursor for in-place buttons and form controls (default [`CursorKind::Default`]).
    pub in_place_control: CursorKind,
    /// Cursor for disabled controls (default [`CursorKind::Default`] — never `Pointer`).
    pub disabled: CursorKind,
}

impl Default for CursorPolicy {
    #[inline]
    fn default() -> Self {
        Self::CRAFT
    }
}

impl CursorPolicy {
    /// Native-app craft default: `Pointer` exclusively for navigation links, `Default` arrow for
    /// in-place buttons/controls and disabled controls.
    pub const CRAFT: Self = Self {
        navigation_link: CursorKind::Pointer,
        in_place_control: CursorKind::Default,
        disabled: CursorKind::Default,
    };

    /// Classic web override: `Pointer` for both navigation links and in-place controls.
    pub const CLASSIC_WEB: Self = Self {
        navigation_link: CursorKind::Pointer,
        in_place_control: CursorKind::Pointer,
        disabled: CursorKind::Default,
    };

    /// Resolves the [`CursorKind`] for `role` with zero allocations.
    #[inline]
    pub const fn resolve(self, role: ControlCursorRole) -> CursorKind {
        match role {
            ControlCursorRole::NavigationLink => self.navigation_link,
            ControlCursorRole::InPlaceControl => self.in_place_control,
            ControlCursorRole::TextInput => CursorKind::Text,
            ControlCursorRole::GrabHandle => CursorKind::Grab,
            ControlCursorRole::Disabled => self.disabled,
        }
    }
}

/// Installs an app-overridable [`CursorPolicy`] signal in the current reactive scope.
pub fn provide_cursor_policy(policy: CursorPolicy) -> LocalSignal<CursorPolicy> {
    let sig = LocalSignal::new(policy);
    provide_context(sig);
    sig
}

/// Reads the nearest scoped [`CursorPolicy`], defaulting to [`CursorPolicy::CRAFT`] with zero
/// heap allocations.
#[inline]
pub fn use_cursor_policy() -> CursorPolicy {
    try_use_context::<LocalSignal<CursorPolicy>>().map_or(CursorPolicy::CRAFT, |sig| sig.get())
}

// ---------------------------------------------------------------------------
// 3. Repeat-Submit Guard (`SubmitFlightGuard`)
// ---------------------------------------------------------------------------

/// Monotonic non-zero token uniquely identifying one in-flight submission attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubmitTicket(u64);

impl SubmitTicket {
    /// Raw monotonic generation number (`>= 1`).
    #[inline]
    pub const fn id(self) -> u64 {
        self.0
    }
}

/// Outcome of attempting to start an async press/submit action via [`SubmitFlightGuard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitAttempt {
    /// Lock acquired: caller may dispatch the async action and must later pass the [`SubmitTicket`]
    /// to [`SubmitFlightGuard::complete`] or [`SubmitFlightGuard::fail`].
    Acquired(SubmitTicket),
    /// Dropped because an earlier press is still in flight.
    DroppedInFlight,
    /// Dropped because a post-completion debounce cooldown has not yet elapsed.
    DroppedCooldown,
}

impl SubmitAttempt {
    /// Returns the acquired [`SubmitTicket`], or `None` when the duplicate press was dropped.
    #[inline]
    pub const fn ticket(self) -> Option<SubmitTicket> {
        match self {
            Self::Acquired(t) => Some(t),
            Self::DroppedInFlight | Self::DroppedCooldown => None,
        }
    }
}

/// Pure, `Copy`, zero-allocation repeat-submit guard preventing duplicate Create / Pay / Send
/// activations while an async press is in flight (with optional safety timeout and post-success
/// cooldown).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubmitFlightGuard {
    active_ticket: Option<SubmitTicket>,
    started_at_ms: u64,
    cooldown_until_ms: Option<u64>,
    next_ticket_id: u64,
    cooldown_ms: u64,
    timeout_ms: u64,
    dropped_count: u32,
}

impl Default for SubmitFlightGuard {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl SubmitFlightGuard {
    /// Creates a new [`SubmitFlightGuard`] with no post-success cooldown and no timeout.
    #[inline]
    pub const fn new() -> Self {
        Self {
            active_ticket: None,
            started_at_ms: 0,
            cooldown_until_ms: None,
            next_ticket_id: 1,
            cooldown_ms: 0,
            timeout_ms: 0,
            dropped_count: 0,
        }
    }

    /// Configures a post-success debounce window in milliseconds. Failures bypass cooldown so the
    /// user can retry immediately.
    #[inline]
    pub const fn with_cooldown_ms(mut self, cooldown_ms: u64) -> Self {
        self.cooldown_ms = cooldown_ms;
        self
    }

    /// Configures an optional safety timeout in milliseconds after which an abandoned in-flight
    /// ticket auto-expires so the control can never remain permanently wedged.
    #[inline]
    pub const fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    #[inline]
    fn expire_if_timed_out(&mut self, now_ms: u64) {
        if self.active_ticket.is_some()
            && self.timeout_ms > 0
            && now_ms.saturating_sub(self.started_at_ms) >= self.timeout_ms
        {
            self.active_ticket = None;
        }
    }

    /// Returns `true` when an async submission is currently in flight at `now_ms`.
    #[inline]
    pub const fn is_in_flight(&self, now_ms: u64) -> bool {
        if self.active_ticket.is_none() {
            return false;
        }
        if self.timeout_ms > 0 && now_ms.saturating_sub(self.started_at_ms) >= self.timeout_ms {
            return false;
        }
        true
    }

    /// Returns the total number of duplicate presses dropped by this guard.
    #[inline]
    pub const fn dropped_count(&self) -> u32 {
        self.dropped_count
    }

    /// Attempts to begin an async submission at `now_ms`. Strictly zero-allocation.
    pub fn try_begin(&mut self, now_ms: u64) -> SubmitAttempt {
        self.expire_if_timed_out(now_ms);
        if self.active_ticket.is_some() {
            self.dropped_count = self.dropped_count.saturating_add(1);
            return SubmitAttempt::DroppedInFlight;
        }
        if let Some(until) = self.cooldown_until_ms {
            if now_ms < until {
                self.dropped_count = self.dropped_count.saturating_add(1);
                return SubmitAttempt::DroppedCooldown;
            }
            self.cooldown_until_ms = None;
        }
        let id = self.next_ticket_id.max(1);
        self.next_ticket_id = id.wrapping_add(1).max(1);
        let ticket = SubmitTicket(id);
        self.active_ticket = Some(ticket);
        self.started_at_ms = now_ms;
        SubmitAttempt::Acquired(ticket)
    }

    /// Marks the active submission as succeeded if `ticket` is still active and has not timed out
    /// at `now_ms`. Stale or expired tickets return `false`.
    pub fn complete(&mut self, ticket: SubmitTicket, now_ms: u64) -> bool {
        self.expire_if_timed_out(now_ms);
        if self.active_ticket != Some(ticket) {
            return false;
        }
        self.active_ticket = None;
        self.cooldown_until_ms =
            (self.cooldown_ms > 0).then(|| now_ms.saturating_add(self.cooldown_ms));
        true
    }

    /// Marks the active submission as failed if `ticket` is still active and has not timed out at
    /// `now_ms`, releasing immediately without cooldown so the user can retry right away.
    pub fn fail(&mut self, ticket: SubmitTicket, now_ms: u64) -> bool {
        self.expire_if_timed_out(now_ms);
        if self.active_ticket != Some(ticket) {
            return false;
        }
        self.active_ticket = None;
        self.cooldown_until_ms = None;
        true
    }

    /// Forces the guard back to idle (e.g. on form reset).
    #[inline]
    pub fn reset(&mut self) {
        self.active_ticket = None;
        self.cooldown_until_ms = None;
    }
}

/// Copyable reactive handle owning a [`SubmitFlightGuard`].
#[derive(Clone, Copy)]
pub struct SubmitFlightHandle {
    guard: LocalSignal<SubmitFlightGuard>,
}

/// Allocates a scope-owned [`SubmitFlightHandle`].
pub fn use_submit_flight_guard(guard: SubmitFlightGuard) -> SubmitFlightHandle {
    SubmitFlightHandle {
        guard: LocalSignal::new(guard),
    }
}

impl SubmitFlightHandle {
    /// Attempts to acquire the flight lock at `now_ms`.
    pub fn try_begin(self, now_ms: u64) -> SubmitAttempt {
        let mut next = self.guard.peek();
        let attempt = next.try_begin(now_ms);
        self.guard.set(next);
        attempt
    }

    /// Completes an in-flight ticket at `now_ms`.
    pub fn complete(self, ticket: SubmitTicket, now_ms: u64) -> bool {
        let mut next = self.guard.peek();
        let ok = next.complete(ticket, now_ms);
        if ok {
            self.guard.set(next);
        }
        ok
    }

    /// Fails an in-flight ticket at `now_ms` so the user can retry immediately.
    pub fn fail(self, ticket: SubmitTicket, now_ms: u64) -> bool {
        let mut next = self.guard.peek();
        let ok = next.fail(ticket, now_ms);
        if ok {
            self.guard.set(next);
        }
        ok
    }

    /// Tracks whether a submission is currently in flight at `now_ms`.
    #[inline]
    pub fn is_in_flight(self, now_ms: u64) -> bool {
        self.guard.get().is_in_flight(now_ms)
    }

    /// Tracks the count of duplicate clicks dropped.
    #[inline]
    pub fn dropped_count(self) -> u32 {
        self.guard.get().dropped_count()
    }

    /// Resets the flight guard to idle.
    pub fn reset(self) {
        let mut next = self.guard.peek();
        next.reset();
        self.guard.set(next);
    }
}
