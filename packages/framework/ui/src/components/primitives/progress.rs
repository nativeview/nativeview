//! Determinate, indeterminate, or timer-interval progress indicator (`nv.progress`).

use nativeview_abi::ColorRgba;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, table_value, AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, View,
};

use crate::parts::{ProgressValue, Rgba};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, ProgressRecipe, ProgressRecipeProps, ProgressSlots,
};

/// Determinate, indeterminate, or timer-interval progress indicator (`nv.progress`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Progress(
    #[prop(default = 0.0)] value: Prop<f32>,
    #[prop(default = 1.0)] total: Prop<f32>,
    #[prop(default = false)] indeterminate: Prop<bool>,
    #[prop(default = false)] counts_down: Prop<bool>,
    #[prop(default = 0)] timer_start_s: Prop<i64>,
    #[prop(default = 0)] timer_end_s: Prop<i64>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ProgressSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let value_copy = value.into_copy();
    let total_copy = total.into_copy();
    let indeterminate_copy = indeterminate.into_copy();
    let counts_down_copy = counts_down.into_copy();
    let start_copy = timer_start_s.into_copy();
    let end_copy = timer_end_s.into_copy();
    let tint_copy = tint.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ProgressSlots { root: slot_root } = slots;

    let row_prop = Prop::Derived(Box::new(move || ProgressValue {
        value: value_copy.get(),
        total: total_copy.get(),
        indeterminate: indeterminate_copy.get(),
        counts_down: counts_down_copy.get(),
        timer_start_s: start_copy.get(),
        timer_end_s: end_copy.get(),
        tint: tint_copy.get().map(Rgba::from),
    }));

    LeafNode::new()
        .test_id(test_id)
        .data_slot("progress")
        .aria(
            AriaProps::new()
                .role(AriaRole::ProgressBar)
                .label(accessibility_label),
        )
        .with(table_value::<ProgressValue, _>(row_prop))
        .class(move || {
            let props = ProgressRecipeProps {
                indeterminate: indeterminate_copy.get(),
            };
            let resolved = match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_progress(&props)),
                None => ProgressRecipe.resolve_slots(&props),
            };
            merge_slot_and_class(resolved.root, slot_root.clone(), class_copy.get())
        })
        .style_opt(nv_style)
        .with(with)
}

/// Alias for [`Progress`], matching `NativeButton` and `NativeSwitch` naming.
pub use Progress as NativeProgress;
