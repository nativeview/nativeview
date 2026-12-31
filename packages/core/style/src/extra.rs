//! Boxed cold-path storage ([`TypedStyleExtra`]), [`AnchorStyle`], and lazy [`ApplyHook`]
//! helpers for [`crate::TypedStyle`].

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_tables::filter::FilterList;
use nativeview_tables::font_settings::FontVariations;
use nativeview_tables::layout_ext::LayoutExt;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, BlendMode, BoxBorders, BoxShadow, CalcTable, HitOutset,
    Isolation, MaskImage, OverflowAnchor, OverscrollBehavior, PointerCaptureMode, ScrollSnapAlign,
    ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness, Scrollbars, TouchAction,
};
use nativeview_tables::rules::NodeSelectors;
use nativeview_tables::transform::Transform2D;

use crate::apply::{ApplyLayoutExtFn, ApplyRulesFn};
use crate::pending_patch::PendingRule;
use crate::TextExt;

/// Boxed optional element-anchoring style properties (`anchor-name`, `anchor-scope`,
/// `position-anchor`, `anchor-fill` size matching, placement, and flip/shift flags).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AnchorStyle {
    /// Local or global `anchor-name` declared by this node.
    pub anchor_name: Option<Cow<'static, str>>,
    /// Target `position-anchor` name for an in-tree positioned element.
    pub anchor_target: Option<Cow<'static, str>>,
    /// Subtree anchor scoping (`anchor-scope: all`).
    pub anchor_scope_all: Option<bool>,
    /// Anchor dimension matching (`None`, `Width`, `Height`, or `Both` for `anchor-fill`).
    pub anchor_size_match: Option<AnchorSizeMatch>,
    /// Placement area relative to the target anchor (`Inset` or adjacent side/alignment).
    pub anchor_placement: Option<AnchorPlacement>,
    /// Main-axis gap in logical points for adjacent anchor placements.
    pub anchor_offset_px: Option<f32>,
    /// Enable collision flipping and `@container anchored(fallback: ...)` reporting.
    pub anchor_flip: Option<bool>,
    /// Enable viewport clamping shift.
    pub anchor_shift: Option<bool>,
}

/// Internal function-pointer hook ignored by `PartialEq` so lazy apply paths stay invisible
/// to style equality while letting LTO dead-strip unused subsystems (`LayoutExt`/Grid, staged rules).
#[derive(Clone, Copy)]
pub(crate) struct ApplyHook<F: Copy>(pub(crate) Option<F>);

impl<F: Copy> Default for ApplyHook<F> {
    #[inline]
    fn default() -> Self {
        Self(None)
    }
}

impl<F: Copy> PartialEq for ApplyHook<F> {
    #[inline]
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl<F: Copy> core::fmt::Debug for ApplyHook<F> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(if self.0.is_some() { "Some(..)" } else { "None" })
    }
}

