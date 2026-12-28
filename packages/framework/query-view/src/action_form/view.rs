//! Progressive `<ActionForm>` view and bound field-control modifier (repeatable real focus
//! transfer via `Interaction::autofocus`, Enter-vs-multiline submit wired through the enclosing
//! form's callbacks, unique form-error alert element, and reactive ARIA attributes).

use core::sync::atomic::{AtomicU64, Ordering};
use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_query::{
    ActionKey, EntityOptimisticTx, EntityStore, OptimisticAction, OptimisticTx, Shared,
};
use nativeview_reactive::{
    create_child_scope, current_scope_id, in_scope, provide_context_in_scope, try_use_context,
    Callback, StoredValue,
};
use nativeview_rpc::{
    Action, CborCodec, DomainStatus, FormDecode, FormPairs, Procedure, RpcCodec, RpcError,
    DEFAULT_MAX_FORM_FIELDS,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, Interaction};
use nativeview_view::{
    table_effect, AriaProps, ChildTarget, IntoOptTextProp, IntoProp, Modifier, MountCx, Node,
    Prop, Show, Text, TypedEventModifier, View,
};
use nativeview_web_html::{FormMethod, HtmlForm, HtmlFormEvent};

use super::submit::{submit_controlled, submit_dom_pairs, FormOptimisticMode};
use super::{use_action_form, UseActionForm};

static NEXT_FORM_ERROR_ID: AtomicU64 = AtomicU64::new(1);

struct ActionFormSubmitContext<P: Procedure<Effect = Action> + 'static> {
    ctrl: UseActionForm<P>,
    reset_on_success: bool,
    optimistic: StoredValue<Option<FormOptimisticMode<P>>>,
    on_success: Option<Callback<P::Output>>,
    on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    on_rejected: Option<Callback<Vec<(String, String)>>>,
}

impl<P: Procedure<Effect = Action> + 'static> Clone for ActionFormSubmitContext<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Procedure<Effect = Action> + 'static> Copy for ActionFormSubmitContext<P> {}

fn submit_authoritative_empty<P>(
    ctrl: UseActionForm<P>,
    reset_on_success: bool,
    optimistic: Option<FormOptimisticMode<P>>,
    on_success: Option<Callback<P::Output>>,
    on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    on_rejected: Option<Callback<Vec<(String, String)>>>,
) where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    if ctrl.has_authoritative_controlled_values() {
        submit_controlled(
            ctrl,
            reset_on_success,
            optimistic,
            on_success,
            on_error,
            on_rejected,
        );
    } else {
        submit_dom_pairs(
            ctrl,
            FormPairs::default(),
            reset_on_success,
            optimistic,
            on_success,
            on_error,
            on_rejected,
        );
    }
}

struct HtmlFormModifier {
    action: String,
    target: Option<String>,
    name: Option<String>,
}

impl Modifier for HtmlFormModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: nativeview_store::NodeId) {
        let mut edit = cx
            .tx
            .edit::<HtmlForm>(node)
            .action(&self.action)
            .method(Some(FormMethod::Post))
            .novalidate(true);
        if let Some(ref target) = self.target {
            edit = edit.target(target);
        }
        if let Some(ref name) = self.name {
            let _ = edit.name(name);
        }
    }
}

/// Modifier binding a field control node to [`UseActionForm<P>`] with:
/// - Reactive `aria-invalid`, `aria-busy`, and `aria-describedby` (`error_id`)
/// - Repeatable programmatic focus transfer (`Interaction::autofocus(true)`) whenever rejected
///   submit targets `name`, clearing `autofocus` once focus lands so repeated rejections re-trigger
/// - Real `KeyDown("Enter")` submission routed through the enclosing [`ActionForm`]'s callbacks
///   (or standalone controller submit) honoring `should_submit_on_enter(multiline, shift)`
pub struct ActionFormFieldModifier<P: Procedure<Effect = Action> + 'static> {
    ctrl: UseActionForm<P>,
    name: String,
    error_id: String,
    multiline: bool,
    reset_on_success: bool,
}

impl<P> ActionFormFieldModifier<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    pub(super) fn new(
        ctrl: UseActionForm<P>,
        name: impl Into<String>,
        error_id: impl Into<String>,
        multiline: bool,
        reset_on_success: bool,
    ) -> Self {
        Self {
            ctrl,
            name: name.into(),
            error_id: error_id.into(),
            multiline,
            reset_on_success,
        }
    }
}

