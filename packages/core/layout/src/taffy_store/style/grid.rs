//! Taffy CSS Grid style traits of [`StyleView`]: zero-alloc word-encoded track lists, dynamic
//! `repeat(auto-fill | auto-fit | N, tracks...)`, nested `min()`/`max()` via `CalcHandle`,
//! `fit-content()`, `grid-auto-*`, placements, and `@container`-aware template resolution.

use nativeview_store::Length;
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrackUnit, RepeatCount};
use nativeview_tables::tables::{
    GridAutoFlow as NvGridAutoFlow, GridItem, GridLayout, GridRepeatView, GridSingleTracksIter,
    GridTrackView, GridTracks, GridTracksIter, GridTracksView,
};

use taffy::geometry::{Line, MinMax, Size};
use taffy::style::{
    AlignContent, AlignItems, AlignSelf, FlexboxContainerStyle, FlexboxItemStyle,
    GenericGridTemplateComponent, GenericRepetition, GridAutoFlow, GridContainerStyle,
    GridItemStyle, GridPlacement, GridTemplateArea, LengthPercentage, MaxTrackSizingFunction,
    MinTrackSizingFunction, OofItemStyle, RepetitionCount, TrackSizingFunction,
};

use super::super::calc::{CalcContext, ResolvedCalc};
use super::{StyleView, StyleViewFlags};

#[allow(clippy::ptr_arg)]
fn line_names(v: &Vec<String>) -> core::slice::Iter<'_, String> {
    v.iter()
}
type NoNames<'a> = core::iter::Map<
    core::slice::Iter<'a, Vec<String>>,
    fn(&Vec<String>) -> core::slice::Iter<'_, String>,
>;
const NO_NAMES: &[Vec<String>] = &[];

#[inline]
fn map_min_pair(
    is_max: bool,
    a: Length,
    b: Length,
    calc_ctx: &CalcContext<'_>,
    cq_basis: (f32, f32),
) -> MinTrackSizingFunction {
    match calc_ctx.resolve_track_pair(is_max, a, b, cq_basis) {
        ResolvedCalc::FoldedPx(px) => MinTrackSizingFunction::length(px),
        ResolvedCalc::Handle(h) => MinTrackSizingFunction::calc(h),
    }
}

#[inline]
fn map_max_pair(
    is_max: bool,
    a: Length,
    b: Length,
    calc_ctx: &CalcContext<'_>,
    cq_basis: (f32, f32),
) -> MaxTrackSizingFunction {
    match calc_ctx.resolve_track_pair(is_max, a, b, cq_basis) {
        ResolvedCalc::FoldedPx(px) => MaxTrackSizingFunction::length(px),
        ResolvedCalc::Handle(h) => MaxTrackSizingFunction::calc(h),
    }
}

#[inline]
fn map_min_unit(
    u: GridTrackUnit,
    calc_ctx: &CalcContext<'_>,
    cq_basis: (f32, f32),
) -> MinTrackSizingFunction {
    match u {
        GridTrackUnit::Auto | GridTrackUnit::Fr(_) => MinTrackSizingFunction::auto(),
        GridTrackUnit::Px(v) => MinTrackSizingFunction::length(v),
        GridTrackUnit::Percent(v) => MinTrackSizingFunction::percent(v / 100.0),
        GridTrackUnit::MinContent => MinTrackSizingFunction::min_content(),
        GridTrackUnit::MaxContent => MinTrackSizingFunction::max_content(),
        GridTrackUnit::Min(a, b) => map_min_pair(false, a, b, calc_ctx, cq_basis),
        GridTrackUnit::Max(a, b) => map_min_pair(true, a, b, calc_ctx, cq_basis),
    }
}

#[inline]
fn map_max_unit(
    u: GridTrackUnit,
    calc_ctx: &CalcContext<'_>,
    cq_basis: (f32, f32),
) -> MaxTrackSizingFunction {
    match u {
        GridTrackUnit::Auto => MaxTrackSizingFunction::auto(),
        GridTrackUnit::Px(v) => MaxTrackSizingFunction::length(v),
        GridTrackUnit::Percent(v) => MaxTrackSizingFunction::percent(v / 100.0),
        GridTrackUnit::Fr(v) => MaxTrackSizingFunction::fr(v),
        GridTrackUnit::MinContent => MaxTrackSizingFunction::min_content(),
        GridTrackUnit::MaxContent => MaxTrackSizingFunction::max_content(),
        GridTrackUnit::Min(a, b) => map_max_pair(false, a, b, calc_ctx, cq_basis),
        GridTrackUnit::Max(a, b) => map_max_pair(true, a, b, calc_ctx, cq_basis),
    }
}

