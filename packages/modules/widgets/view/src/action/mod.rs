//! `nativeview-view` [`Modifier`] and `&mut Transaction` adapters for `nv.widget.action`,
//! `#[widget_action]`, and `#[widget_rpc]` handles — zero `TableAttr`, zero `dioxus-*`, zero
//! `nativeview-ui`.

mod reactive;

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, InteractionEvent, NodeId as AbiNodeId, SurfaceId, TimestampUs};
use nativeview_reactive::{
    provide_context, try_use_context, FlatState, FlatStateOwned, LocalSignal, Signal,
};
use nativeview_store::{NodeId, Transaction};
use nativeview_tables::tables::Interaction;
use nativeview_view::{
    CustomEventModifier, EventListener, Modifier, MountCx, TypedEventModifier,
};
use nativeview_widgets::{
    IntoRpcIntent, RpcWidgetIntent, WidgetAction, WidgetActionCall, WidgetActionRow,
    WidgetActionSpec, WidgetDomain, WidgetRpcCall, WidgetToggleActionCall, WidgetToggleRpcCall,
};

use crate::producer::try_use_widget_entry;

pub use reactive::{
    widget_action_effect, InlineWidgetAction, StaticWidgetAction, WidgetActionCallExt,
    WriteWidgetAction,
};

/// Canonical custom event name dispatched on toggle widget-action nodes in app mode.
///
/// Hosts and tests push this event via [`push_widget_toggle_event`] or
/// `EventBatchBuf::push_custom(..., WIDGET_TOGGLE_EVENT, &[u8::from(checked)])`.
pub const WIDGET_TOGGLE_EVENT: &str = "toggle";

/// Appends a canonical toggle custom event (`WIDGET_TOGGLE_EVENT`) carrying `checked` onto `buf`.
#[inline]
pub fn push_widget_toggle_event(
    buf: &mut EventBatchBuf,
    surface: SurfaceId,
    node: AbiNodeId,
    timestamp: TimestampUs,
    checked: bool,
) {
    buf.push_custom(
        surface,
        node,
        timestamp,
        WIDGET_TOGGLE_EVENT,
        &[u8::from(checked)],
    );
}

#[inline]
fn decode_toggle_event_checked(data: &[u8]) -> Option<bool> {
    match data {
        [0] | b"false" | b"0" => Some(false),
        [1] | b"true" | b"1" => Some(true),
        _ => None,
    }
}

#[inline]
fn in_widget_batch_mode() -> bool {
    try_use_widget_entry().is_some()
}

pub(super) fn write_action_parts(
    tx: &mut Transaction<'_>,
    node: NodeId,
    spec: WidgetActionSpec,
    payload: &[u8],
) -> bool {
    let ok = WidgetActionRow::write_parts(
        tx,
        node,
        spec.action_id,
        spec.schema_hash,
        spec.flags,
        spec.codec,
        spec.route,
        payload,
    );
    if !ok {
        tx.detach::<WidgetAction>(node);
    }
    ok
}

pub(super) fn spec_and_payload_to_row(spec: WidgetActionSpec, payload: Vec<u8>) -> WidgetActionRow {
    WidgetActionRow {
        action_id: spec.action_id,
        schema_hash: spec.schema_hash,
        flags: spec.flags,
        codec: spec.codec,
        route: spec.route.to_owned(),
        payload,
    }
}

type DomainDispatchFn<Op> = Rc<dyn Fn(&Op)>;

/// App-mode reactive context dispatcher applying [`WidgetDomain::Op`] mutations synchronously onto
/// the app's live state store.
pub struct WidgetDomainDispatcher<D: WidgetDomain> {
    dispatch: DomainDispatchFn<D::Op>,
}

impl<D: WidgetDomain> Clone for WidgetDomainDispatcher<D> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            dispatch: Rc::clone(&self.dispatch),
        }
    }
}

