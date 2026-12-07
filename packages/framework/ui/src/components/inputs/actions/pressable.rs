//! Public unstyled native [`Pressable`] primitive (`nv.pressable`) and shared press-activation
//! helpers reused by [`super::NativeButton`], [`super::Button`], and [`super::IconButton`].

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_button::{ButtonRole, PressableValue};
use nativeview_haptics::PressHaptic;
use nativeview_reactive::{untrack, Callback, CopyProp};
use nativeview_store::ValidatedEvent;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    component, table_value, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop,
    TypedEventModifier, View,
};

use super::types::PressAction;
use crate::components::interactive::InteractionProps;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};

#[inline]
pub(crate) fn fire_press(on_press: Option<Callback<()>>, action_invoke: Option<Callback<()>>) {
    if let Some(handler) = on_press {
        let _ = handler.try_call(());
    }
    if let Some(act) = action_invoke {
        let _ = act.try_call(());
    }
}

#[inline]
pub(crate) fn is_activation_key(ev: &ValidatedEvent<'_>) -> bool {
    !ev.repeat()
        && !ev.is_composing()
        && !ev.meta()
        && !ev.ctrl()
        && !ev.alt()
        && matches!(ev.key(), "Enter" | " " | "Space")
}

#[inline]
pub(crate) fn resolve_button_role(
    explicit: Option<ButtonRole>,
    button_type: Option<&str>,
) -> ButtonRole {
    explicit
        .or_else(|| button_type.and_then(ButtonRole::parse))
        .unwrap_or(ButtonRole::Button)
}

