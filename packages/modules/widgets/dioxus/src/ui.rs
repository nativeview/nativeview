//! Ergonomic `nativeview-ui` & Dioxus integration for `nv.widget.style` and `nv.widget.action`.
//!
//! - [`widget_style()`] / [`WidgetStyleBuilder`] / [`widget_style_attr`]: zero-wrapper attachment
//!   of `nv.widget.style` hints onto any `nativeview-ui` component (`Card { nv_table: widget_style().accentable().into(), ... }`).
//! - [`PressAction`] / [`ToggleAction`] adapters converting `#[widget_action]` and `#[widget_rpc]`
//!   handles into `nativeview_dioxus::PressAction` and `nativeview_dioxus::ToggleAction`, attaching
//!   `nv.widget.action` with canonical [`nativeview_widgets::WidgetActionPayload`] resources plus
//!   optional app-mode [`WidgetDomain::apply`] or (`app-rpc` feature) `DioxusQueryBridge` dispatch.

use std::rc::Rc;

use dioxus_core::{AttributeValue, IntoAttributeValue};
use dioxus_signals::{Signal, WritableExt};
use nativeview_dioxus::{table_attr, PressAction, TableAttr, ToggleAction};
use nativeview_store::{NodeId, Transaction};
use nativeview_widgets::{
    ImageAccentMode, IntoRpcIntent, RpcWidgetIntent, WidgetAction, WidgetActionCall,
    WidgetActionRow, WidgetActionSpec, WidgetDomain, WidgetRpcCall, WidgetStyle, WidgetStyleRow,
    WidgetToggleActionCall, WidgetToggleRpcCall,
};

#[cfg(feature = "app-rpc")]
use nativeview_query::OptimisticTx;
#[cfg(feature = "app-rpc")]
use nativeview_query_dioxus::DioxusQueryBridge;
#[cfg(feature = "app-rpc")]
use nativeview_rpc::{Action as RpcAction, CborCodec, Procedure, RpcCodec};

use crate::producer::try_use_widget_entry;

/// Converts a [`WidgetStyleRow`] into a value-diffing [`TableAttr`] for `nv.widget.style`.
///
/// Equal rows across renders skip rewriting; removing the attribute detaches `nv.widget.style`.
#[inline]
pub fn widget_style_attr(row: WidgetStyleRow) -> TableAttr {
    table_attr::<WidgetStyle, WidgetStyleRow>(row, WidgetStyleRow::write)
}

/// Fluent builder for `nv.widget.style` (`nv_table: widget_style().accentable().into()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WidgetStyleBuilder {
    row: WidgetStyleRow,
}

/// Starts a fluent [`WidgetStyleBuilder`] for attaching `nv.widget.style` onto any `nativeview-ui`
/// component or raw RSX element without wrapper views.
#[inline]
pub const fn widget_style() -> WidgetStyleBuilder {
    WidgetStyleBuilder::new()
}

impl WidgetStyleBuilder {
    /// Creates an empty builder with default [`WidgetStyleRow`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            row: WidgetStyleRow::new(),
        }
    }

    /// Creates a builder seeded from an existing [`WidgetStyleRow`].
    #[inline]
    pub const fn from_row(row: WidgetStyleRow) -> Self {
        Self { row }
    }

    /// Marks this node accentable in iOS 18+ tinted/accented widget modes.
    #[inline]
    pub const fn accentable(self) -> Self {
        self.accentable_if(true)
    }

    /// Conditionally sets the `WIDGET_STYLE_ACCENTABLE` bit.
    #[inline]
    pub const fn accentable_if(mut self, enabled: bool) -> Self {
        self.row = self.row.accentable(enabled);
        self
    }

    /// Marks this node privacy-sensitive (redacted on locked Lock Screens).
    #[inline]
    pub const fn privacy_sensitive(self) -> Self {
        self.privacy_sensitive_if(true)
    }

    /// Conditionally sets the `WIDGET_STYLE_PRIVACY_SENSITIVE` bit.
    #[inline]
    pub const fn privacy_sensitive_if(mut self, enabled: bool) -> Self {
        self.row = self.row.privacy_sensitive(enabled);
        self
    }

    /// Opts this node into OS container-relative corner rounding.
    #[inline]
    pub const fn container_relative_shape(self) -> Self {
        self.container_relative_shape_if(true)
    }

    /// Conditionally sets the `WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE` bit.
    #[inline]
    pub const fn container_relative_shape_if(mut self, enabled: bool) -> Self {
        self.row = self.row.container_relative_shape(enabled);
        self
    }

    /// Sets the tinted/accented image rendering mode.
    #[inline]
    pub const fn image_accent_mode(mut self, mode: ImageAccentMode) -> Self {
        self.row = self.row.image_accent_mode(mode);
        self
    }

    /// Extracts the built [`WidgetStyleRow`].
    #[inline]
    pub const fn into_row(self) -> WidgetStyleRow {
        self.row
    }

    /// Converts this builder into a [`TableAttr`].
    #[inline]
    pub fn to_table_attr(self) -> TableAttr {
        widget_style_attr(self.row)
    }
}