impl<D: WidgetDomain> WidgetDomainDispatcher<D> {
    /// Creates a dispatcher backed by an arbitrary app-mode sink closure.
    #[inline]
    pub fn new(dispatch: impl Fn(&D::Op) + 'static) -> Self {
        Self {
            dispatch: Rc::new(dispatch),
        }
    }

    /// Creates a dispatcher mutating a live `LocalSignal<D>` via [`WidgetDomain::apply`].
    #[inline]
    pub fn from_local_signal(state: LocalSignal<D>) -> Self {
        Self::new(move |op| {
            state.with_mut(|d| d.apply(op));
        })
    }

    /// Creates a dispatcher mutating a live flat `Signal<D>` via [`WidgetDomain::apply`].
    #[inline]
    pub fn from_signal(state: Signal<D>) -> Self
    where
        D: FlatState + FlatStateOwned,
    {
        Self::new(move |op| {
            state.update(|d| d.apply(op));
        })
    }

    /// Dispatches `op` into the app's live domain store.
    #[inline]
    pub fn dispatch(&self, op: &D::Op) {
        (self.dispatch)(op);
    }
}

/// Provides a [`WidgetDomainDispatcher<D>`] backed by `state: LocalSignal<D>` into the current
/// reactive scope.
#[inline]
pub fn provide_widget_domain<D: WidgetDomain>(state: LocalSignal<D>) -> WidgetDomainDispatcher<D> {
    let dispatcher = WidgetDomainDispatcher::from_local_signal(state);
    provide_context(dispatcher.clone());
    dispatcher
}

/// Provides a [`WidgetDomainDispatcher<D>`] backed by a flat `Signal<D>` into the current reactive
/// scope.
#[inline]
pub fn provide_widget_domain_flat<D: WidgetDomain + FlatState + FlatStateOwned>(
    state: Signal<D>,
) -> WidgetDomainDispatcher<D> {
    let dispatcher = WidgetDomainDispatcher::from_signal(state);
    provide_context(dispatcher.clone());
    dispatcher
}

/// Provides a custom [`WidgetDomainDispatcher<D>`] into the current reactive scope.
#[inline]
pub fn provide_widget_domain_dispatcher<D: WidgetDomain>(dispatcher: WidgetDomainDispatcher<D>) {
    provide_context(dispatcher);
}

enum ActionPayloadKind {
    Spec {
        spec: WidgetActionSpec,
        payload: Rc<[u8]>,
    },
    Row(WidgetActionRow),
}

type PressFactory = Box<dyn FnOnce() -> EventListener>;
type ToggleFactory = Box<dyn FnOnce() -> Rc<dyn Fn(bool)>>;

enum ActionHandler {
    None,
    Press(PressFactory),
    Toggle(ToggleFactory),
}

/// [`Modifier`] attaching `nv.widget.action` (and its canonical `WidgetActionPayload` resource)
/// onto a `nativeview-view` node, with an optional app-mode `InteractionEvent::Press` or
/// [`WIDGET_TOGGLE_EVENT`] listener resolved lazily at [`Modifier::apply`] mount time.
pub struct WidgetActionModifier {
    kind: ActionPayloadKind,
    handler: ActionHandler,
}

impl WidgetActionModifier {
    fn table_only_spec(spec: WidgetActionSpec, payload: Vec<u8>) -> Self {
        Self {
            kind: ActionPayloadKind::Spec {
                spec,
                payload: Rc::from(payload),
            },
            handler: ActionHandler::None,
        }
    }

    fn with_press_factory(
        spec: WidgetActionSpec,
        payload: Rc<[u8]>,
        factory: impl FnOnce() -> EventListener + 'static,
    ) -> Self {
        Self {
            kind: ActionPayloadKind::Spec { spec, payload },
            handler: ActionHandler::Press(Box::new(factory)),
        }
    }

    fn with_toggle_factory(
        spec: WidgetActionSpec,
        payload: Rc<[u8]>,
        factory: impl FnOnce() -> Rc<dyn Fn(bool)> + 'static,
    ) -> Self {
        Self {
            kind: ActionPayloadKind::Spec { spec, payload },
            handler: ActionHandler::Toggle(Box::new(factory)),
        }
    }

