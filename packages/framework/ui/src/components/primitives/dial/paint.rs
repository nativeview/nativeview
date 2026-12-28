//! Pure geometry and painting of a [`Dial`](super::Dial): which arcs, marks, and dots show a
//! value, as `nv.svg` pictures.

use core::f32::consts::{FRAC_PI_2, TAU};

use nativeview_abi::ColorRgba;
use nativeview_primitives::rotary_dial::{
    DEFAULT_DIAL_START_ANGLE_RAD, DEFAULT_DIAL_SWEEP_ANGLE_RAD,
};
use nativeview_svg::{
    CircularArc, FillRule, GradientStop, Paint, SvgItem, SvgPicture, VectorPathCmd, VectorShape,
};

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
            Self::Arc {
                start_rad,
                sweep_rad,
            } if start_rad.is_finite() && sweep_rad.is_finite() => (start_rad, sweep_rad),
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
    /// Outer-aligned radial lines with longer, heavier major marks every `major_every` steps.
    MajorMinorTicks {
        /// Total number of ticks around the scale.
        count: u32,
        /// Every `major_every`-th tick (`i % major_every == 0`) uses major length and weight.
        major_every: u32,
    },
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

/// How a dial layer encodes its weight and ink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialLayerRole {
    /// Normal mode: literal colors / gradients at full scale weight.
    Normal,
    /// High-contrast unlit rail: thinner band, smaller dots, or shorter ticks in `currentColor`.
    HighContrastRail,
    /// High-contrast active fill or standalone scale: full weight in `currentColor`.
    HighContrastSolid,
}

pub(super) use crate::components::primitives::high_contrast_rail_width;

/// Unlit-dot diameter in high-contrast mode when full-size lit dots sit over the track.
#[inline]
pub(super) fn high_contrast_dot_width(thickness: f32) -> f32 {
    (thickness * 0.42).clamp(1.4, 3.5).min(thickness * 0.5)
}

/// Radius of the gap around a marker dot, in scale thicknesses.
pub(super) const GAP_RADIUS: f32 = 0.85;

/// Smallest change of the value that shows.
const EPS: f32 = 1e-4;

/// Size and scale of a dial.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialGeometry {
    /// Outer square diameter in logical pixels.
    pub size: f32,
    /// Stroke thickness of the circular scale in logical pixels.
    pub thickness: f32,
    /// Angular span shape of the dial.
    pub shape: DialShape,
    /// Visual scale subdivision (band, dots, or ticks).
    pub scale: DialScale,
}

impl DialGeometry {
    /// The center line of the scale; its stroke touches the edge of the box.
    pub fn arc(&self) -> CircularArc {
        let (start, sweep) = self.shape.angles();
        let center = self.size * 0.5;
        CircularArc::new(
            (center, center),
            center - self.thickness * 0.5,
            start,
            sweep,
        )
    }

    /// `scale` with an optional circular cut-out gap (and optional marker dot) around `gap`.
    pub fn picture(&self, scale: Vec<VectorShape>, gap: Option<DialGap>) -> SvgPicture {
        let view_box = (0.0, 0.0, self.size, self.size);
        let Some(gap) = gap.filter(|g| self.is_visible() && g.radius > 0.0) else {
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
            let at = self.arc().point_at(gap.at, 0.0);
            path.extend(CircularArc::new(at, gap.radius, 0.0, TAU).path());
            items.push(SvgItem::Clip {
                path: path.into(),
                fill_rule: FillRule::EvenOdd,
                children: scale.into_iter().map(SvgItem::Shape).collect(),
            });
        }
        if let Some(paint) = gap.dot_paint {
            items.push(SvgItem::Shape(
                self.arc()
                    .slice(gap.at, gap.at)
                    .stroke(self.thickness, paint),
            ));
        }
        SvgPicture::from_items(view_box, items)
    }

    fn is_visible(&self) -> bool {
        self.thickness > 0.0 && self.arc().radius > 0.0
    }

