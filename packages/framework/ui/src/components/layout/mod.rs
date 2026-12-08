//! Layout primitives: [`Stack`], [`Row`], [`ScaledRow`], [`Col`], [`ZStack`], [`Spacer`],
//! [`Separator`], and [`Card`].

pub mod collapsible;
#[cfg(feature = "motion")]
pub mod disclosure;
pub mod dock;
pub mod foldable;
pub mod keyboard_avoiding;
pub mod navbar;
pub mod safe_area;
pub mod split_pane;
pub mod split_pane_state;
pub mod tabs;
pub mod titlebar;

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::{ContainerQuery, RowPatch, StylePatchExt};
use nativeview_tables::tables::{AlignSelf, AriaRole, FlexWrap, OverflowWrap};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::focus::Orientation;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Visual elevation and border style for [`Card`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardVariant {
    /// Raised surface with border and subtle light-mode drop shadow.
    #[default]
    Elevated,
    /// Base surface framed with a crisp 1px border and no shadow.
    Outlined,
    /// Soft tinted surface without drop shadow.
    Subtle,
}

/// Flex stack container supporting horizontal or vertical layout with theme-aware spacing.
#[component]
pub fn Stack(
    #[prop(default)] direction: Prop<Orientation>,
    #[prop(default)] gap: OptProp<f32>,
    #[prop(default)] padding: OptProp<f32>,
    #[prop(default)] align: OptTextProp,
    #[prop(default)] justify: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let direction = direction.into_copy();
    let gap = gap.into_copy();
    let padding = padding.into_copy();
    let align = align.into_copy();
    let justify = justify.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            let mut sb = TypedStyle::new()
                .flex_direction(match direction.get() {
                    Orientation::Horizontal => FlexDirection::Row,
                    Orientation::Vertical => FlexDirection::Column,
                })
                .gap(gap.get().unwrap_or(theme.spacing.sm));

            if let Some(p) = padding.get() {
                sb = sb.padding(p);
            }
            if let Some(a) = align.get() {
                sb = sb.align_items_str(a.as_ref());
            }
            if let Some(j) = justify.get() {
                sb = sb.justify_content_str(j.as_ref());
            }
            sb.merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// Horizontal flex container (`flex-direction: row`, centered cross-axis by default).
#[component]
pub fn Row(
    #[prop(default)] gap: OptProp<f32>,
    #[prop(default)] padding: OptProp<f32>,
    #[prop(default)] align: OptTextProp,
    #[prop(default)] justify: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let gap = gap.into_copy();
    let padding = padding.into_copy();
    let align = align.into_copy();
    let justify = justify.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            let mut sb = TypedStyle::new()
                .flex_row()
                .gap(gap.get().unwrap_or(theme.spacing.sm));
            sb = match align.get() {
                Some(a) => sb.align_items_str(a.as_ref()),
                None => sb.align_items(FlexAlign::Center),
            };
            if let Some(p) = padding.get() {
                sb = sb.padding(p);
            }
            if let Some(j) = justify.get() {
                sb = sb.justify_content_str(j.as_ref());
            }
            sb.merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// Adaptive horizontal-to-vertical layout row for label+value and title+action pairs.
///
/// Renders children side-by-side (`Row` + `Wrap`) at normal text scales and automatically reflows
/// into a vertical `Column` when Dynamic Type reaches `stack_threshold` (default `1.5×`) or when
/// the width available to the row drops to or below `stack_below_width` (a CSS `@container`
/// query, so it follows split panes and sheets, not the viewport).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ScaledRow(
    #[prop(default = 1.5)] stack_threshold: Prop<f32>,
    #[prop(optional, strip_option)] stack_below_width: Option<u16>,
    #[prop(default)] stacked_align: OptProp<FlexAlign>,
    #[prop(default)] gap: OptProp<f32>,
    #[prop(default)] padding: OptProp<f32>,
    #[prop(default)] align: OptTextProp,
    #[prop(default)] justify: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let stack_threshold = stack_threshold.into_copy();
    let stacked_align = stacked_align.into_copy();
    let gap = gap.into_copy();
    let padding = padding.into_copy();
    let align = align.into_copy();
    let justify = justify.into_copy();
    let nv_style = nv_style.into_copy();

    let row = Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            let stacked = theme.text_scale >= stack_threshold.get();
            let col_align = stacked_align.get().unwrap_or(FlexAlign::Stretch);

            let mut sb = TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .gap(gap.get().unwrap_or(theme.spacing.sm));

            if stacked {
                sb = sb.flex_col().align_items(col_align);
            } else {
                sb = sb.flex_row().flex_wrap(FlexWrap::Wrap);
                sb = match align.get() {
                    Some(a) => sb.align_items_str(a.as_ref()),
                    None => sb.align_items(FlexAlign::Center),
                };
                sb = match justify.get() {
                    Some(j) => sb.justify_content_str(j.as_ref()),
                    None => sb.justify_content(FlexJustify::SpaceBetween),
                };
                if let Some(bp) = stack_below_width {
                    sb = sb.at_container(
                        ContainerQuery::max_width(bp),
                        RowPatch::new()
                            .flex_direction(FlexDirection::Column)
                            .align_items(col_align),
                    );
                }
            }

            if let Some(p) = padding.get() {
                sb = sb.padding(p);
            }

            sb.merge_opt(nv_style.get().as_ref())
        })
        .child(children);

    if stack_below_width.is_none() {
        AnyView::new(row)
    } else {
        AnyView::new(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .container_inline_size(),
                )
                .child(row),
        )
    }
}