impl From<WidgetStyleBuilder> for TableAttr {
    #[inline]
    fn from(builder: WidgetStyleBuilder) -> Self {
        builder.to_table_attr()
    }
}

impl IntoAttributeValue for WidgetStyleBuilder {
    #[inline]
    fn into_value(self) -> AttributeValue {
        self.to_table_attr().into_value()
    }
}

#[derive(Clone, PartialEq, Eq)]
struct CompactWidgetAction {
    spec: WidgetActionSpec,
    payload: Rc<[u8]>,
}

fn write_compact_action(tx: &mut Transaction<'_>, node: NodeId, data: &CompactWidgetAction) {
    let ok = WidgetActionRow::write_parts(
        tx,
        node,
        data.spec.action_id,
        data.spec.schema_hash,
        data.spec.flags,
        data.spec.codec,
        data.spec.route,
        &data.payload,
    );
    if !ok {
        debug_assert!(
            false,
            "widget action payload exceeded MAX_ACTION_PAYLOAD_BYTES ({} B)",
            data.payload.len()
        );
        tx.detach::<WidgetAction>(node);
    }
}

#[inline]
fn compact_action_attr(spec: WidgetActionSpec, payload: Rc<[u8]>) -> TableAttr {
    table_attr::<WidgetAction, CompactWidgetAction>(
        CompactWidgetAction { spec, payload },
        write_compact_action,
    )
}

fn write_widget_action_row(tx: &mut Transaction<'_>, node: NodeId, row: &WidgetActionRow) {
    if !WidgetActionRow::write(tx, node, row) {
        debug_assert!(
            false,
            "widget action payload exceeded MAX_ACTION_PAYLOAD_BYTES ({} B)",
            row.payload.len()
        );
        tx.detach::<WidgetAction>(node);
    }
}

/// Converts a [`WidgetActionRow`] into a value-diffing [`TableAttr`] writing `nv.widget.action`
/// and its canonical [`nativeview_widgets::WidgetActionPayload`] resource onto `NodeStore`.
#[inline]
pub fn widget_action_attr(row: WidgetActionRow) -> TableAttr {
    table_attr::<WidgetAction, WidgetActionRow>(row, write_widget_action_row)
}

#[inline]
fn in_widget_batch_mode() -> bool {
    try_use_widget_entry().is_some()
}

type DomainDispatchFn<Op> = Rc<dyn Fn(&Op)>;

/// App-mode Dioxus context dispatcher applying [`WidgetDomain::Op`] mutations synchronously onto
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

    /// Creates a dispatcher mutating a live Dioxus `Signal<D>` via [`WidgetDomain::apply`].
    #[inline]
    pub fn from_signal(state: Signal<D>) -> Self {
        Self::new(move |op| {
            let mut sig = state;
            sig.write().apply(op);
        })
    }

    /// Dispatches `op` into the app's live domain store.
    #[inline]
    pub fn dispatch(&self, op: &D::Op) {
        (self.dispatch)(op);
    }
}

/// Provides a [`WidgetDomainDispatcher<D>`] backed by `state` into the current Dioxus scope so
/// `press_action_for_domain::<D>` and `toggle_action_for_domain::<D>` dispatch into app state.
#[inline]
pub fn provide_widget_domain<D: WidgetDomain>(state: Signal<D>) -> WidgetDomainDispatcher<D> {
    let dispatcher = WidgetDomainDispatcher::from_signal(state);
    dioxus_core::provide_context(dispatcher.clone());
    dispatcher
}

/// Provides a custom [`WidgetDomainDispatcher<D>`] into the current Dioxus scope.
#[inline]
pub fn provide_widget_domain_dispatcher<D: WidgetDomain>(dispatcher: WidgetDomainDispatcher<D>) {
    dioxus_core::provide_context(dispatcher);
}

#[inline]
fn table_only_press(spec: WidgetActionSpec, payload: Vec<u8>) -> PressAction {
    PressAction::table_only(compact_action_attr(spec, Rc::from(payload)))
}

