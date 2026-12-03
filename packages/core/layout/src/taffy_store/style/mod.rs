//! Zero-copy Taffy `StyleView` implementing `CoreStyle`, Flexbox, Grid, and OOF style traits
//! directly over `NodeStore` word columns.

use std::cell::Ref;

use nve_abi::define_bitflags;
use nve_store::{Length, NodeId, NodeStore, NveTable, Word};
use nve_tables::tables::{
    AlignContent as NveAlignContent, AlignItems as NveAlignItems, AlignSelf as NveAlignSelf,
    BoxSizing as NveBoxSizing, ContainerType, Display as NveDisplay,
    FlexDirection as NveFlexDirection, FlexWrap as NveFlexWrap, GridLine as NveGridLine,
    JustifyContent as NveJustifyContent, Layout as NveLayout, Overflow as NveOverflow,
    Position as NvePosition, Visual,
};

use taffy::geometry::{Line, Point, Rect, Size};
use taffy::style::{
    AlignContent, AlignItems, AlignSelf, BoxGenerationMode, BoxSizing, Contain,
    ContainingBlockClaims, CoreStyle, Dimension, Direction, FlexDirection, FlexWrap,
    FlexboxContainerStyle, FlexboxItemStyle, GridPlacement, LengthPercentage, LengthPercentageAuto,
    Overflow, Position,
};

mod grid;

use super::responsive::ResolvedResponsiveStyle;
use crate::scene::EffectiveBox;
use super::transform_cb::has_store_transform;

define_bitflags! {
    /// Compact boolean flags of [`StyleView`].
    #[derive(Default)]
    pub(crate) struct StyleViewFlags(u8) {
        const IS_ROOT = 1 << 0;
        /// Top-layer root hoisted to the layout root (`TopLayerIndex::is_hoisted`).
        const HOISTED = 1 << 1;
        const ROOT_FILLS_VIEWPORT = 1 << 2;
        const RTL = 1 << 3;
    }
}

/// Static default words for nodes without an attached `Layout` row.
pub(crate) const DEFAULT_LAYOUT_WORDS: &[Word; 26] =
    match NveLayout::DESC.defaults.first_chunk::<26>() {
        Some(w) => w,
        None => panic!("Layout table must have 26 words"),
    };

/// Pre-fetched `Layout` word source: either a direct `&[Word; 26]` slice from `NodeStore`
/// (or static defaults) or a shared `Ref` into a per-node responsive memo slot.
pub(crate) enum LayoutSource<'a> {
    Direct(&'a [Word; 26]),
    Responsive(Ref<'a, ResolvedResponsiveStyle>),
}

pub(crate) struct StyleView<'a> {
    pub(crate) store: &'a NodeStore,
    pub(crate) source: LayoutSource<'a>,
    pub(crate) viewport: (f32, f32),
    pub(crate) id: NodeId,
    /// The shared effective-box cascade (`responsive` + live pseudo-state) for this node.
    pub(crate) effective: EffectiveBox,
    pub(crate) flags: StyleViewFlags,
}

