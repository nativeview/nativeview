//! Extended zero-serialization layout primitives (`LayoutExt`): `flex-basis`, `aspect-ratio`,
//! `PositionMode` (`relative` / `absolute` / `sticky` / `fixed`) + edge insets, CSS Grid containers
//! & item placement, RTL logical layout (`LayoutDirection` + `LogicalInlineEdges`), and
//! deterministic `position: sticky` clamping math shared across native backends.

use std::sync::Arc;

use nativeview_abi::{Dimension, EdgeInsets};
use nativeview_store::Length;

use crate::tables::{ContainerType, Display, GridAutoFlow};

/// Strictly typed CSS `position` mode (`#[repr(u8)]`), aliasing canonical [`crate::tables::Position`].
pub use crate::tables::Position as PositionMode;

#[inline]
pub(crate) fn sanitize(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// Optional CSS positioning edge insets (`top`, `right`, `bottom`, `left`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionInsets {
    /// Top inset (`Dimension::Auto` when unset).
    pub top: Dimension,
    /// Right inset (`Dimension::Auto` when unset).
    pub right: Dimension,
    /// Bottom inset (`Dimension::Auto` when unset).
    pub bottom: Dimension,
    /// Left inset (`Dimension::Auto` when unset).
    pub left: Dimension,
}

impl Default for PositionInsets {
    #[inline]
    fn default() -> Self {
        Self::AUTO
    }
}

impl PositionInsets {
    /// All four insets set to `Dimension::Auto`.
    pub const AUTO: Self = Self {
        top: Dimension::Auto,
        right: Dimension::Auto,
        bottom: Dimension::Auto,
        left: Dimension::Auto,
    };

    /// Returns `true` when all four insets are `Dimension::Auto`.
    #[inline]
    pub fn is_auto(&self) -> bool {
        self.top == Dimension::Auto
            && self.right == Dimension::Auto
            && self.bottom == Dimension::Auto
            && self.left == Dimension::Auto
    }
}

/// Text & layout reading direction (`Ltr` or `Rtl`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum LayoutDirection {
    /// Left-to-right writing and layout flow.
    #[default]
    Ltr = 0,
    /// Right-to-left writing and layout flow.
    Rtl = 1,
}

impl LayoutDirection {
    /// Returns `true` if this direction is [`Self::Rtl`].
    #[inline]
    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::Rtl)
    }

}

/// Direction-aware logical inline edges (`inline-start`, `inline-end`), resolving to physical
/// `left`/`right` under [`LayoutDirection::Ltr`] and `right`/`left` under [`LayoutDirection::Rtl`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LogicalInlineEdges {
    /// Optional inline-start edge length in logical points.
    pub start: Option<f32>,
    /// Optional inline-end edge length in logical points.
    pub end: Option<f32>,
}

impl LogicalInlineEdges {
    /// Empty inline edge overrides (`start: None, end: None`).
    pub const EMPTY: Self = Self {
        start: None,
        end: None,
    };

    /// Returns `true` when neither `start` nor `end` is specified.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.start.is_none() && self.end.is_none()
    }

    /// Resolves logical `start`/`end` overrides onto `physical` according to `dir`.
    #[inline]
    pub fn resolve_into(&self, mut physical: EdgeInsets, dir: LayoutDirection) -> EdgeInsets {
        match dir {
            LayoutDirection::Ltr => {
                if let Some(s) = self.start {
                    physical.left = sanitize(s);
                }
                if let Some(e) = self.end {
                    physical.right = sanitize(e);
                }
            }
            LayoutDirection::Rtl => {
                if let Some(s) = self.start {
                    physical.right = sanitize(s);
                }
                if let Some(e) = self.end {
                    physical.left = sanitize(e);
                }
            }
        }
        physical
    }
}

