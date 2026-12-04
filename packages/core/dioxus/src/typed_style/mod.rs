//! Zero-string-parse typed style attribute (`TypedStyle`) passed directly through Dioxus
//! `AttributeValue::Any` into `NvMutationWriter`, backed directly by [`nativeview_style::TypedStyle`].

use std::borrow::Cow;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

use dioxus_core::{AttributeValue, IntoAttributeValue};
use nativeview_abi::{ColorRgba, Dimension, EdgeInsets, FlexAlign, FlexDirection, FlexJustify};
use nativeview_store::{Length, NodeId, Transaction};
pub use nativeview_style::{
    pack_media_query, parse_flex_align, parse_flex_direction, parse_flex_justify,
    PendingContainerRule, PendingResponsiveRule, PendingStateRule, PendingStylePatch,
    StyleExtension, StyleOverrideMask, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT,
};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::{CursorKind, InteractionState};
use nativeview_tables::layout_ext::{GridTrack, GridTrackPlacement, LayoutDirection, PositionMode};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    AlignSelf, BoxShadow, ContainerType, Display, FlexWrap, FontStyle, Overflow, OverflowAnchor,
    OverflowWrap, OverscrollBehavior, PointerCaptureMode, PointerEvents, TextAlign,
    TextDecoration, UserSelect, WhiteSpace,
};
use nativeview_tables::transform::Transform2D;

/// Attribute wire name recognized by [`crate::NvMutationWriter`] for direct [`TypedStyle`] props.
pub const NV_TYPED_STYLE_ATTR: &str = "nv_style";

/// Attribute wire name recognized by [`crate::NvMutationWriter`] for standalone [`MediaQuery`]
/// conditional visibility (`nv_show_on`).
pub const NV_SHOW_ON_ATTR: &str = "nv_show_on";

/// Ergonomic `IntoAttributeValue` wrapper carrying a [`MediaQuery`] into `rsx!` `nv_show_on`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShowOn(pub MediaQuery);

impl From<MediaQuery> for ShowOn {
    #[inline]
    fn from(query: MediaQuery) -> Self {
        Self(query)
    }
}

impl IntoAttributeValue for ShowOn {
    #[inline]
    fn into_value(self) -> AttributeValue {
        AttributeValue::Any(Rc::new(self.0))
    }
}

/// Direct binary layout + visual style payload forwarded via Dioxus `AttributeValue::Any`.
///
/// Thin `#[repr(transparent)]` wrapper around [`nativeview_style::TypedStyle`] adding Dioxus
/// [`IntoAttributeValue`] integration while dereferencing directly to the shared style payload.
#[repr(transparent)]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypedStyle(pub nativeview_style::TypedStyle);

