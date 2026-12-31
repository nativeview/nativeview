//! Zero-copy Taffy `StyleView` implementing `CoreStyle`, Flexbox, Grid, and OOF style traits
//! directly over `NodeStore` word columns.

use std::cell::Ref;

use nativeview_abi::define_bitflags;
use nativeview_store::{Length, NodeId, NodeStore, NvTable, ResourceId, Word};
use nativeview_tables::tables::{
    AlignContent as NvAlignContent, AlignItems as NvAlignItems, AlignSelf as NvAlignSelf,
    BoxBorders, BoxSizing as NvBoxSizing, CalcExprView, CalcTable, ContainerType,
    Display as NvDisplay, FlexDirection as NvFlexDirection, FlexWrap as NvFlexWrap,
    GridLine as NvGridLine, JustifyContent as NvJustifyContent, Layout as NvLayout,
    Overflow as NvOverflow, Position as NvPosition, Scroll, Visual,
};

use taffy::geometry::{Line, Point, Rect, Size};
use taffy::tree::LayoutPartialTree;
use taffy::style::{
    AlignContent, AlignItems, AlignSelf, BoxGenerationMode, BoxSizing, Contain,
    ContainingBlockClaims, CoreStyle, Dimension, Direction, FlexDirection, FlexWrap,
    FlexboxContainerStyle, FlexboxItemStyle, GridPlacement, LengthPercentage, LengthPercentageAuto,
    Overflow, Position,
};

mod grid;
pub(in crate::taffy_store) mod ratio;

use super::calc::CalcContext;
use super::responsive::ResolvedResponsiveStyle;
use crate::scene::EffectiveBox;

define_bitflags! {
    /// Compact boolean flags of [`StyleView`].
    #[derive(Default)]
    pub(crate) struct StyleViewFlags(u8) {
        const IS_ROOT = 1 << 0;
        /// Top-layer root hoisted to the layout root (`TopLayerIndex::is_hoisted`).
        const HOISTED = 1 << 1;
        const ROOT_FILLS_VIEWPORT = 1 << 2;
        const RTL = 1 << 3;
        /// Non-identity resolved `Transform` (base -> `@media` -> `@container` -> `StateRules`).
        const HAS_TRANSFORM = 1 << 4;
        /// A list item: the containing block of its absolutely positioned (outside) marker.
        const LIST_ITEM = 1 << 5;
        /// A list marker box (`GeneratedText::ListMarker`).
        const LIST_MARKER = 1 << 6;
        /// Its size is set: `min` and `max` sizes do not count any more.
        const IS_SIZED = 1 << 7;
    }
}

/// Static default words for nodes without an attached `Layout` row.
pub(crate) const DEFAULT_LAYOUT_WORDS: &[Word; nativeview_tables::tables::LAYOUT_WORDS] =
    match NvLayout::DESC.defaults.first_chunk::<{ nativeview_tables::tables::LAYOUT_WORDS }>() {
        Some(w) => w,
        None => panic!("Layout table word count mismatch"),
    };

