//! Safe `Copy + Send + Sync` value mirrors for Taffy's `CompactLength`, axis accessors,
//! and OriginZero grid placement helpers.

use taffy::geometry::{AbstractAxis, Line, Point, Size};
use taffy::style::{
    CalcHandle, CompactLength, Dimension, GridPlacement, LengthPercentage, LengthPercentageAuto,
    MaxTrackSizingFunction, MinTrackSizingFunction,
};

/// Upper bound on tracks in one direction from explicit line 0 (matches Taffy `MAX_GRID_TRACKS`).
pub(super) const MAX_GRID_TRACKS: u16 = 10_000;
pub(super) const MIN_OZ_LINE: i16 = -(MAX_GRID_TRACKS as i16);
pub(super) const MAX_OZ_LINE: i16 = MAX_GRID_TRACKS as i16;

/// Horizontal + vertical pair (local replacement for Taffy's private `InBothAbsAxis`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) struct BothAxes<T> {
    pub(super) horizontal: T,
    pub(super) vertical: T,
}

/// Abstract-axis accessor helpers for `taffy::geometry::Size` / `Point` (Taffy's are private).
pub(super) trait AxisExt<T: Copy> {
    fn axis_get(self, axis: AbstractAxis) -> T;
    fn axis_set(&mut self, axis: AbstractAxis, val: T);
    fn axis_with(mut self, axis: AbstractAxis, val: T) -> Self
    where
        Self: Sized,
    {
        self.axis_set(axis, val);
        self
    }
}

impl<T: Copy> AxisExt<T> for Size<T> {
    #[inline(always)]
    fn axis_get(self, axis: AbstractAxis) -> T {
        match axis {
            AbstractAxis::Inline => self.width,
            AbstractAxis::Block => self.height,
        }
    }

    #[inline(always)]
    fn axis_set(&mut self, axis: AbstractAxis, val: T) {
        match axis {
            AbstractAxis::Inline => self.width = val,
            AbstractAxis::Block => self.height = val,
        }
    }
}

impl<T: Copy> AxisExt<T> for Point<T> {
    #[inline(always)]
    fn axis_get(self, axis: AbstractAxis) -> T {
        match axis {
            AbstractAxis::Inline => self.x,
            AbstractAxis::Block => self.y,
        }
    }

    #[inline(always)]
    fn axis_set(&mut self, axis: AbstractAxis, val: T) {
        match axis {
            AbstractAxis::Inline => self.x = val,
            AbstractAxis::Block => self.y = val,
        }
    }
}

/// `Send + Sync` value-type mirror of `taffy::CompactLength` (stores `CalcHandle` as `u64` bits
/// so `SubgridScratch` stays strictly `Send + Sync` without any `unsafe`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(in crate::taffy_store) enum SendCompact {
    Length(f32),
    Percent(f32),
    Auto,
    Fr(f32),
    MinContent,
    MaxContent,
    FitContentPx(f32),
    FitContentPercent(f32),
    FitContentCalc(u64),
    FitContentKeyword,
    Stretch,
    Calc(u64),
}

impl SendCompact {
    pub(super) const ZERO: Self = Self::Length(0.0);

    #[inline]
    pub(super) fn from_cl(cl: CompactLength) -> Self {
        if cl.is_plain_calc() {
            return Self::Calc(cl.calc_value().to_bits());
        }
        if cl.is_fit_content_calc() {
            return Self::FitContentCalc(cl.calc_value().to_bits());
        }
        match cl.tag() {
            CompactLength::LENGTH_TAG => Self::Length(cl.value()),
            CompactLength::PERCENT_TAG => Self::Percent(cl.value()),
            CompactLength::AUTO_TAG => Self::Auto,
            CompactLength::FR_TAG => Self::Fr(cl.value()),
            CompactLength::MIN_CONTENT_TAG => Self::MinContent,
            CompactLength::MAX_CONTENT_TAG => Self::MaxContent,
            CompactLength::FIT_CONTENT_PX_TAG => Self::FitContentPx(cl.value()),
            CompactLength::FIT_CONTENT_PERCENT_TAG => Self::FitContentPercent(cl.value()),
            CompactLength::STRETCH_TAG => Self::Stretch,
            _ if cl.is_fit_content() => Self::FitContentKeyword,
            _ => Self::Auto,
        }
    }

    #[inline]
    pub(in crate::taffy_store) fn from_dim(d: Dimension) -> Self {
        Self::from_cl(d.into_raw())
    }

    #[inline]
    pub(in crate::taffy_store) fn from_lpa(d: LengthPercentageAuto) -> Self {
        Self::from_cl(d.into_raw())
    }

    #[inline]
    pub(super) fn from_lp(d: LengthPercentage) -> Self {
        Self::from_cl(d.into_raw())
    }

    #[inline]
    pub(super) fn from_min_track(d: MinTrackSizingFunction) -> Self {
        Self::from_cl(d.into_raw())
    }

    #[inline]
    pub(super) fn from_max_track(d: MaxTrackSizingFunction) -> Self {
        Self::from_cl(d.into_raw())
    }

    #[inline]
    pub(in crate::taffy_store) fn to_dim(self) -> Dimension {
        match self {
            Self::Length(v) => Dimension::length(v),
            Self::Percent(v) => Dimension::percent(v),
            Self::Auto => Dimension::auto(),
            Self::MinContent => Dimension::min_content(),
            Self::MaxContent => Dimension::max_content(),
            Self::FitContentPx(v) => Dimension::fit_content_px(v),
            Self::FitContentPercent(v) => Dimension::fit_content_percent(v),
            Self::FitContentCalc(b) => Dimension::fit_content_calc(CalcHandle::from_bits(b)),
            Self::FitContentKeyword => Dimension::fit_content(),
            Self::Stretch => Dimension::stretch(),
            Self::Calc(b) => Dimension::calc(CalcHandle::from_bits(b)),
            Self::Fr(_) => Dimension::auto(),
        }
    }