#[inline]
fn map_single_track(
    t: GridSingleTrack,
    calc_ctx: &CalcContext<'_>,
    cq_basis: (f32, f32),
) -> TrackSizingFunction {
    match t {
        GridSingleTrack::Auto => MinMax {
            min: MinTrackSizingFunction::auto(),
            max: MaxTrackSizingFunction::auto(),
        },
        GridSingleTrack::Px(v) => MinMax {
            min: MinTrackSizingFunction::length(v),
            max: MaxTrackSizingFunction::length(v),
        },
        GridSingleTrack::Percent(v) => MinMax {
            min: MinTrackSizingFunction::percent(v / 100.0),
            max: MaxTrackSizingFunction::percent(v / 100.0),
        },
        GridSingleTrack::Fr(v) => MinMax {
            min: MinTrackSizingFunction::auto(),
            max: MaxTrackSizingFunction::fr(v),
        },
        GridSingleTrack::MinContent => MinMax {
            min: MinTrackSizingFunction::min_content(),
            max: MaxTrackSizingFunction::min_content(),
        },
        GridSingleTrack::MaxContent => MinMax {
            min: MinTrackSizingFunction::max_content(),
            max: MaxTrackSizingFunction::max_content(),
        },
        GridSingleTrack::FitContentPx(v) => MinMax {
            min: MinTrackSizingFunction::auto(),
            max: MaxTrackSizingFunction::fit_content_px(v),
        },
        GridSingleTrack::FitContentPercent(v) => MinMax {
            min: MinTrackSizingFunction::auto(),
            max: MaxTrackSizingFunction::fit_content_percent(v / 100.0),
        },
        GridSingleTrack::Min(a, b) => match calc_ctx.resolve_track_pair(false, a, b, cq_basis) {
            ResolvedCalc::FoldedPx(px) => MinMax {
                min: MinTrackSizingFunction::length(px),
                max: MaxTrackSizingFunction::length(px),
            },
            ResolvedCalc::Handle(h) => MinMax {
                min: MinTrackSizingFunction::calc(h),
                max: MaxTrackSizingFunction::calc(h),
            },
        },
        GridSingleTrack::Max(a, b) => match calc_ctx.resolve_track_pair(true, a, b, cq_basis) {
            ResolvedCalc::FoldedPx(px) => MinMax {
                min: MinTrackSizingFunction::length(px),
                max: MaxTrackSizingFunction::length(px),
            },
            ResolvedCalc::Handle(h) => MinMax {
                min: MinTrackSizingFunction::calc(h),
                max: MaxTrackSizingFunction::calc(h),
            },
        },
        GridSingleTrack::MinMax(min, max) => MinMax {
            min: map_min_unit(min, calc_ctx, cq_basis),
            max: map_max_unit(max, calc_ctx, cq_basis),
        },
    }
}

#[derive(Clone)]
pub(crate) struct WordRepeatTrackIter<'a> {
    inner: GridSingleTracksIter<'a>,
    calc_ctx: &'a CalcContext<'a>,
    cq_basis: (f32, f32),
}

impl Iterator for WordRepeatTrackIter<'_> {
    type Item = TrackSizingFunction;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let s = self.inner.next()?;
        Some(map_single_track(s, self.calc_ctx, self.cq_basis))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl ExactSizeIterator for WordRepeatTrackIter<'_> {}

#[derive(Clone, Copy)]
pub(crate) struct WordRepetition<'a> {
    view: GridRepeatView<'a>,
    calc_ctx: &'a CalcContext<'a>,
    cq_basis: (f32, f32),
}

impl<'r> GenericRepetition for WordRepetition<'r> {
    type CustomIdent = String;
    type RepetitionTrackList<'a>
        = WordRepeatTrackIter<'r>
    where
        Self: 'a;
    type TemplateLineNames<'a>
        = NoNames<'a>
    where
        Self: 'a;

