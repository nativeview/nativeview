//! Zero-allocation live / realtime streaming series ring buffer and direct flat-resource encoder.
//!
//! Designed for high-frequency telemetry and financial live-line charts (60–120 Hz updates):
//! after upfront buffer allocation, pushing samples, updating the live head point, computing
//! bounds, and encoding a complete validated `nv.res.chart_spec` flat word stream execute with
//! **zero heap allocations** (guarded by `CountingAlloc`).

use nativeview_abi::xxh64_words;
use nativeview_codec::write_flat_op_str_words;

use crate::axes::{AxisFormat, AxisScale};
use crate::desc::{
    CHART_FLAG_HAS_Y_MAX, CHART_FLAG_HAS_Y_MIN, CHART_FLAG_SHOW_AXES, CHART_FLAG_SHOW_CROSSHAIR,
    CHART_FLAG_SHOW_GRID, ChartKind, MAX_CHART_LABEL_BYTES, MAX_CHART_OPS, OP_DATA_POINT,
    OP_SERIES_META, SERIES_FLAG_AREA_FILL, SERIES_FLAG_DASHED, SERIES_FLAG_SMOOTH,
};
use crate::model::{ChartPoint, ChartSeries, ChartSpec};
use crate::palette::ChartColorSlot;
use crate::treemap::TreemapWeighting;

/// Static configuration for encoding a [`LiveChartRing`] straight into a `nv.res.chart_spec` word
/// stream without allocating intermediate [`ChartSpec`] trees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveChartConfig<'a> {
    /// Visualization kind (`Line`, `Area`, or `Sparkline`).
    pub kind: ChartKind,
    /// Series display name.
    pub series_name: &'a str,
    /// Series color slot.
    pub color_slot: ChartColorSlot,
    /// Show gridlines.
    pub show_grid: bool,
    /// Show axes and tick labels.
    pub show_axes: bool,
    /// Show hover/focus crosshair.
    pub show_crosshair: bool,
    /// Fill area under the curve.
    pub area_fill: bool,
    /// Draw dashed line.
    pub dashed: bool,
    /// Use Fritsch–Carlson monotone cubic curve smoothing.
    pub smooth: bool,
    /// Primary Y-axis scale.
    pub y_scale: AxisScale,
    /// Primary Y-axis formatter.
    pub y_format: AxisFormat,
    /// Optional explicit Y lower bound.
    pub y_min: Option<f32>,
    /// Optional explicit Y upper bound.
    pub y_max: Option<f32>,
}

impl Default for LiveChartConfig<'static> {
    fn default() -> Self {
        Self {
            kind: ChartKind::Line,
            series_name: "",
            color_slot: ChartColorSlot::Series0,
            show_grid: true,
            show_axes: true,
            show_crosshair: true,
            area_fill: true,
            dashed: false,
            smooth: true,
            y_scale: AxisScale::Linear,
            y_format: AxisFormat::Auto,
            y_min: None,
            y_max: None,
        }
    }
}

/// Fixed-capacity sliding-window ring buffer for zero-allocation live chart updates.
#[derive(Debug, Clone)]
pub struct LiveChartRing {
    xs: Vec<f32>,
    ys: Vec<f32>,
    head: usize,
    len: usize,
    next_x: f32,
}