/// Boxed cold-path fields of [`crate::TypedStyle`], allocated on demand only when rarely-used
/// visual, layout, interaction, or rule properties are configured.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TypedStyleExtra {
    /// Explicit font family name or stack.
    pub font_family: Option<Cow<'static, str>>,
    /// OpenType variable-font axis settings (`font-variation-settings`).
    pub font_variations: Option<FontVariations>,
    /// `Some(empty)` explicitly clears shadows; `None` leaves them untouched.
    pub box_shadows: Option<Arc<[BoxShadow]>>,
    /// `filter` list (`Some(empty)` = `none`); `None` leaves it untouched.
    pub filter: Option<Arc<FilterList>>,
    /// `backdrop-filter` list (`Some(empty)` = `none`); `None` leaves it untouched.
    pub backdrop_filter: Option<Arc<FilterList>>,
    /// Scrollbar visibility policy (`Auto`, `Always`, `Never`).
    pub scrollbars: Option<Scrollbars>,
    /// Horizontal scroll-chaining / bounce overscroll behavior.
    pub overscroll_behavior_x: Option<OverscrollBehavior>,
    /// Vertical scroll-chaining / bounce overscroll behavior.
    pub overscroll_behavior_y: Option<OverscrollBehavior>,
    /// Scroll anchoring behavior when content above the viewport resizes.
    pub overflow_anchor: Option<OverflowAnchor>,
    /// Scroll container fading-edge length in logical pixels (`0.0` = disabled).
    pub fading_edge_length: Option<f32>,
    /// Scroll container item-level snap axes (`scroll-snap-type` axis component).
    pub scroll_snap_axis: Option<ScrollSnapAxis>,
    /// Scroll container snap strictness (`scroll-snap-type` strictness component).
    pub scroll_snap_strictness: Option<ScrollSnapStrictness>,
    /// Scroll container snapport top inset in logical pixels (`scroll-padding-top`).
    pub scroll_padding_top: Option<u16>,
    /// Scroll container snapport right inset in logical pixels (`scroll-padding-right`).
    pub scroll_padding_right: Option<u16>,
    /// Scroll container snapport bottom inset in logical pixels (`scroll-padding-bottom`).
    pub scroll_padding_bottom: Option<u16>,
    /// Scroll container snapport left inset in logical pixels (`scroll-padding-left`).
    pub scroll_padding_left: Option<u16>,
    /// Child item scroll-snap alignment (`scroll-snap-align`).
    pub scroll_snap_align: Option<ScrollSnapAlign>,
    /// Child item scroll-snap stop behavior (`scroll-snap-stop`).
    pub scroll_snap_stop: Option<ScrollSnapStop>,
    pub(crate) layout_ext: Option<Arc<LayoutExt>>,
    /// Keyed RPN `calc()` expressions (`nv.res.calc_table`) referenced by `Dimension::Calc(slot)`.
    pub calc_exprs: Option<CalcTable>,
    /// Explicit 2D affine transform (translate, scale, rotate, origin).
    pub transform: Option<Transform2D>,
    /// Gradient or multi-layer background fill overriding flat color.
    pub background_fill: Option<BackgroundFill>,
    /// Typed CSS `clip-path` basic shape (`Inset`, `Circle`, `Ellipse`, `Polygon`).
    pub clip_path: Option<BoxShape>,
    /// Typed unified box shape (`border-shape` / per-corner `corner-shape` / cutouts).
    pub border_shape: Option<BoxShape>,
    /// Per-side border overrides and decoupled layout-neutral focus ring (`Visual::box_borders`).
    pub box_borders: Option<BoxBorders>,
    /// Partial staged accent edge stripe override for order-independent authoring and merging.
    pub(crate) stripe_edit: Option<crate::builders::stripe::StripeEdit>,
    /// Responsive visibility media query (`show_on`).
    pub show_on: Option<MediaQuery>,
    /// CSS `container-name` for named `@container` queries.
    pub container_name: Option<Cow<'static, str>>,
    /// Optional in-tree element anchoring (`anchor_name`, `anchor_scope`, `anchor_target`, `anchor-fill`).
    pub anchor: Option<Box<AnchorStyle>>,
    /// Out-of-line inherited typography: list markers (`list-style-*`, `::marker`), the line
    /// clamp (`line-clamp`) and its `text-overflow` mark.
    pub text_ext: Option<Box<TextExt>>,
    /// Unified staged conditional style rules committed into `Responsive::style_rules`.
    pub(crate) style_rules: Option<Arc<Vec<PendingRule>>>,
    /// Sparse per-node selector metadata (`group/<name>`, `peer/<name>`, custom `data-*`).
    pub selector_meta: Option<Arc<NodeSelectors>>,
    /// Automatic pointer-capture policy on press.
    pub capture_mode: Option<PointerCaptureMode>,
    /// CSS `touch-action` gesture handoff mask.
    pub touch_action: Option<TouchAction>,
    /// Pointer hit area grown past the border box without changing layout ([`HitOutset`]).
    pub hit_outset: Option<HitOutset>,
    /// Marks this node as a `group` ancestor for descendant `group-*` state rules.
    pub is_group: Option<bool>,
    /// Marks this node as a `peer` preceding sibling for sibling `peer-*` state rules.
    pub is_peer: Option<bool>,
    /// CSS `isolation` stacking context policy (`Auto`, `Isolate`).
    pub isolation: Option<Isolation>,
    /// CSS `mix-blend-mode` compositing mode (`BlendMode`).
    pub mix_blend_mode: Option<BlendMode>,
    /// Optional CSS `mask-image` + `mask-mode` (`Some(None)` = explicit `mask-none`).
    pub mask_image: Option<Option<MaskImage>>,
    pub(crate) layout_ext_hook: ApplyHook<ApplyLayoutExtFn>,
    pub(crate) rules_hook: ApplyHook<ApplyRulesFn>,
}

impl TypedStyleExtra {
    /// Returns `true` when every cold field is unset.
    pub fn is_empty(&self) -> bool {
        self.font_family.is_none()
            && self.font_variations.is_none()
            && self.box_shadows.is_none()
            && self.filter.is_none()
            && self.backdrop_filter.is_none()
            && self.scrollbars.is_none()
            && self.overscroll_behavior_x.is_none()
            && self.overscroll_behavior_y.is_none()
            && self.overflow_anchor.is_none()
            && self.fading_edge_length.is_none()
            && self.scroll_snap_axis.is_none()
            && self.scroll_snap_strictness.is_none()
            && self.scroll_padding_top.is_none()
            && self.scroll_padding_right.is_none()
            && self.scroll_padding_bottom.is_none()
            && self.scroll_padding_left.is_none()
            && self.scroll_snap_align.is_none()
            && self.scroll_snap_stop.is_none()
            && self.layout_ext.is_none()
            && self.calc_exprs.is_none()
            && self.transform.is_none()
            && self.background_fill.is_none()
            && self.clip_path.is_none()
            && self.border_shape.is_none()
            && self.box_borders.is_none()
            && self.stripe_edit.is_none()
            && self.show_on.is_none()
            && self.container_name.is_none()
            && self.anchor.is_none()
            && self.text_ext.is_none()
            && self.style_rules.is_none()
            && self.selector_meta.is_none()
            && self.capture_mode.is_none()
            && self.touch_action.is_none()
            && self.hit_outset.is_none()
            && self.is_group.is_none()
            && self.is_peer.is_none()
            && self.isolation.is_none()
            && self.mix_blend_mode.is_none()
            && self.mask_image.is_none()
    }
}