/// Pre-fetched `Layout` word source: either a direct `&[Word; LAYOUT_WORDS]` slice from `NodeStore`
/// (or static defaults) or a shared `Ref` into a per-node responsive memo slot.
pub(crate) enum LayoutSource<'a> {
    Direct(&'a [Word; nativeview_tables::tables::LAYOUT_WORDS]),
    Responsive(Ref<'a, ResolvedResponsiveStyle>),
}

pub(crate) struct StyleView<'a> {
    pub(crate) store: &'a NodeStore,
    pub(crate) source: LayoutSource<'a>,
    /// Borrowed viewport/env + per-pass `CalcScratch` context (8 B; keeps `StyleView <= 64 B`).
    pub(crate) calc_ctx: &'a CalcContext<'a>,
    /// Container-query length basis `(cq_w, cq_h)`: enclosing container's content-box axes,
    /// falling back to viewport `(vw, vh)` per CSS Containment 3 §6 (on root, equals viewport).
    pub(crate) cq_basis: (f32, f32),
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
    pub(crate) fn is_list_marker(&self) -> bool {
        self.flags.contains(StyleViewFlags::LIST_MARKER)
    }

    #[inline(always)]
    pub(crate) fn responsive(&self) -> Option<&ResolvedResponsiveStyle> {
        match &self.source {
            LayoutSource::Direct(_) => None,
            LayoutSource::Responsive(r) => Some(&**r),
        }
    }

    #[inline(always)]
    pub(crate) fn layout(&self) -> nativeview_tables::tables::LayoutRef<'_> {
        let words: &[Word; nativeview_tables::tables::LAYOUT_WORDS] = match &self.source {
            LayoutSource::Direct(w) => w,
            LayoutSource::Responsive(r) => &r.layout_words,
        };
        self.store.row_from_words::<NvLayout>(words)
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
    pub(crate) fn effective_display(&self) -> NvDisplay {
        self.effective.display
    }

    #[inline(always)]
    pub(crate) fn effective_container_type(&self) -> ContainerType {
        self.effective.container_type
    }

    #[inline(always)]
    fn effective_border_widths(&self) -> [f32; 4] {
        match self.responsive() {
            Some(r) => BoxBorders::resolve_layout_widths(
                r.border_width,
                r.border_style,
                r.box_borders.as_ref(),
                self.rtl(),
            ),
            None => {
                let v = self.store.row::<Visual>(self.id);
                let bb_id = v.box_borders();
                if bb_id.is_none() {
                    BoxBorders::resolve_layout_widths(v.border_width(), v.border_style(), None, self.rtl())
                } else {
                    let bb = self.store.resource::<BoxBorders>(bb_id).map(|b| b.to_owned());
                    BoxBorders::resolve_layout_widths(
                        v.border_width(),
                        v.border_style(),
                        bb.as_ref(),
                        self.rtl(),
                    )
                }
            }
        }
    }

    #[inline(always)]
    pub(crate) fn effective_overflow(&self) -> (NvOverflow, NvOverflow) {
        match self.responsive() {
            Some(r) => match r.scroll_axes {
                Some(axes) => axes.to_overflow(),
                None => (r.overflow_x, r.overflow_y),
            },
            None => match self.store.try_row::<Scroll>(self.id) {
                Some(sc) => sc.axes().to_overflow(),
                None => {
                    let v = self.store.row::<Visual>(self.id);
                    (v.overflow_x(), v.overflow_y())
                }
            },
        }
    }

    #[inline]
    fn lookup_calc(&self, slot: u16) -> Option<(ResourceId, CalcExprView<'a>)> {
        if let Some(r) = self.responsive() {
            let idx = usize::from(slot);
            if idx < r.calc_slot_res.len() {
                let rid = r.calc_slot_res[idx];
                if rid.is_none() {
                    return None;
                }
                return self
                    .store
                    .resource::<CalcTable>(rid)
                    .and_then(|t| t.get(slot))
                    .map(|e| (rid, e));
            }
            for &rid in r.calc_extra_layers[..usize::from(r.calc_extra_count)].iter().rev() {
                if let Some(expr) = self.store.resource::<CalcTable>(rid).and_then(|t| t.get(slot)) {
                    return Some((rid, expr));
                }
            }
            return None;
        }
        let rid = self.layout().calc_exprs();
        if rid.is_none() {
            return None;
        }
        self.store
            .resource::<CalcTable>(rid)
            .and_then(|t| t.get(slot))
            .map(|e| (rid, e))
    }

    #[inline(always)]
    pub(crate) fn has_min_max_sizing_keyword(&self) -> bool {
        let l = self.layout();
        l.min_width().is_intrinsic_keyword()
            || l.min_height().is_intrinsic_keyword()
            || l.max_width().is_intrinsic_keyword()
            || l.max_height().is_intrinsic_keyword()
    }

    #[inline(always)]
    pub(crate) fn dim(&self, l: Length) -> Dimension {
        self.calc_ctx
            .to_dimension(l, self.cq_basis, |slot| self.lookup_calc(slot))
    }

    #[inline(always)]
    pub(crate) fn lpa(&self, l: Length) -> LengthPercentageAuto {
        self.calc_ctx
            .to_lpa(l, self.cq_basis, |slot| self.lookup_calc(slot))
    }

    #[inline(always)]
    pub(crate) fn lp(&self, l: Length) -> LengthPercentage {
        self.calc_ctx
            .to_lp(l, self.cq_basis, |slot| self.lookup_calc(slot))
    }

    #[inline(always)]
    pub(crate) fn placement(start: NvGridLine, end: NvGridLine) -> Line<GridPlacement<String>> {
        fn map_line(g: NvGridLine) -> GridPlacement<String> {
            match g {
                NvGridLine::Auto => GridPlacement::Auto,
                NvGridLine::Line(n) => GridPlacement::Line(n.into()),
                NvGridLine::Span(n) => GridPlacement::Span(n),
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
            && (self.is_root() || self.effective_display() != NvDisplay::Contents)
        {
            Contain::LAYOUT
        } else {
            Contain::NONE
        }
    }

    #[inline]
    fn box_sizing(&self) -> BoxSizing {
        match self.layout().box_sizing() {
            NvBoxSizing::BorderBox => BoxSizing::BorderBox,
            NvBoxSizing::ContentBox => BoxSizing::ContentBox,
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
        let map = |o: NvOverflow| match o {
            NvOverflow::Visible => Overflow::Visible,
            NvOverflow::Hidden => Overflow::Hidden,
            NvOverflow::Scroll | NvOverflow::Auto => Overflow::Scroll,
            NvOverflow::Clip => Overflow::Clip,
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
            NvPosition::Static => Position::Static,
            NvPosition::Relative => Position::Relative,
            NvPosition::Absolute => Position::Absolute,
            NvPosition::Sticky => Position::Sticky,
            NvPosition::Fixed => Position::Fixed,
        }
    }

    #[inline]
    fn is_containing_block(&self) -> ContainingBlockClaims {
        let is_contents = !self.is_root() && self.effective_display() == NvDisplay::Contents;
        let has_tf =
            !self.is_hidden() && !is_contents && self.flags.contains(StyleViewFlags::HAS_TRANSFORM);
        ContainingBlockClaims {
            // An open overlay is `Fixed`, so it is one for `absolute` boxes; as in CSS, only a
            // transform makes a box the containing block of `fixed` ones.
            absolute: has_tf
                || self.position().is_positioned()
                || self.flags.contains(StyleViewFlags::LIST_ITEM),
            fixed: has_tf,
        }
    }

    #[inline]
    fn inset(&self) -> Rect<LengthPercentageAuto> {
        if self.flags.contains(StyleViewFlags::LIST_MARKER)
            && self.effective.position == NvPosition::Absolute
        {
            // An outside marker hangs before its item's inline-start edge, on the first line.
            let (left, right) = if self.rtl() {
                (LengthPercentageAuto::percent(1.0), LengthPercentageAuto::auto())
            } else {
                (LengthPercentageAuto::auto(), LengthPercentageAuto::percent(1.0))
            };
            return Rect { top: LengthPercentageAuto::length(0.0), right, bottom: LengthPercentageAuto::auto(), left };
        }
        let l = self.layout();
        if !self.is_hoisted_open_overlay()
            && matches!(self.effective.position, NvPosition::Static | NvPosition::Sticky)
        {
            return Rect::auto();
        }
        Rect {
            top: self.lpa(l.inset_top()),
            right: self.lpa(l.inset_right()),
            bottom: self.lpa(l.inset_bottom()),
            left: self.lpa(l.inset_left()),
        }
    }

    #[inline]
    fn size(&self) -> Size<Dimension> {
        if self.is_root() && self.flags.contains(StyleViewFlags::ROOT_FILLS_VIEWPORT) {
            return Size {
                width: Dimension::length(self.cq_basis.0),
                height: Dimension::length(self.cq_basis.1),
            };
        }
        let l = self.layout();
        Size {
            width: self.dim(l.width()),
            height: self.dim(l.height()),
        }
    }

    #[inline]
    fn min_size(&self) -> Size<LengthPercentageAuto> {
        if self.flags.contains(StyleViewFlags::IS_SIZED) { return Size::auto(); }
        let l = self.layout();
        Size {
            width: self.lpa(l.min_width()),
            height: self.lpa(l.min_height()),
        }
    }

    #[inline]
    fn max_size(&self) -> Size<LengthPercentageAuto> {
        if self.flags.contains(StyleViewFlags::IS_SIZED) { return Size::auto(); }
        let l = self.layout();
        let max = Size { width: self.lpa(l.max_width()), height: self.lpa(l.max_height()) };
        if self.aspect_ratio().is_some() { ratio::max_size(self.size(), max) } else { max }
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
            top: self.lpa(l.margin_top()),
            right: self.lpa(right),
            bottom: self.lpa(l.margin_bottom()),
            left: self.lpa(left),
        }
    }

    #[inline]
    fn padding(&self) -> Rect<LengthPercentage> {
        let l = self.layout();
        let (mut left, mut right) = if self.rtl() && l.padding_inline_logical() {
            (l.padding_right(), l.padding_left())
        } else {
            (l.padding_left(), l.padding_right())
        };
        let (ex_l, ex_r) = (l.padding_phys_left(), l.padding_phys_right());
        if ex_l != 0.0 || ex_r != 0.0 {
            let add_phys = |len: Length, ex: f32| -> Length {
                if ex.is_finite() && ex > 0.0 {
                    if len.is_points() {
                        Length::points(len.value() + ex)
                    } else if len.is_auto() {
                        Length::points(ex)
                    } else {
                        len
                    }
                } else {
                    len
                }
            };
            left = add_phys(left, ex_l);
            right = add_phys(right, ex_r);
        }
        Rect {
            top: self.lp(l.padding_top()),
            right: self.lp(right),
            bottom: self.lp(l.padding_bottom()),
            left: self.lp(left),
        }
    }

    #[inline]
    fn border(&self) -> Rect<LengthPercentage> {
        let [top, right, bottom, left] = self.effective_border_widths();
        if top == 0.0 && right == 0.0 && bottom == 0.0 && left == 0.0 {
            Rect::zero()
        } else {
            Rect {
                top: LengthPercentage::length(top),
                right: LengthPercentage::length(right),
                bottom: LengthPercentage::length(bottom),
                left: LengthPercentage::length(left),
            }
        }
    }
}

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
    ro: &super::view::LayoutView<'_>,
    n: taffy::NodeId,
    p_style: &StyleView<'_>,
    inputs: taffy::tree::LayoutInput,
) -> taffy::tree::LayoutOutput {
    use taffy::util::ResolveOrZero;
    let mut first_b = None;
    let mut leaf = taffy::compute_leaf_layout(
        inputs,
        p_style,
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

/// Aligns every outside `ListMarker` child of list item `n` vertically to `n`'s first-line
/// alphabetic baseline (`out.baselines.first`), falling back to `n`'s content-box top when empty.
pub(crate) fn align_outside_list_markers(
    tree: &mut super::view::LayoutView<'_>,
    n: taffy::NodeId,
    parent_width: Option<f32>,
    out: &taffy::tree::LayoutOutput,
) {
    use taffy::util::ResolveOrZero;
    let count = tree.box_children(n).len();
    for i in 0..count {
        let c = tree.box_children(n)[i];
        let ci = c.index();
        if !tree.style_flags.get(ci).is_some_and(|f| f.contains(super::responsive::sync::NodeStyleFlags::LIST_MARKER)) {
            continue;
        }
        let ct = super::view::tid_from_nv(c);
        let is_outside = {
            let cs = tree.style(ct);
            !cs.is_hidden() && cs.position() == Position::Absolute
        };
        if !is_outside || ci >= tree.boxes.len() {
            continue;
        }
        let ps = tree.style(n);
        let calc = |val, basis| tree.resolve_calc_value(val, basis);
        let top = ps.padding().top.resolve_or_zero(parent_width, calc)
            + ps.border().top.resolve_or_zero(parent_width, calc);
        if let Some(item_b) = out.baselines.first.filter(|&b| b.is_finite() && b > top) {
            let marker_b = tree.flex_scratch.last_marker_baseline
                .filter(|&(mid, _)| mid == c)
                .map(|(_, b)| b)
                .or_else(|| {
                    let (_, fb) = tree.measure_with_baseline(
                        ct,
                        Size::NONE,
                        Size { width: taffy::style::AvailableSpace::MaxContent, height: taffy::style::AvailableSpace::MaxContent },
                        Size { width: Some(out.size.width), height: None },
                    );
                    let cs = tree.style(ct);
                    let calc = |val, basis| tree.resolve_calc_value(val, basis);
                    let mtop = cs.padding().top.resolve_or_zero(Some(out.size.width), calc)
                        + cs.border().top.resolve_or_zero(Some(out.size.width), calc);
                    fb.map(|b| mtop + b)
                });
            if let Some(mb) = marker_b.filter(|b| b.is_finite()) {
                tree.boxes[ci].y = item_b - mb;
            }
        } else {
            tree.boxes[ci].y = top;
        }
    }
}