#[inline]
fn table_only_toggle(spec: WidgetActionSpec, payload: Vec<u8>) -> ToggleAction {
    ToggleAction::table_only(compact_action_attr(spec, Rc::from(payload)))
}

/// Converts a local `#[widget_action]` press handle into a table-only [`PressAction`] (widget mode).
#[inline]
pub fn press_action<Op: 'static>(call: WidgetActionCall<Op>) -> PressAction {
    let (spec, payload, _) = call.into_parts();
    table_only_press(spec, payload)
}

/// Converts a local `#[widget_action]` press handle into a [`PressAction`] with an explicit
/// app-mode `on_op` callback (automatically short-circuits to `table_only` inside widget batches).
#[inline]
pub fn press_action_with<Op: 'static>(
    call: WidgetActionCall<Op>,
    on_op: impl Fn(Op) + 'static,
) -> PressAction {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let attr = compact_action_attr(spec, Rc::clone(&shared));
    if in_widget_batch_mode() {
        return PressAction::table_only(attr);
    }
    PressAction::new(attr, move || {
        if let Ok(op) = dispatch(&shared, None) {
            on_op(op);
        }
    })
}

/// Converts a local `#[widget_action]` press handle into a [`PressAction`] that attaches
/// `nv.widget.action` AND dispatches into a contextual [`WidgetDomainDispatcher<D>`] in app mode
/// via non-hook `try_consume_context` inside the invoke closure (safe inside loops).
#[inline]
pub fn press_action_for_domain<D: WidgetDomain>(call: WidgetActionCall<D::Op>) -> PressAction {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let attr = compact_action_attr(spec, Rc::clone(&shared));
    if in_widget_batch_mode() {
        return PressAction::table_only(attr);
    }
    let captured = dioxus_core::try_consume_context::<WidgetDomainDispatcher<D>>();
    PressAction::new(attr, move || {
        let Some(dispatcher) = captured
            .clone()
            .or_else(dioxus_core::try_consume_context::<WidgetDomainDispatcher<D>>)
        else {
            return;
        };
        if let Ok(op) = dispatch(&shared, None) {
            dispatcher.dispatch(&op);
        }
    })
}

/// Converts a local `#[widget_action]` toggle handle into a table-only [`ToggleAction`] (widget mode).
#[inline]
pub fn toggle_action<Op: 'static>(call: WidgetToggleActionCall<Op>) -> ToggleAction {
    let (spec, payload, _) = call.into_parts();
    table_only_toggle(spec, payload)
}

/// Converts a local `#[widget_action]` toggle handle into a [`ToggleAction`] with an explicit
/// app-mode `on_op` callback (automatically short-circuits to `table_only` inside widget batches).
#[inline]
pub fn toggle_action_with<Op: 'static>(
    call: WidgetToggleActionCall<Op>,
    on_op: impl Fn(Op) + 'static,
) -> ToggleAction {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let attr = compact_action_attr(spec, Rc::clone(&shared));
    if in_widget_batch_mode() {
        return ToggleAction::table_only(attr);
    }
    ToggleAction::new(attr, move |checked| {
        if let Ok(op) = dispatch(&shared, Some(checked)) {
            on_op(op);
        }
    })
}

/// Converts a local `#[widget_action]` toggle handle into a [`ToggleAction`] that attaches
/// `nv.widget.action` AND dispatches into a contextual [`WidgetDomainDispatcher<D>`] in app mode
/// via non-hook `try_consume_context` inside the invoke closure (safe inside loops).
#[inline]
pub fn toggle_action_for_domain<D: WidgetDomain>(
    call: WidgetToggleActionCall<D::Op>,
) -> ToggleAction {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let attr = compact_action_attr(spec, Rc::clone(&shared));
    if in_widget_batch_mode() {
        return ToggleAction::table_only(attr);
    }
    let captured = dioxus_core::try_consume_context::<WidgetDomainDispatcher<D>>();
    ToggleAction::new(attr, move |checked| {
        let Some(dispatcher) = captured
            .clone()
            .or_else(dioxus_core::try_consume_context::<WidgetDomainDispatcher<D>>)
        else {
            return;
        };
        if let Ok(op) = dispatch(&shared, Some(checked)) {
            dispatcher.dispatch(&op);
        }
    })
}

/// Converts a `#[widget_rpc]` press handle into a table-only [`PressAction`] (widget mode, zero
/// `nativeview-query` / `tokio` dependency).
#[inline]
pub fn rpc_press_action<I: IntoRpcIntent>(call: WidgetRpcCall<I>) -> PressAction {
    let (spec, payload, _) = call.into_parts();
    table_only_press(spec, payload)
}

