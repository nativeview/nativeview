//! Accessible form controls: `Input`, `Checkbox`, and `Switch`.

#[cfg(any(feature = "checkbox", feature = "toggle"))]
use std::rc::Rc;
#[cfg(feature = "toggle")]
use std::borrow::Cow;

#[cfg(feature = "toggle")]
use nativeview_abi::ColorRgba;
#[cfg(all(feature = "toggle", feature = "haptics"))]
use nativeview_haptics::PressHaptic;
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use nativeview_reactive::{untrack, Callback, CopyProp};
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use nativeview_tables::tables::{AriaRole, AriaTriState};
#[cfg(feature = "toggle")]
use nativeview_view::table_value;
#[cfg(feature = "checkbox")]
use nativeview_view::Text;
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use nativeview_view::{
    component, AnyView, ModifierFn, ModifierList, Node, OptProp, OptTextProp, Prop, View,
};

#[cfg(any(feature = "checkbox", feature = "toggle"))]
use crate::presentation::PresentationPolicy;
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use crate::components::actions::{PressActivationKeys, Pressable, ToggleAction};
#[cfg(feature = "checkbox")]
use crate::components::native_checkbox::NativeCheckbox;
#[cfg(feature = "toggle")]
use crate::components::native_switch::NativeSwitch;
#[cfg(feature = "toggle")]
use crate::components::actions::PressHapticProp;
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use crate::components::form_view::CheckedFormField;
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use crate::components::inputs::field_text::{field_base_id, field_root, FieldText};
#[cfg(feature = "text-input")]
pub use crate::components::inputs::input::Input;
#[cfg(feature = "checkbox")]
use crate::recipes::{CheckboxRecipe, CheckboxRecipeProps, CheckboxSlots};
#[cfg(feature = "toggle")]
use crate::recipes::{SwitchRecipe, SwitchRecipeProps, SwitchSlots};
#[cfg(any(feature = "checkbox", feature = "toggle"))]
use crate::recipes::{merge_slot_and_class, try_use_recipe_theme};

#[cfg(feature = "checkbox")]
pub use nativeview_checkbox::CheckboxState;

