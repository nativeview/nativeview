//! Pure headless geometry and interaction helpers for responsive table/card switching, top
//! horizontal scrollbar thumb synchronization (1:1 with body scroll, LTR/RTL), row hover
//! guidelines that fade under the active hovered row, and row drag-out activation.

/// Default container width threshold (in logical pixels) below which [`ResponsiveSwitchState`]
/// switches from tabular layout to stacked card layout.
pub const DEFAULT_CARD_BREAKPOINT_PX: f32 = 640.0;
/// Default hysteresis band (in logical pixels) preventing rapid table ↔ card oscillation at the
/// breakpoint boundary.
pub const DEFAULT_CARD_HYSTERESIS_PX: f32 = 16.0;
/// Default minimum horizontal thumb length in logical pixels for [`TopScrollbarMetrics`].
pub const DEFAULT_MIN_SCROLL_THUMB_PX: f32 = 36.0;
/// Default pointer displacement threshold in logical pixels before starting a row drag-out.
pub const DEFAULT_ROW_DRAG_SLOP_PX: f32 = 6.0;

/// Active presentation layout mode of a responsive data table.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TableLayoutMode {
    /// Full multi-column virtualized data table.
    #[default]
    Table = 0,
    /// Compact stacked card list for narrow containers / mobile viewports.
    Cards = 1,
}

/// Hysteresis-guarded responsive table ↔ card layout switch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResponsiveSwitchState {
    card_breakpoint_px: f32,
    hysteresis_px: f32,
    mode: TableLayoutMode,
}

impl Default for ResponsiveSwitchState {
    fn default() -> Self {
        Self::new(DEFAULT_CARD_BREAKPOINT_PX)
    }
}

impl ResponsiveSwitchState {
    /// Creates a [`ResponsiveSwitchState`] that switches to [`TableLayoutMode::Cards`] below
    /// `card_breakpoint_px`. Pass `0.0` to disable card switching.
    #[inline]
    pub const fn new(card_breakpoint_px: f32) -> Self {
        Self {
            card_breakpoint_px: if card_breakpoint_px > 0.0 {
                card_breakpoint_px
            } else {
                0.0
            },
            hysteresis_px: DEFAULT_CARD_HYSTERESIS_PX,
            mode: TableLayoutMode::Table,
        }
    }

    /// Configures hysteresis width in logical pixels (`0.0` disables hysteresis).
    #[inline]
    pub const fn with_hysteresis(mut self, hysteresis_px: f32) -> Self {
        self.hysteresis_px = if hysteresis_px > 0.0 {
            hysteresis_px
        } else {
            0.0
        };
        self
    }

    /// Current layout mode.
    #[inline]
    pub const fn mode(&self) -> TableLayoutMode {
        self.mode
    }

    /// Configured breakpoint in logical pixels (`0.0` = disabled).
    #[inline]
    pub const fn card_breakpoint_px(&self) -> f32 {
        self.card_breakpoint_px
    }

    /// Updates and returns the resolved [`TableLayoutMode`] for `container_width_px`.
    /// Zero allocations.
    pub fn update(&mut self, container_width_px: f32) -> TableLayoutMode {
        if self.card_breakpoint_px <= 0.0
            || !container_width_px.is_finite()
            || container_width_px <= 0.0
        {
            self.mode = TableLayoutMode::Table;
            return self.mode;
        }
        let half_h = self.hysteresis_px * 0.5;
        self.mode = match self.mode {
            TableLayoutMode::Table => {
                if container_width_px < self.card_breakpoint_px - half_h {
                    TableLayoutMode::Cards
                } else {
                    TableLayoutMode::Table
                }
            }
            TableLayoutMode::Cards => {
                if container_width_px >= self.card_breakpoint_px + half_h {
                    TableLayoutMode::Table
                } else {
                    TableLayoutMode::Cards
                }
            }
        };
        self.mode
    }
}

/// Geometry of a top horizontal scrollbar thumb synchronized 1:1 with the table body's horizontal
/// scroll offset.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TopScrollbarMetrics {
    /// Whether horizontal overflow exists (`content_width > viewport_width`).
    pub visible: bool,
    /// Proportional thumb length in logical pixels.
    pub thumb_width_px: f32,
    /// Physical leading (`left`) offset of the thumb inside `0..track_width` (mirrored in RTL).
    pub thumb_offset_px: f32,
    /// Normalized scroll ratio in `0.0..=1.0`.
    pub progress: f32,
}

