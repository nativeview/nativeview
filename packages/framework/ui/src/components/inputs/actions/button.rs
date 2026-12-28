//! Accessible styled [`Button`] built on [`crate::Pressable`].

use std::borrow::Cow;
use std::cell::Cell;

use nativeview_primitives::{ActivationLock, ControlCursorPolicy};
use nativeview_reactive::Callback;
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaTriState;
use nativeview_view::{
    AnyView, ModifierFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp,
    View, component,
};

use crate::components::actions::{ButtonSize, ButtonVariant, NativeButton, PressAction, Pressable};
use crate::parts::{busy_content_class, busy_indicator, glass_interactive_mod, native_button_leaf};
use crate::presentation::PresentationPolicy;
use crate::recipes::{
    ButtonRecipe, ButtonRecipeProps, ButtonSlots, merge_slot_and_class, try_use_recipe_theme,
};

/// Accessible styled button built on [`Pressable`] supporting 6 variants, 3 sizes, loading/disabled
/// guards, focus ring, declarative [`PressAction`] / `with: ModifierFn` composition, and
/// `Enter`/`Space` keyboard activation.
///
/// # Examples
///
/// ```
/// use nativeview_ui::{Button, ButtonSize, ButtonVariant};
/// use nativeview_view::{view, IntoAnyView};
///
/// let _btn = view! {
///     Button(variant: ButtonVariant::Primary, size: ButtonSize::Md) {
///         "Save changes"
///     }
/// };
/// ```
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Button(
    #[prop(default)] label: OptTextProp,
    #[prop(default)] variant: Prop<ButtonVariant>,
    #[prop(default)] size: Prop<ButtonSize>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = false)] busy: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option)] activation_lock: Option<ActivationLock>,
    #[prop(default)] cursor_policy: OptProp<ControlCursorPolicy>,
    #[prop(default = false)] disabled_shake: Prop<bool>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_press_start: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_disabled_press: Option<Callback<()>>,
    #[prop(optional, strip_option)] action: Option<PressAction>,
    #[prop(default)] accessibility_label: OptTextProp,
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
    #[prop(default)] slots: ButtonSlots,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
    #[prop(default = AnyView::empty())] children: AnyView,
) -> impl View {
    let label_copy = label.into_copy();
    let variant = variant.into_copy();
    let size = size.into_copy();
    let loading = loading.into_copy();
    let busy = busy.into_copy();
    let disabled = disabled.into_copy();
    let cursor_policy = cursor_policy.into_copy();
    let disabled_shake = disabled_shake.into_copy();
    let accessibility_label = accessibility_label.into_copy();
    let accessibility_hint = accessibility_hint.into_copy();
    let aria_expanded = aria_expanded.into_copy();
    let aria_pressed = aria_pressed.into_copy();
    let aria_controls = aria_controls.into_copy();
    let aria_describedby = aria_describedby.into_copy();
    let id = id.into_copy();
    let button_type = button_type.into_copy();
    let name = name.into_copy();
    let value = value.into_copy();
    let command = command.into_copy();
    let commandfor = commandfor.into_copy();
    let popovertarget = popovertarget.into_copy();
    let popovertargetaction = popovertargetaction.into_copy();
    let test_id = test_id.into_copy();
    let class = class.into_copy();
    let presentation = presentation.into_copy();
    let nv_style = nv_style.into_copy();
    let has_children = !children.is_empty();
    let children = Cell::new(Some(children));

    let is_busy = nativeview_reactive::CopyProp::from_derived(move || {
        loading.get() || busy.get() || activation_lock.is_some_and(|l| l.is_busy())
    });

    let native = {
        let action = action.clone();
        let with = with.clone();
        move || {
            let native_label = TextProp::Derived(Box::new(move || {
                label_copy.get().unwrap_or(Cow::Borrowed(""))
            }));
            let mods = with.call();
            let mut native = NativeButton::builder()
                .label(native_label)
                .variant(variant)
                .size(size)
                .disabled(disabled)
                .loading(is_busy)
                .accessibility_label(accessibility_label)
                .accessibility_hint(accessibility_hint)
                .aria_expanded(aria_expanded)
                .aria_controls(aria_controls)
                .aria_describedby(aria_describedby)
                .id(id)
                .button_type(button_type)
                .name(name)
                .value(value)
                .command(command)
                .commandfor(commandfor)
                .popovertarget(popovertarget)
                .popovertargetaction(popovertargetaction)
                .test_id(test_id)
                .nv_style(nv_style)
                .with(mods);
            if let Some(cb) = on_press {
                native = native.on_press(cb);
            }
            if let Some(act) = action.clone() {
                native = native.action(act);
            }
            native.build()
        }
    };

    let drawn = move || {
        let slots = slots.clone();
        let action = action.clone();
        // The caller's modifiers come last, so a glass of their own wins over the variant's.
        let mut mods = ModifierList::new();
        mods.push(glass_interactive_mod(move || {
            variant.get() == ButtonVariant::Glass
        }));
        mods.extend_list(with.call());
        // Only a childless button can switch modes, so rich children mount exactly once.
        let children = children.take().unwrap_or_else(AnyView::empty);
        let recipe_theme = try_use_recipe_theme();
        let ButtonSlots {
            root: slot_root,
            label: slot_label,
            spinner: slot_spinner,
            ..
        } = slots;

        let resolve_slots = move || {
            let props = ButtonRecipeProps {
                variant: variant.get(),
                size: size.get(),
                loading: is_busy.get(),
                disabled: disabled.get(),
                ..ButtonRecipeProps::default()
            };
            match recipe_theme {
                Some(sig) => sig.with(|rt| rt.resolve_button(&props)),
                None => ButtonRecipe.resolve_slots(&props),
            }
        };

        let root_class = Prop::Derived(Box::new(move || {
            let resolved = resolve_slots();
            merge_slot_and_class(resolved.root, slot_root.clone(), class.get())
        }));
        let label_class = Prop::Derived(Box::new(move || {
            let resolved = resolve_slots();
            busy_content_class(is_busy, resolved.label.merge(slot_label.clone()))
        }));
        let spinner_class = move || {
            let resolved = resolve_slots();
            resolved.spinner.merge(slot_spinner.clone())
        };

        let label_text = Show::new(
            move || label_copy.get().is_some(),
            move || Text(move || label_copy.get().unwrap_or(Cow::Borrowed(""))),
        );
        let label_node = Node::new()
            .data_slot("button-label")
            .class(label_class)
            .child(label_text)
            .child(children);

        let mut pressable = Pressable::builder()
            .id(id)
            .test_id(test_id)
            .data_slot("button-root")
            .class(root_class)
            .with(mods)
            .disabled(disabled)
            .loading(loading)
            .busy(busy)
            .cursor_policy(cursor_policy)
            .disabled_shake(disabled_shake)
            .button_type(button_type)
            .name(name)
            .value(value)
            .command(command)
            .commandfor(commandfor)
            .popovertarget(popovertarget)
            .popovertargetaction(popovertargetaction)
            .accessibility_label(accessibility_label)
            .accessibility_hint(accessibility_hint)
            .aria_expanded(aria_expanded)
            .aria_pressed(aria_pressed)
            .aria_controls(aria_controls)
            .aria_describedby(aria_describedby)
            .nv_style(nv_style)
            .children((label_node, busy_indicator(is_busy, spinner_class)));
        if let Some(lock) = activation_lock {
            pressable = pressable.activation_lock(lock);
        }
        if let Some(cb) = on_press {
            pressable = pressable.on_press(cb);
        }
        if let Some(cb) = on_press_start {
            pressable = pressable.on_press_start(cb);
        }
        if let Some(cb) = on_disabled_press {
            pressable = pressable.on_disabled_press(cb);
        }
        if let Some(act) = action {
            pressable = pressable.action(act);
        }
        AnyView::new(pressable.build())
    };

    if has_children {
        return drawn();
    }
    let native_leaf = native_button_leaf(presentation);
    // The OS button shows a text label: a button without one always draws itself.
    AnyView::new(
        Show::new(
            move || label_copy.with(Option::is_some) && native_leaf(),
            native,
        )
        .fallback(drawn),
    )
}