// Keep `StyleView` within one 64 B cache line (no 128 B by-value responsive overlay).
const _: () = assert!(core::mem::size_of::<StyleView<'_>>() <= 64);

impl<'a> StyleView<'a> {
    #[inline(always)]
    pub(crate) fn is_root(&self) -> bool {
        self.flags.contains(StyleViewFlags::IS_ROOT)
    }

    #[inline(always)]
    pub(crate) fn rtl(&self) -> bool {
        self.flags.contains(StyleViewFlags::RTL)
    }

    #[inline(always)]
    pub(crate) fn responsive(&self) -> Option<&ResolvedResponsiveStyle> {
        match &self.source {
            LayoutSource::Direct(_) => None,
            LayoutSource::Responsive(r) => Some(&**r),
        }
    }

    #[inline(always)]
    pub(crate) fn layout(&self) -> nve_tables::tables::LayoutRef<'_> {
        let words: &[Word; 26] = match &self.source {
            LayoutSource::Direct(w) => w,
            LayoutSource::Responsive(r) => &r.layout_words,
        };
        self.store.row_from_words::<NveLayout>(words)
    }

    #[inline(always)]
    pub(crate) fn is_hidden(&self) -> bool {
        self.effective.is_none()
    }

    /// Hoisted to the layout root (`TopLayerIndex`, which resolved the same effective box).
    #[inline(always)]
    fn is_hoisted_open_overlay(&self) -> bool {
        self.flags.contains(StyleViewFlags::HOISTED)
    }

    #[inline(always)]
    pub(crate) fn effective_display(&self) -> NveDisplay {
        self.effective.display
    }

    #[inline(always)]
    pub(crate) fn effective_container_type(&self) -> ContainerType {
        self.effective.container_type
    }

    #[inline(always)]
    fn effective_border_width(&self) -> f32 {
        match self.responsive() {
            Some(r) => r.border_width,
            None => self.store.row::<Visual>(self.id).border_width(),
        }
    }

    #[inline(always)]
    fn effective_overflow(&self) -> (NveOverflow, NveOverflow) {
        match self.responsive() {
            Some(r) => (r.overflow_x, r.overflow_y),
            None => {
                let v = self.store.row::<Visual>(self.id);
                (v.overflow_x(), v.overflow_y())
            }
        }
    }

    #[inline(always)]
    pub(crate) fn dim(l: Length) -> Dimension {
        if l.is_points() {
            Dimension::length(l.value())
        } else if l.is_percent() {
            Dimension::percent(l.value() / 100.0)
        } else {
            Dimension::auto()
        }
    }

    #[inline(always)]
    pub(crate) fn lpa(l: Length) -> LengthPercentageAuto {
        if l.is_points() {
            LengthPercentageAuto::length(l.value())
        } else if l.is_percent() {
            LengthPercentageAuto::percent(l.value() / 100.0)
        } else {
            LengthPercentageAuto::auto()
        }
    }

    #[inline(always)]
    pub(crate) fn lp(l: Length) -> LengthPercentage {
        if l.is_percent() {
            LengthPercentage::percent(l.value() / 100.0)
        } else if l.is_points() {
            LengthPercentage::length(l.value())
        } else {
            LengthPercentage::length(0.0)
        }
    }

    #[inline(always)]
    pub(crate) fn placement(start: NveGridLine, end: NveGridLine) -> Line<GridPlacement<String>> {
        fn map_line(g: NveGridLine) -> GridPlacement<String> {
            match g {
                NveGridLine::Auto => GridPlacement::Auto,
                NveGridLine::Line(n) => GridPlacement::Line(n.into()),
                NveGridLine::Span(n) => GridPlacement::Span(n),
            }
        }
        Line {
            start: map_line(start),
            end: map_line(end),
        }
    }
}

