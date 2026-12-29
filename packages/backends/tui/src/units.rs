//! U1 point-to-cell unit mapping: layout operates in logical points (`cols * cell_w` ×
//! `rows * cell_h`, scale `1.0`), and the cell painter snaps edges cumulatively so adjacent boxes
//! share exact cell boundaries without gaps or overlaps.

use nativeview_engine::{LayoutRect, Viewport};

/// Default logical width of one terminal cell in layout points.
pub const DEFAULT_CELL_WIDTH: f32 = 8.0;

/// Default logical height of one terminal cell in layout points.
pub const DEFAULT_CELL_HEIGHT: f32 = 16.0;

/// Logical point dimensions of a single terminal cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellMetrics {
    /// Width of one column in logical points (`> 0.0`).
    pub cell_width: f32,
    /// Height of one row in logical points (`> 0.0`).
    pub cell_height: f32,
}

impl Default for CellMetrics {
    #[inline]
    fn default() -> Self {
        Self {
            cell_width: DEFAULT_CELL_WIDTH,
            cell_height: DEFAULT_CELL_HEIGHT,
        }
    }
}

impl CellMetrics {
    /// Creates sanitized cell metrics, falling back to `8×16` if either dimension is non-positive
    /// or non-finite.
    #[inline]
    pub fn new(cell_width: f32, cell_height: f32) -> Self {
        let cw = if cell_width.is_finite() && cell_width > 0.0 {
            cell_width
        } else {
            DEFAULT_CELL_WIDTH
        };
        let ch = if cell_height.is_finite() && cell_height > 0.0 {
            cell_height
        } else {
            DEFAULT_CELL_HEIGHT
        };
        Self {
            cell_width: cw,
            cell_height: ch,
        }
    }

    /// Computes the logical-point [`Viewport`] corresponding to `cols × rows` terminal cells.
    #[inline]
    pub fn viewport_for_cells(self, cols: u16, rows: u16) -> Viewport {
        Viewport {
            width: f32::from(cols) * self.cell_width,
            height: f32::from(rows) * self.cell_height,
            scale_factor: 1.0,
        }
    }

    /// Maps a terminal cell coordinate `(col, row)` to the logical-point center of that cell
    /// (for pointer hit-testing and mouse events).
    #[inline]
    pub fn cell_center_points(self, col: u16, row: u16) -> (f32, f32) {
        (
            (f32::from(col) + 0.5) * self.cell_width,
            (f32::from(row) + 0.5) * self.cell_height,
        )
    }

    /// Cumulatively snaps `rect` to signed cell bounds `(x0, y0, x1, y1)` where
    /// `width = x1 - x0` and `height = y1 - y0`, preserving negative offscreen origins for exact
    /// clipping against the viewport.
    #[inline]
    pub fn snap_rect_signed(self, rect: LayoutRect) -> (i32, i32, i32, i32) {
        if !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
            || rect.width <= 0.0
            || rect.height <= 0.0
        {
            return (0, 0, 0, 0);
        }
        let x0 = (rect.x / self.cell_width).round() as i32;
        let x1 = ((rect.x + rect.width) / self.cell_width).round() as i32;
        let y0 = (rect.y / self.cell_height).round() as i32;
        let y1 = ((rect.y + rect.height) / self.cell_height).round() as i32;
        (x0, y0, x1.max(x0), y1.max(y0))
    }

    /// Cumulatively snaps `rect` to a non-negative [`CellRect`], clamped to `[0, u16::MAX]`.
    #[inline]
    pub fn snap_rect(self, rect: LayoutRect) -> CellRect {
        let (x0, y0, x1, y1) = self.snap_rect_signed(rect);
        let cx0 = x0.clamp(0, i32::from(u16::MAX));
        let cy0 = y0.clamp(0, i32::from(u16::MAX));
        let cx1 = x1.clamp(cx0, i32::from(u16::MAX));
        let cy1 = y1.clamp(cy0, i32::from(u16::MAX));
        CellRect {
            x: cx0 as u16,
            y: cy0 as u16,
            width: (cx1 - cx0) as u16,
            height: (cy1 - cy0) as u16,
        }
    }

