//! Plain-data stroke and document containers ([`InkStroke`], [`InkDocument`]) with tight
//! bounding boxes, trimming, scaling, time replay, and optional canvas painting.

use crate::outline::StrokeOutline;
use crate::types::{finite_or, InkPoint, InkRect, PointerKind, StrokeStyle};

/// Plain-data representation of one committed ink stroke.
#[derive(Debug, Clone, PartialEq)]
pub struct InkStroke {
    /// Input device that drew this stroke.
    pub pointer_kind: PointerKind,
    /// Visual and width-shaping style of the stroke.
    pub style: StrokeStyle,
    /// Chronologically ordered raw input points.
    pub points: Vec<InkPoint>,
}

impl InkStroke {
    /// Creates a new [`InkStroke`] with sanitized style and points.
    #[must_use]
    pub fn new(pointer_kind: PointerKind, style: StrokeStyle, points: Vec<InkPoint>) -> Self {
        Self { pointer_kind, style: style.sanitized(), points }
    }

    /// Returns `true` when the stroke contains no points.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Earliest sample timestamp in microseconds, if non-empty.
    #[inline]
    #[must_use]
    pub fn start_time_us(&self) -> Option<u64> {
        self.points.first().map(|p| p.time_us)
    }

    /// Latest sample timestamp in microseconds, if non-empty.
    #[inline]
    #[must_use]
    pub fn end_time_us(&self) -> Option<u64> {
        self.points.last().map(|p| p.time_us)
    }

    /// Total elapsed duration of this stroke in microseconds.
    #[inline]
    #[must_use]
    pub fn duration_us(&self) -> u64 {
        match (self.start_time_us(), self.end_time_us()) {
            (Some(s), Some(e)) => e.saturating_sub(s),
            _ => 0,
        }
    }

    /// Builds a fresh [`StrokeOutline`] from this stroke's points and style.
    #[must_use]
    pub fn outline(&self) -> StrokeOutline {
        let mut out = StrokeOutline::with_capacity(self.style, self.points.len());
        self.build_outline_into(&mut out);
        out
    }

    /// Rebuilds this stroke's outline into an existing [`StrokeOutline`] buffer (reusing capacity).
    pub fn build_outline_into(&self, out: &mut StrokeOutline) {
        out.reset(self.style);
        for &pt in &self.points {
            out.push_point(pt);
        }
    }

    /// Tight bounding rectangle including variable stroke radii, or `None` if empty.
    #[must_use]
    pub fn bounds(&self) -> Option<InkRect> {
        if self.points.is_empty() {
            return None;
        }
        self.outline().bounds()
    }

    /// Translates and scales this stroke's points and width bounds in place.
    pub(crate) fn transform_in_place(&mut self, ox: f32, oy: f32, sx: f32, sy: f32, dx: f32, dy: f32) {
        let width_scale = sx.min(sy).max(0.0);
        if width_scale > 0.0 && width_scale.is_finite() {
            self.style.min_width = (self.style.min_width * width_scale).clamp(0.1, 256.0);
            self.style.max_width =
                (self.style.max_width * width_scale).clamp(self.style.min_width, 512.0);
            self.style.min_distance = (self.style.min_distance * width_scale).clamp(0.0, 64.0);
        }
        for pt in &mut self.points {
            pt.x = (pt.x - ox) * sx + dx;
            pt.y = (pt.y - oy) * sy + dy;
        }
    }
}

/// Plain-data ink document holding committed strokes and logical viewport dimensions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InkDocument {
    /// Logical document width in pixels.
    pub width: f32,
    /// Logical document height in pixels.
    pub height: f32,
    /// Committed strokes in draw order.
    pub strokes: Vec<InkStroke>,
}