impl CoreStyle for StyleView<'_> {
    type CustomIdent = String;

    #[inline]
    fn box_generation_mode(&self) -> BoxGenerationMode {
        if self.is_hidden() {
            BoxGenerationMode::None
        } else {
            BoxGenerationMode::Normal
        }
    }

    #[inline]
    fn contain(&self) -> Contain {
        let ct = self.effective_container_type();
        if ct != ContainerType::Normal
            && (self.is_root() || self.effective_display() != NveDisplay::Contents)
        {
            Contain::LAYOUT
        } else {
            Contain::NONE
        }
    }

    #[inline]
    fn box_sizing(&self) -> BoxSizing {
        match self.layout().box_sizing() {
            NveBoxSizing::BorderBox => BoxSizing::BorderBox,
            NveBoxSizing::ContentBox => BoxSizing::ContentBox,
        }
    }

    #[inline]
    fn direction(&self) -> Direction {
        if self.rtl() {
            Direction::Rtl
        } else {
            Direction::Ltr
        }
    }

    #[inline]
    fn overflow(&self) -> Point<Overflow> {
        let (ox, oy) = self.effective_overflow();
        let map = |o: NveOverflow| match o {
            NveOverflow::Visible => Overflow::Visible,
            NveOverflow::Hidden => Overflow::Hidden,
            NveOverflow::Scroll | NveOverflow::Auto => Overflow::Scroll,
        };
        Point {
            x: map(ox),
            y: map(oy),
        }
    }

    #[inline]
    fn position(&self) -> Position {
        if self.is_hoisted_open_overlay() {
            return Position::Fixed;
        }
        match self.effective.position {
            NvePosition::Static => Position::Static,
            NvePosition::Relative => Position::Relative,
            NvePosition::Absolute => Position::Absolute,
            NvePosition::Sticky => Position::Sticky,
            NvePosition::Fixed => Position::Fixed,
        }
    }

    #[inline]
    fn is_containing_block(&self) -> ContainingBlockClaims {
        let is_open_ov = self.is_hoisted_open_overlay();
        let is_contents = !self.is_root() && self.effective_display() == NveDisplay::Contents;
        let has_tf = !self.is_hidden()
            && !is_contents
            && match self.responsive() {
                Some(r) => r.has_transform,
                None => has_store_transform(self.store, self.id),
            };
        ContainingBlockClaims {
            absolute: has_tf || is_open_ov || self.position().is_positioned(),
            fixed: has_tf || is_open_ov,
        }
    }

    #[inline]
    fn inset(&self) -> Rect<LengthPercentageAuto> {
        let l = self.layout();
        if !self.is_hoisted_open_overlay()
            && matches!(self.effective.position, NvePosition::Static | NvePosition::Sticky)
        {
            return Rect::auto();
        }
        Rect {
            top: Self::lpa(l.inset_top()),
            right: Self::lpa(l.inset_right()),
            bottom: Self::lpa(l.inset_bottom()),
            left: Self::lpa(l.inset_left()),
        }
    }

    #[inline]
    fn size(&self) -> Size<Dimension> {
        if self.is_root() && self.flags.contains(StyleViewFlags::ROOT_FILLS_VIEWPORT) {
            return Size {
                width: Dimension::length(self.viewport.0),
                height: Dimension::length(self.viewport.1),
            };
        }
        let l = self.layout();
        Size {
            width: Self::dim(l.width()),
            height: Self::dim(l.height()),
        }
    }

    #[inline]
    fn min_size(&self) -> Size<LengthPercentageAuto> {
        let l = self.layout();
        Size {
            width: Self::lpa(l.min_width()),
            height: Self::lpa(l.min_height()),
        }
    }

    #[inline]
    fn max_size(&self) -> Size<LengthPercentageAuto> {
        let l = self.layout();
        Size {
            width: Self::lpa(l.max_width()),
            height: Self::lpa(l.max_height()),
        }
    }

    #[inline]
    fn aspect_ratio(&self) -> Option<f32> {
        self.layout()
            .aspect_ratio()
            .filter(|&r| r.is_finite() && r > 0.0)
    }

    #[inline]
    fn margin(&self) -> Rect<LengthPercentageAuto> {
        let l = self.layout();
        let (left, right) = if self.rtl() && l.margin_inline_logical() {
            (l.margin_right(), l.margin_left())
        } else {
            (l.margin_left(), l.margin_right())
        };
        Rect {
            top: Self::lpa(l.margin_top()),
            right: Self::lpa(right),
            bottom: Self::lpa(l.margin_bottom()),
            left: Self::lpa(left),
        }
    }

    #[inline]
    fn padding(&self) -> Rect<LengthPercentage> {
        let l = self.layout();
        let (left, right) = if self.rtl() && l.padding_inline_logical() {
            (l.padding_right(), l.padding_left())
        } else {
            (l.padding_left(), l.padding_right())
        };
        Rect {
            top: Self::lp(l.padding_top()),
            right: Self::lp(right),
            bottom: Self::lp(l.padding_bottom()),
            left: Self::lp(left),
        }
    }

    #[inline]
    fn border(&self) -> Rect<LengthPercentage> {
        let bw = self.effective_border_width();
        if bw > 0.0 && bw.is_finite() {
            Rect::length(bw)
        } else {
            Rect::zero()
        }
    }
}

