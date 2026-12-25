//! Bounded gauge displaying `value` within `[min, max]` as a circular ring or linear bar
//! (`nv.gauge`).

use std::borrow::Cow;

use nativeview_abi::ColorRgba;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, table_value, AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, View,
};

use crate::components::primitives::GaugeStyle;
use crate::parts::{GaugeValue, Rgba};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, GaugeRecipe, GaugeRecipeProps, GaugeSlots,
};

/// Bounded gauge displaying `value` within `[min, max]` as a circular ring or linear bar
/// (`nv.gauge`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Gauge(
    value: Prop<f32>,
    #[prop(default = 0.0)] min: Prop<f32>,
    #[prop(default = 1.0)] max: Prop<f32>,
    #[prop(default)] style: Prop<GaugeStyle>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] value_text: OptTextProp,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: GaugeSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let value_copy = value.into_copy();
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let style_copy = style.into_copy();
    let label_copy = label.into_copy();
    let value_text_copy = value_text.into_copy();
    let tint_copy = tint.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let GaugeSlots { root: slot_root } = slots;

    let row_prop = Prop::Derived(Box::new(move || GaugeValue {
        value: value_copy.get(),
        min: min_copy.get(),
        max: max_copy.get(),
        style: style_copy.get(),
        label: label_copy.get().map(Cow::into_owned).unwrap_or_default(),
        value_text: value_text_copy
            .get()
            .map(Cow::into_owned)
            .unwrap_or_default(),
        tint: tint_copy.get().map(Rgba::from),
    }));

    LeafNode::new()
        .test_id(test_id)
        .data_slot("gauge")
        .aria(
            AriaProps::new()
                .role(AriaRole::Meter)
                .label(OptTextProp::Derived(Box::new(move || label_copy.get()))),
        )
        .with(table_value::<GaugeValue, _>(row_prop))
        .class(move || {
            let props = GaugeRecipeProps {
                circular: style_copy.get().is_circular(),
            };
            let resolved = match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_gauge(&props)),
                None => GaugeRecipe.resolve_slots(&props),
            };
            merge_slot_and_class(resolved.root, slot_root.clone(), class_copy.get())
        })
        .style_opt(nv_style)
        .with(with)
}