    /// Writes the `nv.widget.action` table row directly onto `node` inside `tx`.
    /// Returns `false` (and detaches `WidgetAction`) when the payload exceeds
    /// `MAX_ACTION_PAYLOAD_BYTES`.
    pub fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        match &self.kind {
            ActionPayloadKind::Spec { spec, payload } => {
                write_action_parts(tx, node, *spec, payload)
            }
            ActionPayloadKind::Row(row) => {
                let ok = WidgetActionRow::write(tx, node, row);
                if !ok {
                    tx.detach::<WidgetAction>(node);
                }
                ok
            }
        }
    }

    /// Returns `true` if this modifier carries an app-mode press listener factory.
    #[inline]
    pub fn has_press_handler(&self) -> bool {
        matches!(self.handler, ActionHandler::Press(_))
    }

    /// Returns `true` if this modifier carries an app-mode toggle listener factory.
    #[inline]
    pub fn has_toggle_handler(&self) -> bool {
        matches!(self.handler, ActionHandler::Toggle(_))
    }
}

impl Modifier for WidgetActionModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        if !self.write_to(&mut cx.tx, node) {
            return;
        }
        if in_widget_batch_mode() {
            return;
        }
        match self.handler {
            ActionHandler::None => {}
            ActionHandler::Press(build_listener) => {
                TypedEventModifier::<Interaction> {
                    event: InteractionEvent::Press,
                    listener: build_listener(),
                }
                .apply(cx, node);
            }
            ActionHandler::Toggle(build_toggle) => {
                let on_toggle = build_toggle();
                CustomEventModifier {
                    name: Cow::Borrowed(WIDGET_TOGGLE_EVENT),
                    listener: Rc::new(move |ev| {
                        if let Some(checked) = decode_toggle_event_checked(ev.event().custom_data())
                        {
                            on_toggle(checked);
                        }
                    }),
                }
                .apply(cx, node);
            }
        }
    }
}

/// Converts a raw [`WidgetActionRow`] into a table-only [`WidgetActionModifier`].
#[inline]
pub fn widget_action_modifier(row: WidgetActionRow) -> WidgetActionModifier {
    WidgetActionModifier {
        kind: ActionPayloadKind::Row(row),
        handler: ActionHandler::None,
    }
}

/// Converts a local `#[widget_action]` press handle into a table-only [`WidgetActionModifier`].
#[inline]
pub fn widget_press_action<Op: 'static>(call: WidgetActionCall<Op>) -> WidgetActionModifier {
    let (spec, payload, _) = call.into_parts();
    WidgetActionModifier::table_only_spec(spec, payload)
}

/// Converts a local `#[widget_action]` press handle into a [`WidgetActionModifier`] with an
/// app-mode `on_op` callback (resolved lazily at mount time; table-only inside widget batches).
#[inline]
pub fn widget_press_action_with<Op: 'static>(
    call: WidgetActionCall<Op>,
    on_op: impl Fn(Op) + 'static,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_press_factory(spec, shared, move || {
        Rc::new(move |_ev| {
            if let Ok(op) = dispatch(&for_cb, None) {
                on_op(op);
            }
        })
    })
}

/// Converts a local `#[widget_action]` press handle into a [`WidgetActionModifier`] dispatching
/// into a contextual [`WidgetDomainDispatcher<D>`] resolved at [`Modifier::apply`] mount time
/// (table-only inside widget batches).
#[inline]
pub fn widget_press_action_for_domain<D: WidgetDomain>(
    call: WidgetActionCall<D::Op>,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_press_factory(spec, shared, move || {
        let captured = try_use_context::<WidgetDomainDispatcher<D>>();
        Rc::new(move |_ev| {
            let Some(dispatcher) = captured
                .clone()
                .or_else(try_use_context::<WidgetDomainDispatcher<D>>)
            else {
                return;
            };
            if let Ok(op) = dispatch(&for_cb, None) {
                dispatcher.dispatch(&op);
            }
        })
    })
}

