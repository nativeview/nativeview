//! A copyable binding to a single registration, including stable control/label/caption ids.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{on_cleanup, try_use_context};
use nativeview_rpc::{Action, CborCodec, DomainStatus, FormDecode, Procedure, RpcCodec};
use nativeview_store::NodeId;
use nativeview_tables::tables::{AriaLive, DebugId, FocusRequestToken, Interaction};
use nativeview_view::{
    AriaProps, Modifier, MountCx, Prop, Text, TextView, TypedEventModifier, table_effect,
};

use super::UseActionForm;
use super::state::Field;
use super::view::ActionFormSubmitContext;

/// A field handle returned by [`UseActionForm::field`]. It follows a moved row and becomes
/// inert on removal, even if a different field later takes its place.
pub struct ActionField<P: Procedure<Effect = Action> + 'static> {
    ctrl: UseActionForm<P>,
    id: u64,
}

impl<P: Procedure<Effect = Action> + 'static> Copy for ActionField<P> {}
impl<P: Procedure<Effect = Action> + 'static> Clone for ActionField<P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P> UseActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Binds an existing field or reserves an identity for a control before its first edit.
    /// Use [`ActionField::label`], [`ActionField::control`] and [`ActionField::caption`] together.
    pub fn field(&self, name: &str) -> ActionField<P> {
        let id = self
            .state
            .try_with_untracked(|st| st.field(name).map(|f| f.id))
            .ok()
            .flatten()
            .or_else(|| {
                self.state
                    .try_write(|st| st.ensure(name).map(|f| f.id))
                    .ok()
                    .flatten()
            })
            .unwrap_or_default();
        ActionField { ctrl: *self, id }
    }
}

impl<P> ActionField<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    fn read<T: Default>(self, read: impl FnOnce(&Field) -> T) -> T {
        self.ctrl
            .state
            .try_with(|st| st.by_id(self.id).map(read))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// The current name for a native or HTML input, updated when its row moves.
    pub fn name(self) -> Option<String> {
        self.ctrl
            .state
            .try_with(|st| st.name(self.id))
            .ok()
            .flatten()
    }

    /// Reads the current controlled value reactively.
    pub fn value(self) -> String {
        self.read(|f| f.current().to_owned())
    }

    /// Edits this registration. A stale input event cannot recreate a removed field.
    pub fn set(self, value: impl Into<String>) {
        let value = value.into();
        self.ctrl.edit_value(value, |st| st.by_id_mut(self.id));
    }

    /// Current inline diagnostic, or `None` if valid.
    pub fn error(self) -> Option<String> {
        self.read(|f| f.message().map(str::to_owned))
    }

    /// Reads the diagnostic or helper without allocating. Disposed bindings return `None`.
    pub fn with_caption<R>(self, helper: &str, read: impl FnOnce(&str) -> R) -> Option<R> {
        self.ctrl
            .state
            .try_with(|st| {
                let f = st.by_id(self.id)?;
                Some(read(f.message().unwrap_or(helper)))
            })
            .ok()
            .flatten()
    }

    /// Stable control id to use as an HTML label's `for` value or a focus target key.
    pub fn label_for_id(self) -> String {
        format!("nv-form-{}-{}", self.ctrl.instance, self.id)
    }
    /// Id of the visible label.
    pub fn label_id(self) -> String {
        format!("{}-label", self.label_for_id())
    }
    /// Id of the single caption, shared by helper and error text.
    pub fn caption_id(self) -> String {
        format!("{}-caption", self.label_for_id())
    }

    /// Requests focus without incrementing the rejection counter.
    pub fn focus(self) {
        let _ = self.ctrl.state.try_write(|st| {
            if st.by_id(self.id).is_some_and(Field::focusable) {
                st.focus_error_target = None;
                st.label_focus = Some((self.id, st.token()));
            }
        });
    }

    /// Visible label that transfers focus on activation.
    pub fn label(self, text: impl Into<String>) -> TextView {
        Text(text.into())
            .debug_id(self.label_id())
            .aria(AriaProps::new().hidden(true))
            .on_press(move |_| self.focus())
    }

    /// A single polite live caption. Errors replace the helper until the field is corrected.
    pub fn caption(self, helper: impl Into<String>) -> TextView {
        let helper = helper.into();
        Text(move || self.error().unwrap_or_else(|| helper.clone()))
            .debug_id(self.caption_id())
            .aria(AriaProps::new().live(AriaLive::Polite))
    }

    /// Binds focus, Enter, blur and ARIA to the corresponding label and caption.
    pub fn control(self) -> ActionFormFieldModifier<P> {
        ActionFormFieldModifier {
            field: self,
            error_id: None,
            multiline: false,
            reset_on_success: false,
            reveal: None,
        }
    }
}

/// Modifier for a bound input. Can reveal the control using the caller's scroll controller
/// immediately before issuing an edge-triggered focus request.
pub struct ActionFormFieldModifier<P: Procedure<Effect = Action> + 'static> {
    field: ActionField<P>,
    error_id: Option<String>,
    multiline: bool,
    reset_on_success: bool,
    reveal: Option<Box<dyn Fn(NodeId)>>,
}