    fn count(&self) -> RepetitionCount {
        match self.view.count() {
            RepeatCount::Fixed(n) => RepetitionCount::Count(n.max(1)),
            RepeatCount::AutoFill => RepetitionCount::AutoFill,
            RepeatCount::AutoFit => RepetitionCount::AutoFit,
        }
    }

    fn tracks(&self) -> Self::RepetitionTrackList<'_> {
        WordRepeatTrackIter {
            inner: self.view.iter(),
            calc_ctx: self.calc_ctx,
            cq_basis: self.cq_basis,
        }
    }

    fn lines_names(&self) -> Self::TemplateLineNames<'_> {
        NO_NAMES
            .iter()
            .map(line_names as fn(&Vec<String>) -> core::slice::Iter<'_, String>)
    }
}

#[derive(Clone)]
pub(crate) struct GridTrackIter<'a> {
    inner: GridTracksIter<'a>,
    calc_ctx: &'a CalcContext<'a>,
    cq_basis: (f32, f32),
}

impl<'a> Iterator for GridTrackIter<'a> {
    type Item = GenericGridTemplateComponent<String, WordRepetition<'a>>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let comp = self.inner.next()?;
        Some(match comp {
            GridTrackView::Single(s) => {
                GenericGridTemplateComponent::Single(map_single_track(s, self.calc_ctx, self.cq_basis))
            }
            GridTrackView::Repeat(view) => GenericGridTemplateComponent::Repeat(WordRepetition {
                view,
                calc_ctx: self.calc_ctx,
                cq_basis: self.cq_basis,
            }),
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl ExactSizeIterator for GridTrackIter<'_> {}

#[derive(Clone)]
pub(crate) struct GridAutoTrackIter<'a> {
    inner: GridTracksIter<'a>,
    repeat_cur: Option<(GridSingleTracksIter<'a>, GridSingleTracksIter<'a>, u16)>,
    remaining: usize,
    calc_ctx: &'a CalcContext<'a>,
    cq_basis: (f32, f32),
}

impl<'a> GridAutoTrackIter<'a> {
    #[inline]
    fn new(view: GridTracksView<'a>, calc_ctx: &'a CalcContext<'a>, cq_basis: (f32, f32)) -> Self {
        let mut remaining = 0usize;
        for comp in view.iter() {
            match comp {
                GridTrackView::Single(_) => remaining = remaining.saturating_add(1),
                GridTrackView::Repeat(r) => {
                    let reps = match r.count() {
                        RepeatCount::Fixed(n) => usize::from(n.max(1)),
                        RepeatCount::AutoFill | RepeatCount::AutoFit => 1,
                    };
                    remaining = remaining.saturating_add(reps.saturating_mul(r.iter().len()));
                }
            }
        }
        Self {
            inner: view.iter(),
            repeat_cur: None,
            remaining,
            calc_ctx,
            cq_basis,
        }
    }
}

impl Iterator for GridAutoTrackIter<'_> {
    type Item = TrackSizingFunction;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((cur, template, reps_left)) = &mut self.repeat_cur {
                if let Some(single) = cur.next() {
                    self.remaining = self.remaining.saturating_sub(1);
                    return Some(map_single_track(single, self.calc_ctx, self.cq_basis));
                }
                if *reps_left > 1 {
                    *reps_left -= 1;
                    *cur = template.clone();
                    continue;
                }
                self.repeat_cur = None;
            }
            match self.inner.next()? {
                GridTrackView::Single(s) => {
                    self.remaining = self.remaining.saturating_sub(1);
                    return Some(map_single_track(s, self.calc_ctx, self.cq_basis));
                }
                GridTrackView::Repeat(r) => {
                    let reps = match r.count() {
                        RepeatCount::Fixed(n) => n.max(1),
                        RepeatCount::AutoFill | RepeatCount::AutoFit => 1,
                    };
                    let it = r.iter();
                    if it.len() > 0 {
                        self.repeat_cur = Some((it.clone(), it, reps));
                    }
                }
            }
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for GridAutoTrackIter<'_> {}

#[inline]
fn map_auto_flow(f: NvGridAutoFlow) -> GridAutoFlow {
    match f {
        NvGridAutoFlow::Row => GridAutoFlow::Row,
        NvGridAutoFlow::Column => GridAutoFlow::Column,
        NvGridAutoFlow::RowDense => GridAutoFlow::RowDense,
        NvGridAutoFlow::ColumnDense => GridAutoFlow::ColumnDense,
    }
}

impl StyleView<'_> {
    /// Returns `true` when `grid-template-columns` is set to `subgrid`.
    #[inline]
    pub(crate) fn is_subgrid_columns(&self) -> bool {
        let rid = match self.responsive() {
            Some(r) => r.grid_template_columns,
            None => match self.store.try_row::<GridLayout>(self.id) {
                Some(g) => g.template_columns(),
                None => return false,
            },
        };
        self.store
            .resource::<GridTracks>(rid)
            .is_some_and(GridTracksView::is_subgrid)
    }

    /// Returns `true` when `grid-template-rows` is set to `subgrid`.
    #[inline]
    pub(crate) fn is_subgrid_rows(&self) -> bool {
        let rid = match self.responsive() {
            Some(r) => r.grid_template_rows,
            None => match self.store.try_row::<GridLayout>(self.id) {
                Some(g) => g.template_rows(),
                None => return false,
            },
        };
        self.store
            .resource::<GridTracks>(rid)
            .is_some_and(GridTracksView::is_subgrid)
    }

    /// Raw `Layout` gap lengths `(column_gap, row_gap)` for distinguishing inherited vs explicit
    /// subgrid gaps.
    #[inline]
    pub(crate) fn raw_gap_lengths(&self) -> (Length, Length) {
        let l = self.layout();
        (l.column_gap(), l.row_gap())
    }
}

impl GridContainerStyle for StyleView<'_> {
    type Repetition<'a>
        = WordRepetition<'a>
    where
        Self: 'a;
    type TemplateTrackList<'a>
        = GridTrackIter<'a>
    where
        Self: 'a;
    type AutoTrackList<'a>
        = GridAutoTrackIter<'a>
    where
        Self: 'a;
    type TemplateLineNames<'a>
        = NoNames<'a>
    where
        Self: 'a;
    type GridTemplateAreas<'a>
        = core::iter::Empty<GridTemplateArea<String>>
    where
        Self: 'a;

