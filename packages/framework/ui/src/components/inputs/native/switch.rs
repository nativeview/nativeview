//! Public [`NativeSwitch`] primitive emitting a zero-child [`LeafNode`] carrying `nv.toggle`.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{Callback, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
pub use nativeview_toggle::ToggleValue;
use nativeview_view::{
    AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop, TypedEventModifier, View,
    component, table_value,
};

use crate::components::actions::ToggleAction;
use crate::components::interactive::InteractionProps;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};
use crate::parts::use_form_checked_value;

#[inline]
fn is_toggle_key(ev: &nativeview_abi::ValidatedEvent<'_>) -> bool {
    !ev.repeat()
        && !ev.is_composing()
        && !ev.meta()
        && !ev.ctrl()
        && !ev.alt()
        && !ev.shift()
        && matches!(ev.key(), " " | "Space" | "Enter")
}

/// Native OS switch primitive emitting a child-free [`LeafNode`] carrying `nv.toggle`.
///
/// Native hosts mount their real OS switch widget (Web renders `<input type="checkbox" role="switch">`,
/// Skia renders via `ToggleSkiaSystem`). Caller-supplied `nv_style` is forwarded directly onto the
/// node without imposing shadow track/thumb children.
///
/// # Examples
///
/// ```
/// use nativeview_ui::NativeSwitch;
/// use nativeview_view::{view, IntoAnyView};
///
/// let _sw = view! {
///     NativeSwitch(checked: true, label: "Airplane Mode")
/// };
/// ```
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeSwitch(
    #[prop(default = false)] checked: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] name: Option<String>,
    #[prop(default)] value: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(optional, strip_option)] action: Option<ToggleAction>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let tip_target_id =
        crate::components::tooltip::TooltipTriggerContext::resolve_target_id(&id, &test_id);
    let checked = checked.into_copy();
    let disabled = disabled.into_copy();
    let label_copy = label.into_copy();
    let tint = tint.into_copy();
    let focusable = focusable.into_copy();
    let tab_index = tab_index.into_copy();
    let value_copy = value.into_copy();
    let aria_desc = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let mut mods = ModifierList::new();
    let toggle_row = Prop::Derived(Box::new(move || ToggleValue {
        checked: checked.get(),
        disabled: disabled.get(),
        label: label_copy.get().map(Cow::into_owned).unwrap_or_default(),
        tint: tint.get().map(nativeview_store::Rgba::from),
    }));
    mods.push(table_value::<ToggleValue, _>(toggle_row));

    let action_invoke = if let Some(act) = action {
        let (act_mod, invoke) = act.into_parts();
        mods.push(act_mod);
        invoke
    } else {
        None
    };

    if let Some(field_name) = name {
        use_form_checked_value(
            field_name.clone(),
            checked,
            disabled,
            value_copy,
            move |restored| {
                if let Some(handler) = on_change {
                    let _ = handler.try_call(restored);
                }
                if let Some(invoke) = action_invoke {
                    let _ = invoke.try_call(restored);
                }
            },
        );
        if let Some(focus) = crate::parts::form_focus_target(Some(&field_name)) {
            mods.push(focus);
        }
        let form_mods = crate::parts::html_invoker_mod(
            OptTextProp::default(),
            OptTextProp::Static(Some(Cow::Owned(field_name))),
            OptTextProp::Derived(Box::new(move || value_copy.get())),
            OptTextProp::default(),
            OptTextProp::default(),
            OptTextProp::default(),
            OptTextProp::default(),
        );
        mods.extend_list(form_mods);
    }

    let has_toggle_handler = on_change.is_some() || action_invoke.is_some();
    #[cfg(feature = "haptics")]
    if has_toggle_handler {
        mods.push(nativeview_haptics::press_haptic_modifier(Prop::Derived(
            Box::new(move || {
                if checked.get() {
                    nativeview_haptics::PressHaptic::ToggleOff
                } else {
                    nativeview_haptics::PressHaptic::ToggleOn
                }
            }),
        )));
    }
    mods.extend_list(with);

    let a11y_label = OptTextProp::Derived(Box::new(move || {
        a11y_copy.get().or_else(|| label_copy.get())
    }));
    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let mut node = LeafNode::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Switch)
                .label(a11y_label)
                .checked(move || {
                    Some(if checked.get() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                })
                .described_by(merged_desc),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled)
                .focusable(focusable)
                .tab_index(move || tab_index.get()),
        );

    if nv_style.is_reactive() || nv_style.get().is_some() || tip_ctx.is_some() {
        node = node.style(move || {
            let base = nv_style.get().unwrap_or_default();
            apply_tooltip_disabled_pointer_events(base, disabled.get(), tip_ctx)
        });
    }

    node = node.with(mods);

    if let Some(tip) = tip_ctx {
        node = node
            .on_blur(move |_| {
                let _ = tip.on_blur.try_call(());
            })
            .when(
                move || !disabled.get(),
                move || {
                    let target = tip_target_id.clone();
                    TypedEventModifier::<Interaction> {
                        event: InteractionEvent::Focus,
                        listener: Rc::new(move |_| {
                            let _ = tip.on_focus_target.try_call(target.clone());
                        }),
                    }
                },
            );
    }

    if has_toggle_handler {
        let toggle_active = Prop::Derived(Box::new(move || !disabled.get()));
        node = node.when(toggle_active, move || {
            let fire = move || {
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
            };
            let press_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener: Rc::new(move |_| fire()),
            };
            // On `wasm32`, `should_prevent_default_widget_key` calls `preventDefault()` on Space
            // for `role="switch"` when a `KeyDown` listener is attached (preventing a duplicate
            // synthetic checkbox click), and Enter does not synthesize clicks on `<input type="checkbox">`,
            // so handling both keys here fires exactly once across Web and native hosts.
            let key_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |cx| {
                    if is_toggle_key(cx.event()) {
                        cx.stop_propagation();
                        fire();
                    }
                }),
            };
            (press_mod, key_mod)
        });
    }

    node
}
