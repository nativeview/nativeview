//! Column specification and keyboard reorder action types for [`super::ColumnManager`].

/// Default column width in logical pixels.
pub const DEFAULT_COLUMN_WIDTH_PX: u32 = 140;
/// Default minimum column width in logical pixels.
pub const DEFAULT_MIN_COLUMN_WIDTH_PX: u32 = 48;
/// Default maximum column width in logical pixels.
pub const DEFAULT_MAX_COLUMN_WIDTH_PX: u32 = 1_600;
/// Default hysteresis band (in logical pixels) preventing auto-hide flicker at width boundaries.
pub const DEFAULT_AUTO_HIDE_HYSTERESIS_PX: u32 = 16;

/// Declarative specification for one column managed by [`super::ColumnManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnSpec {
    /// Stable unique column identifier.
    pub id: String,
    /// Display header label.
    pub title: String,
    /// Natural/default width in logical pixels (restored on resize handle double-click).
    pub default_width_px: u32,
    /// Minimum allowed resize width in logical pixels.
    pub min_width_px: u32,
    /// Maximum allowed resize width in logical pixels.
    pub max_width_px: u32,
    /// Whether clicking/activating the column header sorts by this column.
    pub sortable: bool,
    /// Whether this column exposes interactive resizing.
    pub resizable: bool,
    /// Whether this column can be reordered via pointer drag or `Alt+Arrow`.
    pub reorderable: bool,
    /// Whether this column can be hidden manually or via responsive priority auto-hiding.
    pub hideable: bool,
    /// Whether this column is pinned/frozen at the leading edge (never auto-hidden).
    pub pinned: bool,
    /// Responsive drop priority (`0` = highest importance / dropped last; higher values drop first
    /// when container width shrinks).
    pub priority: u8,
}

impl ColumnSpec {
    /// Creates a column with default width `140px`, sortable, resizable, reorderable, hideable,
    /// priority `0`.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            default_width_px: DEFAULT_COLUMN_WIDTH_PX,
            min_width_px: DEFAULT_MIN_COLUMN_WIDTH_PX,
            max_width_px: DEFAULT_MAX_COLUMN_WIDTH_PX,
            sortable: true,
            resizable: true,
            reorderable: true,
            hideable: true,
            pinned: false,
            priority: 0,
        }
    }

    /// Sets the natural/default column width in logical pixels.
    #[inline]
    pub const fn width(mut self, width_px: u32) -> Self {
        self.default_width_px = width_px;
        self
    }

    /// Sets minimum and maximum resize bounds `(min_px, max_px)`.
    #[inline]
    pub const fn width_bounds(mut self, min_px: u32, max_px: u32) -> Self {
        let lo = if min_px > 0 { min_px } else { 1 };
        let hi = if max_px >= lo { max_px } else { lo };
        self.min_width_px = lo;
        self.max_width_px = hi;
        self
    }

    /// Configures whether the column is sortable.
    #[inline]
    pub const fn sortable(mut self, sortable: bool) -> Self {
        self.sortable = sortable;
        self
    }

    /// Configures whether the column is resizable.
    #[inline]
    pub const fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// Configures whether the column can be reordered.
    #[inline]
    pub const fn reorderable(mut self, reorderable: bool) -> Self {
        self.reorderable = reorderable;
        self
    }

    /// Configures whether the column can be hidden (manually or via responsive priority drop).
    #[inline]
    pub const fn hideable(mut self, hideable: bool) -> Self {
        self.hideable = hideable;
        self
    }

    /// Marks the column as pinned at the leading edge (pinned columns resist auto-hiding).
    #[inline]
    pub const fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// Sets the responsive drop priority (`0` = keep longest, higher = drop sooner on narrow
    /// containers).
    #[inline]
    pub const fn priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }

    #[inline]
    pub(super) fn normalize(&mut self) {
        let lo = self.min_width_px.max(1);
        let hi = self.max_width_px.max(lo);
        self.min_width_px = lo;
        self.max_width_px = hi;
        self.default_width_px = self.default_width_px.clamp(lo, hi);
    }
}

/// Outcome of a keyboard column-reorder gesture (`Alt+ArrowLeft` / `Alt+ArrowRight`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnReorderKeyAction {
    /// Original visual index among visible columns before the swap.
    pub from_visible_idx: usize,
    /// New visual index among visible columns after the swap.
    pub to_visible_idx: usize,
    /// Spec index of the moved column.
    pub spec_index: usize,
}