    /// Snaps a border/stroke width in logical points: any strictly positive width (`> 0.0`)
    /// produces at least `1` cell so thin 1 pt borders never collapse to zero.
    #[inline]
    pub fn snap_border_cells(self, border_width: f32, axis_cell_size: f32) -> u16 {
        if !border_width.is_finite() || border_width <= 0.0 {
            return 0;
        }
        let denom = if axis_cell_size.is_finite() && axis_cell_size > 0.0 {
            axis_cell_size
        } else {
            self.cell_width
        };
        let snapped = (border_width / denom).round().clamp(1.0, f32::from(u16::MAX));
        snapped as u16
    }

    /// Converts a logical horizontal width constraint into whole columns (`floor(w / cell_width)`).
    #[inline]
    pub fn width_to_cols(self, max_width: f32) -> usize {
        if !max_width.is_finite() || max_width <= 0.0 {
            return 0;
        }
        (max_width / self.cell_width).floor().max(0.0) as usize
    }

    /// Rounds a line height in logical points up to whole terminal rows (minimum `1` row).
    #[inline]
    pub fn line_height_rows(self, line_height_pt: f32) -> u16 {
        if !line_height_pt.is_finite() || line_height_pt <= 0.0 {
            return 1;
        }
        (line_height_pt / self.cell_height)
            .ceil()
            .clamp(1.0, f32::from(u16::MAX)) as u16
    }

    /// Resolves live cell metrics from `measurer.cell_grid_size()`, falling back to `self` when
    /// measured against a non-cell measurer so leaf measure hooks never hold stale cell dimensions
    /// after `TuiBackend::set_cell_metrics`.
    #[inline]
    pub fn resolve_from_measurer(self, measurer: &dyn nativeview_layout::TextMeasurer) -> Self {
        match measurer.cell_grid_size() {
            Some((cw, ch)) => Self::new(cw, ch),
            None => self,
        }
    }

    /// Snaps optional layout dimensions `(known_w, known_h)` to whole terminal cell multiples,
    /// falling back per axis to `default_cols` / `default_rows` when a dimension is missing,
    /// non-positive, or non-finite, while preserving a `>= 1.0` point floor on cell dimensions.
    #[must_use]
    #[inline]
    pub fn snap_leaf_size(
        self,
        known_w: Option<f32>,
        known_h: Option<f32>,
        default_cols: u16,
        default_rows: u16,
    ) -> (f32, f32) {
        let cw = self.cell_width.max(1.0);
        let ch = self.cell_height.max(1.0);
        let cols = known_w
            .filter(|w| w.is_finite() && *w > 0.0)
            .map_or(f32::from(default_cols), |w| (w / cw).round().max(1.0));
        let rows = known_h
            .filter(|h| h.is_finite() && *h > 0.0)
            .map_or(f32::from(default_rows), |h| (h / ch).round().max(1.0));
        (cols * cw, rows * ch)
    }

    /// Computes aspect-preserving raster pixel dimensions `(px_w, px_h)` for a `cols × rows`
    /// terminal cell rectangle capped uniformly at `max_edge`.
    ///
    /// For Unicode sub-cell protocols (`is_unicode_protocol == true`), uses the physical cell
    /// aspect ratio `(cols * cell_width) : (rows * cell_height)` with at least 2× supersampling
    /// over `rec` so circles, line strokes, and hatches never stretch horizontally or vertically.
    /// For native pixel protocols (`Kitty`/`iTerm2`/`Sixel`), preserves `rec`'s native resolution.
    pub fn raster_pixel_size(
        self,
        cols: u16,
        rows: u16,
        rec: (u32, u32),
        is_unicode_protocol: bool,
        max_edge: u32,
    ) -> (u32, u32) {
        if cols == 0 || rows == 0 || max_edge == 0 {
            return (0, 0);
        }
        let (w, h) = if is_unicode_protocol {
            let phys_w = (f64::from(cols) * f64::from(self.cell_width.max(1.0))).max(1.0);
            let phys_h = (f64::from(rows) * f64::from(self.cell_height.max(1.0))).max(1.0);
            let scale = (f64::from(rec.0) * 2.0 / phys_w)
                .max(f64::from(rec.1) * 2.0 / phys_h)
                .max(1.0);
            (phys_w * scale, phys_h * scale)
        } else {
            (f64::from(rec.0.max(1)), f64::from(rec.1.max(1)))
        };
        let cap = f64::from(max_edge);
        let max_dim = w.max(h).max(1.0);
        let cap_scale = if max_dim > cap { cap / max_dim } else { 1.0 };
        (
            (w * cap_scale).round().clamp(1.0, cap) as u32,
            (h * cap_scale).round().clamp(1.0, cap) as u32,
        )
    }
}

