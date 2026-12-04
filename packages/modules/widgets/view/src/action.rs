//! `nativeview-view` [`Modifier`] and `&mut Transaction` adapters for `nv.widget.action`,
//! `#[widget_action]`, and `#[widget_rpc]` handles — zero `TableAttr`, zero `dioxus-*`, zero
//! `nativeview-ui`.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    provide_context, try_use_context, FlatState, FlatStateOwned, LocalSignal, Signal,
};
use nativeview_store::{NodeId, Transaction};
use nativeview_tables::tables::Interaction;
use nativeview_view::{EventListener, Modifier, MountCx, TypedEventModifier};
use nativeview_widgets::{
    IntoRpcIntent, RpcWidgetIntent, WidgetAction, WidgetActionCall, WidgetActionRow,
    WidgetActionSpec, WidgetDomain, WidgetRpcCall, WidgetToggleActionCall, WidgetToggleRpcCall,
};

use crate::producer::try_use_widget_entry;

#[inline]
fn in_widget_batch_mode() -> bool {
    try_use_widget_entry().is_some()
}

fn write_action_parts(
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
        debug_assert!(
            false,
            "widget action payload exceeded MAX_ACTION_PAYLOAD_BYTES ({} B)",
            payload.len()
        );
        tx.detach::<WidgetAction>(node);
    }
    ok
}

fn spec_and_payload_to_row(spec: WidgetActionSpec, payload: Vec<u8>) -> WidgetActionRow {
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

/// [`Modifier`] attaching `nv.widget.action` (and its canonical `WidgetActionPayload` resource)
/// onto a `nativeview-view` node, with an optional app-mode `InteractionEvent::Press` handler or
/// toggle callback.
pub struct WidgetActionModifier {
    kind: ActionPayloadKind,
    on_press: Option<EventListener>,
    on_toggle: Option<Rc<dyn Fn(bool)>>,
}

impl WidgetActionModifier {
    fn table_only_spec(spec: WidgetActionSpec, payload: Vec<u8>) -> Self {
        Self {
            kind: ActionPayloadKind::Spec {
                spec,
                payload: Rc::from(payload),
            },
            on_press: None,
            on_toggle: None,
        }
    }

    fn with_press(
        spec: WidgetActionSpec,
        payload: Rc<[u8]>,
        handler: impl Fn() + 'static,
    ) -> Self {
        Self {
            kind: ActionPayloadKind::Spec { spec, payload },
            on_press: Some(Rc::new(move |_ev| handler())),
            on_toggle: None,
        }
    }

    fn with_toggle(
        spec: WidgetActionSpec,
        payload: Rc<[u8]>,
        handler: impl Fn(bool) + 'static,
    ) -> Self {
        Self {
            kind: ActionPayloadKind::Spec { spec, payload },
            on_press: None,
            on_toggle: Some(Rc::new(handler)),
        }
    }

    /// Writes the `nv.widget.action` table row directly onto `node` inside `tx`.
    pub fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        match &self.kind {
            ActionPayloadKind::Spec { spec, payload } => {
                write_action_parts(tx, node, *spec, payload)
            }
            ActionPayloadKind::Row(row) => {
                let ok = WidgetActionRow::write(tx, node, row);
                if !ok {
                    debug_assert!(
                        false,
                        "widget action payload exceeded MAX_ACTION_PAYLOAD_BYTES ({} B)",
                        row.payload.len()
                    );
                    tx.detach::<WidgetAction>(node);
                }
                ok
            }
        }
    }

    /// Invokes the app-mode toggle handler (if attached outside widget batch mode).
    #[inline]
    pub fn invoke_toggle(&self, checked: bool) -> bool {
        if let Some(ref f) = self.on_toggle {
            f(checked);
            true
        } else {
            false
        }
    }

    /// Returns `true` if this modifier carries an app-mode press listener.
    #[inline]
    pub fn has_press_handler(&self) -> bool {
        self.on_press.is_some()
    }

    /// Returns `true` if this modifier carries an app-mode toggle callback.
    #[inline]
    pub fn has_toggle_handler(&self) -> bool {
        self.on_toggle.is_some()
    }
}

