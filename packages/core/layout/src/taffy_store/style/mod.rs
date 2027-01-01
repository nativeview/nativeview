//! Zero-copy Taffy `StyleView` implementing `CoreStyle`, Flexbox, Grid, and OOF style traits
//! directly over `NodeStore` word columns.

use std::cell::Ref;

use nativeview_abi::define_bitflags;
use nativeview_store::{Length, NodeId, NodeStore, NvTable, ResourceId, Word};
use nativeview_tables::tables::{
    BoxBorders, BoxSizing as NvBoxSizing, CalcExprView, CalcTable, ContainerType,
    Display as NvDisplay, GridLine as NvGridLine, Layout as NvLayout, Overflow as NvOverflow,
    Position as NvPosition, Scroll, Visual,
};

use taffy::MaybeResolve;
use taffy::geometry::{Line, Point, Rect, Size};
use taffy::style::{
    BoxGenerationMode, BoxSizing, Contain, ContainingBlockClaims, CoreStyle, Dimension, Direction,
    GridPlacement, LengthPercentage, LengthPercentageAuto, Overflow, Position,
};

mod flex;
mod grid;
mod marker;
pub(in crate::taffy_store) mod ratio;

pub(crate) use flex::compute_leaf_with_baseline;
pub(crate) use marker::align_outside_list_markers;

use super::calc::CalcContext;
use super::responsive::ResolvedResponsiveStyle;
use crate::scene::EffectiveBox;

