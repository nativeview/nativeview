//! Progressive reusable [`Form`], [`FormField`], and [`FormSubmitButton`] components wrapping
//! [`crate::form::FormState`] and [`crate::form_draft::FormController`].
//!
//! - On Web without JS/WASM: emits semantic `<form method="post" action="...">` with native
//!   `<input name="...">` and `<button type="submit">` for zero-JS PRG (`303 See Other`) or
//!   Stage-2 `target="nv-sink"` (`204 No Content`) server actions.
//! - On live WASM and Native (Skia/Headless): validates fields in-app via [`FormController`],
//!   automatically saves/restores dirty drafts when `persist_key` is set, and clears saved drafts
//!   automatically upon verified submission.

use std::borrow::Cow;
use std::collections::BTreeMap;

use nativeview_reactive::{
    create_effect, provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal,
    StoredValue,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, TextAlign};
use nativeview_view::{
    component, AnyView, AriaProps, IntoTextProp, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, Text, TextProp, View,
};

use crate::components::actions::{Button, ButtonSize, ButtonVariant};
use crate::components::forms::Input;
use crate::components::inputs::text::{AutofillHint, InputKind, InputMode, NativeTextInput};
use crate::components::roles::error_text;
use crate::form_draft::FormController;
use crate::surface::{SurfaceStyleExt, TypedTextStyle};
use crate::theme::use_theme;

/// HTTP submission method emitted on `<form method="...">`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormSubmitMethod {
    /// HTTP `GET` query-parameter submission.
    Get,
    /// HTTP `POST` request-body submission.
    #[default]
    Post,
}

impl FormSubmitMethod {
    /// Returns the lowercase HTML `method` attribute value (`"get"` or `"post"`).
    #[inline]
    pub const fn as_html_method(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Post => "post",
        }
    }
}

/// Validated field snapshot delivered to [`Form`]'s `on_submit` handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormSubmitPayload {
    /// Deterministic map of submitted field names to values.
    pub values: BTreeMap<String, String>,
    /// Draft persistence key configured on the enclosing [`Form`], if any.
    pub persist_key: Option<String>,
}

#[derive(Clone, Copy)]
struct FormSubmitContext {
    controller: LocalSignal<LocalSignal<FormController>>,
    on_submit: StoredValue<Option<Callback<FormSubmitPayload>>>,
    clear_draft_on_submit: CopyProp<bool>,
}

/// Reads the enclosing [`Form`]'s active [`FormController`] signal when called inside `<Form>`,
/// staying synchronized if the parent swaps the `controller` prop.
pub fn use_form_context() -> Option<LocalSignal<FormController>> {
    try_use_context::<FormSubmitContext>().map(|ctx| ctx.controller.get())
}

fn dispatch_form_submit(ctx: FormSubmitContext) {
    let ctrl = ctx.controller.peek();
    let clear_draft = untrack(|| ctx.clear_draft_on_submit.get());
    let handler = ctx.on_submit.get();
    let persist_key = ctrl.with_untracked(|c| c.persist_key().map(str::to_owned));
    let values = if clear_draft {
        ctrl.with_mut(|c| c.submit_with(|_| Ok(())).ok())
    } else {
        ctrl.with_mut(|c| c.validate_for_submit())
    };
    if let Some(values) = values
        && let Some(handler) = handler
    {
        let _ = handler.try_call(FormSubmitPayload {
            values,
            persist_key,
        });
    }
}