impl LiveChartRing {
    /// Pre-allocates a ring buffer holding up to `capacity` samples (`capacity.max(1)`).
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            xs: vec![0.0; cap],
            ys: vec![0.0; cap],
            head: 0,
            len: 0,
            next_x: 0.0,
        }
    }

    /// Maximum number of samples retained in the rolling window.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.ys.len()
    }

    /// Current number of stored samples (`0..=self.capacity()`).
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when no samples have been pushed.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Resets the ring without releasing its backing buffers.
    #[inline]
    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
        self.next_x = 0.0;
    }

    /// Appends one sample `(x, y)` in O(1) time with zero heap allocations.
    /// Non-finite values are ignored.
    #[inline]
    pub fn push_xy(&mut self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let cap = self.ys.len();
        let write_idx = if self.len < cap {
            let idx = (self.head + self.len) % cap;
            self.len += 1;
            idx
        } else {
            let idx = self.head;
            self.head = (self.head + 1) % cap;
            idx
        };
        self.xs[write_idx] = x;
        self.ys[write_idx] = y;
        self.next_x = x + 1.0;
        true
    }

    /// Appends a sequential sample `y` (auto-incrementing `x`) with zero heap allocations.
    #[inline]
    pub fn push(&mut self, y: f32) -> bool {
        let x = self.next_x;
        self.push_xy(x, y)
    }

    /// Updates the most recently pushed sample's Y value in-place (for live tick jitter) with
    /// zero heap allocations. Returns `false` if empty or `y` is non-finite.
    #[inline]
    pub fn update_last(&mut self, y: f32) -> bool {
        if self.len == 0 || !y.is_finite() {
            return false;
        }
        let cap = self.ys.len();
        let last_idx = (self.head + self.len - 1) % cap;
        self.ys[last_idx] = y;
        true
    }

    /// Reads the `i`-th chronological sample (`0` is oldest, `len - 1` is newest).
    #[inline]
    pub fn get(&self, i: usize) -> Option<(f32, f32)> {
        if i >= self.len {
            return None;
        }
        let idx = (self.head + i) % self.ys.len();
        Some((self.xs[idx], self.ys[idx]))
    }

    /// Returns `(min_y, max_y)` across all finite samples in the ring with zero allocations.
    pub fn y_bounds(&self) -> Option<(f32, f32)> {
        if self.len == 0 {
            return None;
        }
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for i in 0..self.len {
            if let Some((_, y)) = self.get(i) {
                lo = lo.min(y);
                hi = hi.max(y);
            }
        }
        (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
    }

    /// Synchronizes all ring samples into `spec.series[series_idx]` in-place, reusing existing
    /// `Vec<ChartPoint>` capacity and empty `String`s (zero steady-state heap allocations).
    pub fn sync_into_spec(&self, spec: &mut ChartSpec, series_idx: usize) {
        while spec.series.len() <= series_idx {
            let i = spec.series.len();
            spec.series.push(ChartSeries::new(String::new(), ChartColorSlot::series(i)));
        }
        let pts = &mut spec.series[series_idx].points;
        let existing = pts.len();
        let common = existing.min(self.len);
        for (i, pt) in pts.iter_mut().enumerate().take(common) {
            if let Some((x, y)) = self.get(i) {
                pt.x = x;
                pt.y = y;
                pt.label.clear();
                pt.color_slot = None;
            }
        }
        if self.len < existing {
            pts.truncate(self.len);
        } else {
            pts.reserve(self.len - existing);
            for i in existing..self.len {
                if let Some((x, y)) = self.get(i) {
                    pts.push(ChartPoint::new(x, y));
                }
            }
        }
    }

    /// Encodes a complete, hash-signed, `ChartSpec::validate`-passing flat word stream directly
    /// from this ring buffer into `out` (reusing `out`'s allocation — **0 heap allocations** once
    /// `out` has sufficient capacity, i.e. `>= 10 + 5 + name_words + len * 5`).
    pub fn encode_spec_into(&self, cfg: &LiveChartConfig<'_>, out: &mut Vec<u32>) -> bool {
        let y_min = cfg.y_min.unwrap_or(0.0);
        let y_max = cfg.y_max.unwrap_or(0.0);
        if !y_min.is_finite() || !y_max.is_finite() {
            return false;
        }
        let op_count = 1usize.saturating_add(self.len);
        if op_count > MAX_CHART_OPS {
            return false;
        }
        let mut hflags = 0u32;
        if cfg.show_grid { hflags |= CHART_FLAG_SHOW_GRID; }
        if cfg.show_axes { hflags |= CHART_FLAG_SHOW_AXES; }
        if cfg.show_crosshair { hflags |= CHART_FLAG_SHOW_CROSSHAIR; }
        if cfg.y_min.is_some() { hflags |= CHART_FLAG_HAS_Y_MIN; }
        if cfg.y_max.is_some() { hflags |= CHART_FLAG_HAS_Y_MAX; }

        let mut sflags = 0u32;
        if cfg.area_fill { sflags |= SERIES_FLAG_AREA_FILL; }
        if cfg.dashed { sflags |= SERIES_FLAG_DASHED; }
        if cfg.smooth { sflags |= SERIES_FLAG_SMOOTH; }

        out.clear();
        out.extend_from_slice(&[
            op_count as u32,
            0,
            0,
            cfg.kind as u32,
            hflags,
            cfg.y_scale as u32,
            cfg.y_format as u32,
            TreemapWeighting::Sqrt as u32,
            y_min.to_bits(),
            y_max.to_bits(),
        ]);

        out.extend_from_slice(&[OP_SERIES_META, 0, cfg.color_slot as u32, sflags]);
        if !write_flat_op_str_words(out, cfg.series_name, MAX_CHART_LABEL_BYTES) {
            out.clear();
            return false;
        }

        for i in 0..self.len {
            if let Some((x, y)) = self.get(i) {
                // Inline empty-string DataPoint: [OP_DATA_POINT, series_idx=0, x, y, str_len=0]
                out.extend_from_slice(&[OP_DATA_POINT, 0, x.to_bits(), y.to_bits(), 0]);
            }
        }

        let hash = xxh64_words(&out[3..], 0);
        out[1] = hash as u32;
        out[2] = (hash >> 32) as u32;
        true
    }
}
