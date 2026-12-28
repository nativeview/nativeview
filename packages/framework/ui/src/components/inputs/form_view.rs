//! Progressive reusable [`Form`], `FormField`, and `FormSubmitButton` components wrapping
//! [`crate::form::FormState`], [`crate::form_draft::FormController`], [`FocusScrollController`],
//! and frame-driven RTL/reduced-motion-aware [`SubmitShakeState`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use nativeview_engine::ext::frame::work_clock_us;
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_primitives::craft::{SubmitShakeConfig, SubmitShakeState};
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, ScopeId, StoredValue, create_effect, current_scope_id,
    on_cleanup, provide_context, try_use_context, untrack,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, TextAlign};
#[cfg(feature = "text-input")]
use nativeview_view::TextProp;
use nativeview_view::{
    AnyView, AriaProps, FrameJob, FrameJobHandle, FrameRank, FrameShare, FrameStep, ModifierList,
    MountCx, Node, OptProp, OptTextProp, Prop, Show, Text, View, component, register_frame_job,
};

#[cfg(feature = "text-input")]
use crate::components::forms::Input;
#[cfg(feature = "text-input")]
use crate::components::inputs::text::{AutofillHint, InputMode};
use crate::components::roles::error_text;
use crate::form_draft::{DraftSyncSubscription, FormController};
#[cfg(feature = "text-input")]
use crate::parts::form::FormFieldMountGuard;
use crate::parts::{FocusScrollController, use_focus_and_scroll_controller, use_is_rtl};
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

fn monotonic_work_ms() -> Option<u64> {
    if let Some(us) = work_clock_us() {
        return Some(us / 1000);
    }
    let timer_ms = nativeview_timer::now_ms();
    if timer_ms.is_finite() && timer_ms > 0.0 {
        return Some(timer_ms as u64);
    }
    crate::form::draft_scope::current_epoch_ms()
}

struct FormShakeJob {
    shake: LocalSignal<SubmitShakeState>,
    tick: LocalSignal<u64>,
}

impl FrameJob for FormShakeJob {
    fn rank(&self) -> FrameRank {
        FrameRank::OnScreen
    }
    fn share(&self) -> FrameShare {
        FrameShare {
            budget_us: nativeview_abi::DurationUs(250),
            max_steps: 1,
        }
    }
    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        let Some(now_ms) = monotonic_work_ms() else {
            let _ = self.shake.try_write(SubmitShakeState::cancel);
            return FrameStep::Done;
        };
        let _ = self.tick.try_set(now_ms);
        let active = self
            .shake
            .try_with(|s| s.is_active(now_ms))
            .unwrap_or(false);
        if active {
            FrameStep::More
        } else {
            FrameStep::Done
        }
    }
}

/// Reactive context shared by [`Form`], [`FormField`], and [`FormSubmitButton`].
#[derive(Clone, Copy)]
pub struct FormSubmitContext {
    /// Scope ID of the enclosing [`Form`] (used to distinguish conditional child unmount from
    /// whole-form teardown so navigating away never erases saved drafts).
    pub form_scope: ScopeId,
    /// Signal holding the enclosing form's active [`FormController`].
    pub controller: LocalSignal<LocalSignal<FormController>>,
    /// Scope-owned focus + scroll-into-view controller skipping disabled/ineligible fields.
    pub focus_scroll: FocusScrollController,
    /// Damped horizontal shake state triggered on rejected submit (no-op under `ReducedMotion`).
    pub shake: LocalSignal<SubmitShakeState>,
    #[cfg_attr(
        not(any(feature = "button", feature = "text-input", feature = "web-html")),
        allow(dead_code)
    )]
    shake_tick: LocalSignal<u64>,
    #[cfg_attr(
        not(any(feature = "button", feature = "text-input", feature = "web-html")),
        allow(dead_code)
    )]
    shake_job: StoredValue<Option<FrameJobHandle>>,
    #[cfg_attr(
        not(any(feature = "button", feature = "text-input", feature = "web-html")),
        allow(dead_code)
    )]
    on_submit: StoredValue<Option<Callback<FormSubmitPayload>>>,
    #[cfg_attr(
        not(any(feature = "button", feature = "text-input", feature = "web-html")),
        allow(dead_code)
    )]
    clear_draft_on_submit: CopyProp<bool>,
}

/// Reads the enclosing [`Form`]'s active [`FormController`] signal when called inside `<Form>`.
pub fn use_form_context() -> Option<LocalSignal<FormController>> {
    try_use_context::<FormSubmitContext>().map(|ctx| ctx.controller.get())
}