/// Converts a `#[widget_rpc]` press handle into a [`PressAction`] with a custom app-mode handler.
#[inline]
pub fn rpc_press_action_with<I: IntoRpcIntent>(
    call: WidgetRpcCall<I>,
    on_intent: impl Fn(RpcWidgetIntent<I::Proc, I::Op>) + 'static,
) -> PressAction {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let attr = compact_action_attr(spec, Rc::clone(&shared));
    if in_widget_batch_mode() {
        return PressAction::table_only(attr);
    }
    PressAction::new(attr, move || {
        if let Ok(intent) = dispatch(&shared, None) {
            on_intent(intent.into_rpc_intent());
        }
    })
}

/// Converts a `#[widget_rpc]` toggle handle into a table-only [`ToggleAction`] (widget mode).
#[inline]
pub fn rpc_toggle_action<I: IntoRpcIntent>(call: WidgetToggleRpcCall<I>) -> ToggleAction {
    let (spec, payload, _) = call.into_parts();
    table_only_toggle(spec, payload)
}

/// Converts a `#[widget_rpc]` toggle handle into a [`ToggleAction`] with a custom app-mode handler.
#[inline]
pub fn rpc_toggle_action_with<I: IntoRpcIntent>(
    call: WidgetToggleRpcCall<I>,
    on_intent: impl Fn(RpcWidgetIntent<I::Proc, I::Op>) + 'static,
) -> ToggleAction {
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let attr = compact_action_attr(spec, Rc::clone(&shared));
    if in_widget_batch_mode() {
        return ToggleAction::table_only(attr);
    }
    ToggleAction::new(attr, move |checked| {
        if let Ok(intent) = dispatch(&shared, Some(checked)) {
            on_intent(intent.into_rpc_intent());
        }
    })
}

/// App-mode `#[widget_rpc]` press adapter executing through `DioxusQueryBridge` via non-hook
/// `try_consume_context::<DioxusQueryBridge>()` inside the invoke closure (safe in loops).
#[cfg(feature = "app-rpc")]
pub fn rpc_press_action_app<I>(call: WidgetRpcCall<I>) -> PressAction
where
    I: IntoRpcIntent,
    I::Proc: Procedure<Effect = RpcAction>,
    CborCodec: RpcCodec<<I::Proc as Procedure>::Args>
        + RpcCodec<<I::Proc as Procedure>::Output>
        + RpcCodec<<I::Proc as Procedure>::Error>,
{
    rpc_press_action_app_optimistic(call, |_, _| {})
}