/// Progressive, accessible `<Form>` component emitting a real HTML5 `<form>` on Web and wrapping
/// [`FormController`] validation + automatic draft persistence across Web and Native.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Form(
    #[prop(default)] method: Prop<FormSubmitMethod>,
    #[prop(default)] action: OptTextProp,
    #[prop(default)] target: OptTextProp,
    #[prop(default = false)] novalidate: Prop<bool>,
    #[prop(optional, strip_option, into)] persist_key: Option<String>,
    #[prop(default)] controller: OptProp<LocalSignal<FormController>>,
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<FormSubmitPayload>>,
    #[prop(default = true)] clear_draft_on_submit: Prop<bool>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let controller_prop = controller.into_copy();
    let init_ext = untrack(|| controller_prop.get());
    let fallback_ctrl = LocalSignal::new(if let Some(key) = persist_key {
        FormController::with_default_persistence(key)
    } else {
        FormController::new()
    });
    let init_active = init_ext.unwrap_or(fallback_ctrl);
    init_active.with_mut(|c| {
        if !c.has_restored_draft() && !c.is_dirty() {
            let _ = c.restore_draft();
        }
    });

    let ctrl_sig = LocalSignal::new(init_active);
    let last_restored = StoredValue::new(init_active);
    if controller_prop.is_reactive() {
        create_effect(move || {
            let active = controller_prop.get().unwrap_or(fallback_ctrl);
            if last_restored.get() != active {
                last_restored.set(active);
                active.with_mut(|c| {
                    if !c.has_restored_draft() && !c.is_dirty() {
                        let _ = c.restore_draft();
                    }
                });
            }
            ctrl_sig.set_if_changed(active);
        });
    }

    let ctx = FormSubmitContext {
        controller: ctrl_sig,
        on_submit: StoredValue::new(on_submit),
        clear_draft_on_submit: clear_draft_on_submit.into_copy(),
    };
    provide_context(ctx);

    let method_copy = method.into_copy();
    let action_copy = action.into_copy();
    let target_copy = target.into_copy();
    let novalidate_copy = novalidate.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let form_mod = crate::components::html_tables::html_form_mod(move || {
        let active = ctrl_sig.get();
        let (dirty, restored) = active.with(|c| (c.is_dirty(), c.has_restored_draft()));
        (
            method_copy.get().as_html_method().to_owned(),
            action_copy.get().map(Cow::into_owned),
            target_copy.get().map(Cow::into_owned),
            novalidate_copy.get(),
            dirty,
            restored,
        )
    });

    let form_error_view = Show::new(
        move || ctrl_sig.get().with(|c| c.form_error().is_some()),
        move || {
            Text(move || {
                ctrl_sig
                    .get()
                    .with(|c| c.form_error().unwrap_or("").to_owned())
            })
            .test_id("form-error")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Alert)
                    .live(AriaLive::Assertive),
            )
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .min_width_px(0.0)
                    .line_height_ratio(theme.typography.ui.line_height)
                    .text_style(TypedTextStyle {
                        color: error_text(&theme),
                        font_size: theme.typography.ui.size,
                        font_weight: 500,
                        text_align: TextAlign::Left,
                        opacity: 1.0,
                    })
            })
        },
    );

    let node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .with(form_mod)
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Form))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.md)
                .width_pct(100.0)
                .min_width_px(0.0)
                .merge_opt(nv_style_copy.get().as_ref())
        });

    #[cfg(feature = "web-html")]
    let node = node.on_event::<nativeview_web_html::HtmlForm>(
        nativeview_web_html::HtmlFormEvent::Submit,
        move |_| {
            dispatch_form_submit(ctx);
        },
    );

    node.child(form_error_view).child(children)
}