/// Validates and dispatches submission on the enclosing [`Form`]'s [`FormController`].
#[cfg(any(feature = "button", feature = "text-input", feature = "web-html"))]
pub fn dispatch_form_submit(ctx: FormSubmitContext) {
    let ctrl = ctx.controller.peek();
    let clear_draft = untrack(|| ctx.clear_draft_on_submit.get());
    let handler = ctx.on_submit.get();
    let persist_key = ctrl.with_untracked(|c| c.persist_key().map(str::to_owned));
    let values = ctrl.with_mut(|c| c.validate_for_submit());
    if let Some(values) = values {
        ctx.shake.with_mut(SubmitShakeState::cancel);
        if let Some(handler) = handler {
            let _ = handler.try_call(FormSubmitPayload {
                values,
                persist_key,
            });
        }
        if clear_draft
            && ctrl.is_alive()
            && ctrl.with_untracked(|c| c.form_error().is_none() && c.is_valid())
        {
            ctrl.with_mut(FormController::mark_submit_succeeded);
        }
    } else {
        let candidates = ctrl.with_untracked(|c| c.error_focus_target_keys_in_order());
        if !candidates.is_empty() {
            ctx.focus_scroll
                .focus_first_eligible_and_scroll(candidates, true);
        }
        let reduced = untrack(use_trait::<ReducedMotion>);
        if let Some(now_ms) = monotonic_work_ms() {
            let started = ctx.shake.with_mut(|s| s.trigger(now_ms, reduced));
            ctx.shake_tick.set(now_ms);
            if started && let Some(handle) = ctx.shake_job.get() {
                handle.request();
            }
        } else {
            ctx.shake.with_mut(SubmitShakeState::cancel);
        }
    }
}

/// Progressive, accessible `<Form>` component emitting a real HTML5 `<form>` on Web and wrapping
/// [`FormController`] validation, live cross-tab draft sync, focus+scroll to first eligible error,
/// and reduced-motion-safe RTL-aware shake feedback.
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
    let form_scope = current_scope_id();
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
    let sync_sub: Rc<RefCell<Option<DraftSyncSubscription>>> = Rc::new(RefCell::new(None));
    let install_sync_sub = {
        let sync_sub = Rc::clone(&sync_sub);
        move |active: LocalSignal<FormController>| {
            *sync_sub.borrow_mut() = active.with_untracked(|c| {
                let hub = c.sync_hub()?.clone();
                let key = c.persist_key()?.to_owned();
                let own_writer = c.writer_id();
                Some(hub.subscribe(move |ev| {
                    if ev.key() == key && ev.writer_id() != own_writer && active.is_alive() {
                        active.with_mut(|fc| {
                            let now = fc.now_ms().unwrap_or(0);
                            let _ = fc.sync_from_external_draft(now);
                        });
                    }
                }))
            });
        }
    };
    install_sync_sub(init_active);
    let sync_sub_cleanup = Rc::clone(&sync_sub);
    on_cleanup(move || {
        *sync_sub_cleanup.borrow_mut() = None;
    });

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
                install_sync_sub(active);
            }
            ctrl_sig.set_if_changed(active);
        });
    }

    let focus_scroll = use_focus_and_scroll_controller();
    let shake = LocalSignal::new(SubmitShakeState::new(SubmitShakeConfig::DEFAULT));
    let shake_tick = LocalSignal::new(0u64);
    let shake_job = StoredValue::new(register_frame_job(FormShakeJob {
        shake,
        tick: shake_tick,
    }));

    // Cancel any active shake immediately if ReducedMotion flips true at runtime.
    create_effect(move || {
        if use_trait::<ReducedMotion>() {
            shake.with_mut(SubmitShakeState::cancel);
        }
    });

    let ctx = FormSubmitContext {
        form_scope,
        controller: ctrl_sig,
        focus_scroll,
        shake,
        shake_tick,
        shake_job,
        on_submit: StoredValue::new(on_submit),
        clear_draft_on_submit: clear_draft_on_submit.into_copy(),
    };
    provide_context(ctx);

    let method_copy = method.into_copy();
    let action_copy = action.into_copy();
    let target_copy = target.into_copy();
    let novalidate_copy = novalidate.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let form_mod = crate::parts::html_form_mod(move || {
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
                        text_align: TextAlign::Start,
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
            let reduced = use_trait::<ReducedMotion>();
            let is_rtl = use_is_rtl(None);
            let now_ms = shake_tick.get();
            let shake_x = shake.with(|s| s.offset_x_at(now_ms, is_rtl, reduced));
            let mut st = TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.md)
                .width_pct(100.0)
                .min_width_px(0.0);
            if shake_x != 0.0 {
                st = st.translate(shake_x, 0.0);
            }
            st.merge_opt(nv_style_copy.get().as_ref())
        });

    #[cfg(feature = "web-html")]
    let node = node.on_event::<nativeview_web_html::HtmlForm>(
        nativeview_web_html::HtmlFormEvent::Submit,
        move |_| dispatch_form_submit(ctx),
    );

    node.child(form_error_view).child(children)
}