impl crate::TypedStyle {
    /// Read-only view of `font_family` when set.
    #[inline]
    pub fn font_family_value(&self) -> Option<&str> {
        self.extra.as_deref().and_then(|e| e.font_family.as_deref())
    }

    /// Read-only view of `box_shadows` when set.
    #[inline]
    pub fn box_shadows_value(&self) -> Option<&[BoxShadow]> {
        self.extra.as_deref().and_then(|e| e.box_shadows.as_deref())
    }

    /// Read-only view of `filter` when set.
    #[inline]
    pub fn filter_value(&self) -> Option<&FilterList> {
        self.extra.as_deref().and_then(|e| e.filter.as_deref())
    }

    /// Read-only view of `backdrop_filter` when set.
    #[inline]
    pub fn backdrop_filter_value(&self) -> Option<&FilterList> {
        self.extra
            .as_deref()
            .and_then(|e| e.backdrop_filter.as_deref())
    }

    /// Read-only view of `transform` when set.
    #[inline]
    pub fn transform_value(&self) -> Option<Transform2D> {
        self.extra.as_deref().and_then(|e| e.transform)
    }

    /// Read-only view of `border_shape` when set.
    #[inline]
    pub fn border_shape_value(&self) -> Option<&BoxShape> {
        self.extra.as_deref().and_then(|e| e.border_shape.as_ref())
    }

    /// Read-only view of `box_borders` when set.
    #[inline]
    pub fn box_borders_value(&self) -> Option<BoxBorders> {
        self.extra.as_deref().and_then(|e| e.box_borders)
    }

    /// Read-only view of `clip_path` when set.
    #[inline]
    pub fn clip_path_value(&self) -> Option<&BoxShape> {
        self.extra.as_deref().and_then(|e| e.clip_path.as_ref())
    }

    /// Read-only view of `container_name` when set.
    #[inline]
    pub fn container_name_value(&self) -> Option<&str> {
        self.extra
            .as_deref()
            .and_then(|e| e.container_name.as_deref())
    }

    /// Read-only view of `text_ext` when set.
    #[inline]
    pub fn text_ext_value(&self) -> Option<&TextExt> {
        self.extra.as_deref().and_then(|e| e.text_ext.as_deref())
    }

    /// Read-only view of `anchor` when set.
    #[inline]
    pub fn anchor_value(&self) -> Option<&AnchorStyle> {
        self.extra.as_deref().and_then(|e| e.anchor.as_deref())
    }

    /// Read-only view of `is_group` when set.
    #[inline]
    pub fn is_group_value(&self) -> Option<bool> {
        self.extra.as_deref().and_then(|e| e.is_group)
    }

    /// Read-only view of `hit_outset` when set.
    #[inline]
    pub fn hit_outset_value(&self) -> Option<HitOutset> {
        self.extra.as_deref().and_then(|e| e.hit_outset)
    }

    /// Read-only view of `scrollbars` when set.
    #[inline]
    pub fn scrollbars_value(&self) -> Option<Scrollbars> {
        self.extra.as_deref().and_then(|e| e.scrollbars)
    }

    /// Read-only view of `touch_action` when set.
    #[inline]
    pub fn touch_action_value(&self) -> Option<TouchAction> {
        self.extra.as_deref().and_then(|e| e.touch_action)
    }

    /// Read-only view of `isolation` when set.
    #[inline]
    pub fn isolation_value(&self) -> Option<Isolation> {
        self.extra.as_deref().and_then(|e| e.isolation)
    }

    /// Read-only view of `mix_blend_mode` when set.
    #[inline]
    pub fn mix_blend_mode_value(&self) -> Option<nativeview_tables::tables::BlendMode> {
        self.extra.as_deref().and_then(|e| e.mix_blend_mode)
    }

    /// Read-only view of `mask_image` when set (`Some(None)` = explicit `mask-none`).
    #[inline]
    pub fn mask_image_value(&self) -> Option<Option<&nativeview_tables::tables::MaskImage>> {
        self.extra
            .as_deref()
            .and_then(|e| e.mask_image.as_ref().map(|o| o.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use crate::TypedStyle;

    #[test]
    #[cfg_attr(feature = "origins", ignore = "a style also holds its places")]
    fn typed_style_stays_compact_on_stack() {
        let size = core::mem::size_of::<TypedStyle>();
        assert!(
            size <= 256,
            "TypedStyle must stay compact (<= 256 bytes, got {size} bytes) with cold fields boxed in TypedStyleExtra"
        );
        let plain = TypedStyle::col().padding(8.0).gap(4.0);
        assert!(plain.extra.is_none(), "common styles must not allocate TypedStyleExtra");
    }
}
