//! Progressive [`ActionForm`] and [`use_action_form`] controller uniting 0-JS HTML
//! `<form method="post" novalidate>` PRG fallback (via `nativeview-web-html` `HtmlForm`) with
//! hydrated Web WASM and Native local `FormDecode` validation + CBOR RPC submission — with zero
//! `nativeview-ui` dependency.

use core::cell::Cell;
use core::marker::PhantomData;
use std::rc::Rc;

use nativeview_query::Shared;
use nativeview_reactive::{on_cleanup, Callback, LocalSignal, StoredValue};
use nativeview_rpc::{
    Action, CborCodec, DomainStatus, FormDecode, FormPairs, Procedure, RpcCodec, RpcError,
    DEFAULT_MAX_FORM_FIELDS,
};
use nativeview_style::TypedStyle;
use nativeview_view::{
    ChildTarget, IntoOptTextProp, IntoProp, Modifier, MountCx, Node, TypedEventModifier, View,
};
use nativeview_web_html::{FormMethod, HtmlForm, HtmlFormEvent};

use crate::action_hooks::{use_action, UseAction};

#[derive(Default)]
struct ActionFormState {
    values: Vec<(String, String)>,
    /// True iff `set_field` wrote controlled values since mount / `reset` / last DOM submit.
    /// Prevents an explicit empty DOM submit payload (`""`) from resurrecting stale controlled
    /// values once DOM-serialized payloads are driving the form.
    controlled_dirty: bool,
    field_errors: Vec<(String, String)>,
    form_error: Option<String>,
    submit_count: u32,
}

/// `Copy` reactive controller handle returned by [`use_action_form`].
///
/// Can be used standalone, wired into [`ActionForm::controller`], or wrapped directly by
/// `nativeview-ui` form components without circular crate dependencies.
pub struct UseActionForm<P: Procedure<Effect = Action> + 'static> {
    action: UseAction<P>,
    state: LocalSignal<ActionFormState>,
    mounted: StoredValue<Rc<Cell<bool>>>,
    _marker: PhantomData<fn() -> P>,
}

impl<P: Procedure<Effect = Action> + 'static> Clone for UseActionForm<P> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Procedure<Effect = Action> + 'static> Copy for UseActionForm<P> {}

impl<P> UseActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Returns the underlying [`UseAction<P>`] mutation handle.
    #[inline]
    pub fn action(&self) -> UseAction<P> {
        self.action
    }

    /// Returns `true` while a form submission RPC is in flight.
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.action.is_pending()
    }

    /// Updates controlled field `name` to `value` and clears any prior error for that field.
    pub fn set_field(&self, name: impl Into<String>, value: impl Into<String>) {
        let name = name.into();
        let value = value.into();
        let _ = self.state.try_write(|st| {
            if let Some((_, existing)) = st.values.iter_mut().find(|(k, _)| *k == name) {
                *existing = value;
            } else {
                st.values.push((name.clone(), value));
            }
            st.controlled_dirty = true;
            st.field_errors.retain(|(k, _)| *k != name);
            st.form_error = None;
        });
    }

    pub(crate) fn set_form_error(&self, message: impl Into<String>) {
        let message = message.into();
        let _ = self.state.try_write(|st| {
            st.field_errors.clear();
            st.form_error = Some(message);
        });
    }

    pub(crate) fn clear_controlled_dirty(&self) {
        let _ = self.state.try_write(|st| {
            st.controlled_dirty = false;
        });
    }

    pub(crate) fn has_controlled_values(&self) -> bool {
        self.state.with(|st| st.controlled_dirty)
    }

    /// Returns the current controlled value stored for field `name` (empty string if unset).
    pub fn field_value(&self, name: &str) -> String {
        self.state.with(|st| {
            st.values
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        })
    }

    /// Returns the active validation error message for field `name`, if any.
    pub fn field_error(&self, name: &str) -> Option<String> {
        self.state.with(|st| {
            st.field_errors
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, msg)| msg.clone())
        })
    }

    /// Returns all active `(field, message)` validation error pairs.
    pub fn field_errors(&self) -> Vec<(String, String)> {
        self.state.with(|st| st.field_errors.clone())
    }

    /// Returns the top-level non-field form error message, if any.
    pub fn form_error(&self) -> Option<String> {
        self.state.with(|st| st.form_error.clone())
    }

    /// Returns the number of successful submissions completed by this controller.
    pub fn submit_count(&self) -> u32 {
        self.state.with(|st| st.submit_count)
    }

    /// Clears all controlled values, field errors, form error, and underlying action state.
    pub fn reset(&self) {
        let _ = self.state.try_write(|st| {
            st.values.clear();
            st.controlled_dirty = false;
            st.field_errors.clear();
            st.form_error = None;
        });
        self.action.reset();
    }

    /// Validates `pairs` locally via `P::Args::from_form(&pairs)` (0ms inline field errors, zero
    /// network round-trip), blocks duplicate submissions while `is_pending()`, submits CBOR RPC
    /// in provider scope, applies server `DomainStatus::field_errors()` or `form_error`, and
    /// clears/resets ONLY on success.
    pub fn submit_pairs(
        &self,
        pairs: FormPairs,
        reset_on_success: bool,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        if self.action.is_pending() {
            return;
        }
        match P::Args::from_form(&pairs) {
            Err(field_errs) => {
                let list = field_errs.to_pairs();
                let _ = self.state.try_write(|st| {
                    st.field_errors = list;
                    st.form_error = None;
                });
            }
            Ok(typed_args) => {
                let (client, pending_guard) = self.action.begin_pending_guard();
                let req_seq = pending_guard.req_seq;
                let state = self.state;
                let action = self.action;
                let mounted_cb = self.mounted.with(Rc::clone);
                let _ = state.try_write(|st| {
                    st.field_errors.clear();
                    st.form_error = None;
                });
                action.spawn_in_provider(async move {
                    match action
                        .call_with_pending_guard(client, typed_args, pending_guard)
                        .await
                    {
                        Ok(reply) => {
                            if !action.is_latest_seq(req_seq) {
                                return;
                            }
                            let _ = state.try_write(|st| {
                                st.submit_count = st.submit_count.saturating_add(1);
                                st.field_errors.clear();
                                st.form_error = None;
                                if reset_on_success {
                                    st.values.clear();
                                    st.controlled_dirty = false;
                                }
                            });
                            if mounted_cb.get()
                                && let Some(cb) = on_success
                            {
                                let _ = cb.try_call(reply.value);
                            }
                        }
                        Err(err) => {
                            if !action.is_latest_seq(req_seq) {
                                return;
                            }
                            let _ = state.try_write(|st| match err.as_ref() {
                                RpcError::Domain { error, .. }
                                    if error.field_errors().is_some() =>
                                {
                                    if let Some(fe) = error.field_errors() {
                                        st.field_errors = fe.to_pairs();
                                        st.form_error = None;
                                    }
                                }
                                other => {
                                    st.field_errors.clear();
                                    st.form_error = Some(other.to_string());
                                }
                            });
                            if mounted_cb.get()
                                && let Some(cb) = on_error
                            {
                                let _ = cb.try_call(err);
                            }
                        }
                    }
                });
            }
        }
    }

    /// Submits the controller's currently stored field values.
    pub fn submit(
        &self,
        reset_on_success: bool,
        on_success: Option<Callback<P::Output>>,
        on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
    ) {
        let pairs = self
            .state
            .with(|st| FormPairs::from_pairs(st.values.clone()));
        self.submit_pairs(pairs, reset_on_success, on_success, on_error);
    }
}