define_bitflags! {
    /// Compact boolean flags of [`StyleView`].
    #[derive(Default)]
    pub(crate) struct StyleViewFlags(u16) {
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
        /// A registered [`crate::LeafMeasureHook`] is attached to this node.
        const HAS_MEASURE_HOOK = 1 << 8;
        /// Read as a flex item of a horizontal (`Row`/`RowReverse`) container.
        const FLEX_ITEM_MAIN_H = 1 << 9;
        /// Read as a flex item of a vertical (`Column`/`ColumnReverse`) container.
        const FLEX_ITEM_MAIN_V = 1 << 10;
        /// Read as a CSS Grid item (via `LayoutGridContainer::get_grid_child_style`).
        const GRID_ITEM = 1 << 11;
        /// Enclosing CSS Grid container has `align_items == Stretch` (nativeview-tables default).
        const GRID_PARENT_STRETCH = 1 << 12;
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
    /// Definite parent percentage basis `(w, h)` (`f32::NAN` when indefinite; 8 B to stay <= 64 B).
    pub(crate) parent_basis: (f32, f32),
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
    pub(crate) fn raw_min_width_is_auto(&self) -> bool {
        self.layout().min_width().is_auto()
    }

    #[inline(always)]
    pub(crate) fn raw_min_height_is_auto(&self) -> bool {
        self.layout().min_height().is_auto()
    }

    #[inline(always)]
    pub(crate) fn raw_max_width_is_auto(&self) -> bool {
        self.layout().max_width().is_auto()
    }

    #[inline(always)]
    pub(crate) fn raw_max_height_is_auto(&self) -> bool {
        self.layout().max_height().is_auto()
    }

    #[inline]
    fn has_definite_dim(&self, l: Length, vertical: bool) -> bool {
        if l.is_auto() || l.is_intrinsic_keyword() {
            return false;
        }
        let basis = if vertical { self.parent_basis.1 } else { self.parent_basis.0 };
        let basis = basis.is_finite().then_some(basis);
        self.dim(l)
            .maybe_resolve(basis, |val, b| self.calc_ctx.resolve_handle(self.store, val, b))
            .is_some_and(f32::is_finite)
    }

    #[inline(always)]
    pub(crate) fn raw_aspect_ratio(&self) -> Option<f32> {
        self.layout().aspect_ratio().filter(|&r| r.is_finite() && r > 0.0)
    }

    /// Whether a grid item takes its `auto` axis from the other, explicit one. Taffy would transfer
    /// the size through the ratio before it applies the limits, so it gets no ratio for such an
    /// item. `compute_child_layout` transfers it, with the grid area to resolve percentages.
    #[inline]
    pub(crate) fn defers_grid_item_ratio(&self) -> bool {
        self.flags.contains(StyleViewFlags::GRID_ITEM)
            && self.raw_aspect_ratio().is_some()
            && !self.store.is_inline_context_root(self.id)
            && self.layout().width().is_auto() != self.layout().height().is_auto()
    }

    #[inline]
    fn can_zero_min_for_ratio(&self, vertical: bool) -> bool {
        let main_flag = if vertical { StyleViewFlags::FLEX_ITEM_MAIN_V } else { StyleViewFlags::FLEX_ITEM_MAIN_H };
        if !self.flags.contains(main_flag) {
            return true;
        }
        let (ox, oy) = self.effective_overflow();
        (if vertical { oy } else { ox }) != NvOverflow::Visible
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
        let raw = Size { width: self.dim(l.width()), height: self.dim(l.height()) };
        if self.raw_aspect_ratio().is_some()
            && !self.flags.contains(StyleViewFlags::IS_SIZED)
            && (raw.width.is_auto() != raw.height.is_auto())
        {
            let min = Size { width: self.lpa(l.min_width()), height: self.lpa(l.min_height()) };
            let max = Size { width: self.lpa(l.max_width()), height: self.lpa(l.max_height()) };
            let is_bb = self.box_sizing() == BoxSizing::BorderBox;
            let basis = Size {
                width: self.parent_basis.0.is_finite().then_some(self.parent_basis.0),
                height: self.parent_basis.1.is_finite().then_some(self.parent_basis.1),
            };
            let calc = |val, b| self.calc_ctx.resolve_handle(self.store, val, b);
            let pb_resolved = if is_bb {
                let (p, b) = (self.padding(), self.border());
                let res = |x: LengthPercentage| x.maybe_resolve(basis.width, calc).filter(|v| v.is_finite());
                let sum = |a, c, d, e| Some(res(a)? + res(c)? + res(d)? + res(e)?);
                Size { width: sum(p.left, p.right, b.left, b.right), height: sum(p.top, p.bottom, b.top, b.bottom) }
            } else {
                Size { width: Some(0.0), height: Some(0.0) }
            };
            return ratio::clamped_size(raw, min, max, pb_resolved, basis, is_bb, calc);
        }
        raw
    }

    #[inline]
    fn min_size(&self) -> Size<LengthPercentageAuto> {
        if self.flags.contains(StyleViewFlags::IS_SIZED) { return Size::auto(); }
        let l = self.layout();
        let min = Size { width: self.lpa(l.min_width()), height: self.lpa(l.min_height()) };
        if self.aspect_ratio().is_some() {
            ratio::min_size(self.size(), min, self.can_zero_min_for_ratio(false), self.can_zero_min_for_ratio(true))
        } else {
            min
        }
    }

    #[inline]
    fn max_size(&self) -> Size<LengthPercentageAuto> {
        if self.flags.contains(StyleViewFlags::IS_SIZED) { return Size::auto(); }
        let l = self.layout();
        let max = Size { width: self.lpa(l.max_width()), height: self.lpa(l.max_height()) };
        if self.raw_aspect_ratio().is_some() {
            let is_bb = self.box_sizing() == BoxSizing::BorderBox;
            let basis = Size {
                width: self.parent_basis.0.is_finite().then_some(self.parent_basis.0),
                height: self.parent_basis.1.is_finite().then_some(self.parent_basis.1),
            };
            let calc = |val, b| self.calc_ctx.resolve_handle(self.store, val, b);
            let pb_resolved = if is_bb {
                let (p, b) = (self.padding(), self.border());
                let res = |x: LengthPercentage| x.maybe_resolve(basis.width, calc).filter(|v| v.is_finite());
                let sum = |a, c, d, e| Some(res(a)? + res(c)? + res(d)? + res(e)?);
                Size { width: sum(p.left, p.right, b.left, b.right), height: sum(p.top, p.bottom, b.top, b.bottom) }
            } else {
                Size { width: Some(0.0), height: Some(0.0) }
            };
            ratio::max_size(self.size(), max, pb_resolved, basis, is_bb, calc)
        } else {
            max
        }
    }

    #[inline]
    fn aspect_ratio(&self) -> Option<f32> {
        let ar = self.raw_aspect_ratio()?;
        let l = self.layout();
        if self.defers_grid_item_ratio() {
            return None;
        }
        // On a non-text flex item with a definite main size (`width`/`height` or `flex-basis`) and
        // `auto` cross size, suppress Taffy's pre-flex `item.size.maybe_apply_aspect_ratio` +
        // transferred `min_size` (#1418) so:
        // - flex grow/shrink resolves `target_main` before cross ratio transfer (`A4c`, `C3a`),
        // - containers with `overflow: visible` + `min-cross: auto` keep CSS Sizing 4 §5.1 content floor,
        // - `align-self: stretch` stretches the auto cross axis per CSS Flexbox §9.4, and
        // - Flexbox §4.5 automatic minimum main size stays intact (`B1a`, `B1b`, `C1`, `A4b/d/e/f`).
        // Cross sizing flows through `measure_child_size_cross` -> `ratio::content_size` /
        // `compute_content_size_ratio_clamp` / `measure_leaf_hook`, where `tree.style(n)` keeps `ar` live.
        if !self.store.is_inline_context_root(self.id) {
            if self.flags.contains(StyleViewFlags::FLEX_ITEM_MAIN_H)
                && (self.has_definite_dim(l.width(), false) || self.has_definite_dim(l.flex_basis(), false))
                && l.height().is_auto()
            {
                return None;
            }
            if self.flags.contains(StyleViewFlags::FLEX_ITEM_MAIN_V)
                && (self.has_definite_dim(l.height(), true) || self.has_definite_dim(l.flex_basis(), true))
                && l.width().is_auto()
            {
                return None;
            }
        }
        Some(ar)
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