impl Deref for TypedStyle {
    type Target = nativeview_style::TypedStyle;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for TypedStyle {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl From<nativeview_style::TypedStyle> for TypedStyle {
    #[inline]
    fn from(inner: nativeview_style::TypedStyle) -> Self {
        Self(inner)
    }
}

impl From<TypedStyle> for nativeview_style::TypedStyle {
    #[inline]
    fn from(wrapper: TypedStyle) -> Self {
        wrapper.0
    }
}

impl IntoAttributeValue for TypedStyle {
    #[inline]
    fn into_value(self) -> AttributeValue {
        AttributeValue::Any(Rc::new(self))
    }
}

macro_rules! fwd_builders {
    ($( $name:ident ( $( $arg:ident : $ty:ty ),* $(,)? ) ; )*) => {
        $(
            #[inline]
            pub fn $name(self, $( $arg : $ty ),*) -> Self {
                Self(self.0.$name($( $arg ),*))
            }
        )*
    };
}

impl TypedStyle {
    #[inline]
    pub fn new() -> Self {
        Self(nativeview_style::TypedStyle::new())
    }

    #[inline]
    pub fn row() -> Self {
        Self(nativeview_style::TypedStyle::row())
    }

    #[inline]
    pub fn col() -> Self {
        Self(nativeview_style::TypedStyle::col())
    }

    #[inline]
    pub fn merge(&mut self, other: &TypedStyle) -> &mut Self {
        self.0.merge(&other.0);
        self
    }

    #[inline]
    pub fn merged(self, other: &TypedStyle) -> Self {
        Self(self.0.merged(&other.0))
    }

    #[inline]
    pub fn merge_opt(self, other: Option<&TypedStyle>) -> Self {
        Self(self.0.merge_opt(other.map(|s| &s.0)))
    }

    #[inline]
    pub fn apply_to_tx(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.0.apply_to_tx(tx, node);
    }

    #[inline]
    pub fn apply_to_tx_with_prev(
        &self,
        prev: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
    ) {
        self.0
            .apply_to_tx_with_prev(prev.map(|p| &p.0), tx, node, None);
    }

    #[inline]
    pub fn apply_style_layers_to_tx(&self, tx: &mut Transaction<'_>, node: NodeId, layers: u8) {
        self.0.apply_style_layers_to_tx(tx, node, layers, None);
    }

    #[inline]
    pub fn clear_diff_from(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
    ) {
        self.0
            .clear_diff_from(next.map(|n| &n.0), tx, node, None);
    }

    fwd_builders! {
        // Core sizing & flex layout
        width(dim: Dimension);
        width_px(v: f32);
        width_pct(v: f32);
        width_auto();
        height(dim: Dimension);
        height_px(v: f32);
        height_pct(v: f32);
        height_auto();
        min_width(dim: Dimension);
        min_width_px(v: f32);
        min_width_pct(v: f32);
        min_height(dim: Dimension);
        min_height_px(v: f32);
        min_height_pct(v: f32);
        max_width(dim: Dimension);
        max_width_px(v: f32);
        max_width_pct(v: f32);
        max_height(dim: Dimension);
        max_height_px(v: f32);
        max_height_pct(v: f32);
        flex_direction(dir: FlexDirection);
        flex_direction_str(dir: &str);
        flex_row();
        flex_col();
        flex_row_reverse();
        flex_col_reverse();
        flex_wrap(wrap: FlexWrap);
        justify_content(justify: FlexJustify);
        justify(justify: FlexJustify);
        justify_content_str(justify: &str);
        align_self(align: AlignSelf);
        align_items(align: FlexAlign);
        align(align: FlexAlign);
        align_items_str(align: &str);
        flex(grow: f32);
        flex_1();
        flex_grow(v: f32);
        flex_shrink(v: f32);
        gap(v: f32);
        padding(v: f32);
        padding_xy(horizontal: f32, vertical: f32);
        padding_x(v: f32);
        padding_y(v: f32);
        padding_top(v: f32);
        padding_right(v: f32);
        padding_bottom(v: f32);
        padding_left(v: f32);
        padding_insets(insets: EdgeInsets);
        margin(v: f32);
        margin_xy(horizontal: f32, vertical: f32);
        margin_x(v: f32);
        margin_y(v: f32);
        margin_top(v: f32);
        margin_right(v: f32);
        margin_bottom(v: f32);
        margin_left(v: f32);
        margin_insets(insets: EdgeInsets);

        // Extended layout, grid, logical insets, transforms
        flex_basis(dim: Dimension);
        flex_basis_px(v: f32);
        flex_basis_pct(v: f32);
        aspect_ratio(ratio: f32);
        position(mode: PositionMode);
        position_static();
        position_relative();
        position_absolute();
        position_sticky();
        position_fixed();
        inset_top(dim: Dimension);
        inset_top_px(v: f32);
        inset_right(dim: Dimension);
        inset_right_px(v: f32);
        inset_bottom(dim: Dimension);
        inset_bottom_px(v: f32);
        inset_left(dim: Dimension);
        inset_left_px(v: f32);
        container_type(container_type: ContainerType);
        container_inline_size();
        container_size();
        display(display: Display);
        display_grid();
        grid_cols(tracks: impl Into<Vec<GridTrack>>);
        grid_rows(tracks: impl Into<Vec<GridTrack>>);
        column_gap(v: f32);
        row_gap(v: f32);
        grid_column(placement: GridTrackPlacement);
        grid_row(placement: GridTrackPlacement);
        grid_column_span(span: u16);
        grid_row_span(span: u16);
        direction(dir: LayoutDirection);
        rtl();
        ltr();
        padding_inline_start(v: f32);
        padding_inline_end(v: f32);
        margin_inline_start(v: f32);
        margin_inline_end(v: f32);
        transform(tf: Transform2D);
        translate(x: f32, y: f32);
        scale(s: f32);
        scale_xy(sx: f32, sy: f32);
        rotate(deg: f32);
        transform_origin(ox: f32, oy: f32);

        // Visual, paint, typography, overflow, interaction, responsive & state rules
        bg(color: ColorRgba);
        background(color: ColorRgba);
        background_fill(fill: BackgroundFill);
        linear_gradient(angle_deg: f32, stops: impl Into<Vec<GradientStop>>);
        radial_gradient(center_x: f32, center_y: f32, radius: f32, stops: impl Into<Vec<GradientStop>>);
        color(color: ColorRgba);
        text_color(color: ColorRgba);
        border(width: f32, color: ColorRgba);
        border_width(width: f32);
        border_color(color: ColorRgba);
        radius(radius: f32);
        border_radius(radius: f32);
        opacity(opacity: f32);
        font_size(px: f32);
        z_index(z: i32);
        z_index_auto();
        font_family(family: impl Into<Cow<'static, str>>);
        line_height(lh: Length);
        line_height_px(px: f32);
        line_height_ratio(ratio: f32);
        font_weight(weight: u16);
        font_style(style: FontStyle);
        text_align(align: TextAlign);
        white_space(mode: WhiteSpace);
        overflow_wrap(wrap: OverflowWrap);
        text_decoration(decoration: TextDecoration);
        user_select(mode: UserSelect);
        box_shadows(shadows: impl IntoIterator<Item = BoxShadow>);
        overflow(mode: Overflow);
        overflow_mode(mode: Overflow);
        overflow_x(mode: Overflow);
        overflow_y(mode: Overflow);
        overscroll_behavior(mode: OverscrollBehavior);
        overscroll_behavior_x(mode: OverscrollBehavior);
        overscroll_behavior_y(mode: OverscrollBehavior);
        overflow_anchor(mode: OverflowAnchor);
        show_on(query: MediaQuery);
        at(query: MediaQuery, patch: impl Into<PendingStylePatch>);
        at_with(query: MediaQuery, build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
        at_container(query: ContainerQuery, patch: impl Into<PendingStylePatch>);
        at_container_with(query: ContainerQuery, build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
        on_compact(patch: impl Into<PendingStylePatch>);
        on_medium(patch: impl Into<PendingStylePatch>);
        on_expanded(patch: impl Into<PendingStylePatch>);
        cursor(cursor: CursorKind);
        capture_mode(mode: PointerCaptureMode);
        capture_on_primary_down();
        pointer_events(mode: PointerEvents);
        pointer_events_none();
        on_state(state: InteractionState, patch: impl Into<PendingStylePatch>);
        on_state_with(state: InteractionState, build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
        on_hover(patch: impl Into<PendingStylePatch>);
        on_hover_with(build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
        on_active(patch: impl Into<PendingStylePatch>);
        on_active_with(build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
        on_focus(patch: impl Into<PendingStylePatch>);
        on_focus_with(build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
        on_focus_visible(patch: impl Into<PendingStylePatch>);
        on_focus_visible_with(build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
        on_disabled(patch: impl Into<PendingStylePatch>);
        on_disabled_with(build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
        on_drag_over(patch: impl Into<PendingStylePatch>);
        on_drag_over_with(build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
        drag_over(patch: impl Into<PendingStylePatch>);
        drag_over_with(build: impl FnOnce(PendingStylePatch) -> PendingStylePatch);
    }
}
