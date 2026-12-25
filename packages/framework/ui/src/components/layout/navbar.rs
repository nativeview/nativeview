//! Accessible [`Navbar`] landmark layout chrome primitive built on `nativeview-view` and `Theme`
//! surface/spacing tokens.

use nativeview_abi::EdgeInsets;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop,
    TraitValueScope, View,
};

use crate::components::layout::safe_area::{use_safe_area_insets, SafeAreaEdges, SafeAreaInsets};
pub use crate::components::layout::toolbar::{Toolbar, ToolbarGroup, ToolbarVariant};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, NavbarRecipe, NavbarRecipeProps, NavbarSlots,
};
use crate::theme::use_theme;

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