impl<P> Modifier for ActionFormFieldModifier<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    fn apply(self, cx: &mut MountCx<'_>, node: nativeview_store::NodeId) {
        let ctrl = self.ctrl;
        let name = self.name;
        let multiline = self.multiline;
        let reset_on_success = self.reset_on_success;
        let form_ctx = try_use_context::<ActionFormSubmitContext<P>>();

        // 1. Reactive ARIA (`aria-invalid`, `aria-busy`, `aria-describedby`).
        let aria = ctrl.field_aria_props(name.clone(), self.error_id);
        aria.apply(cx, node);

        // 2. Repeatable real focus transfer via `Interaction::autofocus` whenever rejected submit
        //    targets this field (carrying `seq: u32` so repeated rejections re-arm cleanly).
        let name_focus = name.clone();
        let focus_prop = Prop::Derived(Box::new(move || {
            let target = ctrl.focus_error_target();
            let matched = target.as_ref().is_some_and(|(f, _)| *f == name_focus);
            (matched, target.map_or(0u32, |(_, seq)| seq))
        }));
        table_effect(focus_prop, |tx, node, &(af, _seq): &(bool, u32)| {
            tx.edit::<Interaction>(node).focusable(true).autofocus(af);
        })
        .apply(cx, node);

        // Clear the active focus target once focus lands so subsequent rejections on the same
        // field produce a genuine `false -> true` `autofocus` transition on Web and Native.
        let name_on_focus = name;
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| {
                ctrl.clear_focus_error_target_if(&name_on_focus);
            }),
        }
        .apply(cx, node);

        // 3. Real `KeyDown("Enter")` binding honoring Enter-vs-multiline submit semantics and
        //    routing through the exact same authoritative submission path as `<ActionForm>` submit.
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |ev_cx| {
                let ev = ev_cx.event();
                if ev.key() == "Enter"
                    && UseActionForm::<P>::should_submit_on_enter(multiline, ev.shift())
                {
                    if let Some(fctx) = form_ctx {
                        let opt = fctx.optimistic.try_with(Clone::clone).ok().flatten();
                        submit_authoritative_empty(
                            fctx.ctrl,
                            fctx.reset_on_success,
                            opt,
                            fctx.on_success,
                            fctx.on_error,
                            fctx.on_rejected,
                        );
                    } else {
                        submit_authoritative_empty(ctrl, reset_on_success, None, None, None, None);
                    }
                }
            }),
        }
        .apply(cx, node);
    }
}

/// Progressive typed `<form method="post" novalidate>` view bound to RPC [`Action`] procedure `P`.
pub struct ActionForm<P: Procedure<Effect = Action> + 'static> {
    action: String,
    target: Option<String>,
    name: Option<String>,
    controller: Option<UseActionForm<P>>,
    reset_on_success: bool,
    optimistic: Option<FormOptimisticMode<P>>,
    on_success: Option<Callback<P::Output>>,
    on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    on_rejected: Option<Callback<Vec<(String, String)>>>,
    node: Node,
}

impl<P> ActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Creates a new progressive [`ActionForm`] targeting HTTP `action` path.
    #[inline]
    pub fn new(action: impl Into<String>) -> Self {
        Self {
            action: action.into(),
            target: None,
            name: None,
            controller: None,
            reset_on_success: false,
            optimistic: None,
            on_success: None,
            on_error: None,
            on_rejected: None,
            node: Node::new(),
        }
    }

    /// Registers a custom optimistic query patch closure receiving the decoded, validated
    /// `&P::Args` immediately before dispatching the submission RPC (rolling back automatically
    /// on error or cancellation).
    #[inline]
    pub fn optimistic(
        mut self,
        f: impl Fn(&P::Args, &mut OptimisticTx<'_, CborCodec>) + 'static,
    ) -> Self {
        self.optimistic = Some(FormOptimisticMode::Custom(Rc::new(f)));
        self
    }

    /// Sets HTML `<form target="...">`.
    #[inline]
    pub fn target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Sets HTML `<form name="...">`.
    #[inline]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Binds an external [`UseActionForm<P>`] controller.
    #[inline]
    pub fn controller(mut self, ctrl: UseActionForm<P>) -> Self {
        self.controller = Some(ctrl);
        self
    }

    /// Clears stored form values automatically when the action succeeds.
    #[inline]
    pub fn reset_on_success(mut self, reset: bool) -> Self {
        self.reset_on_success = reset;
        self
    }

    /// Registers a callback invoked with `P::Output` on success while mounted.
    #[inline]
    pub fn on_success(mut self, cb: Callback<P::Output>) -> Self {
        self.on_success = Some(cb);
        self
    }

    /// Registers a callback invoked with `Shared<RpcError<P::Error>>` on error while mounted.
    #[inline]
    pub fn on_error(mut self, cb: Callback<Shared<RpcError<P::Error>>>) -> Self {
        self.on_error = Some(cb);
        self
    }

    /// Registers a callback invoked with `(field, message)` errors on local/server rejection.
    #[inline]
    pub fn on_rejected(mut self, cb: Callback<Vec<(String, String)>>) -> Self {
        self.on_rejected = Some(cb);
        self
    }

    /// Applies a reactive or static [`TypedStyle`] to the `<form>` element.
    #[inline]
    pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M>) -> Self {
        self.node = self.node.style(style);
        self
    }

    /// Attaches a `test_id` to the `<form>` element for UI testing.
    #[inline]
    pub fn test_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
        self.node = self.node.test_id(id);
        self
    }

    /// Appends a single child view inside the `<form>` element.
    #[inline]
    pub fn child<V: View + 'static>(mut self, child: V) -> Self {
        self.node = self.node.child(child);
        self
    }

    /// Appends a child view or tuple of child views inside the `<form>` element.
    #[inline]
    pub fn children<V: View + 'static>(mut self, children: V) -> Self {
        self.node = self.node.children(children);
        self
    }

    /// Applies an arbitrary [`Modifier`] to the underlying `<form>` node.
    #[inline]
    pub fn with<Mod: Modifier + 'static>(mut self, modifier: Mod) -> Self {
        self.node = self.node.with(modifier);
        self
    }
}