/// Repetition count mode for a CSS Grid `repeat(...)` track component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepeatCount {
    /// Fixed positive repetition count (`repeat(3, ...)`).
    Fixed(u16),
    /// Dynamic auto-fill repetition (`repeat(auto-fill, ...)`).
    AutoFill,
    /// Dynamic auto-fit repetition collapsing empty tracks (`repeat(auto-fit, ...)`).
    AutoFit,
}

/// Atomic track sizing unit used inside [`GridSingleTrack::MinMax`] and [`GridTrack::MinMax`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GridTrackUnit {
    /// Automatic intrinsic track sizing (`auto`).
    Auto,
    /// Fixed logical pixel size (`<v>px`).
    Px(f32),
    /// Percentage of the grid container's axis extent (`<v>%`).
    Percent(f32),
    /// Flexible fraction of remaining free space (`<v>fr`).
    Fr(f32),
    /// Minimum intrinsic content contribution (`min-content`).
    MinContent,
    /// Maximum intrinsic content contribution (`max-content`).
    MaxContent,
    /// Two-operand minimum (`min(a, b)`), e.g. `min(240px, 100%)`.
    Min(Length, Length),
    /// Two-operand maximum (`max(a, b)`), e.g. `max(240px, 25%)`.
    Max(Length, Length),
}

/// Non-recursive single CSS Grid track sizing function (valid inside [`GridTrack::Repeat`] and
/// `grid-auto-columns` / `grid-auto-rows`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GridSingleTrack {
    /// Automatic intrinsic track sizing (`auto`).
    Auto,
    /// Fixed logical pixel size (`<v>px`).
    Px(f32),
    /// Percentage of the grid container's axis extent (`<v>%`).
    Percent(f32),
    /// Flexible fraction of remaining free space (`<v>fr`).
    Fr(f32),
    /// Minimum intrinsic content contribution (`min-content`).
    MinContent,
    /// Maximum intrinsic content contribution (`max-content`).
    MaxContent,
    /// Bounded content sizing with fixed pixel ceiling (`fit-content(<v>px)`).
    FitContentPx(f32),
    /// Bounded content sizing with percentage ceiling (`fit-content(<v>%)`).
    FitContentPercent(f32),
    /// Two-operand minimum (`min(a, b)`), e.g. `min(240px, 100%)`.
    Min(Length, Length),
    /// Two-operand maximum (`max(a, b)`), e.g. `max(240px, 25%)`.
    Max(Length, Length),
    /// Bounded track size range (`minmax(min, max)`).
    MinMax(GridTrackUnit, GridTrackUnit),
}

impl GridSingleTrack {
    /// Fixed-pixel single track (clamps non-finite/negative values to `0.0`).
    #[inline] pub fn px(v: f32) -> Self { Self::Px(sanitize(v).max(0.0)) }
    /// Percentage single track (clamps non-finite/negative values to `0.0`).
    #[inline] pub fn percent(v: f32) -> Self { Self::Percent(sanitize(v).max(0.0)) }
    /// Flexible fraction (`fr`) single track.
    #[inline] pub fn fr(v: f32) -> Self { Self::Fr(sanitize(v).max(0.0)) }
    /// Automatic (`auto`) single track.
    #[inline] pub const fn auto() -> Self { Self::Auto }
    /// `min-content` single track.
    #[inline] pub const fn min_content() -> Self { Self::MinContent }
    /// `max-content` single track.
    #[inline] pub const fn max_content() -> Self { Self::MaxContent }
    /// `fit-content(<v>px)` single track.
    #[inline] pub fn fit_content_px(v: f32) -> Self { Self::FitContentPx(sanitize(v).max(0.0)) }
    /// `fit-content(<v>%)` single track.
    #[inline] pub fn fit_content_percent(v: f32) -> Self { Self::FitContentPercent(sanitize(v).max(0.0)) }
    /// `min(a, b)` single track.
    #[inline] pub const fn min(a: Length, b: Length) -> Self { Self::Min(a, b) }
    /// `max(a, b)` single track.
    #[inline] pub const fn max(a: Length, b: Length) -> Self { Self::Max(a, b) }
    /// `minmax(min, max)` single track.
    #[inline] pub const fn minmax(min: GridTrackUnit, max: GridTrackUnit) -> Self { Self::MinMax(min, max) }
    /// Blowout-safe `minmax(0, <fr>fr)` single track.
    #[inline] pub fn minmax_zero_fr(fr: f32) -> Self {
        Self::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(sanitize(fr).max(0.0)))
    }
}

