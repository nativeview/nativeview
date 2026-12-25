//! Layout primitives: [`Stack`], [`Row`], [`ScaledRow`], [`Col`], [`ZStack`], [`Spacer`],
//! [`Separator`], and [`Card`].

pub mod collapsible;
#[cfg(feature = "motion")]
pub mod disclosure;
pub mod dock;
pub mod foldable;
pub mod keyboard;
pub mod navbar;
pub mod safe_area;
pub mod split_pane;
pub mod split_pane_state;
#[cfg(feature = "button")]
pub mod tabs;
pub mod scroll_away;
pub mod titlebar;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::{ContainerQuery, RowPatch, StylePatchExt};
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::focus::Orientation;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, CardRecipe, CardRecipeProps, CardSlots,
};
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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: crate::recipes::SeparatorSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let orientation = orientation.into_copy();
    let margin = margin.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let crate::recipes::SeparatorSlots { root: slot_root } = slots;

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("separator")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Separator))
        .class(move || {
            let props = crate::recipes::SeparatorRecipeProps {
                vertical: orientation.get() == Orientation::Vertical,
            };
            let resolved = match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_separator(&props)),
                None => crate::recipes::SeparatorRecipe.resolve_slots(&props),
            };
            merge_slot_and_class(resolved.root, slot_root.clone(), class_copy.get())
        });
    if margin.is_reactive() || nv_style.is_reactive() || margin.get().is_some() || nv_style.get().is_some() {
        node = node.style(move || {
            let mut sb = TypedStyle::new();
            if let Some(m) = margin.get() {
                sb = sb.margin(m);
            }
            sb.merge_opt(nv_style.get().as_ref())
        });
    }
    node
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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: CardSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let variant = variant.into_copy();
    let padding = padding.into_copy();
    let gap = gap.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let slot_root = slots.root;

    let root_class = Prop::Derived(Box::new(move || {
        let props = CardRecipeProps {
            variant: variant.get(),
        };
        let resolved = match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_card(&props)),
            None => CardRecipe.resolve_slots(&props),
        };
        merge_slot_and_class(resolved.root, slot_root.clone(), class.get())
    }));

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("card-root")
        .with(with)
        .class(root_class)
        .with(nativeview_view::table_effect(
            move || {
                if let Some(s) = nv_style.get() {
                    if (s.style_mask().bits() & nativeview_style::S_COLOR_SCHEME) != 0 {
                        return s.style().color_scheme;
                    }
                }
                if nativeview_view::use_theme_values().is_dark {
                    nativeview_tables::tables::ColorSchemeHint::Dark
                } else {
                    nativeview_tables::tables::ColorSchemeHint::Light
                }
            },
            |tx, id, hint| {
                tx.edit::<nativeview_tables::tables::Visual>(id)
                    .color_scheme(*hint);
            },
        ));
    if padding.is_reactive()
        || gap.is_reactive()
        || nv_style.is_reactive()
        || padding.get().is_some()
        || gap.get().is_some()
        || nv_style.get().is_some()
    {
        node = node.style(move || {
            let mut style = TypedStyle::new();
            if let Some(p) = padding.get() {
                style = style.padding(p);
            }
            if let Some(g) = gap.get() {
                style = style.gap(g);
            }
            style.merge_opt(nv_style.get().as_ref())
        });
    }
    node.child(children)
}