impl Modifier for WidgetActionModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let _ = self.write_to(&mut cx.tx, node);
        if let Some(listener) = self.on_press {
            TypedEventModifier::<Interaction> {
                event: InteractionEvent::Press,
                listener,
            }
            .apply(cx, node);
        }
    }
}

/// Converts a raw [`WidgetActionRow`] into a table-only [`WidgetActionModifier`].
#[inline]
pub fn widget_action_modifier(row: WidgetActionRow) -> WidgetActionModifier {
    WidgetActionModifier {
        kind: ActionPayloadKind::Row(row),
        on_press: None,
        on_toggle: None,
    }
}

/// Converts a local `#[widget_action]` press handle into a table-only [`WidgetActionModifier`].
#[inline]
pub fn widget_press_action<Op: 'static>(call: WidgetActionCall<Op>) -> WidgetActionModifier {
    let (spec, payload, _) = call.into_parts();
    WidgetActionModifier::table_only_spec(spec, payload)
}

/// Converts a local `#[widget_action]` press handle into a [`WidgetActionModifier`] with an
/// app-mode `on_op` callback (automatically table-only inside widget batch sessions).
#[inline]
pub fn widget_press_action_with<Op: 'static>(
    call: WidgetActionCall<Op>,
    on_op: impl Fn(Op) + 'static,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    if in_widget_batch_mode() {
        return WidgetActionModifier::table_only_spec(spec, payload);
    }
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_press(spec, shared, move || {
        if let Ok(op) = dispatch(&for_cb, None) {
            on_op(op);
        }
    })
}

/// Converts a local `#[widget_action]` press handle into a [`WidgetActionModifier`] dispatching
/// into a contextual [`WidgetDomainDispatcher<D>`] in app mode (table-only inside widget batches).
#[inline]
pub fn widget_press_action_for_domain<D: WidgetDomain>(
    call: WidgetActionCall<D::Op>,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    if in_widget_batch_mode() {
        return WidgetActionModifier::table_only_spec(spec, payload);
    }
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    let captured = try_use_context::<WidgetDomainDispatcher<D>>();
    WidgetActionModifier::with_press(spec, shared, move || {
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
}

/// Converts a local `#[widget_action]` toggle handle into a table-only [`WidgetActionModifier`].
#[inline]
pub fn widget_toggle_action<Op: 'static>(call: WidgetToggleActionCall<Op>) -> WidgetActionModifier {
    let (spec, payload, _) = call.into_parts();
    WidgetActionModifier::table_only_spec(spec, payload)
}

/// Converts a local `#[widget_action]` toggle handle into a [`WidgetActionModifier`] with an
/// app-mode `on_op` callback (table-only inside widget batches).
#[inline]
pub fn widget_toggle_action_with<Op: 'static>(
    call: WidgetToggleActionCall<Op>,
    on_op: impl Fn(Op) + 'static,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    if in_widget_batch_mode() {
        return WidgetActionModifier::table_only_spec(spec, payload);
    }
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_toggle(spec, shared, move |checked| {
        if let Ok(op) = dispatch(&for_cb, Some(checked)) {
            on_op(op);
        }
    })
}

