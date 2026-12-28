//! Accessible [`Spinner`] activity indicator (`role="status"`, reduced-motion fallback, and
//! theme-token tinting).

use std::borrow::Cow;

use nativeview_abi::ColorRgba;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{
    AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View,
    component,
};

use crate::parts::{ReducedMotion, SpinnerSize, use_trait};
use crate::recipes::{
    SpinnerRecipe, SpinnerRecipeProps, SpinnerSlots, merge_slot_and_class, try_use_recipe_theme,
};
use crate::theme::use_theme;

/// Accessible activity spinner (`role="status"`, `aria-live="polite"`) with automatic
/// [`ReducedMotion`] fallback (stops spinning and keeps a calm static indicator) and theme-token
/// tinting.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Spinner(
    #[prop(default)] size: Prop<SpinnerSize>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = "Loading")] label: TextProp,
    #[prop(default = false)] show_label: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SpinnerSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let size_copy = size.into_copy();
    let tint_copy = tint.into_copy();
    let label_copy = label.into_copy();
    let show_label_copy = show_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let SpinnerSlots {
        root: slot_root,
        ring: slot_ring,
        label: slot_label,
    } = slots;

    let resolve_slots = move || {
        let props = SpinnerRecipeProps {
            size: size_copy.get(),
            reduced_motion: use_trait::<ReducedMotion>(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_spinner(&props)),
            None => SpinnerRecipe.resolve_slots(&props),
        }
    };

    let ring = Node::new()
        .data_slot("spinner-ring")
        .aria(AriaProps::new().hidden(true))
        .class(move || resolve_slots().ring.merge(slot_ring.clone()))
        .style(move || {
            let theme = use_theme();
            let dim = theme.scaled_control_px(size_copy.get().base_px());
            let mut st = TypedStyle::new().min_width_px(dim).min_height_px(dim);
            if let Some(color) = tint_copy.get() {
                st = st.border_top_color(color);
                if use_trait::<ReducedMotion>() {
                    st = st.border_color(color);
                }
            }
            st
        });

    let effective_label = move || {
        let s = label_copy.get();
        if s.trim().is_empty() {
            Cow::Borrowed("Loading")
        } else {
            s
        }
    };

    let visible_label = Show::new(show_label_copy, move || {
        let slot_label = slot_label.clone();
        Text(effective_label)
            .data_slot("spinner-label")
            .aria(AriaProps::new().hidden(true))
            .class(move || resolve_slots().label.merge(slot_label.clone()))
    });

    Node::new()
        .test_id(test_id)
        .data_slot("spinner")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .live(AriaLive::Polite)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(effective_label())
                }))),
        )
        .class(move || {
            merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
        })
        .style_opt(nv_style_copy)
        .child(ring)
        .child(visible_label)
}
