//! Form-bound checkable ([`CheckedFormField`]), hidden ([`HiddenInput`], [`FormHiddenField`]),
//! and submit ([`FormSubmitButton`]) controls for [`crate::components::inputs::form_view::Form`].

#[cfg(feature = "text-input")]
use std::borrow::Cow;

use nativeview_reactive::Callback;
#[cfg(feature = "button")]
use nativeview_reactive::try_use_context;
#[cfg(feature = "button")]
use nativeview_style::TypedStyle;
#[cfg(feature = "button")]
use nativeview_view::{AnyView, ModifierFn, OptProp};
use nativeview_view::{OptTextProp, Prop, View, component};
#[cfg(feature = "text-input")]
use nativeview_view::{Show, TextProp};

#[cfg(feature = "text-input")]
use super::bindings::use_form_value;
#[cfg(feature = "button")]
use crate::components::actions::{Button, ButtonSize, ButtonVariant};
#[cfg(feature = "button")]
use crate::components::inputs::form_view::{FormSubmitContext, dispatch_form_submit};
#[cfg(feature = "text-input")]
use crate::components::inputs::text::{InputKind, NativeTextInput};

/// Native checkable form field (checkbox, switch).
#[component]
pub fn CheckedFormField(
    #[prop(into)] name: String,
    checked: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] value: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] action_invoke: Option<Callback<bool>>,
) -> impl View {
    let checked = checked.into_copy();
    let disabled_copy = disabled.into_copy();
    let value_copy = value.into_copy();

    super::bindings::use_form_checked_value(
        name.clone(),
        checked,
        disabled_copy,
        value_copy,
        move |restored| {
            if let Some(handler) = on_change {
                let _ = handler.try_call(restored);
            } else if let Some(invoke) = action_invoke {
                let _ = invoke.try_call(restored);
            }
        },
    );

    #[cfg(feature = "text-input")]
    {
        Show::new(
            move || checked.get() && !disabled_copy.get(),
            move || {
                HiddenInput::builder()
                    .name(name.clone())
                    .value(TextProp::Derived(Box::new(move || {
                        value_copy.get().unwrap_or(Cow::Borrowed("on"))
                    })))
                    .build()
            },
        )
    }
    #[cfg(not(feature = "text-input"))]
    {
        let _ = (checked, disabled_copy, value_copy);
    }
}

/// Bare `<input type="hidden" name value>` for 0-JS HTML submissions.
#[cfg(feature = "text-input")]
#[component]
pub fn HiddenInput(#[prop(into)] name: String, value: TextProp) -> impl View {
    NativeTextInput::builder()
        .with(crate::parts::html_form_control_name_mod(
            OptTextProp::Static(Some(Cow::Owned(name))),
        ))
        .input_kind(InputKind::Hidden)
        .value(value)
        .build()
}

/// Hidden form parameter inside [`crate::components::inputs::form_view::Form`].
#[cfg(feature = "text-input")]
#[component]
pub fn FormHiddenField(#[prop(into)] name: String, value: TextProp) -> impl View {
    let value_copy = value.into_copy();
    use_form_value(
        Some(name.clone()),
        TextProp::Derived(Box::new(move || value_copy.get())),
        false,
        nativeview_reactive::CopyProp::from_static(false),
        |_| {},
    );
    HiddenInput::builder()
        .name(name)
        .value(TextProp::Derived(Box::new(move || value_copy.get())))
        .build()
}

/// Submit button inside [`crate::components::inputs::form_view::Form`] emitting `<button type="submit">` and
/// triggering [`crate::form_draft::FormController`] validation + submission on press, except on
/// Web builds with `web-html` where the enclosing `<form>`'s native `submit` event dispatches it.
#[cfg(feature = "button")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn FormSubmitButton(
    #[prop(default)] variant: Prop<ButtonVariant>,
    #[prop(default)] size: Prop<ButtonSize>,
    #[prop(default = false)] loading: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] name: OptTextProp,
    #[prop(default)] value: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default, into)] with: ModifierFn,
    children: AnyView,
) -> impl View {
    // Only a `web-html` `<form>` listens for the native submit event; every other host (including
    // Web runtimes built without `web-html`) must dispatch from the press itself.
    let form_dispatches =
        crate::parts::WEB_HTML_ENABLED && nativeview_style::PlatformKind::runtime().is_web();
    let ctx = (!form_dispatches)
        .then(try_use_context::<FormSubmitContext>)
        .flatten();

    Button::builder()
        .variant(variant)
        .size(size)
        .loading(loading)
        .disabled(disabled)
        .button_type("submit")
        .name(name)
        .value(value)
        .test_id(test_id)
        .nv_style(nv_style)
        .with(with)
        .on_press(move |()| {
            if let Some(c) = ctx {
                dispatch_form_submit(c);
            }
        })
        .children(children)
        .build()
}
