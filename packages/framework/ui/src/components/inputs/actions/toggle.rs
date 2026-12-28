//! Accessible [`Toggle`], [`ToggleGroup`], and [`ToggleGroupItem`] controls (`aria-pressed`),
//! composed directly over [`crate::Pressable`] and [`nativeview_primitives::choice_group`] for
//! single & multiple selection, roving keyboard focus, and RTL arrow mirroring.

use std::borrow::Cow;

use nativeview_primitives::choice_group::{
    ChoiceActivation, ChoiceRole, Item as ChoiceItem, MultiRoot as ChoiceMultiRoot,
    Root as ChoiceRoot, use_choice_item_selected,
};
use nativeview_reactive::{Callback, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_view::{
    AnyView, ModifierList, OptProp, OptTextProp, Prop, Show, Text, View, component,
    use_controlled_signal,
};

use crate::Pressable;
use crate::focus::Orientation;
use crate::parts::{ToggleGroupContext, ToggleSize, ToggleVariant};
use crate::recipes::{
    ToggleRecipe, ToggleRecipeProps, ToggleSlots, merge_slot_and_class, try_use_recipe_theme,
};

/// Standalone two-state pressable toggle button (`role="button"`, `aria-pressed="true"|"false"`).
///
/// Supports both controlled (`pressed` + `on_pressed_change`) and uncontrolled (`default_pressed`)
/// modes, keyboard activation (`Enter` / `Space`), and Forced Colors pressed border highlighting.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Toggle(
    #[prop(default)] pressed: OptProp<bool>,
    #[prop(default = false)] default_pressed: bool,
    #[prop(optional, strip_option, into)] on_pressed_change: Option<Callback<bool>>,
    #[prop(default)] variant: Prop<ToggleVariant>,
    #[prop(default)] size: Prop<ToggleSize>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ToggleSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default = AnyView::empty())] children: AnyView,
) -> impl View {
    let sig = use_controlled_signal(pressed, default_pressed, on_pressed_change);
    let variant_copy = variant.into_copy();
    let size_copy = size.into_copy();
    let disabled_copy = disabled.into_copy();
    let label_copy = label.into_copy();
    let class_copy = class.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ToggleSlots {
        root: slot_root,
        label: slot_label,
        ..
    } = slots;

    let resolve_slots = move || {
        let props = ToggleRecipeProps {
            variant: variant_copy.get(),
            size: size_copy.get(),
            pressed: sig.get(),
            disabled: disabled_copy.get(),
            vertical: false,
        };
        match recipe_theme {
            Some(rt_sig) => rt_sig.with(|rt| rt.resolve_toggle(&props)),
            None => ToggleRecipe.resolve_slots(&props),
        }
    };

    let label_node = Show::new(
        move || label_copy.get().is_some(),
        move || {
            let slot_label = slot_label.clone();
            Text(move || label_copy.get().unwrap_or(Cow::Borrowed("")))
                .data_slot("toggle-label")
                .class(move || resolve_slots().label.merge(slot_label.clone()))
        },
    );

    let extra = (!children.is_empty()).then_some(children);

    Pressable::builder()
        .id(id)
        .test_id(test_id)
        .data_slot("toggle")
        .aria_role(AriaRole::Button)
        .aria_pressed(OptProp::Derived(Box::new(move || {
            Some(if sig.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        })))
        .disabled(disabled_copy)
        .accessibility_label(accessibility_label)
        .aria_describedby(aria_describedby)
        .class(Prop::Derived(Box::new(move || {
            merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
        })))
        .nv_style(nv_style)
        .with(with)
        .on_press(move |()| {
            if !untrack(|| disabled_copy.get()) {
                let next = !untrack(|| sig.get());
                sig.set(next);
            }
        })
        .children(AnyView::new((label_node, extra)))
        .build()
}

/// Accessible single- or multi-select toggle group (`role="group"`) with roving keyboard focus,
/// `Home`/`End`, disabled skipping, and RTL horizontal arrow mirroring via
/// [`nativeview_primitives::choice_group`].
///
/// Set `multiple: false` (default) for single selection (`value` / `default_value` /
/// `on_value_change`, optional `required`), or `multiple: true` for multi-selection (`values` /
/// `default_values` / `on_values_change`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ToggleGroup(
    #[prop(default = false)] multiple: bool,
    #[prop(default)] value: OptProp<String>,
    #[prop(default, into)] default_value: String,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(default = false)] required: bool,
    #[prop(default)] values: OptProp<Vec<String>>,
    #[prop(default)] default_values: Vec<String>,
    #[prop(optional, strip_option, into)] on_values_change: Option<Callback<Vec<String>>>,
    #[prop(default)] variant: Prop<ToggleVariant>,
    #[prop(default)] size: Prop<ToggleSize>,
    #[prop(default)] orientation: Prop<Orientation>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = true)] loop_navigation: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ToggleSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let variant_copy = variant.into_copy();
    let size_copy = size.into_copy();
    let orientation_copy = orientation.into_copy();
    let disabled_copy = disabled.into_copy();
    let class_copy = class.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ToggleSlots {
        group: slot_group, ..
    } = slots;

    ToggleGroupContext::provide(variant_copy, size_copy);

    let resolve_slots = move || {
        let props = ToggleRecipeProps {
            variant: variant_copy.get(),
            size: size_copy.get(),
            pressed: false,
            disabled: disabled_copy.get(),
            vertical: orientation_copy.get() == Orientation::Vertical,
        };
        match recipe_theme {
            Some(rt_sig) => rt_sig.with(|rt| rt.resolve_toggle(&props)),
            None => ToggleRecipe.resolve_slots(&props),
        }
    };

    let group_class = Prop::Derived(Box::new(move || {
        merge_slot_and_class(resolve_slots().group, slot_group.clone(), class_copy.get())
    }));

    if multiple {
        let mut b = ChoiceMultiRoot::builder()
            .values(values)
            .default_values(default_values)
            .role(ChoiceRole::ToggleGroup)
            .orientation(orientation_copy)
            .direction(direction)
            .activation(ChoiceActivation::Manual)
            .loop_navigation(loop_navigation)
            .disabled(disabled_copy)
            .id(id)
            .accessibility_label(accessibility_label)
            .test_id(test_id)
            .data_slot("toggle-group")
            .class(group_class)
            .nv_style(nv_style)
            .with(with)
            .children(children);
        if let Some(cb) = on_values_change {
            b = b.on_values_change(cb);
        }
        AnyView::new(b.build())
    } else {
        let mut b = ChoiceRoot::builder()
            .value(value)
            .default_value(default_value)
            .required(required)
            .role(ChoiceRole::ToggleGroup)
            .orientation(orientation_copy)
            .direction(direction)
            .activation(ChoiceActivation::Manual)
            .loop_navigation(loop_navigation)
            .disabled(disabled_copy)
            .id(id)
            .accessibility_label(accessibility_label)
            .test_id(test_id)
            .data_slot("toggle-group")
            .class(group_class)
            .nv_style(nv_style)
            .with(with)
            .children(children);
        if let Some(cb) = on_value_change {
            b = b.on_value_change(cb);
        }
        AnyView::new(b.build())
    }
}