impl TopScrollbarMetrics {
    /// Computes exact top scrollbar thumb metrics synced 1:1 with `scroll_x`. Zero allocations.
    pub fn compute(
        scroll_x: f64,
        content_width: f64,
        viewport_width: f64,
        track_width: f32,
        min_thumb_px: f32,
        is_rtl: bool,
    ) -> Self {
        if !scroll_x.is_finite()
            || !content_width.is_finite()
            || !viewport_width.is_finite()
            || !track_width.is_finite()
            || track_width <= 0.0
            || viewport_width <= 0.0
            || content_width <= viewport_width + 0.5
        {
            return Self::default();
        }
        let max_scroll = (content_width - viewport_width).max(1.0);
        let progress = (scroll_x.clamp(0.0, max_scroll) / max_scroll) as f32;
        let min_thumb = min_thumb_px.max(0.0).min(track_width);
        let raw_thumb = ((viewport_width / content_width) as f32) * track_width;
        let thumb_width_px = raw_thumb.clamp(min_thumb, track_width);
        let travel = (track_width - thumb_width_px).max(0.0);
        let logical_offset = progress * travel;
        let thumb_offset_px = if is_rtl {
            (travel - logical_offset).max(0.0)
        } else {
            logical_offset
        };
        Self {
            visible: true,
            thumb_width_px,
            thumb_offset_px,
            progress,
        }
    }

    /// Maps a thumb pointer drag displacement `delta_x_px` (relative to `start_scroll_x`) 1:1 back
    /// to body `scroll_x` (inverting direction in RTL). Zero allocations.
    pub fn scroll_x_for_drag_delta(
        start_scroll_x: f64,
        delta_x_px: f32,
        content_width: f64,
        viewport_width: f64,
        track_width: f32,
        min_thumb_px: f32,
        is_rtl: bool,
    ) -> f64 {
        if !delta_x_px.is_finite() || content_width <= viewport_width + 0.5 || track_width <= 0.0 {
            return 0.0;
        }
        let max_scroll = (content_width - viewport_width).max(0.0);
        let m = Self::compute(
            start_scroll_x,
            content_width,
            viewport_width,
            track_width,
            min_thumb_px,
            is_rtl,
        );
        let travel = f64::from((track_width - m.thumb_width_px).max(0.0));
        if travel <= 1e-4 {
            return 0.0;
        }
        let signed = if is_rtl {
            -f64::from(delta_x_px)
        } else {
            f64::from(delta_x_px)
        };
        (start_scroll_x + (signed / travel) * max_scroll).clamp(0.0, max_scroll)
    }

    /// Maps a click at `track_x_px` along the scrollbar track to a centered body `scroll_x`.
    /// Zero allocations.
    pub fn scroll_x_for_track_click(
        track_x_px: f32,
        content_width: f64,
        viewport_width: f64,
        track_width: f32,
        min_thumb_px: f32,
        is_rtl: bool,
    ) -> f64 {
        if !track_x_px.is_finite() || content_width <= viewport_width + 0.5 || track_width <= 0.0 {
            return 0.0;
        }
        let max_scroll = (content_width - viewport_width).max(0.0);
        let m = Self::compute(
            0.0,
            content_width,
            viewport_width,
            track_width,
            min_thumb_px,
            is_rtl,
        );
        let travel = (track_width - m.thumb_width_px).max(0.0);
        if travel <= 1e-4 {
            return 0.0;
        }
        let desired_phys = (track_x_px - m.thumb_width_px * 0.5).clamp(0.0, travel);
        let logical_ratio = if is_rtl {
            (travel - desired_phys) / travel
        } else {
            desired_phys / travel
        };
        (f64::from(logical_ratio) * max_scroll).clamp(0.0, max_scroll)
    }
}

/// Tracks the actively hovered row so row divider guidelines fade cleanly above and beneath the
/// active hovered row (honoring `ReducedMotion`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RowHoverState {
    hovered_row: Option<usize>,
}

impl RowHoverState {
    /// Creates an idle [`RowHoverState`].
    #[inline]
    pub const fn new() -> Self {
        Self { hovered_row: None }
    }