impl<P> ActionForm<P>
where
    P: OptimisticAction<CborCodec> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Wires `P: OptimisticAction` (`action_key`, `apply_optimistic`, `apply_entity_optimistic`,
    /// and zero-flicker `on_settled`) directly into form submission with automatic rollback on
    /// server error or cancellation.
    #[inline]
    pub fn with_default_optimism(mut self) -> Self {
        fn action_key_fn<A: OptimisticAction<CborCodec>>(args: &A::Args) -> ActionKey {
            A::action_key(args)
        }
        fn apply_query_fn<A: OptimisticAction<CborCodec>>(
            args: &A::Args,
            tx: &mut OptimisticTx<'_, CborCodec>,
        ) {
            A::apply_optimistic(args, tx);
        }
        fn apply_entity_fn<A: OptimisticAction<CborCodec>>(
            args: &A::Args,
            tx: &mut EntityOptimisticTx<'_>,
        ) {
            A::apply_entity_optimistic(args, tx);
        }
        fn on_settled_fn<A: OptimisticAction<CborCodec>>(
            args: &A::Args,
            output: &A::Output,
            entities: &EntityStore,
        ) {
            A::on_settled(args, output, entities);
        }
        self.optimistic = Some(FormOptimisticMode::DefaultOptimistic {
            action_key: action_key_fn::<P>,
            apply_query: apply_query_fn::<P>,
            apply_entity: apply_entity_fn::<P>,
            on_settled: on_settled_fn::<P>,
        });
        self
    }
}

impl<P> View for ActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let ctrl = self.controller.unwrap_or_else(use_action_form::<P>);
        let (reset_on_success, optimistic, on_success, on_error, on_rejected) = (
            self.reset_on_success,
            self.optimistic,
            self.on_success,
            self.on_error,
            self.on_rejected,
        );
        let parent_scope = current_scope_id();
        let form_scope = create_child_scope(parent_scope).unwrap_or(parent_scope);
        let opt_stored = in_scope(form_scope, || StoredValue::new(optimistic));
        let submit_ctx = ActionFormSubmitContext {
            ctrl,
            reset_on_success,
            optimistic: opt_stored,
            on_success,
            on_error,
            on_rejected,
        };
        provide_context_in_scope(form_scope, submit_ctx);

        let err_seq = NEXT_FORM_ERROR_ID.fetch_add(1, Ordering::Relaxed);
        let form_error_id = format!("nv-action-form-error-{err_seq}");
        let form_error_id_aria = form_error_id.clone();

        let error_alert = Show::new(
            move || ctrl.form_error().is_some(),
            move || {
                Text(move || ctrl.form_error().unwrap_or_default())
                    .debug_id(form_error_id.clone())
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Alert)
                            .live(AriaLive::Assertive),
                    )
            },
        );

        let node = self
            .node
            .aria(
                AriaProps::new()
                    .busy(move || ctrl.is_pending() || ctrl.is_validating())
                    .invalid(move || {
                        ctrl.form_error().is_some() || !ctrl.field_errors().is_empty()
                    })
                    .described_by(move || {
                        ctrl.form_error()
                            .map(|_| Cow::Owned(form_error_id_aria.clone()))
                    }),
            )
            .with(HtmlFormModifier {
                action: self.action,
                target: self.target,
                name: self.name,
            })
            .with(TypedEventModifier::<HtmlForm> {
                event: HtmlFormEvent::Submit,
                listener: Rc::new(move |ev_cx| {
                    let opt = opt_stored.try_with(Clone::clone).ok().flatten();
                    let text = ev_cx.event().text();
                    if text.is_empty() {
                        submit_authoritative_empty(
                            ctrl,
                            reset_on_success,
                            opt,
                            on_success,
                            on_error,
                            on_rejected,
                        );
                    } else {
                        ctrl.mark_dom_input_source();
                        match FormPairs::from_urlencoded_limited(text, DEFAULT_MAX_FORM_FIELDS) {
                            Ok(pairs) => {
                                submit_dom_pairs(
                                    ctrl,
                                    pairs,
                                    reset_on_success,
                                    opt,
                                    on_success,
                                    on_error,
                                    on_rejected,
                                );
                            }
                            Err(msg) => ctrl.set_form_error(msg),
                        }
                    }
                }),
            })
            .child(error_alert);

        in_scope(form_scope, || {
            node.mount(cx, target);
        });
    }
}
