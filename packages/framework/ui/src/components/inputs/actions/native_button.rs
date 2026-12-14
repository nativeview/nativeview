//! Public [`NativeButton`] primitive emitting a zero-child [`LeafNode`] carrying `nv.button`.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_button::{ButtonRole, ButtonSize, ButtonValue, ButtonVariant};
#[cfg(feature = "haptics")]
use nativeview_haptics::PressHaptic;
use nativeview_reactive::{untrack, Callback, CopyProp};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, Interaction};
use nativeview_view::{
    component, table_value, AriaProps, LeafNode, ModifierList, OptProp, OptTextProp, Prop,
    TextProp, TypedEventModifier, View,
};

use super::pressable::{fire_press, resolve_button_role};
use super::types::{is_activation_key, PressAction, PressHapticProp};
use crate::components::interactive::InteractionProps;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
};

/// Native OS button primitive emitting a child-free [`LeafNode`] carrying `nv.button`.
///
/// Native hosts mount their real OS button widget (Web renders `<button>`, Skia renders via
/// `ButtonSkiaSystem`). Any caller-supplied `nv_style` (`Visual` / `Typography` / `Layout`) is
/// forwarded directly onto the node so each native primitive displays whatever styles it natively
/// supports.
///
/// # Examples
///
/// ```
/// use nativeview_ui::{ButtonSize, ButtonVariant, NativeButton};
/// use nativeview_view::{view, IntoAnyView};
///
/// let _btn = view! {
///     NativeButton(label: "Save", variant: ButtonVariant::Primary, size: ButtonSize::Md)
/// };
/// ```
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeButton(
    label: TextProp,
    #[prop(default)] variant: Prop<ButtonVariant>,
    #[prop(default)] size: Prop<ButtonSize>,
    #[prop(default)] role: OptProp<ButtonRole>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default)] tint: OptProp<ColorRgba>,
    #[prop(default = true)] focusable: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    #[prop(optional, strip_option)] action: Option<PressAction>,
    #[prop(default)] haptic: OptProp<PressHapticProp>,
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
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let label_copy = label.into_copy();
    let variant = variant.into_copy();
    let size = size.into_copy();
    let role = role.into_copy();
    let disabled = disabled.into_copy();
    let loading = loading.into_copy();
    let tint = tint.into_copy();
    let focusable = focusable.into_copy();
    let tab_index = tab_index.into_copy();
    let nv_style = nv_style.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let aria_desc = aria_describedby.into_copy();
    let button_type_copy = button_type.into_copy();
    let blocked = CopyProp::from_derived(move || disabled.get() || loading.get());

    let mut mods = ModifierList::new();
    let button_row = Prop::Derived(Box::new(move || ButtonValue {
        label: label_copy.get().into_owned(),
        variant: variant.get(),
        size: size.get(),
        role: resolve_button_role(role.get(), button_type_copy.get().as_deref()),
        disabled: disabled.get(),
        loading: loading.get(),
        tint: tint.get().map(nativeview_store::Rgba::from),
    }));
    mods.push(table_value::<ButtonValue, _>(button_row));

    // Resolve `button_type` solely into `Button::role` so `HtmlFormControl` never writes a
    // conflicting `type="..."` attribute.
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

    mods.extend_list(with);

    let effective_a11y_label = OptTextProp::Derived(Box::new(move || {
        a11y_copy.get().or_else(|| {
            let text = label_copy.get();
            (!text.is_empty()).then_some(text)
        })
    }));
    let merged_desc = OptTextProp::Derived(Box::new(move || {
        merge_aria_describedby(aria_desc.get().map(Cow::into_owned), tip_ctx).map(Cow::Owned)
    }));

    let has_handler = on_press.is_some() || action_invoke.is_some();

    let mut node = LeafNode::new()
        .debug_id(id)
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(effective_a11y_label)
                .hint(accessibility_hint)
                .expanded(aria_expanded)
                .controls(aria_controls)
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
            if !nativeview_style::PlatformKind::runtime().is_web() {
                list.push(TypedEventModifier::<Interaction> {
                    event: InteractionEvent::KeyDown,
                    listener: Rc::new(move |cx| {
                        if !untrack(|| blocked.get()) && is_activation_key(cx.event()) {
                            cx.stop_propagation();
                            fire_press(on_press, action_invoke);
                        }
                    }),
                });
            }
            list
        });
    }

    node
}