/// Strictly typed CSS Grid template track component (supports dynamic `auto-fill`/`auto-fit` and
/// multi-track repetition patterns).
#[derive(Debug, Clone, PartialEq)]
pub enum GridTrack {
    /// Automatic intrinsic track sizing (`auto`).
    Auto,
    /// Fixed logical pixel size (`<v>px`).
    Px(f32),
    /// Percentage of the grid container's axis extent (`<v>%`).
    Percent(f32),
    /// Flexible fraction of remaining free space (`<v>fr`).
    Fr(f32),
    /// Minimum intrinsic content contribution (`min-content`).
    MinContent,
    /// Maximum intrinsic content contribution (`max-content`).
    MaxContent,
    /// Bounded content sizing with fixed pixel ceiling (`fit-content(<v>px)`).
    FitContentPx(f32),
    /// Bounded content sizing with percentage ceiling (`fit-content(<v>%)`).
    FitContentPercent(f32),
    /// Two-operand minimum (`min(a, b)`), e.g. `min(240px, 100%)`.
    Min(Length, Length),
    /// Two-operand maximum (`max(a, b)`), e.g. `max(240px, 25%)`.
    Max(Length, Length),
    /// Bounded track size range (`minmax(min, max)`).
    MinMax(GridTrackUnit, GridTrackUnit),
    /// Repetition of one or more tracks (`repeat(count | auto-fill | auto-fit, tracks...)`).
    Repeat(RepeatCount, Arc<[GridSingleTrack]>),
}

impl From<GridSingleTrack> for GridTrack {
    #[inline]
    fn from(s: GridSingleTrack) -> Self {
        match s {
            GridSingleTrack::Auto => Self::Auto,
            GridSingleTrack::Px(v) => Self::Px(v),
            GridSingleTrack::Percent(v) => Self::Percent(v),
            GridSingleTrack::Fr(v) => Self::Fr(v),
            GridSingleTrack::MinContent => Self::MinContent,
            GridSingleTrack::MaxContent => Self::MaxContent,
            GridSingleTrack::FitContentPx(v) => Self::FitContentPx(v),
            GridSingleTrack::FitContentPercent(v) => Self::FitContentPercent(v),
            GridSingleTrack::Min(a, b) => Self::Min(a, b),
            GridSingleTrack::Max(a, b) => Self::Max(a, b),
            GridSingleTrack::MinMax(min, max) => Self::MinMax(min, max),
        }
    }
}

