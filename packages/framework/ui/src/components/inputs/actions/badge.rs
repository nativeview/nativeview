//! Compact semantic pill, frosted glass, or quiet hairline [`Badge`].

use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View,
    component,
};

use crate::components::actions::BadgeVariant;
use crate::parts::glass_continuous_mod;
use crate::recipes::{
    BadgeRecipe, BadgeRecipeProps, BadgeSlots, merge_slot_and_class, try_use_recipe_theme,
};

/// Compact semantic pill, translucent glass, or quiet hairline badge (`Neutral`, `Accent`,
/// `Success`, `Warning`, `Danger`, `Hairline`, `Glass`, with optional `subtle` hairline
/// presentation and optional `leading` indicator/icon view).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Badge(
    label: TextProp,
    #[prop(default)] variant: Prop<BadgeVariant>,
    #[prop(default = false)] subtle: Prop<bool>,
    #[prop(optional, strip_option)] leading: Option<AnyView>,
    #[prop(default = AriaRole::Status)] role: AriaRole,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: BadgeSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let needs_glass = variant.is_reactive() || variant.get() == BadgeVariant::Glass;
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

    let mut mods = ModifierList::new();
    if needs_glass {
        mods.push(glass_continuous_mod(move || {
            variant.get() == BadgeVariant::Glass
        }));
    }
    mods.extend_list(with);

    let mut root = Node::new()
        .test_id(test_id)
        .data_slot("badge-root")
        .with(mods)
        .aria(AriaProps::new().role(role).label(accessibility_label))
        .class(root_class)
        .style_opt(nv_style);

    if let Some(leading) = leading {
        root = root.child(leading);
    }

    root.child(Text(label).data_slot("badge-label").class(label_class))
}
