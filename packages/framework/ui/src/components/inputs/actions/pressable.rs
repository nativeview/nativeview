//! Public unstyled native [`Pressable`] primitive (`nv.pressable`) and shared press-activation
//! helpers reused by [`super::NativeButton`], [`super::Button`], and [`super::IconButton`].

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_button::{ButtonRole, PressableValue};
#[cfg(feature = "haptics")]
use nativeview_haptics::PressHaptic;
use nativeview_reactive::{untrack, Callback, CopyProp};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    component, table_value, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop,
    TypedEventModifier, View,
};

use super::types::{matches_activation_keys, PressAction, PressActivationKeys, PressHapticProp};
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
fn needs_web_key_handler(role: AriaRole, mode: PressActivationKeys) -> bool {
    match mode {
        PressActivationKeys::None => false,
        PressActivationKeys::SpaceOnly => true,
        PressActivationKeys::EnterAndSpace => {
            !matches!(role, AriaRole::Button | AriaRole::Switch)
        }
    }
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
/// use nativeview_style::{StyleSpec, TypedStyle};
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
    #[prop(default = false)] keep_focus_on_press: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(default = PressActivationKeys::EnterAndSpace)] activation_keys: Prop<PressActivationKeys>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option)] action: Option<PressAction>,
    #[prop(default)] haptic: OptProp<PressHapticProp>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_hint: OptTextProp,
    #[prop(default)] aria_has_popup: OptProp<AriaHasPopup>,
    #[prop(default)] aria_checked: OptProp<AriaTriState>,
    #[prop(default)] aria_selected: OptProp<AriaTriState>,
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
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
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
    let keep_focus_on_press = keep_focus_on_press.into_copy();
    let tab_index = tab_index.into_copy();
    let activation_keys = activation_keys.into_copy();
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

    #[cfg(feature = "haptics")]
    let haptic_copy = haptic.into_copy();
    #[cfg(feature = "haptics")]
    let reactive_haptic = haptic_copy.is_reactive();
    #[cfg(feature = "haptics")]
    if !reactive_haptic
        && let Some(h) = haptic_copy.get()
    {
        mods.push(nativeview_haptics::press_haptic_modifier(h));
    }
    #[cfg(not(feature = "haptics"))]
    let _ = haptic;

    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let has_handler = on_press.is_some() || action_invoke.is_some();

    let mut inter_props = InteractionProps::new()
        .disabled(disabled)
        .focusable(focusable)
        .tab_index(move || tab_index.get());
    if keep_focus_on_press.is_reactive() || keep_focus_on_press.get() {
        inter_props = inter_props.keep_focus_on_press(keep_focus_on_press);
    }

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot(data_slot)
        .class(class)
        .aria(
            AriaProps::new()
                .role(move || Some(aria_role.get()))
                .label(accessibility_label)
                .hint(accessibility_hint)
                .has_popup(aria_has_popup)
                .checked(aria_checked)
                .selected(aria_selected)
                .expanded(aria_expanded)
                .pressed(aria_pressed)
                .controls(aria_controls)
                .described_by(merged_desc),
        )
        // Only `disabled` marks `Interaction::disabled` (native HTML `disabled`); `loading`
        // preserves keyboard/screen-reader focus with `aria-busy` + `aria-disabled` while Rust
        // blocks activation. Pass explicit `tab_index` straight through so `<button>` never emits
        // redundant `tabindex="0"` and non-native roles receive `tabindex="0"` via `focusable`.
        .with(inter_props);

    if nv_style.is_reactive() || nv_style.get().is_some() || tip_ctx.is_some() {
        node = node.style(move || {
            let base = nv_style.get().unwrap_or_default();
            apply_tooltip_disabled_pointer_events(base, blocked.get(), tip_ctx)
        });
    }

    node = node.with(mods);

    #[cfg(feature = "haptics")]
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

    // Apply caller `with` modifiers after built-in tables and haptics so callers can override
    // haptics or attach unified `KeyDown` handlers (when `activation_keys` is `None`).
    node = node.with(with);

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
            let mut list = ModifierList::new();
            list.push(press_mod);
            if nativeview_style::PlatformKind::runtime().is_web() {
                // Native `<button>` synthesizes `click` on Enter/Space, so skip `KeyDown` when
                // `activation_keys == EnterAndSpace` and `aria_role` is `Button | Switch`; keep
                // `KeyDown` for `SpaceOnly` (paired with Web's `preventDefault` on Space/Enter for
                // `<button role="checkbox|radio">`) and for non-button roles rendering as `<div>`.
                let needs_key_fallback = aria_role.is_reactive()
                    || activation_keys.is_reactive()
                    || needs_web_key_handler(aria_role.get(), activation_keys.get());
                if needs_key_fallback {
                    list.push(TypedEventModifier::<Interaction> {
                        event: InteractionEvent::KeyDown,
                        listener: Rc::new(move |cx| {
                            let role = untrack(|| aria_role.get());
                            let mode = untrack(|| activation_keys.get());
                            if !needs_web_key_handler(role, mode) || untrack(|| blocked.get()) {
                                return;
                            }
                            let ev = cx.event();
                            if matches_activation_keys(ev, mode) {
                                cx.stop_propagation();
                                fire_press(on_press, action_invoke);
                            } else if mode == PressActivationKeys::SpaceOnly
                                && matches!(role, AriaRole::Button | AriaRole::Switch)
                                && !ev.is_composing()
                                && !ev.meta()
                                && !ev.ctrl()
                                && !ev.alt()
                                && ev.key() == "Enter"
                            {
                                // Suppress browser `<button>` click synthesis on `Enter` without
                                // firing `on_press` (`should_prevent_default_consumed_button_key`).
                                cx.stop_propagation();
                            }
                        }),
                    });
                }
            } else {
                let needs_key = activation_keys.is_reactive()
                    || activation_keys.get() != PressActivationKeys::None;
                if needs_key {
                    list.push(TypedEventModifier::<Interaction> {
                        event: InteractionEvent::KeyDown,
                        listener: Rc::new(move |cx| {
                            if !untrack(|| blocked.get())
                                && matches_activation_keys(
                                    cx.event(),
                                    untrack(|| activation_keys.get()),
                                )
                            {
                                cx.stop_propagation();
                                fire_press(on_press, action_invoke);
                            }
                        }),
                    });
                }
            }
            list
        });
    }

    node.child(children)
}