impl InkDocument {
    /// Creates an empty [`InkDocument`] with logical dimensions `(width, height)`.
    #[inline]
    #[must_use]
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width: finite_or(width, 0.0).max(0.0),
            height: finite_or(height, 0.0).max(0.0),
            strokes: Vec::new(),
        }
    }

    /// Returns `true` when the document has no strokes with points.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.strokes.iter().all(InkStroke::is_empty)
    }

    /// Number of strokes in the document.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.strokes.len()
    }

    /// Tight bounding box enclosing all strokes and their variable widths, or `None` if empty.
    #[must_use]
    pub fn bounds(&self) -> Option<InkRect> {
        let mut outline = StrokeOutline::new(StrokeStyle::default());
        let mut acc: Option<InkRect> = None;
        for stroke in &self.strokes {
            stroke.build_outline_into(&mut outline);
            if let Some(b) = outline.bounds() {
                acc = Some(match acc {
                    Some(cur) => cur.union(b),
                    None => b,
                });
            }
        }
        acc
    }

    /// Translates all strokes so their tight bounding box starts at `(padding, padding)` and
    /// shrinks `(width, height)` to fit tightly.
    #[must_use]
    pub fn trim(&self, padding: f32) -> Self {
        let pad = finite_or(padding, 0.0).max(0.0);
        let Some(bounds) = self.bounds() else {
            return Self::new(0.0, 0.0);
        };
        let mut out = Self {
            width: bounds.width + pad * 2.0,
            height: bounds.height + pad * 2.0,
            strokes: self.strokes.clone(),
        };
        for stroke in &mut out.strokes {
            stroke.transform_in_place(bounds.x, bounds.y, 1.0, 1.0, pad, pad);
        }
        out
    }

    /// Scales and translates all strokes to fit inside `target`.
    ///
    /// When `preserve_aspect` is `true`, strokes are scaled uniformly and centered inside
    /// `target`. Single-point dots or flat lines scale cleanly without division by zero.
    #[must_use]
    pub fn scale_to_box(&self, target: InkRect, preserve_aspect: bool) -> Self {
        let dst = InkRect::new(target.x, target.y, target.width, target.height);
        if dst.is_empty() {
            return Self::new(0.0, 0.0);
        }
        let Some(src) = self.bounds() else {
            return Self::new(dst.max_x(), dst.max_y());
        };
        let sx_raw = if src.width > 1e-6 { dst.width / src.width } else { 1.0 };
        let sy_raw = if src.height > 1e-6 { dst.height / src.height } else { 1.0 };
        let (sx, sy) = if preserve_aspect {
            let s = if src.width <= 1e-6 && src.height <= 1e-6 {
                1.0
            } else if src.width <= 1e-6 {
                sy_raw
            } else if src.height <= 1e-6 {
                sx_raw
            } else {
                sx_raw.min(sy_raw)
            };
            (s, s)
        } else {
            (sx_raw, sy_raw)
        };
        let scaled_w = src.width * sx;
        let scaled_h = src.height * sy;
        let dx = dst.x + (dst.width - scaled_w) * 0.5;
        let dy = dst.y + (dst.height - scaled_h) * 0.5;

        let mut out = Self {
            width: dst.max_x(),
            height: dst.max_y(),
            strokes: self.strokes.clone(),
        };
        for stroke in &mut out.strokes {
            stroke.transform_in_place(src.x, src.y, sx, sy, dx, dy);
        }
        out
    }

    /// Earliest sample timestamp across all strokes, if any.
    #[must_use]
    pub fn origin_time_us(&self) -> Option<u64> {
        self.strokes.iter().filter_map(InkStroke::start_time_us).min()
    }

    /// Total time span from the earliest point to the latest point in microseconds.
    #[must_use]
    pub fn total_duration_us(&self) -> u64 {
        let Some(first) = self.origin_time_us() else {
            return 0;
        };
        let last = self
            .strokes
            .iter()
            .filter_map(InkStroke::end_time_us)
            .max()
            .unwrap_or(first);
        last.saturating_sub(first)
    }

    /// Materializes the partial document drawn up to `elapsed_us` microseconds from the first
    /// point, interpolating the live tip smoothly between samples.
    #[must_use]
    pub fn replay_at(&self, elapsed_us: u64) -> Self {
        let mut out = Self::new(self.width, self.height);
        self.replay_into(elapsed_us, &mut out);
        out
    }

    /// Writes the replay state at `elapsed_us` into a caller-reused `out` document (reusing
    /// existing `strokes` and point `Vec` capacities in steady state).
    pub fn replay_into(&self, elapsed_us: u64, out: &mut Self) {
        out.width = self.width;
        out.height = self.height;
        let Some(origin) = self.origin_time_us() else {
            for s in &mut out.strokes {
                s.points.clear();
            }
            out.strokes.clear();
            return;
        };
        let cutoff = origin.saturating_add(elapsed_us);
        let mut written = 0usize;
        for src in &self.strokes {
            let Some(start) = src.start_time_us() else {
                continue;
            };
            if start > cutoff {
                continue;
            }
            if written == out.strokes.len() {
                out.strokes.push(InkStroke {
                    pointer_kind: src.pointer_kind,
                    style: src.style,
                    points: Vec::with_capacity(src.points.len()),
                });
            }
            let dst = &mut out.strokes[written];
            dst.pointer_kind = src.pointer_kind;
            dst.style = src.style;
            dst.points.clear();

            let mut last_kept: Option<InkPoint> = None;
            for &pt in &src.points {
                if pt.time_us <= cutoff {
                    dst.points.push(pt);
                    last_kept = Some(pt);
                } else {
                    if let Some(prev) = last_kept
                        && pt.time_us > prev.time_us
                    {
                        let t = (cutoff - prev.time_us) as f64 / (pt.time_us - prev.time_us) as f64;
                        let tf = t.clamp(0.0, 1.0) as f32;
                        let pressure = match (prev.pressure, pt.pressure) {
                            (Some(a), Some(b)) => Some(a + (b - a) * tf),
                            (Some(a), None) => Some(a),
                            (None, Some(b)) => Some(b),
                            (None, None) => None,
                        };
                        dst.points.push(InkPoint {
                            x: prev.x + (pt.x - prev.x) * tf,
                            y: prev.y + (pt.y - prev.y) * tf,
                            time_us: cutoff,
                            pressure,
                        });
                    }
                    break;
                }
            }
            if !dst.points.is_empty() {
                written += 1;
            }
        }
        out.strokes.truncate(written);
    }

    /// Paints every stroke in this document onto any [`nativeview_canvas::CanvasPainter`].
    #[cfg(feature = "canvas")]
    pub fn paint_canvas<P: nativeview_canvas::CanvasPainter + ?Sized>(&self, painter: &mut P) {
        let mut outline = StrokeOutline::new(StrokeStyle::default());
        for stroke in &self.strokes {
            stroke.build_outline_into(&mut outline);
            outline.paint_canvas(painter, stroke.style.color);
        }
    }
}