/// Converts a local `#[widget_action]` toggle handle into a table-only [`WidgetActionModifier`].
#[inline]
pub fn widget_toggle_action<Op: 'static>(call: WidgetToggleActionCall<Op>) -> WidgetActionModifier {
    let (spec, payload, _) = call.into_parts();
    WidgetActionModifier::table_only_spec(spec, payload)
}

/// Converts a local `#[widget_action]` toggle handle into a [`WidgetActionModifier`] with an
/// app-mode `on_op` callback wired to [`WIDGET_TOGGLE_EVENT`] (table-only inside widget batches).
#[inline]
pub fn widget_toggle_action_with<Op: 'static>(
    call: WidgetToggleActionCall<Op>,
    on_op: impl Fn(Op) + 'static,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_toggle_factory(spec, shared, move || {
        Rc::new(move |checked| {
            if let Ok(op) = dispatch(&for_cb, Some(checked)) {
                on_op(op);
            }
        })
    })
}

/// Converts a local `#[widget_action]` toggle handle into a [`WidgetActionModifier`] dispatching
/// [`WIDGET_TOGGLE_EVENT`] into a contextual [`WidgetDomainDispatcher<D>`] resolved at mount time
/// (table-only inside widget batches).
#[inline]
pub fn widget_toggle_action_for_domain<D: WidgetDomain>(
    call: WidgetToggleActionCall<D::Op>,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_toggle_factory(spec, shared, move || {
        let captured = try_use_context::<WidgetDomainDispatcher<D>>();
        Rc::new(move |checked| {
            let Some(dispatcher) = captured
                .clone()
                .or_else(try_use_context::<WidgetDomainDispatcher<D>>)
            else {
                return;
            };
            if let Ok(op) = dispatch(&for_cb, Some(checked)) {
                dispatcher.dispatch(&op);
            }
        })
    })
}

/// Converts a `#[widget_rpc]` press handle into a table-only [`WidgetActionModifier`].
#[inline]
pub fn widget_rpc_press_action<I: IntoRpcIntent>(call: WidgetRpcCall<I>) -> WidgetActionModifier {
    let (spec, payload, _) = call.into_parts();
    WidgetActionModifier::table_only_spec(spec, payload)
}

/// Converts a `#[widget_rpc]` press handle into a [`WidgetActionModifier`] with an app-mode
/// `on_intent` handler (resolved lazily at mount time; table-only inside widget batches).
#[inline]
pub fn widget_rpc_press_action_with<I: IntoRpcIntent>(
    call: WidgetRpcCall<I>,
    on_intent: impl Fn(RpcWidgetIntent<I::Proc, I::Op>) + 'static,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_press_factory(spec, shared, move || {
        Rc::new(move |_ev| {
            if let Ok(intent) = dispatch(&for_cb, None) {
                on_intent(intent.into_rpc_intent());
            }
        })
    })
}

/// Converts a `#[widget_rpc]` toggle handle into a table-only [`WidgetActionModifier`].
#[inline]
pub fn widget_rpc_toggle_action<I: IntoRpcIntent>(
    call: WidgetToggleRpcCall<I>,
) -> WidgetActionModifier {
    let (spec, payload, _) = call.into_parts();
    WidgetActionModifier::table_only_spec(spec, payload)
}

/// Converts a `#[widget_rpc]` toggle handle into a [`WidgetActionModifier`] with an app-mode
/// `on_intent` handler wired to [`WIDGET_TOGGLE_EVENT`] (table-only inside widget batches).
#[inline]
pub fn widget_rpc_toggle_action_with<I: IntoRpcIntent>(
    call: WidgetToggleRpcCall<I>,
    on_intent: impl Fn(RpcWidgetIntent<I::Proc, I::Op>) + 'static,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_toggle_factory(spec, shared, move || {
        Rc::new(move |checked| {
            if let Ok(intent) = dispatch(&for_cb, Some(checked)) {
                on_intent(intent.into_rpc_intent());
            }
        })
    })
}