/// Converts a local `#[widget_action]` toggle handle into a [`WidgetActionModifier`] dispatching
/// into a contextual [`WidgetDomainDispatcher<D>`] in app mode (table-only inside widget batches).
#[inline]
pub fn widget_toggle_action_for_domain<D: WidgetDomain>(
    call: WidgetToggleActionCall<D::Op>,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    if in_widget_batch_mode() {
        return WidgetActionModifier::table_only_spec(spec, payload);
    }
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    let captured = try_use_context::<WidgetDomainDispatcher<D>>();
    WidgetActionModifier::with_toggle(spec, shared, move |checked| {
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
}

/// Converts a `#[widget_rpc]` press handle into a table-only [`WidgetActionModifier`].
#[inline]
pub fn widget_rpc_press_action<I: IntoRpcIntent>(call: WidgetRpcCall<I>) -> WidgetActionModifier {
    let (spec, payload, _) = call.into_parts();
    WidgetActionModifier::table_only_spec(spec, payload)
}

/// Converts a `#[widget_rpc]` press handle into a [`WidgetActionModifier`] with an app-mode
/// `on_intent` handler (table-only inside widget batches).
#[inline]
pub fn widget_rpc_press_action_with<I: IntoRpcIntent>(
    call: WidgetRpcCall<I>,
    on_intent: impl Fn(RpcWidgetIntent<I::Proc, I::Op>) + 'static,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    if in_widget_batch_mode() {
        return WidgetActionModifier::table_only_spec(spec, payload);
    }
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_press(spec, shared, move || {
        if let Ok(intent) = dispatch(&for_cb, None) {
            on_intent(intent.into_rpc_intent());
        }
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
/// `on_intent` handler (table-only inside widget batches).
#[inline]
pub fn widget_rpc_toggle_action_with<I: IntoRpcIntent>(
    call: WidgetToggleRpcCall<I>,
    on_intent: impl Fn(RpcWidgetIntent<I::Proc, I::Op>) + 'static,
) -> WidgetActionModifier {
    let (spec, payload, dispatch) = call.into_parts();
    if in_widget_batch_mode() {
        return WidgetActionModifier::table_only_spec(spec, payload);
    }
    let shared: Rc<[u8]> = Rc::from(payload);
    let for_cb = Rc::clone(&shared);
    WidgetActionModifier::with_toggle(spec, shared, move |checked| {
        if let Ok(intent) = dispatch(&for_cb, Some(checked)) {
            on_intent(intent.into_rpc_intent());
        }
    })
}

/// Extension trait attaching any `#[widget_action]` or `#[widget_rpc]` handle onto a
/// `nativeview-view` node (`Modifier`) or directly into an open `NodeStore` `&mut Transaction`.
pub trait WidgetActionCallExt: Sized {
    /// Converts this call handle into a table-only [`WidgetActionModifier`] for `.with(...)`.
    fn into_modifier(self) -> WidgetActionModifier;

    /// Writes `nv.widget.action` and its canonical payload directly onto `node` inside `tx`.
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool;

    /// Converts this call handle into an owned [`WidgetActionRow`].
    fn into_action_row(self) -> WidgetActionRow;
}

impl<Op: 'static> WidgetActionCallExt for WidgetActionCall<Op> {
    #[inline]
    fn into_modifier(self) -> WidgetActionModifier {
        widget_press_action(self)
    }

    #[inline]
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        let (spec, payload, _) = self.into_parts();
        write_action_parts(tx, node, spec, &payload)
    }

    #[inline]
    fn into_action_row(self) -> WidgetActionRow {
        let (spec, payload, _) = self.into_parts();
        spec_and_payload_to_row(spec, payload)
    }
}

impl<Op: 'static> WidgetActionCallExt for WidgetToggleActionCall<Op> {
    #[inline]
    fn into_modifier(self) -> WidgetActionModifier {
        widget_toggle_action(self)
    }

    #[inline]
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        let (spec, payload, _) = self.into_parts();
        write_action_parts(tx, node, spec, &payload)
    }

    #[inline]
    fn into_action_row(self) -> WidgetActionRow {
        let (spec, payload, _) = self.into_parts();
        spec_and_payload_to_row(spec, payload)
    }
}

impl<I: IntoRpcIntent> WidgetActionCallExt for WidgetRpcCall<I> {
    #[inline]
    fn into_modifier(self) -> WidgetActionModifier {
        widget_rpc_press_action(self)
    }

    #[inline]
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        let (spec, payload, _) = self.into_parts();
        write_action_parts(tx, node, spec, &payload)
    }

    #[inline]
    fn into_action_row(self) -> WidgetActionRow {
        let (spec, payload, _) = self.into_parts();
        spec_and_payload_to_row(spec, payload)
    }
}

impl<I: IntoRpcIntent> WidgetActionCallExt for WidgetToggleRpcCall<I> {
    #[inline]
    fn into_modifier(self) -> WidgetActionModifier {
        widget_rpc_toggle_action(self)
    }

    #[inline]
    fn write_to(self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        let (spec, payload, _) = self.into_parts();
        write_action_parts(tx, node, spec, &payload)
    }

    #[inline]
    fn into_action_row(self) -> WidgetActionRow {
        let (spec, payload, _) = self.into_parts();
        spec_and_payload_to_row(spec, payload)
    }
}