impl GridTrack {
    /// Automatic (`auto`) grid track.
    #[inline] pub const fn auto() -> Self { Self::Auto }
    /// Fixed-pixel grid track.
    #[inline] pub fn px(v: f32) -> Self { Self::Px(sanitize(v).max(0.0)) }
    /// Percentage grid track.
    #[inline] pub fn percent(v: f32) -> Self { Self::Percent(sanitize(v).max(0.0)) }
    /// Flexible fraction (`fr`) grid track.
    #[inline] pub fn fr(v: f32) -> Self { Self::Fr(sanitize(v).max(0.0)) }
    /// `min-content` grid track.
    #[inline] pub const fn min_content() -> Self { Self::MinContent }
    /// `max-content` grid track.
    #[inline] pub const fn max_content() -> Self { Self::MaxContent }
    /// `fit-content(<v>px)` grid track.
    #[inline] pub fn fit_content_px(v: f32) -> Self { Self::FitContentPx(sanitize(v).max(0.0)) }
    /// `fit-content(<v>%)` grid track.
    #[inline] pub fn fit_content_percent(v: f32) -> Self { Self::FitContentPercent(sanitize(v).max(0.0)) }
    /// `min(a, b)` grid track.
    #[inline] pub const fn min(a: Length, b: Length) -> Self { Self::Min(a, b) }
    /// `max(a, b)` grid track.
    #[inline] pub const fn max(a: Length, b: Length) -> Self { Self::Max(a, b) }
    /// `minmax(min, max)` grid track.
    #[inline] pub const fn minmax(min: GridTrackUnit, max: GridTrackUnit) -> Self { Self::MinMax(min, max) }
    /// Blowout-safe `minmax(0, <fr>fr)` track.
    #[inline] pub fn minmax_zero_fr(fr: f32) -> Self {
        Self::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(sanitize(fr).max(0.0)))
    }
    /// Fixed `repeat(count.max(1), track)` grid track list component.
    #[inline] pub fn repeat(count: u16, track: GridSingleTrack) -> Self {
        Self::Repeat(RepeatCount::Fixed(count.max(1)), Arc::from([track]))
    }
    /// Multi-track `repeat(count, tracks...)` grid track list component.
    #[inline] pub fn repeat_many(count: RepeatCount, tracks: impl Into<Arc<[GridSingleTrack]>>) -> Self {
        let count = match count {
            RepeatCount::Fixed(n) => RepeatCount::Fixed(n.max(1)),
            other => other,
        };
        Self::Repeat(count, tracks.into())
    }
    /// Dynamic `repeat(auto-fill, tracks...)` component.
    #[inline] pub fn repeat_auto_fill(tracks: impl Into<Arc<[GridSingleTrack]>>) -> Self {
        Self::Repeat(RepeatCount::AutoFill, tracks.into())
    }
    /// Dynamic `repeat(auto-fit, tracks...)` component.
    #[inline] pub fn repeat_auto_fit(tracks: impl Into<Arc<[GridSingleTrack]>>) -> Self {
        Self::Repeat(RepeatCount::AutoFit, tracks.into())
    }
    /// Convenience for `repeat(count, <fr>fr)`.
    #[inline] pub fn repeat_fr(count: u16, fr: f32) -> Self { Self::repeat(count, GridSingleTrack::fr(fr)) }
    /// Convenience for blowout-safe `repeat(count, minmax(0, 1fr))`.
    #[inline] pub fn repeat_minmax_zero_fr(count: u16) -> Self {
        Self::repeat(count, GridSingleTrack::minmax_zero_fr(1.0))
    }
}

/// Strictly typed CSS Grid line endpoint (`auto`, signed 1-based line index, or `span N`).
pub use nativeview_store::GridLine;

/// Start/end placement along a single CSS Grid axis (`grid-column` or `grid-row`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct GridTrackPlacement {
    /// Starting grid line or span.
    pub start: GridLine,
    /// Ending grid line or span.
    pub end: GridLine,
}

impl GridTrackPlacement {
    /// Automatic grid placement on both start and end (`auto / auto`).
    pub const AUTO: Self = Self {
        start: GridLine::Auto,
        end: GridLine::Auto,
    };

    /// Returns [`Self::AUTO`].
    #[inline]
    pub const fn auto() -> Self {
        Self::AUTO
    }

    /// Places the item starting at explicit 1-based grid line `start` (`start / auto`).
    #[inline]
    pub const fn line(start: i16) -> Self {
        Self {
            start: GridLine::Line(start),
            end: GridLine::Auto,
        }
    }

    /// Places the item from explicit grid line `start` to `end` (`start / end`).
    #[inline]
    pub const fn range(start: i16, end: i16) -> Self {
        Self {
            start: GridLine::Line(start),
            end: GridLine::Line(end),
        }
    }

    /// Spans `count.max(1)` tracks from the auto-placed start (`span N / auto`).
    #[inline]
    pub const fn span(count: u16) -> Self {
        Self {
            start: GridLine::Span(if count == 0 { 1 } else { count }),
            end: GridLine::Auto,
        }
    }

