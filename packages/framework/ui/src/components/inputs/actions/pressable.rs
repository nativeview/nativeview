//! Public unstyled native [`Pressable`] primitive (`nv.pressable`) composing
//! [`nativeview_primitives::Pressable`] with `nativeview-ui`'s tooltip trigger context,
//! HTML invoker attributes, and declarative [`PressAction`] support.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_button::ButtonRole;
use nativeview_primitives::{ActivationLock, ControlCursorPolicy};
use nativeview_reactive::{Callback, CopyProp, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaHasPopup, AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    AnyView, ModifierList, OptProp, OptTextProp, Prop, TypedEventModifier, View, WhenModifier,
    component,
};

use crate::components::actions::PressAction;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};
use crate::parts::{PressActivationKeys, PressHapticProp};

/// Fires both `on_press` and an optional [`PressAction`] callback in order.
#[inline]
pub fn fire_press(on_press: Option<Callback<()>>, action_invoke: Option<Callback<()>>) {
    if let Some(handler) = on_press {
        let _ = handler.try_call(());
    }
    if let Some(act) = action_invoke {
        let _ = act.try_call(());
    }
}

/// Resolves an explicit [`ButtonRole`] or HTML `button_type` string into a [`ButtonRole`].
#[inline]
pub fn resolve_button_role(explicit: Option<ButtonRole>, button_type: Option<&str>) -> ButtonRole {
    explicit
        .or_else(|| button_type.and_then(ButtonRole::parse))
        .unwrap_or(ButtonRole::Button)
}

/// Unstyled interactive pressable primitive (`nv.pressable`).
///
/// Composes [`nativeview_primitives::Pressable`] with `nativeview-ui` tooltip trigger wiring,
/// HTML invoker command/popover attributes, and declarative [`PressAction`] modifiers.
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
    #[prop(default = false)] busy: Prop<bool>,
    #[prop(optional, strip_option)] activation_lock: Option<ActivationLock>,
    #[prop(default)] cursor_policy: OptProp<ControlCursorPolicy>,
    #[prop(default = false)] disabled_shake: Prop<bool>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default = false)] keep_focus_on_press: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(default = PressActivationKeys::EnterAndSpace)] activation_keys: Prop<
        PressActivationKeys,
    >,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_press_start: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_disabled_press: Option<Callback<()>>,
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
    let busy = busy.into_copy();
    let nv_style = nv_style.into_copy();
    let aria_desc = aria_describedby.into_copy();
    let button_type_copy = button_type.into_copy();
    let blocked = CopyProp::from_derived(move || {
        disabled.get()
            || loading.get()
            || busy.get()
            || activation_lock.is_some_and(|l| l.is_busy())
    });

    let mut mods = ModifierList::new();
    // Resolve `button_type` solely into `Pressable::role` (single source of `type="..."`) so
    // `HtmlFormControl` never writes a conflicting button type.
    mods.extend_list(crate::parts::html_invoker_mod(
        OptTextProp::default(),
        name,
        value,
        command,
        commandfor,
        popovertarget,
        popovertargetaction,
    ));

    let action_invoke = if let Some(act) = action {
        let (act_mod, invoke) = act.into_parts();
        mods.push(act_mod);
        invoke
    } else {
        None
    };

    // Caller `with` modifiers come after invoker/action modifiers.
    mods.extend_list(with);

    if let Some(tip) = tip_ctx {
        let focus_target_id = untrack(|| id.get())
            .or_else(|| untrack(|| test_id.get()))
            .map(Cow::into_owned);
        mods.push(TypedEventModifier::<Interaction> {
            event: InteractionEvent::Blur,
            listener: Rc::new(move |_| {
                let _ = tip.on_blur.try_call(());
            }),
        });
        mods.push(WhenModifier::new(
            move || !blocked.get(),
            move || {
                let target = focus_target_id.clone();
                TypedEventModifier::<Interaction> {
                    event: InteractionEvent::Focus,
                    listener: Rc::new(move |_| {
                        let _ = tip.on_focus_target.try_call(target.clone());
                    }),
                }
            },
        ));
    }

    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let resolved_style =
        if nv_style.is_reactive() || untrack(|| nv_style.get().is_some()) || tip_ctx.is_some() {
            OptProp::Derived(Box::new(move || {
                let base = nv_style.get().unwrap_or_default();
                Some(apply_tooltip_disabled_pointer_events(
                    base,
                    blocked.get(),
                    tip_ctx,
                ))
            }))
        } else {
            OptProp::Static(None)
        };

    let role_opt = if aria_role.is_reactive() {
        OptProp::Derived(Box::new(move || Some(aria_role.get())))
    } else {
        OptProp::Static(Some(untrack(|| aria_role.get())))
    };
    let button_role_opt = if role.is_reactive() || button_type_copy.is_reactive() {
        OptProp::Derived(Box::new(move || {
            Some(resolve_button_role(
                role.get(),
                button_type_copy.get().as_deref(),
            ))
        }))
    } else {
        OptProp::Static(Some(untrack(|| {
            resolve_button_role(role.get(), button_type_copy.get().as_deref())
        })))
    };

    let mut builder = nativeview_primitives::Pressable::builder()
        .disabled(disabled)
        .loading(loading)
        .busy(busy)
        .cursor_policy(cursor_policy)
        .disabled_shake(disabled_shake)
        .focusable(focusable)
        .keep_focus_on_press(keep_focus_on_press)
        .tab_index(tab_index)
        .role(role_opt)
        .button_role(button_role_opt)
        .activation_keys(activation_keys)
        .haptic(haptic)
        .id(id)
        .test_id(test_id)
        .data_slot(data_slot)
        .accessibility_label(accessibility_label)
        .accessibility_hint(accessibility_hint)
        .aria_expanded(aria_expanded)
        .aria_pressed(aria_pressed)
        .aria_checked(aria_checked)
        .aria_selected(aria_selected)
        .aria_haspopup(aria_has_popup)
        .aria_controls(aria_controls)
        .aria_describedby(merged_desc)
        .class(class)
        .nv_style(resolved_style)
        .with(mods)
        .children(children);

    if let Some(lock) = activation_lock {
        builder = builder.activation_lock(lock);
    }
    if let Some(cb) = on_press_start {
        builder = builder.on_press_start(cb);
    }
    if let Some(cb) = on_disabled_press {
        builder = builder.on_disabled_press(cb);
    }
    if on_press.is_some() || action_invoke.is_some() {
        builder = builder.on_press(Callback::new(move |()| {
            fire_press(on_press, action_invoke);
        }));
    }

    builder.build()
}
