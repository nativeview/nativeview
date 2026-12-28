//! Unstyled compound Switch primitive (`switch::{Root, Thumb}`).
//!
//! Emits WAI-ARIA `switch`, `aria-checked="true|false"`, `Enter`/`Space` keyboard activation,
//! and `data-slot="switch-*"` with zero visual opinions.

use nativeview_reactive::{Callback, provide_context, try_use_context, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_view::{
    AnyView, ControlledSignal, ModifierList, OptProp, OptTextProp, Prop, View, component,
    use_controlled_signal,
};

use crate::pressable::{PressActivationKeys, Pressable};

#[derive(Clone)]
struct SwitchContext {
    checked: ControlledSignal<bool>,
}

/// Returns whether the enclosing [`Root`] switch is currently checked.
#[inline]
pub fn use_switch_checked() -> bool {
    try_use_context::<SwitchContext>().is_some_and(|c| c.checked.get())
}

/// Interactive switch root managing controlled or uncontrolled boolean checked state.
#[component]
pub fn Root(
    #[prop(default)] checked: OptProp<bool>,
    #[prop(default = false)] default_checked: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_checked_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let checked_sig = use_controlled_signal(checked, default_checked, on_checked_change);
    provide_context(SwitchContext {
        checked: checked_sig.clone(),
    });

    let aria_checked = OptProp::Derived(Box::new({
        let s = checked_sig.clone();
        move || {
            Some(if s.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        }
    }));

    let on_press = Callback::new(move |()| {
        let cur = untrack(|| checked_sig.get());
        checked_sig.set(!cur);
    });

    Pressable::builder()
        .disabled(disabled)
        .role(AriaRole::Switch)
        .activation_keys(PressActivationKeys::EnterAndSpace)
        .on_press(on_press)
        .id(id)
        .test_id(test_id)
        .data_slot("switch-root")
        .accessibility_label(accessibility_label)
        .aria_checked(aria_checked)
        .aria_describedby(aria_describedby)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Unstyled switch thumb element (`data-slot="switch-thumb"`).
#[component]
pub fn Thumb(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    super::styled_slot_node("switch-thumb", class, nv_style, with)
}
