//! Square icon-only [`IconButton`] built on [`crate::Pressable`] and [`crate::IconButtonRecipe`].

use nativeview_reactive::Callback;
use nativeview_style::{tw, SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaTriState;
use nativeview_view::{
    component, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View,
};

use crate::components::actions::{ButtonSize, ButtonVariant, PressAction, Pressable};
use crate::parts::{busy_content_class, busy_indicator, glass_interactive_mod};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, IconButtonRecipe, IconButtonRecipeProps,
    IconButtonSlots,
};

/// Square icon-only button built on [`Pressable`] that **requires** `accessibility_label` for
/// screen-reader clarity.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn IconButton(
    accessibility_label: TextProp,
    #[prop(default)] icon: TextProp,
    #[prop(default = ButtonVariant::Ghost)] variant: Prop<ButtonVariant>,
    #[prop(default)] size: Prop<ButtonSize>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option)] action: Option<PressAction>,
    #[prop(default)] accessibility_hint: OptTextProp,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
    #[prop(default)] aria_pressed: OptProp<AriaTriState>,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] button_type: OptTextProp,
    #[prop(default)] name: OptTextProp,
    #[prop(default)] value: OptTextProp,
    #[prop(default)] command: OptTextProp,
    #[prop(default)] commandfor: OptTextProp,
    #[prop(default)] popovertarget: OptTextProp,
    #[prop(default)] popovertargetaction: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: IconButtonSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional)] children: Option<AnyView>,
) -> impl View {
    let variant = variant.into_copy();
    let size = size.into_copy();
    let loading = loading.into_copy();
    let disabled = disabled.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let IconButtonSlots {
        root: slot_root,
        icon: slot_icon,
        spinner: slot_spinner,
    } = slots;

    let resolve_slots = move || {
        let props = IconButtonRecipeProps {
            variant: variant.get(),
            size: size.get(),
            loading: loading.get(),
            disabled: disabled.get(),
            ..IconButtonRecipeProps::default()
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_icon_button(&props)),
            None => IconButtonRecipe.resolve_slots(&props),
        }
    };

    let btn_class = Prop::Derived(Box::new(move || {
        let resolved = resolve_slots();
        merge_slot_and_class(resolved.root, slot_root.clone(), class.get())
    }));
    let icon_class = move || {
        let resolved = resolve_slots();
        resolved.icon.merge(slot_icon.clone())
    };
    let spinner_class = move || {
        let resolved = resolve_slots();
        resolved.spinner.merge(slot_spinner.clone())
    };

    let a11y_label = accessibility_label.into_copy();
    let icon_copy = icon.into_copy();

    let content = match children {
        Some(child) => AnyView::new(
            Node::new()
                .data_slot("icon-button-icon")
                .class(move || {
                    busy_content_class(loading, tw!("flex flex-row items-center justify-center"))
                })
                .child(child),
        ),
        None => AnyView::new(
            Text(move || icon_copy.get())
                .data_slot("icon-button-icon")
                .class(move || busy_content_class(loading, icon_class())),
        ),
    };
    let body = AnyView::new((content, busy_indicator(loading, spinner_class)));

    // The caller's modifiers come last, so a glass of their own wins over the variant's.
    let mut mods = ModifierList::new();
    mods.push(glass_interactive_mod(move || {
        variant.get() == ButtonVariant::Glass
    }));
    mods.extend_list(with);

    let mut pressable = Pressable::builder()
        .id(id)
        .test_id(test_id)
        .data_slot("icon-button-root")
        .class(btn_class)
        .with(mods)
        .disabled(disabled)
        .loading(loading)
        .button_type(button_type)
        .name(name)
        .value(value)
        .command(command)
        .commandfor(commandfor)
        .popovertarget(popovertarget)
        .popovertargetaction(popovertargetaction)
        .accessibility_label(OptTextProp::Derived(Box::new(move || Some(a11y_label.get()))))
        .accessibility_hint(accessibility_hint)
        .aria_expanded(aria_expanded)
        .aria_pressed(aria_pressed)
        .aria_controls(aria_controls)
        .aria_describedby(aria_describedby)
        .nv_style(nv_style)
        .children(body);
    if let Some(cb) = on_press {
        pressable = pressable.on_press(cb);
    }
    if let Some(act) = action {
        pressable = pressable.action(act);
    }
    pressable.build()
}