    fn grid_template_rows(&self) -> Option<Self::TemplateTrackList<'_>> {
        let rid = match self.responsive() {
            Some(r) => r.grid_template_rows,
            None => self.store.try_row::<GridLayout>(self.id)?.template_rows(),
        };
        let res = self.store.resource::<GridTracks>(rid)?;
        // `subgrid` sentinel reserved for Slice S6; omit explicit template tracks here.
        (!res.is_subgrid() && !res.is_empty()).then(|| GridTrackIter {
            inner: res.iter(),
            calc_ctx: self.calc_ctx,
            cq_basis: self.cq_basis,
        })
    }

    fn grid_template_columns(&self) -> Option<Self::TemplateTrackList<'_>> {
        let rid = match self.responsive() {
            Some(r) => r.grid_template_columns,
            None => self
                .store
                .try_row::<GridLayout>(self.id)?
                .template_columns(),
        };
        let res = self.store.resource::<GridTracks>(rid)?;
        (!res.is_subgrid() && !res.is_empty()).then(|| GridTrackIter {
            inner: res.iter(),
            calc_ctx: self.calc_ctx,
            cq_basis: self.cq_basis,
        })
    }

    fn grid_auto_rows(&self) -> Self::AutoTrackList<'_> {
        let rid = match self.responsive() {
            Some(r) => r.grid_auto_rows,
            None => self
                .store
                .try_row::<GridLayout>(self.id)
                .map_or(nativeview_store::ResourceId::NONE, |g| g.auto_rows()),
        };
        let view = self
            .store
            .resource::<GridTracks>(rid)
            .filter(|v| !v.is_subgrid())
            .unwrap_or(GridTracksView::EMPTY);
        GridAutoTrackIter::new(view, self.calc_ctx, self.cq_basis)
    }

    fn grid_auto_columns(&self) -> Self::AutoTrackList<'_> {
        let rid = match self.responsive() {
            Some(r) => r.grid_auto_columns,
            None => self
                .store
                .try_row::<GridLayout>(self.id)
                .map_or(nativeview_store::ResourceId::NONE, |g| g.auto_columns()),
        };
        let view = self
            .store
            .resource::<GridTracks>(rid)
            .filter(|v| !v.is_subgrid())
            .unwrap_or(GridTracksView::EMPTY);
        GridAutoTrackIter::new(view, self.calc_ctx, self.cq_basis)
    }

    fn grid_auto_flow(&self) -> GridAutoFlow {
        let flow = match self.responsive() {
            Some(r) => r.grid_auto_flow,
            None => self
                .store
                .try_row::<GridLayout>(self.id)
                .map_or(NvGridAutoFlow::Row, |g| g.auto_flow()),
        };
        map_auto_flow(flow)
    }

    fn grid_template_areas(&self) -> Option<Self::GridTemplateAreas<'_>> {
        None
    }

    fn grid_template_column_names(&self) -> Option<Self::TemplateLineNames<'_>> {
        None
    }

    fn grid_template_row_names(&self) -> Option<Self::TemplateLineNames<'_>> {
        None
    }

    fn gap(&self) -> Size<LengthPercentage> {
        FlexboxContainerStyle::gap(self)
    }

    fn align_content(&self) -> AlignContent {
        FlexboxContainerStyle::align_content(self)
    }

    fn justify_content(&self) -> AlignContent {
        FlexboxContainerStyle::justify_content(self)
    }

    fn align_items(&self) -> AlignItems {
        FlexboxContainerStyle::align_items(self)
    }
}