/// Vertical flex container (`flex-direction: column`).
#[component]
pub fn Col(
    #[prop(default)] gap: OptProp<f32>,
    #[prop(default)] padding: OptProp<f32>,
    #[prop(default)] align: OptTextProp,
    #[prop(default)] justify: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let gap = gap.into_copy();
    let padding = padding.into_copy();
    let align = align.into_copy();
    let justify = justify.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            let mut sb = TypedStyle::new()
                .flex_col()
                .gap(gap.get().unwrap_or(theme.spacing.sm));
            if let Some(p) = padding.get() {
                sb = sb.padding(p);
            }
            if let Some(a) = align.get() {
                sb = sb.align_items_str(a.as_ref());
            }
            if let Some(j) = justify.get() {
                sb = sb.justify_content_str(j.as_ref());
            }
            sb.merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// Overlapping layout container (`position: relative`) hosting children directly so overlay
/// children can position themselves with absolute positioning.
#[component]
pub fn ZStack(
    #[prop(default)] padding: OptProp<f32>,
    #[prop(default)] align: OptTextProp,
    #[prop(default)] justify: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let padding = padding.into_copy();
    let align = align.into_copy();
    let justify = justify.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let mut sb = TypedStyle::new().position_relative();
            if let Some(p) = padding.get() {
                sb = sb.padding(p);
            }
            if let Some(a) = align.get() {
                sb = sb.align_items_str(a.as_ref());
            }
            if let Some(j) = justify.get() {
                sb = sb.justify_content_str(j.as_ref());
            }
            sb.merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// Flexible empty spacer (`flex-grow: 1`) expanding along its parent flex axis, with an optional
/// minimum main-axis length (`flex-basis`).
#[component]
pub fn Spacer(
    #[prop(default)] min_len_px: OptProp<f32>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let min_len_px = min_len_px.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let mut sb = TypedStyle::new().flex_grow(1.0);
            if let Some(len) = min_len_px.get() {
                let clamped = if len.is_finite() && len > 0.0 { len } else { 0.0 };
                sb = sb.flex_basis_px(clamped).flex_shrink(0.0);
            }
            sb.merge_opt(nv_style.get().as_ref())
        })
}

/// Accessible divider rule (`accessibilityRole="separator"`).
#[component]
pub fn Separator(
    #[prop(default)] orientation: Prop<Orientation>,
    #[prop(default)] margin: OptProp<f32>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let orientation = orientation.into_copy();
    let margin = margin.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Separator))
        .style(move || {
            let theme = use_theme();
            let mut sb = match orientation.get() {
                Orientation::Horizontal => TypedStyle::new().width_pct(100.0).height_px(1.0),
                Orientation::Vertical => {
                    TypedStyle::new().width_px(1.0).align_self(AlignSelf::Stretch)
                }
            };
            if let Some(m) = margin.get() {
                sb = sb.margin(m);
            }
            sb.surface(TypedSurfaceStyle {
                background: theme.border.default,
                border_width: 0.0,
                border_color: ColorRgba::TRANSPARENT,
                border_radius: 0.0,
                opacity: 1.0,
                box_shadow: None,
            })
            .merge_opt(nv_style.get().as_ref())
        })
}

/// Elevated, outlined, or subtle surface card container with explicit full-property styling.
///
/// # Examples
///
/// ```
/// use nativeview_ui::{Card, CardVariant};
/// use nativeview_view::{view, IntoAnyView};
///
/// let _card = view! {
///     Card(variant: CardVariant::Outlined) {
///         "Account settings"
///     }
/// };
/// ```
#[component]
pub fn Card(
    #[prop(default)] variant: Prop<CardVariant>,
    #[prop(default)] padding: OptProp<f32>,
    #[prop(default)] gap: OptProp<f32>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let variant = variant.into_copy();
    let padding = padding.into_copy();
    let gap = gap.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .style(move || {
            let theme = use_theme();
            let variant = variant.get();
            let (bg, border_width, border_color, shadow) = match variant {
                CardVariant::Elevated => (
                    theme.surface.raised,
                    if theme.is_high_contrast() { 2.0 } else { 1.0 },
                    theme.border.default,
                    theme.elevation.raised,
                ),
                CardVariant::Outlined => (
                    theme.surface.base,
                    if theme.is_high_contrast() { 2.0 } else { 1.0 },
                    theme.border.default,
                    None,
                ),
                CardVariant::Subtle => (
                    theme.surface.subtle,
                    if theme.is_high_contrast() { 1.0 } else { 0.0 },
                    if theme.is_high_contrast() {
                        theme.border.default
                    } else {
                        ColorRgba::TRANSPARENT
                    },
                    None,
                ),
            };

            TypedStyle::new()
                .flex_col()
                .max_width_pct(100.0)
                .min_width_px(0.0)
                .color_scheme(theme.scheme())
                .overflow_wrap(OverflowWrap::BreakWord)
                .padding(padding.get().unwrap_or(theme.spacing.lg))
                .gap(gap.get().unwrap_or(theme.spacing.sm))
                .surface(TypedSurfaceStyle {
                    background: bg,
                    border_width,
                    border_color,
                    border_radius: theme.radius.lg,
                    opacity: 1.0,
                    box_shadow: shadow,
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}