    /// Currently hovered visible row index, if any.
    #[inline]
    pub const fn hovered_row(&self) -> Option<usize> {
        self.hovered_row
    }

    /// Sets the hovered row index. Returns `true` if changed.
    #[inline]
    pub fn set_hovered(&mut self, row: Option<usize>) -> bool {
        if self.hovered_row == row {
            return false;
        }
        self.hovered_row = row;
        true
    }

    /// Clears hover only when `row` matches the currently hovered row (guards against out-of-order
    /// `PointerLeave` arriving after `PointerEnter` on the next row).
    #[inline]
    pub fn clear_if_matches(&mut self, row: usize) -> bool {
        if self.hovered_row == Some(row) {
            self.hovered_row = None;
            true
        } else {
            false
        }
    }

    /// Returns `true` when `row` is currently hovered.
    #[inline]
    pub const fn is_hovered(&self, row: usize) -> bool {
        matches!(self.hovered_row, Some(h) if h == row)
    }

    /// Opacity (`0.0` or `1.0`) for the bottom divider guideline of `row`: fades to `0.0` for the
    /// hovered row itself AND the row directly above it so the active row pill floats cleanly
    /// without harsh hairline collisions. Zero allocations.
    #[inline]
    pub const fn bottom_guideline_opacity(&self, row: usize) -> f32 {
        match self.hovered_row {
            Some(h) if h == row || row.saturating_add(1) == h => 0.0,
            _ => 1.0,
        }
    }

    /// Guideline opacity transition duration in milliseconds (`0` under reduced motion).
    #[inline]
    pub const fn transition_ms(reduced_motion: bool) -> u32 {
        if reduced_motion { 0 } else { 120 }
    }
}

/// Payload delivered to row drag-out hooks when the user drags one or more rows out of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct RowDragPayload<K> {
    /// Key of the row where the drag started.
    pub lead_key: K,
    /// Visible index of the lead row.
    pub lead_row: usize,
    /// All dragged row keys (when the lead row is selected, carries all selected rows; otherwise
    /// just `[lead_key]`).
    pub dragged_keys: Vec<K>,
    /// Current surface pointer X coordinate.
    pub pointer_x: f32,
    /// Current surface pointer Y coordinate.
    pub pointer_y: f32,
}

/// Lifecycle state for row drag-out pointer slop disambiguation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowDragTracker {
    slop_px: f32,
    armed_row: Option<usize>,
    start_x: f32,
    start_y: f32,
    active: bool,
}

impl Default for RowDragTracker {
    fn default() -> Self {
        Self::new(DEFAULT_ROW_DRAG_SLOP_PX)
    }
}

impl RowDragTracker {
    /// Creates a [`RowDragTracker`] with `slop_px` activation distance.
    #[inline]
    pub const fn new(slop_px: f32) -> Self {
        Self {
            slop_px: if slop_px > 0.0 {
                slop_px
            } else {
                DEFAULT_ROW_DRAG_SLOP_PX
            },
            armed_row: None,
            start_x: 0.0,
            start_y: 0.0,
            active: false,
        }
    }

    /// Arms a potential drag on `row` at `(x, y)`.
    #[inline]
    pub fn arm(&mut self, row: usize, x: f32, y: f32) {
        self.armed_row = Some(row);
        self.start_x = x;
        self.start_y = y;
        self.active = false;
    }

    /// Updates pointer coordinates; returns `Some((row, just_started))` once drag slop is crossed.
    /// Zero allocations.
    #[inline]
    pub fn update(&mut self, x: f32, y: f32) -> Option<(usize, bool)> {
        let row = self.armed_row?;
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        if self.active {
            return Some((row, false));
        }
        let dx = x - self.start_x;
        let dy = y - self.start_y;
        if dx * dx + dy * dy >= self.slop_px * self.slop_px {
            self.active = true;
            Some((row, true))
        } else {
            None
        }
    }

    /// Ends or cancels any armed/active row drag; returns `Some(row)` if a drag had activated.
    #[inline]
    pub fn finish(&mut self) -> Option<usize> {
        let was_active = self.active;
        let row = self.armed_row.take();
        self.active = false;
        if was_active { row } else { None }
    }

    /// Returns `true` when a row drag-out has crossed slop and is actively dragging.
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.active
    }
}