/// Bound text input inside [`Form`]: emits `<input name="...">`, syncs with [`FormController`],
/// unifies IME composition + committed `max_length` validation with submit, registers its
/// interactive leaf with [`FocusScrollController`], and cleanly unregisters on conditional unmount.
#[cfg(feature = "text-input")]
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
    #[prop(default)] max_length: OptProp<u16>,
    #[prop(default = false)] overflow_tolerant_max_length: Prop<bool>,
    #[prop(default = true)] unregister_on_unmount: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let ctx = try_use_context::<FormSubmitContext>();
    let init_val = initial_value.unwrap_or_default();
    let label_copy = label.into_copy();
    let disabled_copy = disabled.into_copy();
    let secure_copy = secure.into_copy();
    let input_type_copy = input_type.into_copy();
    // Secure / password fields are marked sensitive so their values never reach draft storage.
    let sensitive = move || {
        secure_copy.get()
            || input_type_copy
                .get()
                .is_some_and(|t| t.eq_ignore_ascii_case("password"))
    };
    let max_length_copy = max_length.into_copy();
    let overflow_tolerant_copy = overflow_tolerant_max_length.into_copy();
    let unregister_copy = unregister_on_unmount.into_copy();

    let mount_guard = ctx.map(|c| {
        let name_reg = name.clone();
        let init_ctrl = untrack(|| c.controller.get());
        let (init_disabled, init_sensitive) = untrack(|| (disabled_copy.get(), sensitive()));
        init_ctrl.with_mut(|fc| {
            if init_sensitive {
                fc.set_sensitive(&name_reg, true);
            }
            fc.ensure_text_field(&name_reg, &init_val);
            if init_disabled {
                fc.set_disabled(&name_reg, true);
            }
        });
        let guard = FormFieldMountGuard::mount(c, init_ctrl, &name_reg, unregister_copy);

        create_effect(move || {
            let ctrl = c.controller.get();
            if guard.swap_controller(ctrl, &name_reg) {
                ctrl.with_mut(|fc| fc.ensure_text_field(&name_reg, &init_val));
            } else if let Some(fref) = guard.field_ref()
                && ctrl.with_untracked(|fc| fc.typed_value_by_ref(&fref).is_none())
            {
                ctrl.with_mut(|fc| fc.ensure_control_text_field_by_ref(&fref, &init_val));
            }
            let is_disabled = disabled_copy.get();
            let is_sensitive = sensitive();
            let max_opt = overflow_tolerant_copy
                .get()
                .then(|| max_length_copy.get().map(usize::from))
                .flatten();
            let lbl = label_copy.get();
            let lbl_text = lbl.as_deref().unwrap_or(&name_reg);
            let fref = guard.field_ref();
            let (dis_diff, max_diff, sens_diff) = ctrl.with_untracked(|fc| match fref.as_ref() {
                Some(r) => (
                    fc.is_disabled_by_ref(r) != is_disabled,
                    !fc.field_max_length_matches_by_ref(r, max_opt, lbl_text),
                    fc.is_sensitive_by_ref(r) != is_sensitive,
                ),
                None => (
                    fc.is_disabled(&name_reg) != is_disabled,
                    !fc.field_max_length_matches(&name_reg, max_opt, lbl_text),
                    fc.resolve_field_ref(&name_reg)
                        .is_some_and(|r| fc.is_sensitive_by_ref(&r) != is_sensitive),
                ),
            });
            if dis_diff || max_diff || sens_diff {
                ctrl.with_mut(|fc| match fref.as_ref() {
                    Some(r) => {
                        if sens_diff {
                            fc.set_sensitive_by_ref(r, is_sensitive);
                        }
                        if dis_diff {
                            fc.set_disabled_by_ref(r, is_disabled);
                        }
                        if max_diff {
                            fc.set_field_max_length_by_ref(r, max_opt, lbl_text);
                        }
                    }
                    None => {
                        if sens_diff {
                            fc.set_sensitive(&name_reg, is_sensitive);
                        }
                        if dis_diff {
                            fc.set_disabled(&name_reg, is_disabled);
                        }
                        if max_diff {
                            fc.set_field_max_length(&name_reg, max_opt, lbl_text);
                        }
                    }
                });
            }
        });
        guard
    });

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let field_id = tid_init.clone().unwrap_or_else(|| format!("field-{name}"));
    let resolved_tid = tid_init.unwrap_or_else(|| field_id.clone());

    let name_val = name.clone();
    let name_err = name.clone();
    let name_change = name.clone();
    let name_blur = name.clone();
    let name_comp_start = name.clone();
    let name_comp_end = name.clone();
    let mut leaf_mods = ModifierList::new();
    if let (Some(c), Some(guard)) = (ctx, mount_guard) {
        leaf_mods.push(c.focus_scroll.register_target_reactive(guard.focus_key()));
    }

    let name_for_html = name.clone();
    Input::builder()
        .id(field_id)
        .test_id(resolved_tid)
        .name(OptTextProp::Derived(Box::new(move || {
            if let (Some(c), Some(fref)) = (ctx, mount_guard.and_then(|g| g.field_ref()))
                && let Some(pos) = c.controller.get().with(|fc| fc.format_field_ref(&fref))
            {
                return Some(Cow::Owned(pos));
            }
            Some(Cow::Owned(name_for_html.clone()))
        })))
        .input_type(OptTextProp::Derived(Box::new(move || {
            input_type_copy.get()
        })))
        .required(required)
        .label(OptTextProp::Derived(Box::new(move || label_copy.get())))
        .placeholder(placeholder)
        .helper_text(helper_text)
        .error(OptTextProp::Derived(Box::new(move || {
            ctx.and_then(|c| {
                c.controller.get().with(|fc| {
                    let err = match mount_guard.and_then(|g| g.field_ref()) {
                        Some(fref) => fc.visible_error_by_ref(&fref),
                        None => fc.visible_error(&name_err),
                    };
                    err.map(|s| Cow::Owned(s.to_owned()))
                })
            })
        })))
        .value(TextProp::Derived(Box::new(move || {
            Cow::Owned(
                ctx.map(|c| {
                    c.controller
                        .get()
                        .with(|fc| match mount_guard.and_then(|g| g.field_ref()) {
                            Some(fref) => fc.display_text_by_ref(&fref),
                            None => fc.display_text(&name_val),
                        })
                })
                .unwrap_or_default(),
            )
        })))
        .secure(secure_copy)
        .multiline(multiline)
        .disabled(disabled_copy)
        .read_only(read_only)
        .autocomplete(autocomplete)
        .input_mode(input_mode)
        .max_length(OptProp::Derived(Box::new(move || max_length_copy.get())))
        .overflow_tolerant_max_length(Prop::Derived(Box::new(move || {
            overflow_tolerant_copy.get()
        })))
        .controlled_length_validation(ctx.is_some())
        .nv_style(nv_style)
        .input_with(leaf_mods)
        .on_change(move |next: String| {
            if let Some(c) = ctx {
                c.controller
                    .peek()
                    .with_mut(|fc| match mount_guard.and_then(|g| g.field_ref()) {
                        Some(fref) => fc.set_text_by_ref(&fref, next),
                        None => fc.set_text(&name_change, next),
                    });
            }
        })
        .on_blur(move |()| {
            if let Some(c) = ctx {
                c.controller.peek().with_mut(|fc| {
                    let _ = match mount_guard.and_then(|g| g.field_ref()) {
                        Some(fref) => fc.touch_by_ref(&fref),
                        None => fc.touch(&name_blur),
                    };
                });
            }
        })
        .on_composition_start(move |_: String| {
            if let Some(c) = ctx {
                c.controller
                    .peek()
                    .with_mut(|fc| match mount_guard.and_then(|g| g.field_ref()) {
                        Some(fref) => fc.set_field_composing_by_ref(&fref, true),
                        None => fc.set_field_composing(&name_comp_start, true),
                    });
            }
        })
        .on_composition_end(move |_: String| {
            if let Some(c) = ctx {
                c.controller
                    .peek()
                    .with_mut(|fc| match mount_guard.and_then(|g| g.field_ref()) {
                        Some(fref) => fc.set_field_composing_by_ref(&fref, false),
                        None => fc.set_field_composing(&name_comp_end, false),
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

pub use crate::parts::form::CheckedFormField;
#[cfg(feature = "button")]
pub use crate::parts::form::FormSubmitButton;
#[cfg(any(feature = "button", feature = "overlays"))]
pub use crate::parts::form::use_choice_form_value;
#[cfg(feature = "text-input")]
pub use crate::parts::form::{FormHiddenField, HiddenInput};
pub use crate::parts::form::{use_form_checked_value, use_form_value, use_form_value_pair};