/// Accessible tri-state checkbox (`CheckboxState`, `aria-checked="true"|"false"|"mixed"`,
/// `Space`-only toggle, draft-safe `FormHiddenField`, and `TooltipTriggerContext` integration)
/// built on [`Pressable`].
#[cfg(feature = "checkbox")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Checkbox(
    #[prop(default)] checked: Prop<CheckboxState>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(default)] value: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(optional, strip_option)] action: Option<ToggleAction>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: CheckboxSlots,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let checked = checked.into_copy();
    let disabled = disabled.into_copy();
    let label_copy = label.into_copy();
    let value = value.into_copy();
    let id = id.into_copy();
    let aria_describedby = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let test_id = test_id.into_copy();
    let class = class.into_copy();
    let presentation = presentation.into_copy();
    let nv_style = nv_style.into_copy();

    let recipe_theme = try_use_recipe_theme();
    let resolve_cb_slots = move || {
        let state = checked.get();
        let props = CheckboxRecipeProps {
            checked: matches!(state, CheckboxState::Checked),
            indeterminate: matches!(state, CheckboxState::Indeterminate),
            disabled: disabled.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_checkbox(&props)),
            None => CheckboxRecipe.resolve_slots(&props),
        }
    };

    let native = {
        let name = name.clone();
        let action = action.clone();
        let with = with.clone();
        let slots = slots.clone();
        move || {
            let field = FieldText::new(&field_base_id("nv-checkbox", id, test_id), label_copy, a11y_copy);
            let mut mods = with.call();
            mods.push(field.labelled_by_aria());
            let mut leaf = NativeCheckbox::builder()
                .checked(checked)
                .disabled(disabled)
                .label(label_copy)
                .value(value)
                .id(id)
                .aria_describedby(aria_describedby)
                .accessibility_label(a11y_copy)
                .test_id(test_id)
                .with(mods);
            if let Some(n) = name.clone() {
                leaf = leaf.name(n);
            }
            if let Some(cb) = on_change {
                leaf = leaf.on_change(cb);
            }
            if let Some(act) = action.clone() {
                leaf = leaf.action(act);
            }
            let toggle = toggle_on_label_press(
                disabled,
                move || untrack(|| checked.get()).toggled_bool(),
                on_change,
                action.clone(),
            );
            let CheckboxSlots { root: slot_root, label: slot_label, .. } = slots.clone();
            // The leaf, then its label, which toggles it like an HTML `<label>`.
            field_root(
                "checkbox-root",
                move || merge_slot_and_class(resolve_cb_slots().root, slot_root.clone(), class.get()),
                nv_style,
            )
            .child(leaf.build())
            .child(field.label_view(
                "checkbox-label",
                move || resolve_cb_slots().label.merge(slot_label.clone()),
                Some(toggle),
            ))
        }
    };

    let drawn = move || {
        let slots = slots.clone();
        let name = name.clone();
        let action = action.clone();
        let with = with.call();
        let CheckboxSlots {
            root: slot_root,
            box_el: slot_box,
            indicator: slot_indicator,
            label: slot_label,
        } = slots;
        let field = FieldText::new(&field_base_id("nv-checkbox", id, test_id), label_copy, a11y_copy);

        let mut mods = ModifierList::new();
        let action_invoke = if let Some(act) = action {
            let (act_mod, invoke) = act.into_parts();
            mods.push(act_mod);
            invoke
        } else {
            None
        };
        mods.push(field.labelled_by_aria());
        mods.extend_list(with);

        let has_toggle_handler = on_change.is_some() || action_invoke.is_some();

        let checkbox_box = Node::new()
            .data_slot("checkbox-box")
            .class(move || resolve_cb_slots().box_el.merge(slot_box.clone()))
            .child(
                Text(move || match checked.get() {
                    CheckboxState::Indeterminate => "\u{2212}",
                    CheckboxState::Checked => "\u{2713}",
                    CheckboxState::Unchecked => "",
                })
                .data_slot("checkbox-indicator")
                .class(move || resolve_cb_slots().indicator.merge(slot_indicator.clone())),
            );

        let label_view = field.label_view(
            "checkbox-label",
            move || resolve_cb_slots().label.merge(slot_label.clone()),
            None,
        );

        let hidden_field = name.map(|field_name| {
            let mut cf = CheckedFormField::builder()
                .name(field_name)
                .checked(move || checked.get().is_checked())
                .value(value);
            if let Some(cb) = on_change {
                cf = cf.on_change(cb);
            }
            if let Some(cb) = action_invoke {
                cf = cf.action_invoke(cb);
            }
            cf.build()
        });

        let root_class = Prop::Derived(Box::new(move || {
            merge_slot_and_class(resolve_cb_slots().root, slot_root.clone(), class.get())
        }));

        let mut pressable = Pressable::builder()
            .id(id)
            .test_id(test_id)
            .data_slot("checkbox-root")
            .class(root_class)
            .aria_role(AriaRole::Checkbox)
            .aria_checked(OptProp::Derived(Box::new(move || {
                Some(match checked.get() {
                    CheckboxState::Unchecked => AriaTriState::False,
                    CheckboxState::Checked => AriaTriState::True,
                    CheckboxState::Indeterminate => AriaTriState::Mixed,
                })
            })))
            .activation_keys(PressActivationKeys::SpaceOnly)
            .disabled(disabled)
            .accessibility_label(field.name())
            .aria_describedby(aria_describedby)
            .nv_style(nv_style)
            .with(mods)
            .children((checkbox_box, label_view, hidden_field));

        if has_toggle_handler {
            pressable = pressable.on_press(move |()| {
                if untrack(|| disabled.get()) {
                    return;
                }
                let next = untrack(|| checked.get()).toggled_bool();
                if let Some(handler) = on_change {
                    let _ = handler.try_call(next);
                }
                if let Some(act) = action_invoke {
                    let _ = act.try_call(next);
                }
            });
        }

        AnyView::new(pressable.build())
    };

    AnyView::new(crate::presentation::leaf_presentation::<nativeview_checkbox::Checkbox, _, _>(
        presentation,
        native,
        drawn,
    ))
}

