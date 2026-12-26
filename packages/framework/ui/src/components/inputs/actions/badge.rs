//! Compact semantic pill or quiet hairline [`Badge`].

use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View,
};

use crate::components::actions::BadgeVariant;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, BadgeRecipe, BadgeRecipeProps, BadgeSlots,
};

/// Compact semantic pill or quiet hairline badge (`Neutral`, `Accent`, `Success`, `Warning`,
/// `Danger`, `Hairline`, with optional `subtle` hairline presentation).
#[component]
pub fn Badge(
    label: TextProp,
    #[prop(default)] variant: Prop<BadgeVariant>,
    #[prop(default = false)] subtle: Prop<bool>,
    #[prop(default = AriaRole::Status)] role: AriaRole,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: BadgeSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let variant = variant.into_copy();
    let subtle = subtle.into_copy();
    let class = class.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let BadgeSlots {
        root: slot_root,
        label: slot_label,
    } = slots;

    let resolve_slots = move || {
        let props = BadgeRecipeProps {
            variant: variant.get(),
            subtle: subtle.get(),
            ..BadgeRecipeProps::default()
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_badge(&props)),
            None => BadgeRecipe.resolve_slots(&props),
        }
    };

    let root_class = Prop::Derived(Box::new(move || {
        let resolved = resolve_slots();
        merge_slot_and_class(resolved.root, slot_root.clone(), class.get())
    }));
    let label_class = Prop::Derived(Box::new(move || {
        let resolved = resolve_slots();
        resolved.label.merge(slot_label.clone())
    }));

    Node::new()
        .test_id(test_id)
        .data_slot("badge-root")
        .with(with)
        .aria(
            AriaProps::new()
                .role(role)
                .label(accessibility_label),
        )
        .class(root_class)
        .style_opt(nv_style)
        .child(Text(label).data_slot("badge-label").class(label_class))
}