/// Axis-aligned rectangle in terminal cell coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct CellRect {
    /// Left column (0-indexed).
    pub x: u16,
    /// Top row (0-indexed).
    pub y: u16,
    /// Width in columns.
    pub width: u16,
    /// Height in rows.
    pub height: u16,
}

impl CellRect {
    /// Creates a new cell rectangle.
    #[inline]
    pub const fn new(x: u16, y: u16, width: u16, height: u16) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Exclusive right edge (`x + width`, saturating).
    #[inline]
    pub const fn right(self) -> u16 {
        self.x.saturating_add(self.width)
    }

    /// Exclusive bottom edge (`y + height`, saturating).
    #[inline]
    pub const fn bottom(self) -> u16 {
        self.y.saturating_add(self.height)
    }

    /// Returns `true` when either dimension is zero.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Returns the intersection of `self` and `other` (empty when disjoint).
    #[inline]
    pub const fn intersect(self, other: Self) -> Self {
        let x0 = if self.x > other.x { self.x } else { other.x };
        let y0 = if self.y > other.y { self.y } else { other.y };
        let x1 = if self.right() < other.right() {
            self.right()
        } else {
            other.right()
        };
        let y1 = if self.bottom() < other.bottom() {
            self.bottom()
        } else {
            other.bottom()
        };
        if x1 <= x0 || y1 <= y0 {
            Self::new(x0, y0, 0, 0)
        } else {
            Self::new(x0, y0, x1 - x0, y1 - y0)
        }
    }

    /// Returns `true` if cell `(col, row)` lies strictly inside this rectangle.
    #[inline]
    pub const fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x && col < self.right() && row >= self.y && row < self.bottom()
    }

    /// Maps an aspect-corrected media placement `(dst_x, dst_y, dst_w, dst_h)` (in units where
    /// width was scaled by `cell_aspect` and height is in cell rows) back into a non-empty
    /// [`CellRect`] guaranteed to lie strictly within `self`.
    #[inline]
    pub fn fit_placement(
        self,
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
        cell_aspect: f32,
    ) -> Self {
        if self.is_empty() {
            return self;
        }
        let inv_a = 1.0 / cell_aspect.max(0.25);
        let max_x = self.right().saturating_sub(1);
        let max_y = self.bottom().saturating_sub(1);
        let x = self
            .x
            .saturating_add((dst_x * inv_a).round().max(0.0) as u16)
            .min(max_x);
        let y = self
            .y
            .saturating_add(dst_y.round().max(0.0) as u16)
            .min(max_y);
        let avail_w = self.right().saturating_sub(x).max(1);
        let avail_h = self.bottom().saturating_sub(y).max(1);
        let w = (dst_w * inv_a).round().clamp(1.0, f32::from(avail_w)) as u16;
        let h = dst_h.round().clamp(1.0, f32::from(avail_h)) as u16;
        Self::new(x, y, w, h)
    }
}

/// Axis-aligned rectangle in terminal cell coordinates with a signed `(x, y)` origin so
/// scrolled-offscreen content preserves exact clip offsets without squishing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct SignedCellRect {
    /// Left column (may be negative when scrolled past the left edge).
    pub x: i32,
    /// Top row (may be negative when scrolled past the top edge).
    pub y: i32,
    /// Unclipped width in columns.
    pub width: u16,
    /// Unclipped height in rows.
    pub height: u16,
}

