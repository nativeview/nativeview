//! Accessible [`Navbar`], [`Toolbar`], and [`ToolbarGroup`] layout chrome primitives built on
//! `nativeview-view` and `Theme` surface/spacing tokens.

use nativeview_abi::EdgeInsets;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaOrientation, AriaRole};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop,
    TraitValueScope, View,
};

use crate::components::interactive::InteractionProps;
use crate::components::layout::safe_area::{use_safe_area_insets, SafeAreaEdges, SafeAreaInsets};
use crate::focus::Orientation;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, NavbarRecipe, NavbarRecipeProps, NavbarSlots,
    ToolbarRecipe, ToolbarRecipeProps, ToolbarSlots,
};
use crate::theme::use_theme;

/// Visual surface style for [`Toolbar`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolbarVariant {
    /// Raised/base bar surface with subtle border (default; automatically upgrades to Liquid Glass
    /// when `Theme::prefers_glass_chrome()` is `true`).
    #[default]
    Surface,
    /// Recessed subtle surface well for secondary/inline toolbars.
    Subtle,
    /// Chrome-free transparent container.
    Transparent,
    /// Translucent Liquid Glass bar (`nv.glass`) over backdrop content.
    Glass,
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
    #[prop(default = SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL)] safe_area: Prop<SafeAreaEdges>,
    #[prop(default)] height: OptProp<f32>,
    #[prop(default)] padding_x: OptProp<f32>,
    #[prop(default)] gap: OptProp<f32>,
    #[prop(optional, strip_option)] leading: Option<AnyView>,
    #[prop(optional, strip_option)] trailing: Option<AnyView>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: NavbarSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let bordered = bordered.into_copy();
    let elevated = elevated.into_copy();
    let safe_area = safe_area.into_copy();
    let height = height.into_copy();
    let padding_x = padding_x.into_copy();
    let gap = gap.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let NavbarSlots {
        root: slot_root,
        row: slot_row,
        leading: slot_leading,
        center: slot_center,
        trailing: slot_trailing,
    } = slots;
    let resolve_nav = move || {
        let props = NavbarRecipeProps {
            bordered: bordered.get(),
            elevated: elevated.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_navbar(&props)),
            None => NavbarRecipe.resolve_slots(&props),
        }
    };

    let mut row = Node::new()
        .data_slot("navbar-row")
        .class(move || resolve_nav().row.merge(slot_row.clone()))
        .style(move || {
            let mut sb = TypedStyle::new();
            if let Some(g) = gap.get() {
                sb = sb.gap(g);
            }
            sb
        });

    if let Some(lead) = leading {
        row = row.child(
            Node::new()
                .data_slot("navbar-leading")
                .class(move || resolve_nav().leading.merge(slot_leading.clone()))
                .child(lead),
        );
    }

    row = row.child(
        Node::new()
            .data_slot("navbar-center")
            .class(move || resolve_nav().center.merge(slot_center.clone()))
            .style(move || {
                let mut sb = TypedStyle::new();
                if let Some(g) = gap.get() {
                    sb = sb.gap(g);
                }
                sb
            })
            .child(children),
    );

    if let Some(trail) = trailing {
        row = row.child(
            Node::new()
                .data_slot("navbar-trailing")
                .class(move || resolve_nav().trailing.merge(slot_trailing.clone()))
                .child(trail),
        );
    }

    let scoped_row = TraitValueScope::<SafeAreaInsets, _>::new(
        move || use_safe_area_insets().consuming(safe_area.get()),
        row,
    );

    Node::new()
        .test_id(test_id)
        .data_slot("navbar")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Navigation)
                .label(accessibility_label),
        )
        .class(move || {
            merge_slot_and_class(resolve_nav().root, slot_root.clone(), class_copy.get())
        })
        .style(move || {
            let theme = use_theme();
            let h = height
                .get()
                .unwrap_or_else(|| theme.scaled_control_px(52.0));
            let safe = use_safe_area_insets().masked(safe_area.get());
            let mut sb = TypedStyle::new().min_height_px(h + safe.top + safe.bottom);
            if padding_x.get().is_some() || safe != SafeAreaInsets::ZERO {
                let px = padding_x.get().unwrap_or(theme.spacing.md);
                sb = sb.padding_insets(EdgeInsets::symmetric(theme.spacing.xs, px));
            }
            sb = sb.merge_opt(nv_style.get().as_ref());
            if safe != SafeAreaInsets::ZERO {
                sb = sb.add_padding_insets(safe.to_edge_insets());
            }
            sb
        })
        .child(scoped_row)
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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ToolbarSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let orientation = orientation.into_copy();
    let variant = variant.into_copy();
    let compact = compact.into_copy();
    let wrap = wrap.into_copy();
    let gap = gap.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ToolbarSlots { root: slot_root, .. } = slots;

    let data_mod = crate::components::html_tables::html_data_attrs_mod(|| {
        vec![("role".to_owned(), "toolbar".to_owned())]
    });

    let effective_variant = move || {
        let v = variant.get();
        if v == ToolbarVariant::Surface && use_theme().prefers_glass_chrome() {
            ToolbarVariant::Glass
        } else {
            v
        }
    };

    let mut mods = ModifierList::new();
    mods.push(data_mod);
    #[cfg(feature = "glass")]
    mods.push(nativeview_glass::glass_modifier(move || {
        (effective_variant() == ToolbarVariant::Glass)
            .then(|| nativeview_glass::GlassSpec::regular().continuous_corners(true))
    }));
    mods.extend_list(with);

    Node::new()
        .test_id(test_id)
        .data_slot("toolbar")
        .with(mods)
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
        .class(move || {
            let props = ToolbarRecipeProps {
                variant: effective_variant(),
                vertical: orientation.get() == Orientation::Vertical,
                compact: compact.get(),
                wrap: wrap.get(),
            };
            let resolved = match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_toolbar(&props)),
                None => ToolbarRecipe.resolve_slots(&props),
            };
            merge_slot_and_class(resolved.root, slot_root.clone(), class_copy.get())
        })
        .style(move || {
            let mut sb = TypedStyle::new();
            if let Some(g) = gap.get() {
                sb = sb.gap(g);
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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let orientation = orientation.into_copy();
    let gap = gap.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();

    Node::new()
        .test_id(test_id)
        .data_slot("toolbar-group")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(accessibility_label),
        )
        .class(move || {
            let props = ToolbarRecipeProps {
                vertical: orientation.get() == Orientation::Vertical,
                ..ToolbarRecipeProps::default()
            };
            let resolved = match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_toolbar(&props)),
                None => ToolbarRecipe.resolve_slots(&props),
            };
            resolved.group.merge(class_copy.get())
        })
        .style(move || {
            let mut sb = TypedStyle::new();
            if let Some(g) = gap.get() {
                sb = sb.gap(g);
            }
            sb.merge_opt(nv_style.get().as_ref())
        })
        .child(children)
}