/// Bound text input inside [`Form`]: emits `<input name="...">`, syncs with [`FormController`],
/// saves dirty drafts automatically, marks touched on blur, and displays visible validation errors.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn FormField(
    #[prop(into)] name: String,
    #[prop(optional, strip_option, into)] initial_value: Option<String>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] input_type: OptTextProp,
    #[prop(default = false)] secure: Prop<bool>,
    #[prop(default = false)] multiline: Prop<bool>,
    #[prop(default = false)] required: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default)] autocomplete: OptProp<AutofillHint>,
    #[prop(default)] input_mode: OptProp<InputMode>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let ctx = try_use_context::<FormSubmitContext>();
    let init_val = initial_value.unwrap_or_default();
    if let Some(c) = ctx {
        let name_reg = name.clone();
        create_effect(move || {
            let ctrl = c.controller.get();
            let needs_init = ctrl.with_untracked(|fc| fc.state().value::<String>(&name_reg).is_none());
            if needs_init {
                ctrl.with_mut(|fc| fc.ensure_text_field(&name_reg, &init_val));
            }
        });
    }

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let field_id = tid_init
        .clone()
        .unwrap_or_else(|| format!("field-{name}"));
    let resolved_tid = tid_init.unwrap_or_else(|| field_id.clone());

    let name_val = name.clone();
    let name_err = name.clone();
    let name_change = name.clone();
    let name_blur = name.clone();

    Input::builder()
        .id(field_id)
        .test_id(resolved_tid)
        .name(name)
        .input_type(input_type)
        .required(required)
        .label(label)
        .placeholder(placeholder)
        .helper_text(helper_text)
        .error(OptTextProp::Derived(Box::new(move || {
            ctx.and_then(|c| {
                c.controller
                    .get()
                    .with(|fc| fc.visible_error(&name_err).map(|s| Cow::Owned(s.to_owned())))
            })
        })))
        .value(TextProp::Derived(Box::new(move || {
            Cow::Owned(
                ctx.map(|c| c.controller.get().with(|fc| fc.text_value(&name_val)))
                    .unwrap_or_default(),
            )
        })))
        .secure(secure)
        .multiline(multiline)
        .disabled(disabled)
        .read_only(read_only)
        .autocomplete(autocomplete)
        .input_mode(input_mode)
        .nv_style(nv_style)
        .on_change(move |next: String| {
            if let Some(c) = ctx {
                let ctrl = c.controller.peek();
                ctrl.with_mut(|fc| fc.set_text(&name_change, next));
            }
        })
        .on_blur(move |()| {
            if let Some(c) = ctx {
                let ctrl = c.controller.peek();
                ctrl.with_mut(|fc| {
                    let _ = fc.touch(&name_blur);
                });
            }
        })
        .on_submit(move |_: String| {
            if let Some(c) = ctx {
                dispatch_form_submit(c);
            }
        })
        .build()
}

/// Mirrors a controlled control's serialized `value` prop into the enclosing [`Form`]'s
/// [`FormController`] with the prop as the single source of truth
/// (`[INV:controls-form-draft-safe]`).
///
/// Registers `name` (`optional` fields are omitted from submissions while empty), keeps the
/// controller synchronized whenever `value` changes (comparing borrowed `&str`s before writing),
/// and claims any restored `<Form persist_key>` draft once, delivering it to `on_draft` after
/// mount commit.
pub(crate) fn use_form_value<M>(
    name: Option<String>,
    value: impl IntoTextProp<M>,
    optional: bool,
    on_draft: impl FnMut(String) + 'static,
) {
    let Some(field) = name else {
        return;
    };
    let Some(ctx) = try_use_context::<FormSubmitContext>() else {
        return;
    };
    let value_copy = value.into_text_prop().into_copy();
    let ctrl_init = untrack(|| ctx.controller.get());
    let init_val = untrack(|| value_copy.get());

    let draft = ctrl_init.with_mut(|c| {
        if optional {
            c.mark_optional(&field);
        }
        c.ensure_text_field(&field, init_val.as_ref());
        let d = c.take_restored_draft(&field).filter(|d| d != init_val.as_ref());
        if d.is_none() && c.text_ref(&field) != Some(init_val.as_ref()) {
            c.set_text(&field, init_val.as_ref());
        }
        d
    });

    let on_draft = std::rc::Rc::new(std::cell::RefCell::new(on_draft));
    if let Some(d) = draft {
        let cb = std::rc::Rc::clone(&on_draft);
        apply_restored_draft(d, move |val| (cb.borrow_mut())(val));
    }

    let bound_ctrl = StoredValue::new(ctrl_init);
    create_effect(move || {
        let ctrl = ctx.controller.get();
        let next = value_copy.get();
        let mut swapped_draft = None;
        if bound_ctrl.get() != ctrl {
            bound_ctrl.set(ctrl);
            swapped_draft = ctrl.with_mut(|c| {
                if optional {
                    c.mark_optional(&field);
                }
                c.ensure_text_field(&field, next.as_ref());
                c.take_restored_draft(&field).filter(|d| d != next.as_ref())
            });
        }
        let target = if let Some(d) = swapped_draft {
            untrack(|| (on_draft.borrow_mut())(d));
            untrack(|| value_copy.get())
        } else {
            next
        };
        let differs = ctrl.with_untracked(|c| c.text_ref(&field) != Some(target.as_ref()));
        if differs {
            ctrl.with_mut(|c| c.set_text(&field, target.as_ref()));
        }
    });
}