/// Toggleable item inside a [`ToggleGroup`] inheriting the group's `variant`, `size`, roving
/// focus order, RTL arrow navigation, and `aria-pressed` projection.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ToggleGroupItem(
    #[prop(into)] value: String,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ToggleSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default = AnyView::empty())] children: AnyView,
) -> impl View {
    let group_ctx = ToggleGroupContext::try_use();
    let disabled_copy = disabled.into_copy();
    let label_copy = label.into_copy();
    let class_copy = class.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ToggleSlots {
        root: slot_root,
        label: slot_label,
        ..
    } = slots;

    let item_val_root = value.clone();
    let item_val_label = value.clone();
    let resolve_for_pressed = move |pressed: bool| {
        let props = ToggleRecipeProps {
            variant: group_ctx.map_or(ToggleVariant::Default, |c| c.variant.get()),
            size: group_ctx.map_or(ToggleSize::Md, |c| c.size.get()),
            pressed,
            disabled: disabled_copy.get(),
            vertical: false,
        };
        match recipe_theme {
            Some(rt_sig) => rt_sig.with(|rt| rt.resolve_toggle(&props)),
            None => ToggleRecipe.resolve_slots(&props),
        }
    };

    let label_node = Show::new(
        move || label_copy.get().is_some(),
        move || {
            let slot_label = slot_label.clone();
            let val = item_val_label.clone();
            Text(move || label_copy.get().unwrap_or(Cow::Borrowed("")))
                .data_slot("toggle-group-item-label")
                .class(move || {
                    resolve_for_pressed(use_choice_item_selected(&val))
                        .label
                        .merge(slot_label.clone())
                })
        },
    );

    let extra = (!children.is_empty()).then_some(children);

    ChoiceItem::builder()
        .value(value)
        .disabled(disabled_copy)
        .id(id)
        .test_id(test_id)
        .data_slot("toggle-group-item")
        .accessibility_label(accessibility_label)
        .class(Prop::Derived(Box::new(move || {
            merge_slot_and_class(
                resolve_for_pressed(use_choice_item_selected(&item_val_root)).root,
                slot_root.clone(),
                class_copy.get(),
            )
        })))
        .nv_style(nv_style)
        .with(with)
        .children(AnyView::new((label_node, extra)))
        .build()
}
