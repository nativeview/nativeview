//! Flexbox container/item style traits and leaf baseline layout for [`StyleView`].

use nativeview_tables::tables::{
    AlignContent as NvAlignContent, AlignItems as NvAlignItems, AlignSelf as NvAlignSelf,
    FlexDirection as NvFlexDirection, FlexWrap as NvFlexWrap, JustifyContent as NvJustifyContent,
};
use taffy::geometry::Size;
use taffy::style::{
    AlignContent, AlignItems, AlignSelf, Dimension, FlexDirection, FlexWrap,
    FlexboxContainerStyle, FlexboxItemStyle, LengthPercentage,
};
use taffy::tree::{LayoutInput, LayoutOutput, SizingMode};
use taffy::util::ResolveOrZero;
use taffy::{CoreStyle, LayoutPartialTree};

use super::StyleView;

impl FlexboxContainerStyle for StyleView<'_> {
    #[inline]
    fn flex_direction(&self) -> FlexDirection {
        match self.layout().flex_direction() {
            NvFlexDirection::Column => FlexDirection::Column,
            NvFlexDirection::Row => FlexDirection::Row,
            NvFlexDirection::ColumnReverse => FlexDirection::ColumnReverse,
            NvFlexDirection::RowReverse => FlexDirection::RowReverse,
        }
    }

    #[inline]
    fn flex_wrap(&self) -> FlexWrap {
        match self.layout().flex_wrap() {
            NvFlexWrap::NoWrap => FlexWrap::NoWrap,
            NvFlexWrap::Wrap => FlexWrap::Wrap,
            NvFlexWrap::WrapReverse => FlexWrap::WrapReverse,
        }
    }

    #[inline]
    fn gap(&self) -> Size<LengthPercentage> {
        let l = self.layout();
        Size {
            width: self.lp(l.column_gap()),
            height: self.lp(l.row_gap()),
        }
    }

    #[inline]
    fn align_content(&self) -> AlignContent {
        match self.layout().align_content() {
            NvAlignContent::Stretch => AlignContent::STRETCH,
            NvAlignContent::FlexStart => AlignContent::FLEX_START,
            NvAlignContent::Center => AlignContent::CENTER,
            NvAlignContent::FlexEnd => AlignContent::FLEX_END,
            NvAlignContent::SpaceBetween => AlignContent::SPACE_BETWEEN,
            NvAlignContent::SpaceAround => AlignContent::SPACE_AROUND,
            NvAlignContent::SpaceEvenly => AlignContent::SPACE_EVENLY,
        }
    }

    #[inline]
    fn align_items(&self) -> AlignItems {
        match self.layout().align_items() {
            NvAlignItems::Stretch => AlignItems::STRETCH,
            NvAlignItems::FlexStart => AlignItems::FLEX_START,
            NvAlignItems::Center => AlignItems::CENTER,
            NvAlignItems::FlexEnd => AlignItems::FLEX_END,
            NvAlignItems::Baseline => AlignItems::BASELINE,
        }
    }

    #[inline]
    fn justify_content(&self) -> AlignContent {
        match self.layout().justify_content() {
            NvJustifyContent::FlexStart => AlignContent::FLEX_START,
            NvJustifyContent::Center => AlignContent::CENTER,
            NvJustifyContent::FlexEnd => AlignContent::FLEX_END,
            NvJustifyContent::SpaceBetween => AlignContent::SPACE_BETWEEN,
            NvJustifyContent::SpaceAround => AlignContent::SPACE_AROUND,
            NvJustifyContent::SpaceEvenly => AlignContent::SPACE_EVENLY,
        }
    }
}

impl FlexboxItemStyle for StyleView<'_> {
    #[inline]
    fn flex_basis(&self) -> Dimension {
        self.dim(self.layout().flex_basis())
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
            NvAlignSelf::Auto => None,
            NvAlignSelf::Stretch => Some(AlignSelf::STRETCH),
            NvAlignSelf::FlexStart => Some(AlignSelf::FLEX_START),
            NvAlignSelf::Center => Some(AlignSelf::CENTER),
            NvAlignSelf::FlexEnd => Some(AlignSelf::FLEX_END),
            NvAlignSelf::Baseline => Some(AlignSelf::BASELINE),
        }
    }
}

/// Computes leaf layout and stamps `baselines.first` from `measure_with_baseline`.
pub(crate) fn compute_leaf_with_baseline(
    ro: &super::super::view::LayoutView<'_>,
    n: taffy::NodeId,
    mut p_style: StyleView<'_>,
    inputs: LayoutInput,
) -> LayoutOutput {
    if inputs.sizing_mode == SizingMode::InherentSize {
        p_style.parent_basis = (
            if ro.parent_cross_indefinite.width { f32::NAN } else { inputs.parent_size.width.unwrap_or(f32::NAN) },
            if ro.parent_cross_indefinite.height { f32::NAN } else { inputs.parent_size.height.unwrap_or(f32::NAN) },
        );
    }
    let mut first_b = None;
    let mut leaf = taffy::compute_leaf_layout(
        inputs,
        &p_style,
        |val, basis| ro.resolve_calc_value(val, basis),
        |k, a| {
            let (sz, fb) = ro.measure_with_baseline(n, k, a, inputs.parent_size);
            first_b = fb;
            sz
        },
    );
    if let Some(fb) = first_b && !p_style.contain().suppresses_baseline() {
        let calc = |val, basis| ro.resolve_calc_value(val, basis);
        let top = p_style.padding().top.resolve_or_zero(inputs.parent_size.width, calc)
            + p_style.border().top.resolve_or_zero(inputs.parent_size.width, calc);
        leaf.baselines.first = Some(top + fb);
    }
    leaf
}