    /// Starts at explicit line `start` and spans `count.max(1)` tracks (`start / span N`).
    #[inline]
    pub const fn line_span(start: i16, count: u16) -> Self {
        Self {
            start: GridLine::Line(start),
            end: GridLine::Span(if count == 0 { 1 } else { count }),
        }
    }

    /// Returns `true` when both start and end are `GridLine::Auto`.
    #[inline]
    pub const fn is_auto(self) -> bool {
        matches!((self.start, self.end), (GridLine::Auto, GridLine::Auto))
    }

}

/// Grid item placement (`grid-column` + `grid-row`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct GridItemPlacement {
    /// Horizontal track placement (`grid-column`).
    pub column: GridTrackPlacement,
    /// Vertical track placement (`grid-row`).
    pub row: GridTrackPlacement,
}

impl GridItemPlacement {
    /// Returns `true` when both column and row placements are automatic.
    #[inline]
    pub const fn is_auto(self) -> bool {
        self.column.is_auto() && self.row.is_auto()
    }
}

/// CSS Grid container track templates, auto-track sizing, flow mode, and independent axis gaps
/// (allocated only on grid nodes).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GridLayout {
    /// Column track template list (`grid-template-columns`).
    pub template_columns: Vec<GridTrack>,
    /// Row track template list (`grid-template-rows`).
    pub template_rows: Vec<GridTrack>,
    /// Whether `grid-template-columns` is set to `subgrid`.
    pub template_columns_subgrid: bool,
    /// Whether `grid-template-rows` is set to `subgrid`.
    pub template_rows_subgrid: bool,
    /// Implicit column track sizing (`grid-auto-columns`).
    pub auto_columns: Vec<GridSingleTrack>,
    /// Implicit row track sizing (`grid-auto-rows`).
    pub auto_rows: Vec<GridSingleTrack>,
    /// Auto-placement flow direction and density (`grid-auto-flow`).
    pub auto_flow: GridAutoFlow,
    /// Optional column gutter width in logical points (`column-gap`).
    pub column_gap: Option<f32>,
    /// Optional row gutter height in logical points (`row-gap`).
    pub row_gap: Option<f32>,
}

impl GridLayout {
    /// Returns `true` when no column/row templates, auto tracks, flow override, or explicit gaps are set.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.template_columns.is_empty()
            && self.template_rows.is_empty()
            && !self.template_columns_subgrid
            && !self.template_rows_subgrid
            && self.auto_columns.is_empty()
            && self.auto_rows.is_empty()
            && self.auto_flow == GridAutoFlow::Row
            && self.column_gap.is_none()
            && self.row_gap.is_none()
    }
}

/// Extended zero-serialization layout metadata held lazily (`Option<Box<LayoutExt>>`) on nodes
/// that opt into `flex-basis`, `aspect-ratio`, `position` + insets, CSS Grid, or RTL logical edges.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayoutExt {
    /// Effective CSS `display` mode.
    pub display: Display,
    /// Flex item initial main size (`flex-basis`).
    pub flex_basis: Dimension,
    /// Optional preferred `width / height` aspect ratio.
    pub aspect_ratio: Option<f32>,
    /// CSS `position` scheme (`Static`, `Relative`, `Absolute`, `Sticky`, `Fixed`).
    pub position: PositionMode,
    /// Positioning edge offsets (`top`, `right`, `bottom`, `left`).
    pub insets: PositionInsets,
    /// Optional explicit writing direction override (`Ltr` or `Rtl`).
    pub direction: Option<LayoutDirection>,
    /// Direction-aware logical inline padding overrides.
    pub padding_inline: LogicalInlineEdges,
    /// Additive physical horizontal padding `(left, right)` applied on top of logical inline
    /// padding when writing direction is inherited (`Direction::Inherit`).
    pub padding_phys_x: (f32, f32),
    /// Direction-aware logical inline margin overrides.
    pub margin_inline: LogicalInlineEdges,
    /// Optional CSS Grid container track configuration.
    pub grid: Option<Box<GridLayout>>,
    /// CSS Grid child item column/row placement.
    pub grid_item: GridItemPlacement,
    /// CSS `@container` query container type (`Normal`, `InlineSize`, `Size`).
    pub container_type: ContainerType,
    /// CSS Flex/Grid item visual & paint order (`order`, defaults to `0`).
    pub order: i32,
}