impl SignedCellRect {
    /// Creates a new signed cell rectangle.
    #[inline]
    pub const fn new(x: i32, y: i32, width: u16, height: u16) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Exclusive right edge (`x + width`, saturating).
    #[inline]
    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.width as i32)
    }

    /// Exclusive bottom edge (`y + height`, saturating).
    #[inline]
    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.height as i32)
    }

    /// Returns `true` when either dimension is zero.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Returns the non-negative visible intersection of `self` with `clip`.
    #[inline]
    pub const fn intersect(self, clip: CellRect) -> CellRect {
        if self.is_empty() || clip.is_empty() {
            return CellRect::new(0, 0, 0, 0);
        }
        let cx0 = clip.x as i32;
        let cy0 = clip.y as i32;
        let cx1 = clip.right() as i32;
        let cy1 = clip.bottom() as i32;
        let x1 = self.right();
        let y1 = self.bottom();
        let sx = if self.x > cx0 { self.x } else { cx0 };
        let sy = if self.y > cy0 { self.y } else { cy0 };
        let ex = if x1 < cx1 { x1 } else { cx1 };
        let ey = if y1 < cy1 { y1 } else { cy1 };
        if ex <= sx || ey <= sy {
            CellRect::new(0, 0, 0, 0)
        } else {
            CellRect::new(sx as u16, sy as u16, (ex - sx) as u16, (ey - sy) as u16)
        }
    }

    /// Returns `true` when the entire rectangle is visible and equals `vis` with non-negative
    /// origin.
    #[inline]
    pub const fn matches_visible(self, vis: CellRect) -> bool {
        self.x == vis.x as i32
            && self.y == vis.y as i32
            && self.width == vis.width
            && self.height == vis.height
    }
}

impl From<CellRect> for SignedCellRect {
    #[inline]
    fn from(r: CellRect) -> Self {
        Self::new(i32::from(r.x), i32::from(r.y), r.width, r.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_snapping_keeps_adjacent_boxes_seam_free() {
        let m = CellMetrics::default(); // 8x16
        // Three equal 1/3 panels spanning 80 cols = 640 pt -> 213.333 pt each.
        let w = 640.0 / 3.0;
        let r0 = m.snap_rect(LayoutRect { x: 0.0, y: 0.0, width: w, height: 16.0 });
        let r1 = m.snap_rect(LayoutRect { x: w, y: 0.0, width: w, height: 16.0 });
        let r2 = m.snap_rect(LayoutRect { x: 2.0 * w, y: 0.0, width: w, height: 16.0 });
        assert_eq!(r0.x, 0);
        assert_eq!(r0.right(), r1.x);
        assert_eq!(r1.right(), r2.x);
        assert_eq!(r2.right(), 80);
    }

    #[test]
    fn nonzero_border_always_snaps_to_at_least_one_cell() {
        let m = CellMetrics::default();
        assert_eq!(m.snap_border_cells(0.0, m.cell_width), 0);
        assert_eq!(m.snap_border_cells(-1.0, m.cell_width), 0);
        assert_eq!(m.snap_border_cells(0.5, m.cell_width), 1);
        assert_eq!(m.snap_border_cells(1.0, m.cell_width), 1);
        assert_eq!(m.snap_border_cells(2.0, m.cell_width), 1);
        assert_eq!(m.snap_border_cells(16.0, m.cell_width), 2);
    }

    #[test]
    fn negative_origin_clips_without_shifting_right_edge() {
        let m = CellMetrics::default();
        let (x0, y0, x1, y1) = m.snap_rect_signed(LayoutRect {
            x: -16.0,
            y: -16.0,
            width: 40.0,
            height: 48.0,
        });
        assert_eq!((x0, y0, x1, y1), (-2, -1, 3, 2));
        let clipped = m.snap_rect(LayoutRect {
            x: -16.0,
            y: -16.0,
            width: 40.0,
            height: 48.0,
        });
        assert_eq!(clipped, CellRect::new(0, 0, 3, 2));
    }

    #[test]
    fn snap_leaf_size_snaps_per_axis_and_clamps_fractional_cells_to_one_point() {
        let m = CellMetrics::default(); // 8x16
        assert_eq!(m.snap_leaf_size(None, None, 32, 10), (256.0, 160.0));
        assert_eq!(m.snap_leaf_size(Some(100.0), None, 32, 10), (104.0, 160.0));
        assert_eq!(m.snap_leaf_size(Some(0.0), Some(-4.0), 32, 12), (256.0, 192.0));
        assert_eq!(m.snap_leaf_size(Some(f32::NAN), Some(f32::INFINITY), 32, 9), (256.0, 144.0));
        assert_eq!(m.snap_leaf_size(Some(1.0), Some(1.0), 32, 10), (8.0, 16.0));

        // Fractional cell dimensions (< 1.0) must floor at 1.0 pt rather than shrinking below 1.
        let sub = CellMetrics::new(0.5, 0.5);
        assert_eq!(sub.snap_leaf_size(None, None, 32, 10), (32.0, 10.0));
        assert_eq!(sub.snap_leaf_size(Some(0.25), Some(3.6), 32, 10), (1.0, 4.0));
    }
}
