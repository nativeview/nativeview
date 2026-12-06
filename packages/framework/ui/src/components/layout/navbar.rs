//! Accessible [`Navbar`], [`Toolbar`], and [`ToolbarGroup`] layout chrome primitives built on
//! `nativeview-view` and `Theme` surface/spacing tokens.

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaOrientation, AriaRole, FlexWrap};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::components::interactive::InteractionProps;
use crate::focus::Orientation;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Visual surface style for [`Toolbar`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolbarVariant {
    /// Raised/base bar surface with subtle border (default).
    #[default]
    Surface,
    /// Recessed subtle surface well for secondary/inline toolbars.
    Subtle,
    /// Chrome-free transparent container.
    Transparent,
}

/// Top-level horizontal navigation bar landmark (`role="navigation"`) with optional `leading`
/// (brand / title / back button) and `trailing` (actions / theme / profile) slots flanking main
/// `children`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Navbar(
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default = true)] bordered: Prop<bool>,
    #[prop(default = false)] elevated: Prop<bool>,
    #[prop(default)] height: OptProp<f32>,
    #[prop(default)] padding_x: OptProp<f32>,
    #[prop(default)] gap: OptProp<f32>,
    #[prop(optional, strip_option)] leading: Option<AnyView>,
    #[prop(optional, strip_option)] trailing: Option<AnyView>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let bordered = bordered.into_copy();
    let elevated = elevated.into_copy();
    let height = height.into_copy();
    let padding_x = padding_x.into_copy();
    let gap = gap.into_copy();
    let nv_style = nv_style.into_copy();

    let mut bar = Node::new()
        .test_id(test_id)
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Navigation)
                .label(accessibility_label),
        )
        .style(move || {
            let theme = use_theme();
            let h = height
                .get()
                .unwrap_or_else(|| theme.scaled_control_px(52.0));
            let px = padding_x.get().unwrap_or(theme.spacing.md);
            let is_elevated = elevated.get();
            let has_border = bordered.get();
            TypedStyle::new()
                .flex_row()
                .width_pct(100.0)
                .min_height_px(h)
                .padding_xy(px, theme.spacing.xs)
                .gap(gap.get().unwrap_or(theme.spacing.sm))
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .surface(TypedSurfaceStyle {
                    background: if is_elevated {
                        theme.surface.raised
                    } else {
                        theme.surface.base
                    },
                    border_width: if has_border { 1.0 } else { 0.0 },
                    border_color: if has_border {
                        theme.border.subtle
                    } else {
                        ColorRgba::TRANSPARENT
                    },
                    border_radius: 0.0,
                    opacity: 1.0,
                    box_shadow: if is_elevated {
                        theme.elevation.raised
                    } else {
                        None
                    },
                })
                .merge_opt(nv_style.get().as_ref())
        });

    if let Some(lead) = leading {
        bar = bar.child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(theme.spacing.sm)
                        .flex_shrink(0.0)
                })
                .child(lead),
        );
    }

    bar = bar.child(
        Node::new()
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_row()
                    .flex_grow(1.0)
                    .flex_shrink(1.0)
                    .min_width_px(0.0)
                    .align_items(FlexAlign::Center)
                    .gap(gap.get().unwrap_or(theme.spacing.xs))
            })
            .child(children),
    );

    if let Some(trail) = trailing {
        bar = bar.child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(theme.spacing.sm)
                        .flex_shrink(0.0)
                })
                .child(trail),
        );
    }

    bar
}

/// Accessible composite action toolbar (`role="group"`, `roving_focus_group = true`) supporting
/// horizontal and vertical orientations, wrapping, compact density, and theme surface variants.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Toolbar(
    #[prop(default = Orientation::Horizontal)] orientation: Prop<Orientation>,
    #[prop(default)] variant: Prop<ToolbarVariant>,
    #[prop(default = false)] compact: Prop<bool>,
    #[prop(default = false)] wrap: Prop<bool>,
    #[prop(default)] gap: OptProp<f32>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let orientation = orientation.into_copy();
    let variant = variant.into_copy();
    let compact = compact.into_copy();
    let wrap = wrap.into_copy();
    let gap = gap.into_copy();
    let nv_style = nv_style.into_copy();

    let data_mod = crate::components::html_tables::html_data_attrs_mod(|| {
        vec![("role".to_owned(), "toolbar".to_owned())]
    });

    Node::new()
        .test_id(test_id)
        .with(data_mod)
        .with(with)
        .with(InteractionProps::new().roving_focus_group(true))
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(accessibility_label)
                .orientation(move || {
                    Some(match orientation.get() {
                        Orientation::Horizontal => AriaOrientation::Horizontal,
                        Orientation::Vertical => AriaOrientation::Vertical,
                    })
                }),
        )
        .style(move || {
            let theme = use_theme();
            let is_compact = compact.get();
            let pad_x = if is_compact {
                theme.spacing.xs
            } else {
                theme.spacing.sm
            };
            let pad_y = if is_compact {
                theme.spacing.xs * 0.5
            } else {
                theme.spacing.xs
            };
            let default_gap = if is_compact {
                theme.spacing.xs * 0.5
            } else {
                theme.spacing.xs
            };
            let (bg, border_w, border_c) = match variant.get() {
                ToolbarVariant::Surface => (theme.surface.base, 1.0, theme.border.subtle),
                ToolbarVariant::Subtle => (theme.surface.subtle, 1.0, theme.border.subtle),
                ToolbarVariant::Transparent => {
                    (ColorRgba::TRANSPARENT, 0.0, ColorRgba::TRANSPARENT)
                }
            };
            let mut sb = TypedStyle::new()
                .flex_direction(match orientation.get() {
                    Orientation::Horizontal => FlexDirection::Row,
                    Orientation::Vertical => FlexDirection::Column,
                })
                .align_items(FlexAlign::Center)
                .padding_xy(pad_x, pad_y)
                .gap(gap.get().unwrap_or(default_gap))
                .surface(TypedSurfaceStyle {
                    background: bg,
                    border_width: border_w,
                    border_color: border_c,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                });
            if wrap.get() {
                sb = sb.flex_wrap(FlexWrap::Wrap);
            }
            sb.merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}

/// Semantic cluster of related actions inside a [`Toolbar`].
#[component]
pub fn ToolbarGroup(
    #[prop(default = Orientation::Horizontal)] orientation: Prop<Orientation>,
    #[prop(default)] gap: OptProp<f32>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let orientation = orientation.into_copy();
    let gap = gap.into_copy();
    let nv_style = nv_style.into_copy();

    Node::new()
        .test_id(test_id)
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(accessibility_label),
        )
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_direction(match orientation.get() {
                    Orientation::Horizontal => FlexDirection::Row,
                    Orientation::Vertical => FlexDirection::Column,
                })
                .align_items(FlexAlign::Center)
                .gap(gap.get().unwrap_or(theme.spacing.xs))
                .merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}