impl LayoutExt {
    /// Returns `true` if every extended layout property equals its CSS initial value.
    #[inline]
    pub fn is_default(&self) -> bool {
        self.display == Display::Flex
            && self.flex_basis == Dimension::Auto
            && self.aspect_ratio.is_none()
            && self.position == PositionMode::Static
            && self.insets.is_auto()
            && self.direction.is_none()
            && self.padding_inline.is_empty()
            && self.padding_phys_x == (0.0, 0.0)
            && self.margin_inline.is_empty()
            && self.grid.as_deref().is_none_or(GridLayout::is_empty)
            && self.grid_item.is_auto()
            && self.container_type == ContainerType::Normal
            && self.order == 0
    }

    /// Lazily allocates and returns a mutable reference to [`Self::grid`].
    #[inline]
    pub fn grid_mut(&mut self) -> &mut GridLayout {
        self.grid.get_or_insert_with(|| Box::new(GridLayout::default()))
    }
}

/// Resolves a sticky edge threshold [`Dimension`] against `viewport_extent` (and scroll viewport
/// axes `(vw, vh)` as fallback for container-relative units).
#[inline]
fn resolve_sticky_inset(dim: Dimension, viewport_extent: f32, vw: f32, vh: f32) -> Option<f32> {
    match dim {
        Dimension::Auto => None,
        Dimension::Points(v) if v.is_finite() => Some(v),
        Dimension::Percent(p) if p.is_finite() => Some(viewport_extent * (p / 100.0)),
        Dimension::Cqw(p) | Dimension::Cqi(p) | Dimension::Vw(p) if p.is_finite() => {
            Some(vw * (p / 100.0))
        }
        Dimension::Cqh(p)
        | Dimension::Cqb(p)
        | Dimension::Vh(p)
        | Dimension::Dvh(p)
        | Dimension::Svh(p)
        | Dimension::Lvh(p)
            if p.is_finite() =>
        {
            Some(vh * (p / 100.0))
        }
        Dimension::Vmin(p) if p.is_finite() => Some(vw.min(vh) * (p / 100.0)),
        Dimension::Vmax(p) if p.is_finite() => Some(vw.max(vh) * (p / 100.0)),
        _ => None,
    }
}

