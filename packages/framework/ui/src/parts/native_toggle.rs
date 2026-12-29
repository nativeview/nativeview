//! Shared zero-child OS-native toggle leaf builder unifying [`crate::NativeCheckbox`]
//! (`nv.checkbox`) and [`crate::NativeSwitch`] (`nv.toggle`) form binding, ARIA projection,
//! tooltip integration, haptics, and keyboard/press dispatch.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, CopyProp, untrack};
use nativeview_store::{TableValue, ValidatedEvent};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    AriaProps, LeafNode, ModifierList, OptTextProp, Prop, TypedEventModifier,
    table_value,
};

use crate::components::inputs::field_text::OptText;

/// Builds a zero-child OS-native toggle [`LeafNode`] carrying `V` (`CheckboxValue` or
/// `ToggleValue`) with form binding, ARIA projection, tooltip integration, haptics, and
/// keyboard/press dispatch.
#[allow(clippy::too_many_arguments)]
pub fn build_native_toggle_leaf<V>(
    row_prop: Prop<V>,
    role: AriaRole,
    checked_tri: impl Fn() -> Option<AriaTriState> + 'static,
    is_checked_bool: CopyProp<bool>,
    next_toggled: impl Fn() -> bool + Copy + 'static,
    is_toggle_key: fn(&ValidatedEvent<'_>) -> bool,
    disabled: CopyProp<bool>,
    label_copy: OptText,
    focusable: CopyProp<bool>,
    tab_index: CopyProp<Option<i16>>,
    name: Option<String>,
    value_copy: OptText,
    on_change: Option<Callback<bool>>,
    action: Option<crate::ToggleAction>,
    id: OptTextProp,
    aria_desc: OptText,
    a11y_copy: OptText,
    test_id: OptTextProp,
    nv_style: CopyProp<Option<TypedStyle>>,
    with: ModifierList,
) -> LeafNode
where
    V: TableValue + Clone + PartialEq + 'static,
{
    let tip_ctx = crate::components::tooltip::use_tooltip_trigger();
    let tip_target_id =
        crate::components::tooltip::TooltipTriggerContext::resolve_target_id(&id, &test_id);

    let mut mods = ModifierList::new();
    mods.push(table_value::<V, _>(row_prop));

    let action_invoke = if let Some(act) = action {
        let (act_mod, invoke) = act.into_parts();
        mods.push(act_mod);
        invoke
    } else {
        None
    };

    if let Some(field_name) = name {
        crate::parts::use_form_checked_value(
            field_name.clone(),
            is_checked_bool,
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
                if next_toggled() {
                    nativeview_haptics::PressHaptic::ToggleOn
                } else {
                    nativeview_haptics::PressHaptic::ToggleOff
                }
            }),
        )));
    }
    mods.extend_list(with);

    let a11y_label = OptTextProp::Derived(Box::new(move || {
        a11y_copy.get().or_else(|| label_copy.get())
    }));
    let merged_desc = OptTextProp::Derived(Box::new(move || {
        crate::components::tooltip::merge_aria_describedby(
            aria_desc.get().map(Cow::into_owned),
            tip_ctx,
        )
        .map(Cow::Owned)
    }));

    let mut node = LeafNode::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(role)
                .label(a11y_label)
                .checked(checked_tri)
                .described_by(merged_desc),
        )
        .with(
            crate::components::interactive::InteractionProps::new()
                .disabled(disabled)
                .focusable(focusable)
                .tab_index(move || tab_index.get()),
        );

    if nv_style.is_reactive() || nv_style.get().is_some() || tip_ctx.is_some() {
        node = node.style(move || {
            let base = nv_style.get().unwrap_or_default();
            crate::components::tooltip::apply_tooltip_disabled_pointer_events(
                base,
                disabled.get(),
                tip_ctx,
            )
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
                let next = untrack(next_toggled);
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