impl<P: Procedure<Effect = Action> + 'static> ActionFormFieldModifier<P> {
    /// Configures multiline behavior. Enter in a multiline control never submits.
    pub fn multiline(mut self, value: bool) -> Self {
        self.multiline = value;
        self
    }
    /// Registers a host-independent reveal callback, e.g. a scroll-into-view request.
    pub fn reveal_with(mut self, reveal: impl Fn(NodeId) + 'static) -> Self {
        self.reveal = Some(Box::new(reveal));
        self
    }
    pub(super) fn standalone(mut self, error_id: String, multiline: bool, reset: bool) -> Self {
        self.error_id = Some(error_id);
        self.multiline = multiline;
        self.reset_on_success = reset;
        self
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
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let field = self.field;
        let ctrl = field.ctrl;
        let state = ctrl.state;
        let id = field.id;
        let Ok(Some(owner)) = state.try_write(|st| {
            let owner = st.token();
            let f = st.by_id_mut(id)?;
            f.control = Some((owner, node));
            f.detached = false;
            Some(owner)
        }) else {
            return;
        };
        on_cleanup(move || {
            let _ = state.try_write(|st| {
                if let Some(f) = st.by_id_mut(id)
                    && f.control == Some((owner, node))
                {
                    f.control = None;
                    f.detached = true;
                    st.clear_focus(id);
                }
            });
        });

        let aria = AriaProps::new()
            .invalid(move || field.read(|f| f.message().is_some()))
            .busy(move || field.read(|f| f.validation.is_some()));
        if let Some(error_id) = self.error_id {
            aria.described_by(move || {
                field.read(|f| f.message().map(|_| Cow::Owned(error_id.clone())))
            })
            .apply(cx, node);
        } else {
            cx.tx.edit::<DebugId>(node).id(&field.label_for_id());
            aria.labelled_by(field.label_id())
                .described_by(field.caption_id())
                .apply(cx, node);
        }
        let request = Prop::Derived(Box::new(move || {
            state
                .try_with(|st| {
                    let f = st.by_id(id)?;
                    if f.control != Some((owner, node)) || !f.focusable() {
                        return None;
                    }
                    st.focus_error_target
                        .filter(|(target, _)| *target == id)
                        .map(|(_, seq)| (true, u64::from(seq)))
                        .or_else(|| {
                            st.label_focus
                                .filter(|(target, _)| *target == id)
                                .map(|(_, seq)| (false, seq))
                        })
                })
                .ok()
                .flatten()
        }));
        let mut last = None;
        table_effect(request, move |tx, node, next: &Option<(bool, u64)>| {
            let changed = last != *next;
            last = *next;
            if changed && let Some((true, seq)) = *next {
                let target = state
                    .try_with_untracked(|st| st.resolve_target(tx.store()))
                    .ok()
                    .flatten();
                if target != Some(id) {
                    let _ = state.try_write(|st| {
                        if st.focus_error_target == Some((id, seq as u32)) {
                            st.focus_error_target = target.map(|other| (other, seq as u32));
                        }
                    });
                    tx.edit::<Interaction>(node)
                        .focusable(true)
                        .autofocus(false);
                    return;
                }
            }
            let token = tx
                .store()
                .try_row::<Interaction>(node)
                .map_or(FocusRequestToken::None, |i| i.focus_request());
            let blocked = matches!(next, Some((false, _)))
                && super::focus::document_position(tx.store(), node).is_none();
            let error = next.is_some_and(|(error, _)| error) && !blocked;
            if changed && next.is_some() && !blocked {
                if let Some(reveal) = &self.reveal {
                    reveal(node);
                }
                tx.edit::<Interaction>(node).focus_request(token.next());
            }
            tx.edit::<Interaction>(node)
                .focusable(true)
                .autofocus(error);
        })
        .apply(cx, node);

        TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |_| {
                let _ = state.try_write(|st| st.clear_focus(id));
            }),
        }
        .apply(cx, node);
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::Blur,
            listener: Rc::new(move |_| {
                let _ = state.try_write(|st| {
                    if let Some(f) = st.by_id_mut(id) {
                        f.touched = true;
                    }
                });
            }),
        }
        .apply(cx, node);

        let context =
            try_use_context::<ActionFormSubmitContext<P>>().filter(|ctx| ctx.ctrl.state == state);
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                let ev = cx.event();
                if ev.key() == "Enter"
                    && !ev.is_composing()
                    && !ev.repeat()
                    && ev.key_code() != 229
                    && UseActionForm::<P>::should_submit_on_enter(self.multiline, ev.shift())
                    && state.is_alive()
                {
                    if ctrl.is_pending() || ctrl.is_validating() {
                        cx.prevent_default();
                    } else if let Some(ctx) = context {
                        if ctx.has_controller() || ctrl.has_authoritative_controlled_values() {
                            cx.prevent_default();
                            ctx.submit("");
                        }
                    } else if ctrl.has_authoritative_controlled_values() {
                        cx.prevent_default();
                        ctrl.submission(self.reset_on_success, None, None)
                            .run(super::submit::Source::Controlled);
                    }
                }
            }),
        }
        .apply(cx, node);
    }
}