/// Unstyled interactive pressable primitive (`nv.pressable`).
///
/// Uses native button semantics underneath (`<button data-nv-pressable="">` with a `@layer nv-base`
/// chrome reset on Web; native button accessibility, focusability, `Enter`/`Space` activation, and
/// `InteractionEvent::Press` on Skia/native hosts) while always rendering its children identically
/// across every platform. User `nv_style` rules always take precedence over any browser defaults.
///
/// # Examples
///
/// ```
/// use nativeview_style::TypedStyle;
/// use nativeview_ui::Pressable;
/// use nativeview_view::{view, IntoAnyView, Text};
///
/// let _p = view! {
///     Pressable(nv_style: TypedStyle::new().padding(8.0)) {
///         Text("Tap me")
///     }
/// };
/// ```
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Pressable(
    #[prop(default = AriaRole::Button)] aria_role: Prop<AriaRole>,
    #[prop(default)] role: OptProp<ButtonRole>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option)] action: Option<PressAction>,
    #[prop(default)] haptic: OptProp<PressHaptic>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_hint: OptTextProp,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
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
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let aria_role = aria_role.into_copy();
    let role = role.into_copy();
    let disabled = disabled.into_copy();
    let loading = loading.into_copy();
    let focusable = focusable.into_copy();
    let tab_index = tab_index.into_copy();
    let nv_style = nv_style.into_copy();
    let aria_desc = aria_describedby.into_copy();
    let button_type_copy = button_type.into_copy();
    let blocked = CopyProp::from_derived(move || disabled.get() || loading.get());

    let mut mods = ModifierList::new();
    let pressable_row = Prop::Derived(Box::new(move || PressableValue {
        role: resolve_button_role(role.get(), button_type_copy.get().as_deref()),
        disabled: disabled.get(),
        loading: loading.get(),
    }));
    mods.push(table_value::<PressableValue, _>(pressable_row));

    // Resolve `button_type` solely into `Pressable::role` (single source of `type="..."`) so
    // `HtmlFormControl` never writes a conflicting button type.
    let invoker_mods = crate::components::html_tables::html_invoker_mod(
        OptTextProp::default(),
        name,
        value,
        command,
        commandfor,
        popovertarget,
        popovertargetaction,
    );
    mods.extend_list(invoker_mods);

    let action_invoke = if let Some(act) = action {
        let (act_mod, invoke) = act.into_parts();
        mods.push(act_mod);
        invoke
    } else {
        None
    };

    let haptic_copy = haptic.into_copy();
    let reactive_haptic = haptic_copy.is_reactive();
    if !reactive_haptic
        && let Some(h) = haptic_copy.get()
    {
        mods.push(nativeview_haptics::press_haptic_modifier(h));
    }

    mods.extend_list(with);

    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let has_handler = on_press.is_some() || action_invoke.is_some();

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(move || Some(aria_role.get()))
                .label(accessibility_label)
                .hint(accessibility_hint)
                .expanded(aria_expanded)
                .controls(aria_controls)
                .described_by(merged_desc),
        )
        // Only `disabled` marks `Interaction::disabled` (native HTML `disabled`); `loading`
        // preserves keyboard/screen-reader focus with `aria-busy` + `aria-disabled` while Rust
        // blocks activation. Pass explicit `tab_index` straight through so `<button>` never emits
        // redundant `tabindex="0"` and non-native roles receive `tabindex="0"` via `focusable`.
        .with(
            InteractionProps::new()
                .disabled(disabled)
                .focusable(focusable)
                .tab_index(move || tab_index.get()),
        );

    if nv_style.is_reactive() || nv_style.get().is_some() || tip_ctx.is_some() {
        node = node.style(move || {
            let base = nv_style.get().unwrap_or_default();
            apply_tooltip_disabled_pointer_events(base, blocked.get(), tip_ctx)
        });
    }

    node = node.with(mods);

    if reactive_haptic {
        node = node.when(
            move || haptic_copy.get().is_some(),
            move || {
                nativeview_haptics::press_haptic_modifier(Prop::Derived(Box::new(move || {
                    haptic_copy.get().unwrap_or(PressHaptic::Selection)
                })))
            },
        );
    }

    if let Some(tip) = tip_ctx {
        node = node
            .on_blur(move |_| {
                let _ = tip.on_blur.try_call(());
            })
            .when(
                move || !blocked.get(),
                move || TypedEventModifier::<Interaction> {
                    event: InteractionEvent::Focus,
                    listener: Rc::new(move |_| {
                        let _ = tip.on_focus.try_call(());
                    }),
                },
            );
    }

    if has_handler {
        let press_active = Prop::Derived(Box::new(move || !blocked.get()));
        node = node.when(press_active, move || {
            let press_mod = TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener: Rc::new(move |_| {
                    if !untrack(|| blocked.get()) {
                        fire_press(on_press, action_invoke);
                    }
                }),
            };
            #[cfg(not(target_arch = "wasm32"))]
            {
                let key_mod = TypedEventModifier::<Interaction> {
                    event: InteractionEvent::KeyDown,
                    listener: Rc::new(move |cx| {
                        if !untrack(|| blocked.get()) && is_activation_key(cx.event()) {
                            cx.stop_propagation();
                            fire_press(on_press, action_invoke);
                        }
                    }),
                };
                (press_mod, key_mod)
            }
            #[cfg(target_arch = "wasm32")]
            {
                // Native `<button>` fires `click` on Enter/Space, so skip `KeyDown` when
                // `aria_role` is `AriaRole::Button`; keep the fallback for non-button roles that
                // render as `<div>` / `<a>` etc.
                let needs_key_fallback =
                    aria_role.is_reactive() || aria_role.get() != AriaRole::Button;
                let mut list = ModifierList::new();
                list.push(press_mod);
                if needs_key_fallback {
                    list.push(TypedEventModifier::<Interaction> {
                        event: InteractionEvent::KeyDown,
                        listener: Rc::new(move |cx| {
                            if untrack(|| aria_role.get()) != AriaRole::Button
                                && !untrack(|| blocked.get())
                                && is_activation_key(cx.event())
                            {
                                cx.stop_propagation();
                                fire_press(on_press, action_invoke);
                            }
                        }),
                    });
                }
                list
            }
        });
    }

    node.child(children)
}