/// Coordinated two-field variant of [`use_form_value`] (used by [`crate::RangeSlider`]):
/// claims restored drafts for both optional field names in one step and delivers the combined
/// `(Option<String>, Option<String>)` pair once (both on mount and on controller swap).
pub(crate) fn use_form_value_pair(
    first_name: Option<String>,
    first_value: CopyProp<Cow<'static, str>>,
    second_name: Option<String>,
    second_value: CopyProp<Cow<'static, str>>,
    on_drafts: impl FnMut(Option<String>, Option<String>) + 'static,
) {
    if first_name.is_none() && second_name.is_none() {
        return;
    }
    let Some(ctx) = try_use_context::<FormSubmitContext>() else {
        return;
    };
    let ctrl_init = untrack(|| ctx.controller.get());
    let init_first = untrack(|| first_value.get());
    let init_second = untrack(|| second_value.get());

    fn claim_pair(
        ctrl: LocalSignal<FormController>,
        first_name: Option<&str>,
        f_val: &str,
        second_name: Option<&str>,
        s_val: &str,
    ) -> (Option<String>, Option<String>) {
        ctrl.with_mut(|c| {
            let d1 = first_name.and_then(|field| {
                c.ensure_text_field(field, f_val);
                c.take_restored_draft(field).filter(|d| d != f_val)
            });
            let d2 = second_name.and_then(|field| {
                c.ensure_text_field(field, s_val);
                c.take_restored_draft(field).filter(|d| d != s_val)
            });
            if d1.is_none() && d2.is_none() {
                if let Some(field) = first_name && c.text_ref(field) != Some(f_val) {
                    c.set_text(field, f_val);
                }
                if let Some(field) = second_name && c.text_ref(field) != Some(s_val) {
                    c.set_text(field, s_val);
                }
            }
            (d1, d2)
        })
    }

    let (d1, d2) = claim_pair(
        ctrl_init,
        first_name.as_deref(),
        init_first.as_ref(),
        second_name.as_deref(),
        init_second.as_ref(),
    );
    let on_drafts = std::rc::Rc::new(std::cell::RefCell::new(on_drafts));
    if d1.is_some() || d2.is_some() {
        let cb = std::rc::Rc::clone(&on_drafts);
        apply_restored_draft((d1, d2), move |(v1, v2)| (cb.borrow_mut())(v1, v2));
    }

    let bound_ctrl = StoredValue::new(ctrl_init);
    create_effect(move || {
        let ctrl = ctx.controller.get();
        let next_first = first_value.get();
        let next_second = second_value.get();
        let swapped = if bound_ctrl.get() != ctrl {
            bound_ctrl.set(ctrl);
            let pair = claim_pair(
                ctrl,
                first_name.as_deref(),
                next_first.as_ref(),
                second_name.as_deref(),
                next_second.as_ref(),
            );
            (pair.0.is_some() || pair.1.is_some()).then_some(pair)
        } else {
            None
        };
        let (target_first, target_second) = if let Some((v1, v2)) = swapped {
            untrack(|| (on_drafts.borrow_mut())(v1, v2));
            untrack(|| (first_value.get(), second_value.get()))
        } else {
            (next_first, next_second)
        };
        let (diff1, diff2) = ctrl.with_untracked(|c| {
            (
                first_name
                    .as_deref()
                    .is_some_and(|f| c.text_ref(f) != Some(target_first.as_ref())),
                second_name
                    .as_deref()
                    .is_some_and(|f| c.text_ref(f) != Some(target_second.as_ref())),
            )
        });
        if diff1 || diff2 {
            ctrl.with_mut(|c| {
                if diff1 && let Some(ref field) = first_name {
                    c.set_text(field, target_first.as_ref());
                }
                if diff2 && let Some(ref field) = second_name {
                    c.set_text(field, target_second.as_ref());
                }
            });
        }
    });
}