/// App-mode `#[widget_rpc]` press adapter applying an optimistic `OptimisticTx` patch derived from
/// `RpcWidgetIntent::optimistic` synchronously before spawning the RPC in `QueryClientProvider`'s
/// scope via `DioxusQueryBridge::run_optimistic_action`.
#[cfg(feature = "app-rpc")]
pub fn rpc_press_action_app_optimistic<I, Opt>(
    call: WidgetRpcCall<I>,
    optimistic: Opt,
) -> PressAction
where
    I: IntoRpcIntent,
    I::Proc: Procedure<Effect = RpcAction>,
    CborCodec: RpcCodec<<I::Proc as Procedure>::Args>
        + RpcCodec<<I::Proc as Procedure>::Output>
        + RpcCodec<<I::Proc as Procedure>::Error>,
    Opt: Fn(&I::Op, &mut OptimisticTx<'_, CborCodec>) + 'static,
{
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let attr = compact_action_attr(spec, Rc::clone(&shared));
    if in_widget_batch_mode() {
        return PressAction::table_only(attr);
    }
    let optimistic = Rc::new(optimistic);
    let captured_bridge = dioxus_core::try_consume_context::<DioxusQueryBridge>();
    PressAction::new(attr, move || {
        let Some(bridge) = captured_bridge
            .clone()
            .or_else(dioxus_core::try_consume_context::<DioxusQueryBridge>)
        else {
            return;
        };
        let Ok(raw_intent) = dispatch(&shared, None) else {
            return;
        };
        dispatch_rpc_intent_via_bridge::<I, Opt>(&bridge, raw_intent.into_rpc_intent(), &optimistic);
    })
}

/// App-mode `#[widget_rpc]` toggle adapter executing through `DioxusQueryBridge` via non-hook
/// `try_consume_context::<DioxusQueryBridge>()` inside the invoke closure (safe in loops).
#[cfg(feature = "app-rpc")]
pub fn rpc_toggle_action_app<I>(call: WidgetToggleRpcCall<I>) -> ToggleAction
where
    I: IntoRpcIntent,
    I::Proc: Procedure<Effect = RpcAction>,
    CborCodec: RpcCodec<<I::Proc as Procedure>::Args>
        + RpcCodec<<I::Proc as Procedure>::Output>
        + RpcCodec<<I::Proc as Procedure>::Error>,
{
    rpc_toggle_action_app_optimistic(call, |_, _| {})
}

/// App-mode `#[widget_rpc]` toggle adapter applying an optimistic `OptimisticTx` patch derived
/// from `RpcWidgetIntent::optimistic` synchronously before spawning the RPC in
/// `QueryClientProvider`'s scope via `DioxusQueryBridge::run_optimistic_action`.
#[cfg(feature = "app-rpc")]
pub fn rpc_toggle_action_app_optimistic<I, Opt>(
    call: WidgetToggleRpcCall<I>,
    optimistic: Opt,
) -> ToggleAction
where
    I: IntoRpcIntent,
    I::Proc: Procedure<Effect = RpcAction>,
    CborCodec: RpcCodec<<I::Proc as Procedure>::Args>
        + RpcCodec<<I::Proc as Procedure>::Output>
        + RpcCodec<<I::Proc as Procedure>::Error>,
    Opt: Fn(&I::Op, &mut OptimisticTx<'_, CborCodec>) + 'static,
{
    let (spec, payload, dispatch) = call.into_parts();
    let shared: Rc<[u8]> = Rc::from(payload);
    let attr = compact_action_attr(spec, Rc::clone(&shared));
    if in_widget_batch_mode() {
        return ToggleAction::table_only(attr);
    }
    let optimistic = Rc::new(optimistic);
    let captured_bridge = dioxus_core::try_consume_context::<DioxusQueryBridge>();
    ToggleAction::new(attr, move |checked| {
        let Some(bridge) = captured_bridge
            .clone()
            .or_else(dioxus_core::try_consume_context::<DioxusQueryBridge>)
        else {
            return;
        };
        let Ok(raw_intent) = dispatch(&shared, Some(checked)) else {
            return;
        };
        dispatch_rpc_intent_via_bridge::<I, Opt>(&bridge, raw_intent.into_rpc_intent(), &optimistic);
    })
}

#[cfg(feature = "app-rpc")]
fn dispatch_rpc_intent_via_bridge<I, Opt>(
    bridge: &DioxusQueryBridge,
    intent: RpcWidgetIntent<I::Proc, I::Op>,
    optimistic: &Rc<Opt>,
) where
    I: IntoRpcIntent,
    I::Proc: Procedure<Effect = RpcAction>,
    CborCodec: RpcCodec<<I::Proc as Procedure>::Args>
        + RpcCodec<<I::Proc as Procedure>::Output>
        + RpcCodec<<I::Proc as Procedure>::Error>,
    Opt: Fn(&I::Op, &mut OptimisticTx<'_, CborCodec>) + 'static,
{
    let opt_op = intent.optimistic;
    let opt_fn = Rc::clone(optimistic);
    let _ = bridge.run_optimistic_action::<I::Proc, _>(intent.args, move |tx| {
        if let Some(ref op) = opt_op {
            opt_fn(op, tx);
        }
    });
}

/// Fluent conversion from typed press widget call handles to [`PressAction`].
pub trait WidgetPressActionExt: Sized {
    /// Converts into a widget-mode (table-only) [`PressAction`].
    fn into_press_action(self) -> PressAction;
}

impl<Op: 'static> WidgetPressActionExt for WidgetActionCall<Op> {
    #[inline]
    fn into_press_action(self) -> PressAction {
        press_action(self)
    }
}

impl<I: IntoRpcIntent> WidgetPressActionExt for WidgetRpcCall<I> {
    #[inline]
    fn into_press_action(self) -> PressAction {
        rpc_press_action(self)
    }
}

/// Fluent conversion from typed toggle widget call handles to [`ToggleAction`].
pub trait WidgetToggleActionExt: Sized {
    /// Converts into a widget-mode (table-only) [`ToggleAction`].
    fn into_toggle_action(self) -> ToggleAction;
}

impl<Op: 'static> WidgetToggleActionExt for WidgetToggleActionCall<Op> {
    #[inline]
    fn into_toggle_action(self) -> ToggleAction {
        toggle_action(self)
    }
}

impl<I: IntoRpcIntent> WidgetToggleActionExt for WidgetToggleRpcCall<I> {
    #[inline]
    fn into_toggle_action(self) -> ToggleAction {
        rpc_toggle_action(self)
    }
}
