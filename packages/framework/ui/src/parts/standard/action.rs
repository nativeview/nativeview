//! One-shot actions that must never auto-repeat when Enter is held down.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_primitives::{is_activation_key, is_ime_composition_event};
use nativeview_reactive::{Callback, untrack};
use nativeview_style::StyleSpec;
use nativeview_tables::tables::Interaction;
use nativeview_view::{AnyView, ModifierList, OptTextProp, Prop, TypedEventModifier, View};

/// Builds an accessible button for one-shot actions that must never auto-repeat when `Enter` or
/// `Space` is held down or modified with `Shift`.
#[allow(clippy::too_many_arguments)]
pub fn action_button(
    test_id: String,
    slot: &'static str,
    label: OptTextProp,
    disabled: Prop<bool>,
    class: StyleSpec,
    mut modifiers: ModifierList,
    activate: impl Fn() + 'static,
    children: AnyView,
) -> impl View {
    let disabled = disabled.into_copy();
    let press = Callback::new(move |()| {
        if !untrack(|| disabled.get()) {
            activate();
        }
    });
    // Suppress the browser's synthesized click as well as native key repeats. A modifier
    // chord (including Shift+Enter) must never submit a second step.
    modifiers.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if !matches!(ev.key(), "Enter" | " " | "Space") || is_ime_composition_event(ev) {
                return;
            }
            let activate = !ev.shift() && is_activation_key(ev);
            cx.prevent_default();
            if activate {
                cx.stop_propagation();
                let _ = press.try_call(());
            }
        }),
    });
    #[cfg(feature = "button")]
    {
        crate::components::actions::Pressable::builder()
            .test_id(test_id)
            .data_slot(slot)
            .accessibility_label(label)
            .disabled(disabled)
            .activation_keys(crate::parts::PressActivationKeys::None)
            .class(class)
            .with(modifiers)
            .on_press(press)
            .children(children)
            .build()
    }
    #[cfg(not(feature = "button"))]
    {
        use nativeview_tables::tables::AriaRole;
        use nativeview_view::{AriaProps, Node};
        Node::new()
            .test_id(test_id)
            .data_slot(slot)
            .aria(AriaProps::new().role(AriaRole::Button).label(label))
            .with(
                crate::parts::InteractionProps::new()
                    .disabled(disabled)
                    .focusable(move || !disabled.get())
                    .tab_index(move || if disabled.get() { -1i16 } else { 0i16 }),
            )
            .class(class)
            .with(modifiers)
            .on_press(move |_| {
                let _ = press.try_call(());
            })
            .child(children)
    }
}