fn apply_restored_draft<T: 'static>(draft: T, on_draft: impl FnOnce(T) + 'static) {
    let pending = std::cell::RefCell::new(Some((draft, on_draft)));
    create_effect(move || {
        if let Some((draft_val, cb)) = pending.borrow_mut().take() {
            cb(draft_val);
        }
    });
}

/// [`use_form_value`] for a single-choice control (radio group, select): the field is omitted
/// while nothing is selected, and a restored draft is applied only when it names an enabled
/// option.
pub(crate) fn use_choice_form_value(
    name: Option<String>,
    value: CopyProp<Option<Cow<'static, str>>>,
    options: CopyProp<Vec<crate::components::listbox::ListOption>>,
    on_change: Option<Callback<String>>,
) {
    use_form_value(
        name,
        TextProp::Derived(Box::new(move || value.get().unwrap_or(Cow::Borrowed("")))),
        true,
        move |draft| {
            let valid = untrack(|| {
                options.with(|opts| opts.iter().any(|o| !o.disabled && o.value == draft))
            });
            if valid && let Some(handler) = on_change {
                let _ = handler.try_call(draft);
            }
        },
    );
}

/// Native checkable form field (checkbox, switch): submits `value` (default `"on"`, like HTML)
/// while checked and is omitted from the submission while unchecked; a restored draft re-applies
/// the checked state through `on_change` (or `action_invoke` when `on_change` is unset).
#[component]
pub(crate) fn CheckedFormField(
    #[prop(into)] name: String,
    checked: Prop<bool>,
    #[prop(default)] value: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<bool>>,
    #[prop(optional, strip_option, into)] action_invoke: Option<Callback<bool>>,
) -> impl View {
    let checked = checked.into_copy();
    let value_copy = value.into_copy();
    let submitted = TextProp::Derived(Box::new(move || {
        if checked.get() {
            value_copy.get().unwrap_or(Cow::Borrowed("on"))
        } else {
            Cow::Borrowed("")
        }
    }));

    use_form_value(Some(name.clone()), submitted, true, move |draft| {
        let restored = !draft.is_empty();
        if let Some(handler) = on_change {
            let _ = handler.try_call(restored);
        } else if let Some(invoke) = action_invoke {
            let _ = invoke.try_call(restored);
        }
    });

    Show::new(checked, move || {
        HiddenInput::builder()
            .name(name.clone())
            .value(TextProp::Derived(Box::new(move || {
                value_copy.get().unwrap_or(Cow::Borrowed("on"))
            })))
            .build()
    })
}

/// Bare `<input type="hidden" name value>` for 0-JS HTML submissions: a hidden `TextInput` row
/// that every host prunes from layout, paint, focus and the accessibility tree.
#[component]
pub(crate) fn HiddenInput(#[prop(into)] name: String, value: TextProp) -> impl View {
    NativeTextInput::builder()
        .with(crate::components::html_tables::html_form_control_name_mod(
            OptTextProp::Static(Some(Cow::Owned(name))),
        ))
        .input_kind(InputKind::Hidden)
        .value(value)
        .build()
}

/// Hidden form parameter inside [`Form`]: emits `<input type="hidden" name="..." value="...">`
/// for 0-JS HTML submissions and mirrors `value` into [`FormController`] for native and hydrated
/// WASM submissions (the prop always wins over a restored draft).
#[component]
pub fn FormHiddenField(#[prop(into)] name: String, value: TextProp) -> impl View {
    let value_copy = value.into_copy();
    use_form_value(
        Some(name.clone()),
        TextProp::Derived(Box::new(move || value_copy.get())),
        false,
        |_| {},
    );
    HiddenInput::builder()
        .name(name)
        .value(TextProp::Derived(Box::new(move || value_copy.get())))
        .build()
}

/// Submit button inside [`Form`] emitting `<button type="submit" name="..." value="...">` on Web
/// and triggering [`FormController`] validation + submission on Native/Headless press.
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
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = (!nativeview_style::PlatformKind::runtime().is_web())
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
