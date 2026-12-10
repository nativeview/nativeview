//! Configuration and column-sizing types for [`super::GridLayout`].

use crate::layout::{Axis, InlineDirection, PositioningMode, resolve_column_count};
use crate::px::Px16;

/// Upper bound on active column tracks (`u16::MAX - 1`), reserving `u16::MAX` as an unpinned
/// sentinel and preventing OOM or `u16` wraparound on hostile widths/configs.
pub(crate) const MAX_GRID_COLUMNS: usize = (u16::MAX as usize) - 1;

/// Responsive column count specification for [`super::GridLayout`] and [`crate::MasonryLayout`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GridColumns {
    /// Fixed number of columns (clamped to `>= 1`).
    Fixed(usize),
    /// Automatically fits as many columns of at least `min_item_width_px` as fit inside the
    /// available cross-axis extent (accounting for `cross_gap`), capped by `max_columns`.
    AutoFit {
        /// Minimum cross-axis extent per column in logical pixels.
        min_item_width_px: f32,
        /// Optional upper bound on column count.
        max_columns: Option<usize>,
    },
}

impl Default for GridColumns {
    fn default() -> Self {
        Self::Fixed(2)
    }
}

impl GridColumns {
    /// Resolves the active column count (`>= 1`) for an available cross-axis extent and gap.
    #[inline]
    pub fn columns_for_width(self, available_cross_px16: Px16, cross_gap_px16: Px16) -> usize {
        match self {
            Self::Fixed(n) => n.clamp(1, MAX_GRID_COLUMNS),
            Self::AutoFit {
                min_item_width_px,
                max_columns,
            } => {
                if !min_item_width_px.is_finite() || min_item_width_px <= 0.0 {
                    return 1;
                }
                let avail = available_cross_px16.to_f64();
                let gap = cross_gap_px16.to_f64();
                let min_w = f64::from(min_item_width_px);
                let denom = min_w + gap;
                let fitted = if denom <= 0.0 || avail <= 0.0 {
                    1usize
                } else {
                    let ratio = ((avail + gap) / denom).floor();
                    if !ratio.is_finite() || ratio >= MAX_GRID_COLUMNS as f64 {
                        MAX_GRID_COLUMNS
                    } else {
                        (ratio as usize).max(1)
                    }
                };
                match max_columns {
                    Some(max) => fitted.min(max.clamp(1, MAX_GRID_COLUMNS)),
                    None => fitted,
                }
            }
        }
    }
}

/// Read-only per-item column span provider queried when rebuilding grid rows.
pub trait ItemSpanProvider {
    /// Desired column span for `index` given `columns` active tracks (clamped to `1..=columns`).
    fn col_span(&self, index: usize, columns: usize) -> usize;
}

/// Configuration for [`super::GridLayout`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLayoutConfig {
    /// Primary scroll axis (`Vertical` or `Horizontal`).
    pub axis: Axis,
    /// Inline direction (`Ltr` or `Rtl`).
    pub direction: InlineDirection,
    /// Placement strategy (`PositionedCanvas` default or `FlowSpacers`).
    pub positioning: PositioningMode,
    /// Fixed or responsive column specification.
    pub columns: GridColumns,
    /// Main-axis spacing between consecutive rows (or column-bands in horizontal grids).
    pub main_gap_px16: Px16,
    /// Cross-axis spacing between adjacent tracks.
    pub cross_gap_px16: Px16,
    /// Leading main-axis padding before row `0`.
    pub padding_start_px16: Px16,
    /// Trailing main-axis padding after the final row.
    pub padding_end_px16: Px16,
    /// Leading cross-axis padding.
    pub cross_padding_start_px16: Px16,
    /// Trailing cross-axis padding.
    pub cross_padding_end_px16: Px16,
}

impl Default for GridLayoutConfig {
    fn default() -> Self {
        Self {
            axis: Axis::Vertical,
            direction: InlineDirection::Ltr,
            positioning: PositioningMode::PositionedCanvas,
            columns: GridColumns::Fixed(2),
            main_gap_px16: Px16::ZERO,
            cross_gap_px16: Px16::ZERO,
            padding_start_px16: Px16::ZERO,
            padding_end_px16: Px16::ZERO,
            cross_padding_start_px16: Px16::ZERO,
            cross_padding_end_px16: Px16::ZERO,
        }
    }
}

impl GridLayoutConfig {
    /// Resolves the active column count (`>= 1`) for `viewport_cross_px16`.
    #[inline]
    pub fn resolve_columns(&self, viewport_cross_px16: Px16) -> usize {
        resolve_column_count(
            self.columns,
            viewport_cross_px16,
            self.cross_padding_start_px16,
            self.cross_padding_end_px16,
            self.cross_gap_px16,
        )
    }
}
