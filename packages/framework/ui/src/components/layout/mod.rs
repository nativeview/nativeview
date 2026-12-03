//! Layout primitives: [`Stack`], [`Row`], [`ScaledRow`], [`Col`], [`ZStack`], [`Spacer`],
//! [`Separator`], and [`Card`].

#[cfg(feature = "motion")]
pub mod disclosure;
pub mod keyboard_avoiding;
pub mod split_pane;
pub mod split_pane_state;
pub mod tabs;

use dioxus_core_macro::Props;
use nve_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify};
use nve_dioxus::prelude::*;

use crate::focus::Orientation;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Visual elevation and border style for [`Card`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardVariant {
    #[default]
    Elevated,
    Outlined,
    Subtle,
}

/// Flex stack container supporting horizontal or vertical layout with theme-aware spacing.
#[component]
pub fn Stack(
    #[props(default)] direction: Orientation,
    #[props(default)] gap: Option<f32>,
    #[props(default)] padding: Option<f32>,
    #[props(default)] align: Option<String>,
    #[props(default)] justify: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let mut sb = TypedStyle::new()
        .flex_direction(match direction {
            Orientation::Horizontal => FlexDirection::Row,
            Orientation::Vertical => FlexDirection::Column,
        })
        .gap(gap.unwrap_or(theme.spacing.sm));

    if let Some(p) = padding {
        sb = sb.padding(p);
    }
    if let Some(ref a) = align {
        sb = sb.align_items_str(a);
    }
    if let Some(ref j) = justify {
        sb = sb.justify_content_str(j);
    }

    rsx! {
        view {
            test_id: test_id,
            nve_table: nve_table,
            nve_style: sb.merge_opt(nve_style.as_ref()),
            {children}
        }
    }
}

/// Horizontal flex container (`flex-direction: row`, centered cross-axis by default).
#[component]
pub fn Row(
    #[props(default)] gap: Option<f32>,
    #[props(default)] padding: Option<f32>,
    #[props(default)] align: Option<String>,
    #[props(default)] justify: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let mut sb = TypedStyle::new()
        .flex_row()
        .gap(gap.unwrap_or(theme.spacing.sm));
    sb = match align.as_deref() {
        Some(a) => sb.align_items_str(a),
        None => sb.align_items(FlexAlign::Center),
    };

    if let Some(p) = padding {
        sb = sb.padding(p);
    }
    if let Some(ref j) = justify {
        sb = sb.justify_content_str(j);
    }

    rsx! {
        view {
            test_id: test_id,
            nve_table: nve_table,
            nve_style: sb.merge_opt(nve_style.as_ref()),
            {children}
        }
    }
}

/// Adaptive horizontal-to-vertical layout row for label+value and title+action pairs.
///
/// Renders children side-by-side (`Row` + `Wrap`) at normal text scales and automatically reflows
/// into a vertical `Column` when Dynamic Type reaches `stack_threshold` (default `1.5×`) or when
/// the width available to the row drops to or below `stack_below_width` (a CSS `@container`
/// query, so it follows split panes and sheets, not the viewport), preventing clipping and
/// sibling overlap at 150%–300% text scaling.
#[component]
pub fn ScaledRow(
    #[props(default = 1.5)] stack_threshold: f32,
    #[props(default)] stack_below_width: Option<u16>,
    #[props(default)] stacked_align: Option<FlexAlign>,
    #[props(default)] gap: Option<f32>,
    #[props(default)] padding: Option<f32>,
    #[props(default)] align: Option<String>,
    #[props(default)] justify: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let stacked = theme.text_scale >= stack_threshold;
    let col_align = stacked_align.unwrap_or(FlexAlign::Stretch);

    let mut sb = TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .gap(gap.unwrap_or(theme.spacing.sm));

    if stacked {
        sb = sb.flex_col().align_items(col_align);
    } else {
        sb = sb.flex_row().flex_wrap(FlexWrap::Wrap);
        sb = match align.as_deref() {
            Some(a) => sb.align_items_str(a),
            None => sb.align_items(FlexAlign::Center),
        };
        sb = match justify.as_deref() {
            Some(j) => sb.justify_content_str(j),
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

    if let Some(p) = padding {
        sb = sb.padding(p);
    }

    let row = rsx! {
        view {
            test_id: test_id,
            nve_style: sb.merge_opt(nve_style.as_ref()),
            {children}
        }
    };
    // `stack_below_width` queries the row's own available width: an `inline-size` container
    // wrapper supplies it (an element never queries itself), so the row reflows inside split
    // panes, sheets, and grid cells independently of the viewport.
    if stack_below_width.is_none() {
        return row;
    }
    rsx! {
        view {
            nve_style: TypedStyle::new().width_pct(100.0).min_width_px(0.0).container_inline_size(),
            {row}
        }
    }
}

/// Vertical flex container (`flex-direction: column`).
#[component]
pub fn Col(
    #[props(default)] gap: Option<f32>,
    #[props(default)] padding: Option<f32>,
    #[props(default)] align: Option<String>,
    #[props(default)] justify: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
    let mut sb = TypedStyle::new()
        .flex_col()
        .gap(gap.unwrap_or(theme.spacing.sm));

    if let Some(p) = padding {
        sb = sb.padding(p);
    }
    if let Some(ref a) = align {
        sb = sb.align_items_str(a);
    }
    if let Some(ref j) = justify {
        sb = sb.justify_content_str(j);
    }

    rsx! {
        view {
            test_id: test_id,
            nve_table: nve_table,
            nve_style: sb.merge_opt(nve_style.as_ref()),
            {children}
        }
    }
}

/// Overlapping layout container (`position: relative`) hosting children directly so overlay
/// children can position themselves with [`PositionMode::Absolute`].
#[component]
pub fn ZStack(
    #[props(default)] padding: Option<f32>,
    #[props(default)] align: Option<String>,
    #[props(default)] justify: Option<String>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let mut sb = TypedStyle::new().position_relative();
    if let Some(p) = padding {
        sb = sb.padding(p);
    }
    if let Some(ref a) = align {
        sb = sb.align_items_str(a);
    }
    if let Some(ref j) = justify {
        sb = sb.justify_content_str(j);
    }

    rsx! {
        view {
            test_id: test_id,
            nve_table: nve_table,
            nve_style: sb.merge_opt(nve_style.as_ref()),
            {children}
        }
    }
}

/// Flexible empty spacer (`flex-grow: 1`) expanding along its parent flex axis, with an optional
/// minimum main-axis length (`flex-basis`).
#[component]
pub fn Spacer(
    #[props(default)] min_len_px: Option<f32>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
) -> Element {
    let mut sb = TypedStyle::new().flex_grow(1.0);
    if let Some(len) = min_len_px {
        let clamped = if len.is_finite() && len > 0.0 { len } else { 0.0 };
        sb = sb.flex_basis_px(clamped).flex_shrink(0.0);
    }

    rsx! {
        view {
            test_id: test_id,
            nve_table: nve_table,
            nve_style: sb.merge_opt(nve_style.as_ref()),
        }
    }
}

/// Accessible divider rule (`accessibilityRole="separator"`).
#[component]
pub fn Separator(
    #[props(default)] orientation: Orientation,
    #[props(default)] margin: Option<f32>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
) -> Element {
    let theme = use_theme();
    let mut sb = match orientation {
        Orientation::Horizontal => TypedStyle::new().width_pct(100.0).height_px(1.0),
        Orientation::Vertical => TypedStyle::new().width_px(1.0).align_self(AlignSelf::Stretch),
    };
    if let Some(m) = margin {
        sb = sb.margin(m);
    }
    let sep_style = sb
        .surface(TypedSurfaceStyle {
            background: theme.border.default,
            border_width: 0.0,
            border_color: ColorRgba::TRANSPARENT,
            border_radius: 0.0,
            opacity: 1.0,
            box_shadow: None,
        })
        .merge_opt(nve_style.as_ref());

    rsx! {
        view {
            test_id: test_id,
            nve_table: nve_table,
            accessibility_role: "separator",
            nve_style: sep_style,
        }
    }
}

/// Elevated, outlined, or subtle surface card container with explicit full-property styling.
#[component]
pub fn Card(
    #[props(default)] variant: CardVariant,
    #[props(default)] padding: Option<f32>,
    #[props(default)] gap: Option<f32>,
    #[props(default)] nve_style: Option<TypedStyle>,
    #[props(default)] nve_table: Option<TableAttr>,
    #[props(default)] test_id: Option<String>,
    children: Element,
) -> Element {
    let theme = use_theme();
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

    let card_style = TypedStyle::new()
        .flex_col()
        .max_width_pct(100.0)
        .min_width_px(0.0)
        .overflow_wrap(OverflowWrap::BreakWord)
        .padding(padding.unwrap_or(theme.spacing.lg))
        .gap(gap.unwrap_or(theme.spacing.sm))
        .surface(TypedSurfaceStyle {
            background: bg,
            border_width,
            border_color,
            border_radius: theme.radius.lg,
            opacity: 1.0,
            box_shadow: shadow,
        })
        .merge_opt(nve_style.as_ref());

    rsx! {
        view {
            test_id: test_id,
            nve_table: nve_table,
            nve_style: card_style,
            {children}
        }
    }
}