    /// Draws `paint` on the scale from fraction `from` to fraction `to` using `role`.
    fn paint_with_role(
        &self,
        out: &mut Vec<VectorShape>,
        paint: &DialPaint,
        major_paint: Option<&DialPaint>,
        from: f32,
        to: f32,
        role: DialLayerRole,
    ) {
        if *paint == DialPaint::None || !self.is_visible() {
            return;
        }
        let arc = self.arc();
        let end = if arc.is_closed() { -EPS } else { EPS };
        let (lo, hi) = (from.min(to) - EPS, from.max(to) + end);

        if let DialScale::MajorMinorTicks { count, major_every } = self.scale {
            self.paint_major_minor(
                out,
                arc,
                count,
                major_every,
                paint,
                major_paint,
                (lo, hi),
                role,
            );
            return;
        }

        let (count, half, width) = match self.scale {
            DialScale::Band => {
                match role {
                    DialLayerRole::Normal => match paint {
                        DialPaint::Gradient(stops) => {
                            out.extend(arc.stroke_gradient(self.thickness, stops, from, to))
                        }
                        _ => out.push(
                            arc.slice(from, to)
                                .stroke(self.thickness, paint.color_at(0.0)),
                        ),
                    },
                    DialLayerRole::HighContrastRail => {
                        out.push(arc.slice(from, to).stroke(
                            high_contrast_rail_width(self.thickness),
                            Paint::CURRENT_COLOR,
                        ));
                    }
                    DialLayerRole::HighContrastSolid => {
                        out.push(
                            arc.slice(from, to)
                                .stroke(self.thickness, Paint::CURRENT_COLOR),
                        );
                    }
                }
                return;
            }
            DialScale::Dots(count) => {
                let w = match role {
                    DialLayerRole::HighContrastRail => high_contrast_dot_width(self.thickness),
                    DialLayerRole::Normal | DialLayerRole::HighContrastSolid => self.thickness,
                };
                (count, 0.0, w)
            }
            // Round caps reach half the line's width past its ends.
            DialScale::Ticks(count) => {
                let base_w = (self.size / 64.0).clamp(1.0, self.thickness);
                let full_half = (self.thickness - base_w) * 0.5;
                match role {
                    DialLayerRole::Normal => (count, full_half, base_w),
                    DialLayerRole::HighContrastRail => {
                        let w = (base_w * 0.85).max(1.0).min(self.thickness);
                        (count, (full_half * 0.42).max(0.0), w)
                    }
                    DialLayerRole::HighContrastSolid => {
                        let w = (base_w * 1.25).min(self.thickness);
                        (count, ((self.thickness - w) * 0.5).max(0.0), w)
                    }
                }
            }
            DialScale::MajorMinorTicks { .. } => unreachable!(),
        };
        if role != DialLayerRole::Normal {
            let mut path = Vec::new();
            for t in arc.marks(count).filter(|t| (lo..=hi).contains(t)) {
                arc.push_tick(&mut path, t, -half, half);
            }
            if !path.is_empty() {
                out.push(VectorShape::stroked(path, Paint::CURRENT_COLOR, width));
            }
            return;
        }
        Self::push_colored_marks(
            out,
            arc,
            arc.marks(count).filter(|t| (lo..=hi).contains(t)),
            paint,
            -half,
            half,
            width,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_major_minor(
        &self,
        out: &mut Vec<VectorShape>,
        arc: CircularArc,
        count: u32,
        major_every: u32,
        paint: &DialPaint,
        major_paint: Option<&DialPaint>,
        (lo, hi): (f32, f32),
        role: DialLayerRole,
    ) {
        let base_w = (self.size / 64.0).clamp(1.0, self.thickness);
        let (minor_w, major_w, minor_frac, major_frac) = match role {
            DialLayerRole::Normal => (base_w, (base_w * 1.55).min(self.thickness), 0.62, 1.0),
            DialLayerRole::HighContrastRail => (
                (base_w * 0.85).max(1.0).min(self.thickness),
                (base_w * 1.25).min(self.thickness),
                0.36,
                0.58,
            ),
            DialLayerRole::HighContrastSolid => {
                (base_w, (base_w * 1.65).min(self.thickness), 0.60, 1.0)
            }
        };
        let minor_outer = (self.thickness - minor_w) * 0.5;
        let minor_inner = minor_outer - (self.thickness - minor_w).max(0.0) * minor_frac;
        let major_outer = (self.thickness - major_w) * 0.5;
        let major_inner = major_outer - (self.thickness - major_w).max(0.0) * major_frac;
        let is_major = |i: usize| major_every > 0 && i.is_multiple_of(major_every as usize);

        if role != DialLayerRole::Normal {
            let (mut minor_path, mut major_path) = (Vec::new(), Vec::new());
            for (i, t) in arc.marks(count).enumerate() {
                if !(lo..=hi).contains(&t) {
                    continue;
                }
                if is_major(i) {
                    arc.push_tick(&mut major_path, t, major_inner, major_outer);
                } else {
                    arc.push_tick(&mut minor_path, t, minor_inner, minor_outer);
                }
            }
            if !minor_path.is_empty() {
                out.push(VectorShape::stroked(
                    minor_path,
                    Paint::CURRENT_COLOR,
                    minor_w,
                ));
            }
            if !major_path.is_empty() {
                out.push(VectorShape::stroked(
                    major_path,
                    Paint::CURRENT_COLOR,
                    major_w,
                ));
            }
            return;
        }
        let minor_ts = arc
            .marks(count)
            .enumerate()
            .filter(|&(i, t)| (lo..=hi).contains(&t) && !is_major(i))
            .map(|(_, t)| t);
        Self::push_colored_marks(out, arc, minor_ts, paint, minor_inner, minor_outer, minor_w);
        if major_every > 0 {
            let mp = major_paint
                .filter(|p| **p != DialPaint::None)
                .unwrap_or(paint);
            let major_ts = arc
                .marks(count)
                .enumerate()
                .filter(|&(i, t)| (lo..=hi).contains(&t) && is_major(i))
                .map(|(_, t)| t);
            Self::push_colored_marks(out, arc, major_ts, mp, major_inner, major_outer, major_w);
        }
    }

    fn push_colored_marks(
        out: &mut Vec<VectorShape>,
        arc: CircularArc,
        marks: impl Iterator<Item = f32>,
        paint: &DialPaint,
        inner: f32,
        outer: f32,
        width: f32,
    ) {
        let mut run: Option<(ColorRgba, Vec<_>)> = None;
        for t in marks {
            let color = paint.color_at(t);
            if run.as_ref().is_some_and(|(c, _)| *c != color)
                && let Some((c, path)) = run.take()
            {
                out.push(VectorShape::stroked(path, c, width));
            }
            arc.push_tick(
                &mut run.get_or_insert_with(|| (color, Vec::new())).1,
                t,
                inner,
                outer,
            );
        }
        if let Some((c, path)) = run {
            out.push(VectorShape::stroked(path, c, width));
        }
    }

    /// The whole scale in `track` under `role` (with optional `major_track` for `MajorMinorTicks`).
    pub fn track_with_role(
        &self,
        track: &DialPaint,
        major_track: Option<&DialPaint>,
        role: DialLayerRole,
    ) -> Vec<VectorShape> {
        let mut shapes = Vec::new();
        self.paint_with_role(&mut shapes, track, major_track, 0.0, 1.0, role);
        shapes
    }

    /// The whole scale in `track` (normal mode).
    #[cfg(test)]
    pub fn track(&self, track: &DialPaint) -> Vec<VectorShape> {
        self.track_with_role(track, None, DialLayerRole::Normal)
    }

    /// The scale between `origin` and `value` (fractions) in `fill` under `role`.
    pub fn fill_with_role(
        &self,
        fill: &DialPaint,
        origin: f32,
        value: f32,
        role: DialLayerRole,
    ) -> Vec<VectorShape> {
        let mut shapes = Vec::new();
        if (value - origin).abs() > EPS {
            self.paint_with_role(&mut shapes, fill, None, origin, value, role);
        }
        shapes
    }

    /// The scale between `origin` and `value` (fractions) in `fill` (normal mode).
    #[cfg(test)]
    pub fn fill(&self, fill: &DialPaint, origin: f32, value: f32) -> Vec<VectorShape> {
        self.fill_with_role(fill, origin, value, DialLayerRole::Normal)
    }
}

/// Circular cut-out gap at a dial's value, with an optional marker dot in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialGap {
    /// Fraction of the scale.
    pub at: f32,
    /// Cut-out radius in viewBox units.
    pub radius: f32,
    /// `None` cuts the gap only (for `marker_view`).
    pub dot_paint: Option<Paint>,
}
