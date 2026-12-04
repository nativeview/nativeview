//! Taffy CSS Grid style traits of [`StyleView`]: word-encoded track lists, placements, and the
//! `@container`-aware template resolution.

use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack, GridTrackUnit};
use nativeview_tables::tables::{GridItem, GridLayout, GridTracks, GridTracksIter};

use taffy::geometry::{Line, MinMax, Size};
use taffy::style::{
    AlignContent, AlignItems, AlignSelf, FlexboxContainerStyle, FlexboxItemStyle,
    GenericGridTemplateComponent, GenericRepetition, GridContainerStyle, GridItemStyle,
    GridPlacement, GridTemplateArea, LengthPercentage, MaxTrackSizingFunction,
    MinTrackSizingFunction, OofItemStyle, RepetitionCount, TrackSizingFunction,
};

use super::StyleView;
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
fn map_min_unit(u: GridTrackUnit) -> MinTrackSizingFunction {
    match u {
        GridTrackUnit::Auto | GridTrackUnit::Fr(_) => MinTrackSizingFunction::auto(),
        GridTrackUnit::Px(v) => MinTrackSizingFunction::length(v),
        GridTrackUnit::Percent(v) => MinTrackSizingFunction::percent(v / 100.0),
        GridTrackUnit::MinContent => MinTrackSizingFunction::min_content(),
        GridTrackUnit::MaxContent => MinTrackSizingFunction::max_content(),
    }
}

#[inline]
fn map_max_unit(u: GridTrackUnit) -> MaxTrackSizingFunction {
    match u {
        GridTrackUnit::Auto => MaxTrackSizingFunction::auto(),
        GridTrackUnit::Px(v) => MaxTrackSizingFunction::length(v),
        GridTrackUnit::Percent(v) => MaxTrackSizingFunction::percent(v / 100.0),
        GridTrackUnit::Fr(v) => MaxTrackSizingFunction::fr(v),
        GridTrackUnit::MinContent => MaxTrackSizingFunction::min_content(),
        GridTrackUnit::MaxContent => MaxTrackSizingFunction::max_content(),
    }
}

#[inline]
fn map_single_track(t: GridSingleTrack) -> TrackSizingFunction {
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
        GridSingleTrack::MinMax(min, max) => MinMax {
            min: map_min_unit(min),
            max: map_max_unit(max),
        },
    }
}

#[derive(Clone, Copy)]
pub(crate) struct WordRepetition {
    count: u16,
    track: TrackSizingFunction,
}

impl GenericRepetition for WordRepetition {
    type CustomIdent = String;
    type RepetitionTrackList<'a> = core::iter::Once<TrackSizingFunction>;
    type TemplateLineNames<'a> = NoNames<'a>;

    fn count(&self) -> RepetitionCount {
        RepetitionCount::Count(self.count)
    }

    fn tracks(&self) -> Self::RepetitionTrackList<'_> {
        core::iter::once(self.track)
    }

    fn lines_names(&self) -> Self::TemplateLineNames<'_> {
        NO_NAMES
            .iter()
            .map(line_names as fn(&Vec<String>) -> core::slice::Iter<'_, String>)
    }
}

#[derive(Clone)]
pub(crate) struct GridTrackIter<'a>(GridTracksIter<'a>);

impl Iterator for GridTrackIter<'_> {
    type Item = GenericGridTemplateComponent<String, WordRepetition>;

    fn next(&mut self) -> Option<Self::Item> {
        let t = self.0.next()?;
        Some(match t {
            GridTrack::Auto => GenericGridTemplateComponent::Single(MinMax {
                min: MinTrackSizingFunction::auto(),
                max: MaxTrackSizingFunction::auto(),
            }),
            GridTrack::Px(v) => GenericGridTemplateComponent::Single(MinMax {
                min: MinTrackSizingFunction::length(v),
                max: MaxTrackSizingFunction::length(v),
            }),
            GridTrack::Percent(v) => GenericGridTemplateComponent::Single(MinMax {
                min: MinTrackSizingFunction::percent(v / 100.0),
                max: MaxTrackSizingFunction::percent(v / 100.0),
            }),
            GridTrack::Fr(v) => GenericGridTemplateComponent::Single(MinMax {
                min: MinTrackSizingFunction::auto(),
                max: MaxTrackSizingFunction::fr(v),
            }),
            GridTrack::MinMax(min, max) => GenericGridTemplateComponent::Single(MinMax {
                min: map_min_unit(min),
                max: map_max_unit(max),
            }),
            GridTrack::Repeat(count, single) => {
                GenericGridTemplateComponent::Repeat(WordRepetition {
                    count: count.max(1),
                    track: map_single_track(single),
                })
            }
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl ExactSizeIterator for GridTrackIter<'_> {}

impl GridContainerStyle for StyleView<'_> {
    type Repetition<'a>
        = WordRepetition
    where
        Self: 'a;
    type TemplateTrackList<'a>
        = GridTrackIter<'a>
    where
        Self: 'a;
    type AutoTrackList<'a>
        = core::iter::Empty<TrackSizingFunction>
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
        (!res.is_empty()).then(|| GridTrackIter(res.iter()))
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
        (!res.is_empty()).then(|| GridTrackIter(res.iter()))
    }

    fn grid_auto_rows(&self) -> Self::AutoTrackList<'_> {
        core::iter::empty()
    }

    fn grid_auto_columns(&self) -> Self::AutoTrackList<'_> {
        core::iter::empty()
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
        FlexboxItemStyle::align_self(self)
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
