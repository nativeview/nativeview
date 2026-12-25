//! Pure geometry and painting of a [`Dial`](super::Dial): which arcs, marks, and dots show a
//! value, as `nv.svg` pictures.

use core::f32::consts::{FRAC_PI_2, TAU};

use nativeview_abi::ColorRgba;
use nativeview_primitives::rotary_dial::{DEFAULT_DIAL_START_ANGLE_RAD, DEFAULT_DIAL_SWEEP_ANGLE_RAD};
use nativeview_svg::{CircularArc, FillRule, GradientStop, SvgItem, SvgPicture, VectorPathCmd, VectorShape};

/// Part of the circle a dial covers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum DialShape {
    /// Three quarters of a circle, open at the bottom.
    #[default]
    Open,
    /// The whole circle, starting at 12 o'clock.
    Ring,
    /// Any arc. Angles are radians, `0` at 3 o'clock, clockwise.
    Arc {
        /// Angle of the minimum.
        start_rad: f32,
        /// Angle from the minimum to the maximum.
        sweep_rad: f32,
    },
}

impl DialShape {
    /// `(start, sweep)` in radians.
    pub const fn angles(self) -> (f32, f32) {
        match self {
            Self::Open => (DEFAULT_DIAL_START_ANGLE_RAD, DEFAULT_DIAL_SWEEP_ANGLE_RAD),
            Self::Ring => (-FRAC_PI_2, TAU),
            Self::Arc { start_rad, sweep_rad } if start_rad.is_finite() && sweep_rad.is_finite() => (start_rad, sweep_rad),
            Self::Arc { .. } => Self::Open.angles(),
        }
    }
}

/// What a dial's scale is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DialScale {
    /// A continuous band.
    #[default]
    Band,
    /// Evenly spaced dots.
    Dots(u32),
    /// Evenly spaced radial lines.
    Ticks(u32),
}

/// Colors of a dial's track or fill.
#[derive(Debug, Clone, PartialEq)]
pub enum DialPaint {
    /// Not drawn.
    None,
    /// One color.
    Solid(ColorRgba),
    /// Colors along the whole scale, sorted by position. Drawn opaque on a [`DialScale::Band`].
    Gradient(Vec<GradientStop>),
}

impl From<ColorRgba> for DialPaint {
    fn from(color: ColorRgba) -> Self {
        Self::Solid(color)
    }
}

impl DialPaint {
    /// The color at fraction `t` of the scale.
    pub fn color_at(&self, t: f32) -> ColorRgba {
        match self {
            Self::None => ColorRgba::TRANSPARENT,
            Self::Solid(color) => *color,
            Self::Gradient(stops) => GradientStop::sample(stops, t),
        }
    }
}

/// Radius of the gap around a marker dot, in scale thicknesses.
const GAP_RADIUS: f32 = 0.85;

/// Smallest change of the value that shows.
const EPS: f32 = 1e-4;

/// Size and scale of a dial.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct DialGeometry {
    pub size: f32,
    pub thickness: f32,
    pub shape: DialShape,
    pub scale: DialScale,
}

impl DialGeometry {
    /// The center line of the scale; its stroke touches the edge of the box.
    pub fn arc(&self) -> CircularArc {
        let (start, sweep) = self.shape.angles();
        let center = self.size * 0.5;
        CircularArc::new((center, center), center - self.thickness * 0.5, start, sweep)
    }

    /// `scale` with a gap cut around fraction `gap`, and `dot` in that gap.
    pub fn picture(&self, scale: Vec<VectorShape>, marker: Option<DialDot>) -> SvgPicture {
        let view_box = (0.0, 0.0, self.size, self.size);
        let Some(marker) = marker.filter(|_| self.is_visible()) else {
            return SvgPicture::new(view_box, scale);
        };
        let mut items = Vec::with_capacity(2);
        if !scale.is_empty() {
            // The box without the gap's circle, so whatever lies under the dial shows through.
            let s = self.size;
            let mut path = vec![
                VectorPathCmd::MoveTo(0.0, 0.0),
                VectorPathCmd::LineTo(s, 0.0),
                VectorPathCmd::LineTo(s, s),
                VectorPathCmd::LineTo(0.0, s),
                VectorPathCmd::Close,
            ];
            let at = self.arc().point_at(marker.at, 0.0);
            path.extend(CircularArc::new(at, self.thickness * GAP_RADIUS, 0.0, TAU).path());
            items.push(SvgItem::Clip {
                path: path.into(),
                fill_rule: FillRule::EvenOdd,
                children: scale.into_iter().map(SvgItem::Shape).collect(),
            });
        }
        if let Some(color) = marker.color {
            items.push(SvgItem::Shape(self.arc().slice(marker.at, marker.at).stroke(self.thickness, color)));
        }
        SvgPicture::from_items(view_box, items)
    }

    fn is_visible(&self) -> bool {
        self.thickness > 0.0 && self.arc().radius > 0.0
    }

    /// Draws `paint` on the scale from fraction `from` to fraction `to`.
    fn paint(&self, out: &mut Vec<VectorShape>, paint: &DialPaint, from: f32, to: f32) {
        if *paint == DialPaint::None || !self.is_visible() {
            return;
        }
        let arc = self.arc();
        let (count, half, width) = match self.scale {
            DialScale::Band => {
                match paint {
                    DialPaint::Gradient(stops) => out.extend(arc.stroke_gradient(self.thickness, stops, from, to)),
                    _ => out.push(arc.slice(from, to).stroke(self.thickness, paint.color_at(0.0))),
                }
                return;
            }
            DialScale::Dots(count) => (count, 0.0, self.thickness),
            // Round caps reach half the line's width past its ends.
            DialScale::Ticks(count) => {
                let width = (self.size / 64.0).clamp(1.0, self.thickness);
                (count, (self.thickness - width) * 0.5, width)
            }
        };
        // An open scale has a mark at both ends. On a circle the last mark's step ends at the
        // first mark, so `k` of `count` steps light `k` marks.
        let end = if arc.is_closed() { -EPS } else { EPS };
        let (lo, hi) = (from.min(to) - EPS, from.max(to) + end);
        // Marks of one color share a shape.
        let mut run: Option<(ColorRgba, Vec<_>)> = None;
        for t in arc.marks(count).filter(|t| (lo..=hi).contains(t)) {
            let color = paint.color_at(t);
            if run.as_ref().is_some_and(|(c, _)| *c != color)
                && let Some((c, path)) = run.take()
            {
                out.push(VectorShape::stroked(path, c, width));
            }
            arc.push_tick(&mut run.get_or_insert_with(|| (color, Vec::new())).1, t, -half, half);
        }
        if let Some((c, path)) = run {
            out.push(VectorShape::stroked(path, c, width));
        }
    }

    /// The whole scale in `track`.
    pub fn track(&self, track: &DialPaint) -> Vec<VectorShape> {
        let mut shapes = Vec::new();
        self.paint(&mut shapes, track, 0.0, 1.0);
        shapes
    }

    /// The scale between `origin` and `value` (fractions) in `fill`.
    pub fn fill(&self, fill: &DialPaint, origin: f32, value: f32) -> Vec<VectorShape> {
        let mut shapes = Vec::new();
        if (value - origin).abs() > EPS {
            self.paint(&mut shapes, fill, origin, value);
        }
        shapes
    }
}

/// The gap at a dial's value and the dot in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct DialDot {
    /// Fraction of the scale.
    pub at: f32,
    /// `None` cuts the gap only.
    pub color: Option<ColorRgba>,
}