    #[inline]
    pub(in crate::taffy_store) fn to_lpa(self) -> LengthPercentageAuto {
        match self {
            Self::Length(v) => LengthPercentageAuto::length(v),
            Self::Percent(v) => LengthPercentageAuto::percent(v),
            Self::Calc(b) => LengthPercentageAuto::calc(CalcHandle::from_bits(b)),
            _ => LengthPercentageAuto::auto(),
        }
    }

    #[inline]
    pub(super) fn to_lp(self) -> LengthPercentage {
        match self {
            Self::Length(v) => LengthPercentage::length(v),
            Self::Percent(v) => LengthPercentage::percent(v),
            Self::Calc(b) => LengthPercentage::calc(CalcHandle::from_bits(b)),
            _ => LengthPercentage::length(0.0),
        }
    }

    #[inline]
    pub(super) fn to_min_track(self) -> MinTrackSizingFunction {
        match self {
            Self::Length(v) => MinTrackSizingFunction::length(v),
            Self::Percent(v) => MinTrackSizingFunction::percent(v),
            Self::MinContent => MinTrackSizingFunction::min_content(),
            Self::MaxContent => MinTrackSizingFunction::max_content(),
            Self::Calc(b) => MinTrackSizingFunction::calc(CalcHandle::from_bits(b)),
            _ => MinTrackSizingFunction::auto(),
        }
    }

    #[inline]
    pub(super) fn to_max_track(self) -> MaxTrackSizingFunction {
        match self {
            Self::Length(v) => MaxTrackSizingFunction::length(v),
            Self::Percent(v) => MaxTrackSizingFunction::percent(v),
            Self::Fr(v) => MaxTrackSizingFunction::fr(v),
            Self::MinContent => MaxTrackSizingFunction::min_content(),
            Self::MaxContent => MaxTrackSizingFunction::max_content(),
            Self::FitContentPx(v) => MaxTrackSizingFunction::fit_content_px(v),
            Self::FitContentPercent(v) => MaxTrackSizingFunction::fit_content_percent(v),
            Self::FitContentCalc(b) => {
                MaxTrackSizingFunction::fit_content_calc(CalcHandle::from_bits(b))
            }
            Self::Calc(b) => MaxTrackSizingFunction::calc(CalcHandle::from_bits(b)),
            _ => MaxTrackSizingFunction::auto(),
        }
    }
}

/// Local OriginZero placement endpoint (mirrors Taffy's private `OriginZeroGridPlacement`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum OzPlacement {
    Auto,
    Line(i16),
    Span(u16),
}

impl OzPlacement {
    #[inline]
    pub(super) fn from_grid_placement(p: &GridPlacement<String>, explicit_count: u16) -> Self {
        match *p {
            GridPlacement::Auto => Self::Auto,
            GridPlacement::Line(gl) => {
                let raw = gl.as_i16();
                if raw == 0 {
                    return Self::Auto;
                }
                let oz = if raw > 0 {
                    (raw as i32) - 1
                } else {
                    (raw as i32) + (explicit_count as i32) + 1
                };
                Self::Line(oz.clamp(MIN_OZ_LINE as i32, MAX_OZ_LINE as i32) as i16)
            }
            GridPlacement::Span(n) => Self::Span(n.max(1)),
            _ => Self::Auto,
        }
    }

    #[inline]
    pub(super) fn from_line(
        line: &Line<GridPlacement<String>>,
        explicit_count: u16,
    ) -> Line<OzPlacement> {
        Line {
            start: Self::from_grid_placement(&line.start, explicit_count),
            end: Self::from_grid_placement(&line.end, explicit_count),
        }
    }
}

#[inline]
pub(super) fn placement_is_definite(p: Line<OzPlacement>) -> bool {
    matches!(p.start, OzPlacement::Line(_)) || matches!(p.end, OzPlacement::Line(_))
}

#[inline]
pub(super) fn placement_indefinite_span(p: Line<OzPlacement>) -> u16 {
    match (p.start, p.end) {
        (OzPlacement::Span(s), _) | (_, OzPlacement::Span(s)) => s.max(1),
        _ => 1,
    }
}

#[inline]
pub(super) fn placement_resolve_definite(p: Line<OzPlacement>) -> Line<i16> {
    match (p.start, p.end) {
        (OzPlacement::Line(s), OzPlacement::Line(e)) => {
            if s == e {
                Line {
                    start: s,
                    end: s.saturating_add(1),
                }
            } else if s > e {
                Line { start: e, end: s }
            } else {
                Line { start: s, end: e }
            }
        }
        (OzPlacement::Line(s), OzPlacement::Span(n)) => Line {
            start: s,
            end: (s as i32 + n as i32).clamp(MIN_OZ_LINE as i32, MAX_OZ_LINE as i32) as i16,
        },
        (OzPlacement::Span(n), OzPlacement::Line(e)) => Line {
            start: (e as i32 - n as i32).clamp(MIN_OZ_LINE as i32, MAX_OZ_LINE as i32) as i16,
            end: e,
        },
        (OzPlacement::Line(s), OzPlacement::Auto) => Line {
            start: s,
            end: s.saturating_add(1),
        },
        (OzPlacement::Auto, OzPlacement::Line(e)) => Line {
            start: e.saturating_sub(1),
            end: e,
        },
        _ => Line { start: 0, end: 1 },
    }
}