impl StyleView<'_> {
    /// `normal`, which is what the default `align_items` means, aligns a grid item with an aspect
    /// ratio like `start` and not like `stretch` (CSS Grid §6.2).
    fn ratio_keeps_grid_height(&self) -> bool {
        self.raw_aspect_ratio().is_some() && self.layout().height().is_auto()
    }

    /// The alignment of this item in the rows of a grid with `parent` as its `align_items`.
    pub(in crate::taffy_store) fn align_in_grid(&self, parent: AlignItems) -> AlignSelf {
        FlexboxItemStyle::align_self(self).unwrap_or(
            if parent == AlignItems::STRETCH && self.ratio_keeps_grid_height() { AlignSelf::START } else { parent },
        )
    }
}

impl GridItemStyle for StyleView<'_> {
    fn grid_row(&self) -> Line<GridPlacement<String>> {
        if let Some(r) = self.responsive() {
            let g = self.store.row_from_words::<GridItem>(&r.grid_item_words);
            return Self::placement(g.row_start(), g.row_end());
        }
        self.store
            .try_row::<GridItem>(self.id)
            .map_or(Line::auto(), |g| {
                Self::placement(g.row_start(), g.row_end())
            })
    }

    fn grid_column(&self) -> Line<GridPlacement<String>> {
        if let Some(r) = self.responsive() {
            let g = self.store.row_from_words::<GridItem>(&r.grid_item_words);
            return Self::placement(g.column_start(), g.column_end());
        }
        self.store
            .try_row::<GridItem>(self.id)
            .map_or(Line::auto(), |g| {
                Self::placement(g.column_start(), g.column_end())
            })
    }

    fn align_self(&self) -> Option<AlignSelf> {
        FlexboxItemStyle::align_self(self).or_else(|| {
            (self.flags.contains(StyleViewFlags::GRID_PARENT_STRETCH) && self.ratio_keeps_grid_height())
                .then_some(AlignSelf::START)
        })
    }

    fn justify_self(&self) -> Option<AlignSelf> {
        if self.defers_grid_item_ratio() && self.layout().width().is_auto() {
            return Some(AlignSelf::START);
        }
        None
    }
}

impl OofItemStyle for StyleView<'_> {
    fn grid_row(&self) -> Line<GridPlacement<String>> {
        GridItemStyle::grid_row(self)
    }

    fn grid_column(&self) -> Line<GridPlacement<String>> {
        GridItemStyle::grid_column(self)
    }

    fn align_self(&self) -> Option<AlignSelf> {
        FlexboxItemStyle::align_self(self)
    }
}
