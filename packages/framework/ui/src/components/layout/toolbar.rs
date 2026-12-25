//! Accessible composite action toolbar ([`Toolbar`], [`ToolbarGroup`], [`ToolbarVariant`]).

use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaOrientation, AriaRole};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::focus::Orientation;
use crate::parts::{glass_continuous_mod, html_data_attrs_mod, InteractionProps};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, ToolbarRecipe, ToolbarRecipeProps, ToolbarSlots,
};
use crate::theme::use_theme;

pub use crate::parts::ToolbarVariant;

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

    let data_mod = html_data_attrs_mod(|| vec![("role".to_owned(), "toolbar".to_owned())]);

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
    mods.push(glass_continuous_mod(move || {
        effective_variant() == ToolbarVariant::Glass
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