/// Creates a `Copy` progressive form controller bound to RPC [`Action`] procedure `P`.
pub fn use_action_form<P>() -> UseActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
{
    let action = use_action::<P>();
    let state = LocalSignal::new(ActionFormState::default());
    let mounted_flag = Rc::new(Cell::new(true));
    let mounted_drop = Rc::clone(&mounted_flag);
    on_cleanup(move || {
        mounted_drop.set(false);
    });
    let mounted = StoredValue::new(mounted_flag);
    UseActionForm {
        action,
        state,
        mounted,
        _marker: PhantomData,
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

/// Progressive typed `<form method="post" novalidate>` view bound to RPC [`Action`] procedure `P`.
///
/// - On 0-JS browsers: renders semantic `<form method="post" action="..." novalidate>` targeting
///   `nativeview-server`'s `FormRoute` (`303 See Other` / `204 No Content` / `422`).
/// - On hydrated Web WASM and Native: handles [`HtmlFormEvent::Submit`] via local `FormDecode`
///   validation + CBOR RPC submission through [`UseActionForm<P>`].
pub struct ActionForm<P: Procedure<Effect = Action> + 'static> {
    action: String,
    target: Option<String>,
    name: Option<String>,
    controller: Option<UseActionForm<P>>,
    reset_on_success: bool,
    on_success: Option<Callback<P::Output>>,
    on_error: Option<Callback<Shared<RpcError<P::Error>>>>,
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
    /// Creates a new progressive [`ActionForm`] targeting HTTP `action` path (for 0-JS PRG).
    #[inline]
    pub fn new(action: impl Into<String>) -> Self {
        Self {
            action: action.into(),
            target: None,
            name: None,
            controller: None,
            reset_on_success: false,
            on_success: None,
            on_error: None,
            node: Node::new(),
        }
    }

    /// Sets HTML `<form target="...">` (e.g. `"nv-sink"` for 0-JS live streams).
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

    /// Binds an external [`UseActionForm<P>`] controller created via [`use_action_form`].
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
        let reset_on_success = self.reset_on_success;
        let on_success = self.on_success;
        let on_error = self.on_error;

        self.node
            .with(HtmlFormModifier {
                action: self.action,
                target: self.target,
                name: self.name,
            })
            .with(TypedEventModifier::<HtmlForm> {
                event: HtmlFormEvent::Submit,
                listener: Rc::new(move |ev_cx| {
                    let text = ev_cx.event().text();
                    if text.is_empty() {
                        if ctrl.has_controlled_values() {
                            ctrl.submit(reset_on_success, on_success, on_error);
                        } else {
                            ctrl.submit_pairs(
                                FormPairs::default(),
                                reset_on_success,
                                on_success,
                                on_error,
                            );
                        }
                    } else {
                        ctrl.clear_controlled_dirty();
                        match FormPairs::from_urlencoded_limited(text, DEFAULT_MAX_FORM_FIELDS) {
                            Ok(pairs) => {
                                ctrl.submit_pairs(pairs, reset_on_success, on_success, on_error);
                            }
                            Err(msg) => {
                                ctrl.set_form_error(msg);
                            }
                        }
                    }
                }),
            })
            .mount(cx, target);
    }
}