/// Accessible toggle switch (`accessibilityRole="switch"`, `aria-checked`, `Space`/`Enter` toggle)
/// built on [`Pressable`], emitting the standalone `nv.toggle` table alongside fallback track/thumb
/// children.
#[cfg(feature = "toggle")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Switch(
    #[prop(default = false)] checked: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(optional, strip_option)] action: Option<ToggleAction>,
    #[prop(default)] haptic: OptProp<PressHapticProp>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: SwitchSlots,
    #[prop(default)] presentation: OptProp<PresentationPolicy>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
) -> impl View {
    let checked = checked.into_copy();
    let disabled = disabled.into_copy();
    let label_copy = label.into_copy();
    #[cfg(feature = "haptics")]
    let haptic_copy = haptic.into_copy();
    #[cfg(not(feature = "haptics"))]
    let _ = haptic;
    let tint = tint.into_copy();
    let id = id.into_copy();
    let aria_describedby = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let test_id = test_id.into_copy();
    let class = class.into_copy();
    let presentation = presentation.into_copy();
    let nv_style = nv_style.into_copy();

    let recipe_theme = try_use_recipe_theme();
    let resolve_sw_slots = move || {
        let props = SwitchRecipeProps {
            checked: checked.get(),
            disabled: disabled.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_switch(&props)),
            None => SwitchRecipe.resolve_slots(&props),
        }
    };

    let native = {
        let name = name.clone();
        let action = action.clone();
        let with = with.clone();
        let slots = slots.clone();
        move || {
            let field = FieldText::new(&field_base_id("nv-switch", id, test_id), label_copy, a11y_copy);
            let mut mods = with.call();
            mods.push(field.labelled_by_aria());
            let mut leaf = NativeSwitch::builder()
                .checked(checked)
                .disabled(disabled)
                .label(label_copy)
                .tint(tint)
                .id(id)
                .aria_describedby(aria_describedby)
                .accessibility_label(a11y_copy)
                .test_id(test_id)
                .with(mods);
            if let Some(n) = name.clone() {
                leaf = leaf.name(n);
            }
            if let Some(cb) = on_change {
                leaf = leaf.on_change(cb);
            }
            if let Some(act) = action.clone() {
                leaf = leaf.action(act);
            }
            let toggle = toggle_on_label_press(
                disabled,
                move || !untrack(|| checked.get()),
                on_change,
                action.clone(),
            );
            let SwitchSlots { root: slot_root, label: slot_label, .. } = slots.clone();
            // The leaf, then its label, which toggles it like an HTML `<label>`.
            field_root(
                "switch-root",
                move || merge_slot_and_class(resolve_sw_slots().root, slot_root.clone(), class.get()),
                nv_style,
            )
            .child(leaf.build())
            .child(field.label_view(
                "switch-label",
                move || resolve_sw_slots().label.merge(slot_label.clone()),
                Some(toggle),
            ))
        }
    };

    let drawn = move || {
        let slots = slots.clone();
        let name = name.clone();
        let action = action.clone();
        let with = with.call();
        let SwitchSlots {
            root: slot_root,
            track: slot_track,
            thumb: slot_thumb,
            label: slot_label,
        } = slots;
        let field = FieldText::new(&field_base_id("nv-switch", id, test_id), label_copy, a11y_copy);

        let mut mods = ModifierList::new();
        let toggle_row = Prop::Derived(Box::new(move || nativeview_toggle::ToggleValue {
            checked: checked.get(),
            disabled: disabled.get(),
            label: label_copy.get().map(Cow::into_owned).unwrap_or_default(),
            tint: tint.get().map(nativeview_store::Rgba::from),
        }));
        mods.push(table_value::<nativeview_toggle::ToggleValue, _>(toggle_row));

        let action_invoke = if let Some(act) = action {
            let (act_mod, invoke) = act.into_parts();
            mods.push(act_mod);
            invoke
        } else {
            None
        };

        let has_toggle_handler = on_change.is_some() || action_invoke.is_some();
        mods.push(field.labelled_by_aria());
        mods.extend_list(with);

        let track_view = Node::new()
            .data_slot("switch-track")
            .class(move || resolve_sw_slots().track.merge(slot_track.clone()))
            .style(move || {
                if checked.get()
                    && let Some(tint_val) = tint.get()
                {
                    TypedStyle::new().bg(tint_val).border_color(tint_val)
                } else {
                    TypedStyle::new()
                }
            })
            .child(
                Node::new()
                    .data_slot("switch-thumb")
                    .class(move || resolve_sw_slots().thumb.merge(slot_thumb.clone())),
            );

        let label_view = field.label_view(
            "switch-label",
            move || resolve_sw_slots().label.merge(slot_label.clone()),
            None,
        );

        let hidden_field = name.map(|field_name| {
            let mut cf = CheckedFormField::builder()
                .name(field_name)
                .checked(checked);
            if let Some(cb) = on_change {
                cf = cf.on_change(cb);
            }
            if let Some(cb) = action_invoke {
                cf = cf.action_invoke(cb);
            }
            cf.build()
        });

        let root_class = Prop::Derived(Box::new(move || {
            merge_slot_and_class(resolve_sw_slots().root, slot_root.clone(), class.get())
        }));

        // Keep track first child, label second, hidden field last.
        let mut pressable = Pressable::builder()
            .id(id)
            .test_id(test_id)
            .data_slot("switch-root")
            .class(root_class)
            .aria_role(AriaRole::Switch)
            .aria_checked(OptProp::Derived(Box::new(move || {
                Some(if checked.get() {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                })
            })))
            .activation_keys(PressActivationKeys::EnterAndSpace)
            .disabled(disabled)
            .accessibility_label(field.name())
            .aria_describedby(aria_describedby)
            .nv_style(nv_style)
            .with(mods)
            .children((track_view, label_view, hidden_field));

        if has_toggle_handler {
            #[cfg(feature = "haptics")]
            {
                // C1 declarative toggle haptics (`ToggleOn` / `ToggleOff` by next state) unless the caller
                // passes an explicit `haptic` prop (which stays sticky across toggles).
                pressable = pressable.haptic(OptProp::Derived(Box::new(move || {
                    haptic_copy.get().or_else(|| {
                        Some(if checked.get() {
                            PressHaptic::ToggleOff
                        } else {
                            PressHaptic::ToggleOn
                        })
                    })
                })));
            }
            pressable = pressable.on_press(move |()| {
                if untrack(|| disabled.get()) {
                    return;
                }
                let next = !untrack(|| checked.get());
                if let Some(handler) = on_change {
                    let _ = handler.try_call(next);
                }
                if let Some(act) = action_invoke {
                    let _ = act.try_call(next);
                }
            });
        } else {
            #[cfg(feature = "haptics")]
            if haptic_copy.is_reactive() || haptic_copy.get().is_some() {
                pressable = pressable.haptic(OptProp::Derived(Box::new(move || haptic_copy.get())));
            }
        }

        AnyView::new(pressable.build())
    };

    AnyView::new(crate::presentation::leaf_presentation::<nativeview_toggle::Toggle, _, _>(
        presentation,
        native,
        drawn,
    ))
}

/// The callback a checkable control's visible label fires on press: toggles it to `next()`
/// through `on_change` and `action`, like pressing the control itself.
#[cfg(any(feature = "checkbox", feature = "toggle"))]
fn toggle_on_label_press(
    disabled: CopyProp<bool>,
    next: impl Fn() -> bool + 'static,
    on_change: Option<Callback<bool>>,
    action: Option<ToggleAction>,
) -> Rc<dyn Fn()> {
    Rc::new(move || {
        if untrack(|| disabled.get()) {
            return;
        }
        let next = next();
        if let Some(handler) = on_change {
            let _ = handler.try_call(next);
        }
        if let Some(act) = &action {
            act.call(next);
        }
    })
}
