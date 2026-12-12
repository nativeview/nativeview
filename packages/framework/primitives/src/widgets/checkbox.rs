//! Unstyled compound Checkbox primitive (`checkbox::{Root, Indicator, CheckboxState}`).
//!
//! Emits WAI-ARIA `checkbox`, `aria-checked="true|false|mixed"`, `Space`-only keyboard activation,
//! and `data-slot="checkbox-*"` with zero visual opinions.

use nativeview_checkbox::CheckboxState;
use nativeview_reactive::{provide_context, try_use_context, untrack, Callback};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_view::{
    component, use_controlled_signal, AnyView, ChildrenFn, ControlledSignal, ModifierList, Node,
    OptProp, OptTextProp, Prop, Show, View,
};

use crate::pressable::{PressActivationKeys, Pressable};

pub use nativeview_checkbox::CheckboxState as State;

#[derive(Clone)]
struct CheckboxContext {
    state: ControlledSignal<CheckboxState>,
}

/// Interactive checkbox root managing checked / unchecked / indeterminate state.
#[component]
pub fn Root(
    #[prop(default)] checked: OptProp<CheckboxState>,
    #[prop(default)] default_checked: CheckboxState,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_checked_change: Option<Callback<CheckboxState>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let state_sig = use_controlled_signal(checked, default_checked, on_checked_change);
    provide_context(CheckboxContext {
        state: state_sig.clone(),
    });

    let aria_checked = OptProp::Derived(Box::new({
        let s = state_sig.clone();
        move || {
            Some(match s.get() {
                CheckboxState::Unchecked => AriaTriState::False,
                CheckboxState::Checked => AriaTriState::True,
                CheckboxState::Indeterminate => AriaTriState::Mixed,
            })
        }
    }));

    let on_press = Callback::new(move |()| {
        let next = match untrack(|| state_sig.get()) {
            CheckboxState::Checked => CheckboxState::Unchecked,
            CheckboxState::Unchecked | CheckboxState::Indeterminate => CheckboxState::Checked,
        };
        state_sig.set(next);
    });

    Pressable::builder()
        .disabled(disabled)
        .role(AriaRole::Checkbox)
        .activation_keys(PressActivationKeys::SpaceOnly)
        .on_press(on_press)
        .id(id)
        .test_id(test_id)
        .data_slot("checkbox-root")
        .accessibility_label(accessibility_label)
        .aria_checked(aria_checked)
        .aria_describedby(aria_describedby)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children)
        .build()
}

/// Renders its children only when the enclosing [`Root`] checkbox is checked or indeterminate
/// (or always when `force_mount: true`).
#[component]
pub fn Indicator(
    #[prop(default = false)] force_mount: bool,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let ctx = try_use_context::<CheckboxContext>();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let visible = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            force_mount
                || ctx
                    .as_ref()
                    .is_some_and(|c| c.state.get() != CheckboxState::Unchecked)
        }
    }));
    Show::new(visible, move || {
        let mut node = Node::new()
            .data_slot("checkbox-indicator")
            .class(move || class_copy.get());
        if nv_style_copy.is_reactive() || untrack(|| nv_style_copy.get().is_some()) {
            node = node.style(move || nv_style_copy.get().unwrap_or_default());
        }
        node.child(children.call())
    })
}