/// Clamps one axis (`dx` or `dy`) for CSS `position: sticky` in content-space coordinates.
///
/// - `item_pos` / `item_size`: sticky item's normal-flow origin and extent along this axis.
/// - `cb_pos` / `cb_size`: containing block's normal-flow origin and extent along this axis.
/// - `vp_pos` / `vp_size`: nearest scroll container viewport's origin and extent along this axis.
/// - `scroll`: scroll container offset along this axis (may be negative for RTL horizontal scroll).
/// - `min_inset` / `max_inset`: resolved start (`top`/`left`) and end (`bottom`/`right`) insets.
/// - `start_wins`: when both insets over-constrain (item taller/wider than sticky view rect),
///   `true` prefers `min_inset` (Y axis and LTR X axis) and `false` prefers `max_inset` (RTL X axis).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn clamp_sticky_axis(
    item_pos: f32,
    item_size: f32,
    cb_pos: f32,
    cb_size: f32,
    vp_pos: f32,
    vp_size: f32,
    scroll: f32,
    min_inset: Option<f32>,
    max_inset: Option<f32>,
    start_wins: bool,
) -> f32 {
    if min_inset.is_none() && max_inset.is_none() {
        return 0.0;
    }
    let ip = sanitize(item_pos);
    let isz = sanitize(item_size).max(0.0);
    let cp = sanitize(cb_pos);
    let csz = sanitize(cb_size).max(0.0);
    let vp = sanitize(vp_pos);
    let vsz = sanitize(vp_size).max(0.0);
    let sc = sanitize(scroll);

    let cb_min = cp;
    let cb_max = (cp + csz - isz).max(cb_min);
    let min_delta = (cb_min - ip).min(0.0);
    let max_delta = (cb_max - ip).max(0.0);

    let vis_start = vp + sc;
    let vis_end = vp + vsz + sc;

    // CSS Position 3 §3.5: when sticky view rect < item size (auto = 0), reduce secondary inset.
    let mut eff_min = min_inset.filter(|v| v.is_finite());
    let mut eff_max = max_inset.filter(|v| v.is_finite());
    let (min_r, max_r) = (eff_min.unwrap_or(0.0), eff_max.unwrap_or(0.0));
    if vsz - min_r - max_r < isz {
        if start_wins {
            if eff_min.is_some() && eff_max.is_some() { return ((vis_start + min_r) - ip).clamp(min_delta, max_delta); }
            if eff_max.is_some() { eff_max = Some(vsz - min_r - isz); }
        } else {
            if eff_min.is_some() && eff_max.is_some() { return ((vis_end - max_r - isz) - ip).clamp(min_delta, max_delta); }
            if eff_min.is_some() { eff_min = Some(vsz - max_r - isz); }
        }
    }

    let mut delta = 0.0f32;
    if let Some(inset) = eff_max {
        let want_max = (vis_end - inset - isz) - ip;
        if delta > want_max {
            delta = want_max.max(min_delta);
        }
    }
    if let Some(inset) = eff_min {
        let want_min = (vis_start + inset) - ip;
        if delta < want_min {
            delta = want_min.min(max_delta);
        }
    }
    delta
}

/// Computes deterministic CSS `position: sticky` offset `(dx, dy)` in content-space coordinates
/// (added on top of normal scroll shift `(item - scroll + delta)`), honoring `dir` for horizontal
/// inline-start precedence (`Ltr` prefers `left`; `Rtl` prefers `right`).
pub fn compute_sticky_offset_directed(
    item_rect: (f32, f32, f32, f32),
    container_rect: (f32, f32, f32, f32),
    scroll_viewport: (f32, f32, f32, f32),
    scroll_offset: (f32, f32),
    insets: PositionInsets,
    dir: LayoutDirection,
) -> (f32, f32) {
    let ((ix, iy, iw, ih), (cx, cy, cw, ch), (vx, vy, vw, vh), (sx, sy)) =
        (item_rect, container_rect, scroll_viewport, scroll_offset);
    let top = resolve_sticky_inset(insets.top, vh, vw, vh);
    let bottom = resolve_sticky_inset(insets.bottom, vh, vw, vh);
    let left = resolve_sticky_inset(insets.left, vw, vw, vh);
    let right = resolve_sticky_inset(insets.right, vw, vw, vh);
    (
        clamp_sticky_axis(ix, iw, cx, cw, vx, vw, sx, left, right, !dir.is_rtl()),
        clamp_sticky_axis(iy, ih, cy, ch, vy, vh, sy, top, bottom, true),
    )
}

/// Computes deterministic CSS `position: sticky` offset `(dx, dy)` assuming `LayoutDirection::Ltr`.
#[inline]
pub fn compute_sticky_offset(
    item_rect: (f32, f32, f32, f32),
    container_rect: (f32, f32, f32, f32),
    scroll_viewport: (f32, f32, f32, f32),
    scroll_offset: (f32, f32),
    insets: PositionInsets,
) -> (f32, f32) {
    compute_sticky_offset_directed(item_rect, container_rect, scroll_viewport, scroll_offset, insets, LayoutDirection::Ltr)
}
