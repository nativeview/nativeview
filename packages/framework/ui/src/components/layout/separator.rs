//! Accessible divider rule (`accessibilityRole="separator"`).

use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

use crate::focus::Orientation;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, SeparatorRecipe, SeparatorRecipeProps,
    SeparatorSlots,
};

/// Accessible divider rule (`accessibilityRole="separator"`).
#[component]
pub fn Separator(
    #[prop(default)] orientation: Prop<Orientation>,
    #[prop(default)] margin: OptProp<f32>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SeparatorSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let orientation = orientation.into_copy();
    let margin = margin.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let SeparatorSlots { root: slot_root } = slots;

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("separator")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Separator))
        .class(move || {
            let props = SeparatorRecipeProps {
                vertical: orientation.get() == Orientation::Vertical,
            };
            let resolved = match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_separator(&props)),
                None => SeparatorRecipe.resolve_slots(&props),
            };
            merge_slot_and_class(resolved.root, slot_root.clone(), class_copy.get())
        });
    if margin.is_reactive()
        || nv_style.is_reactive()
        || margin.get().is_some()
        || nv_style.get().is_some()
    {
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