impl FlexboxContainerStyle for StyleView<'_> {
    #[inline]
    fn flex_direction(&self) -> FlexDirection {
        match self.layout().flex_direction() {
            NveFlexDirection::Column => FlexDirection::Column,
            NveFlexDirection::Row => FlexDirection::Row,
            NveFlexDirection::ColumnReverse => FlexDirection::ColumnReverse,
            NveFlexDirection::RowReverse => FlexDirection::RowReverse,
        }
    }

    #[inline]
    fn flex_wrap(&self) -> FlexWrap {
        match self.layout().flex_wrap() {
            NveFlexWrap::NoWrap => FlexWrap::NoWrap,
            NveFlexWrap::Wrap => FlexWrap::Wrap,
            NveFlexWrap::WrapReverse => FlexWrap::WrapReverse,
        }
    }

    #[inline]
    fn gap(&self) -> Size<LengthPercentage> {
        let l = self.layout();
        Size {
            width: Self::lp(l.column_gap()),
            height: Self::lp(l.row_gap()),
        }
    }

    #[inline]
    fn align_content(&self) -> AlignContent {
        match self.layout().align_content() {
            NveAlignContent::Stretch => AlignContent::STRETCH,
            NveAlignContent::FlexStart => AlignContent::FLEX_START,
            NveAlignContent::Center => AlignContent::CENTER,
            NveAlignContent::FlexEnd => AlignContent::FLEX_END,
            NveAlignContent::SpaceBetween => AlignContent::SPACE_BETWEEN,
            NveAlignContent::SpaceAround => AlignContent::SPACE_AROUND,
            NveAlignContent::SpaceEvenly => AlignContent::SPACE_EVENLY,
        }
    }

    #[inline]
    fn align_items(&self) -> AlignItems {
        match self.layout().align_items() {
            NveAlignItems::Stretch => AlignItems::STRETCH,
            NveAlignItems::FlexStart => AlignItems::FLEX_START,
            NveAlignItems::Center => AlignItems::CENTER,
            NveAlignItems::FlexEnd => AlignItems::FLEX_END,
            NveAlignItems::Baseline => AlignItems::BASELINE,
        }
    }

    #[inline]
    fn justify_content(&self) -> AlignContent {
        match self.layout().justify_content() {
            NveJustifyContent::FlexStart => AlignContent::FLEX_START,
            NveJustifyContent::Center => AlignContent::CENTER,
            NveJustifyContent::FlexEnd => AlignContent::FLEX_END,
            NveJustifyContent::SpaceBetween => AlignContent::SPACE_BETWEEN,
            NveJustifyContent::SpaceAround => AlignContent::SPACE_AROUND,
            NveJustifyContent::SpaceEvenly => AlignContent::SPACE_EVENLY,
        }
    }
}

impl FlexboxItemStyle for StyleView<'_> {
    #[inline]
    fn flex_basis(&self) -> Dimension {
        Self::dim(self.layout().flex_basis())
    }

    #[inline]
    fn flex_grow(&self) -> f32 {
        self.layout().flex_grow()
    }

    #[inline]
    fn flex_shrink(&self) -> f32 {
        self.layout().flex_shrink()
    }

    #[inline]
    fn align_self(&self) -> Option<AlignSelf> {
        match self.layout().align_self() {
            NveAlignSelf::Auto => None,
            NveAlignSelf::Stretch => Some(AlignSelf::STRETCH),
            NveAlignSelf::FlexStart => Some(AlignSelf::FLEX_START),
            NveAlignSelf::Center => Some(AlignSelf::CENTER),
            NveAlignSelf::FlexEnd => Some(AlignSelf::FLEX_END),
            NveAlignSelf::Baseline => Some(AlignSelf::BASELINE),
        }
    }
}
