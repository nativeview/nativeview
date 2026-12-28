//! Pure-spec widget domain, action metadata descriptors, and typed `#[widget_action]` /
//! `#[widget_rpc]` call handles.

use core::fmt;

use nativeview_codec::{ByteReader, ByteSink, CodecError, NvDecode, NvEncode};
use nativeview_rpc::Procedure;
use nativeview_store::{NodeId, Transaction};

use crate::router::DispatchError;
use crate::tables::{WidgetActionCodec, WidgetActionRow};

/// Pure domain state folded from `(widget-state.nv + outbox/*.nv-op)`.
///
/// Implemented once by the application and shared verbatim between the main app and widget
/// extensions.
pub trait WidgetDomain: Clone + NvEncode + NvDecode + Default + 'static {
    type Op: NvEncode + NvDecode + 'static;

    /// Applies one deterministic domain operation in-place.
    fn apply(&mut self, op: &Self::Op);
}

/// Deterministic `u64` action identity (`xxh64(name, 0)`), identical to `Key64::of(name).0`.
#[inline]
pub const fn action_id(name: &str) -> u64 {
    nativeview_hash::xxh64(name.as_bytes(), 0)
}

/// Compile-time schema fingerprint for `#[widget_rpc]` actions combining `Procedure::NAME` and
/// canonical argument signature.
pub const fn rpc_schema_hash(proc_name: &str, args_sig: &str) -> u64 {
    let prefix = b"nv.widget.rpc.schema.v1\0";
    let mut h = nativeview_hash::xxh64(prefix, 0);
    h = nativeview_hash::xxh64(proc_name.as_bytes(), h);
    nativeview_hash::xxh64(args_sig.as_bytes(), h)
}

/// Intent returned by a `#[widget_rpc]` constructor pairing RPC procedure arguments with an
/// optional optimistic local domain op.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcWidgetIntent<P: Procedure, Op> {
    pub args: P::Args,
    pub optimistic: Option<Op>,
    pub reload_optimistic: bool,
}

impl<P: Procedure, Op> RpcWidgetIntent<P, Op> {
    #[inline]
    pub const fn new(args: P::Args) -> Self {
        Self {
            args,
            optimistic: None,
            reload_optimistic: true,
        }
    }

    #[inline]
    pub fn optimistic(mut self, op: Op) -> Self {
        self.optimistic = Some(op);
        self
    }

    #[inline]
    pub const fn reload_optimistic(mut self, reload: bool) -> Self {
        self.reload_optimistic = reload;
        self
    }
}

/// Projection trait extracting `(Proc, Op)` from [`RpcWidgetIntent`] (including through type
/// aliases returned by `#[widget_rpc]` functions).
pub trait IntoRpcIntent: Sized + 'static {
    type Proc: Procedure;
    type Op: NvEncode + NvDecode + 'static;

    fn into_rpc_intent(self) -> RpcWidgetIntent<Self::Proc, Self::Op>;
}

impl<P, Op> IntoRpcIntent for RpcWidgetIntent<P, Op>
where
    P: Procedure,
    Op: NvEncode + NvDecode + 'static,
{
    type Proc = P;
    type Op = Op;

    #[inline]
    fn into_rpc_intent(self) -> RpcWidgetIntent<P, Op> {
        self
    }
}

/// Typed `u64` widget action identity (`xxh64(name, 0)`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct WidgetActionId(pub u64);

impl WidgetActionId {
    /// Returns the raw `u64` action identifier.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns the raw `u64` action identifier.
    #[inline]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for WidgetActionId {
    #[inline]
    fn from(v: u64) -> Self {
        Self(v)
    }
}

impl fmt::Display for WidgetActionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::LowerHex for WidgetActionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&self.0, f)
    }
}

impl NvEncode for WidgetActionId {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        self.0.encode(w)
    }
}

impl NvDecode for WidgetActionId {
    const MIN_ENCODED_BYTES: usize = <u64 as NvDecode>::MIN_ENCODED_BYTES;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        u64::decode(r).map(Self)
    }
}

/// Static compile-time descriptor emitted by `#[widget_action]` and `#[widget_rpc]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetActionSpec {
    pub name: &'static str,
    pub action_id: WidgetActionId,
    pub schema_hash: u64,
    pub reload_kind: &'static str,
    pub flags: u8,
    pub codec: WidgetActionCodec,
    pub route: &'static str,
}

/// Registration descriptor for a local `#[widget_action]` consumable by `WidgetActionRouter`.
#[derive(Clone, Copy)]
pub struct WidgetActionDescriptor<Op> {
    pub spec: WidgetActionSpec,
    pub decode_and_invoke: fn(&[u8], Option<bool>) -> Result<Op, DispatchError>,
}

impl<Op> WidgetActionDescriptor<Op> {
    #[inline]
    pub const fn new(
        spec: WidgetActionSpec,
        decode_and_invoke: fn(&[u8], Option<bool>) -> Result<Op, DispatchError>,
    ) -> Self {
        Self {
            spec,
            decode_and_invoke,
        }
    }
}

/// Registration descriptor for an async `#[widget_rpc]` consumable by `WidgetActionRouter`.
#[derive(Clone, Copy)]
pub struct WidgetRpcDescriptor<I> {
    pub spec: WidgetActionSpec,
    pub http_prefix: &'static str,
    pub decode_and_invoke: fn(&[u8], Option<bool>) -> Result<I, DispatchError>,
}

impl<I> WidgetRpcDescriptor<I> {
    #[inline]
    pub const fn new(
        spec: WidgetActionSpec,
        http_prefix: &'static str,
        decode_and_invoke: fn(&[u8], Option<bool>) -> Result<I, DispatchError>,
    ) -> Self {
        Self {
            spec,
            http_prefix,
            decode_and_invoke,
        }
    }
}

/// Shared interface over all four typed widget action call handles for building `WidgetActionRow`.
pub trait WidgetActionBinding {
    fn spec(&self) -> WidgetActionSpec;
    fn payload_bytes(&self) -> &[u8];

    /// Writes this action binding directly onto `node` inside `tx`, avoiding the redundant
    /// intermediate `route` and `payload` clones of `to_action_row()` + `WidgetActionRow::write`.
    #[inline]
    fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) -> bool {
        let s = self.spec();
        WidgetActionRow::write_parts(
            tx,
            node,
            s.action_id,
            s.schema_hash,
            s.flags,
            s.codec,
            s.route,
            self.payload_bytes(),
        )
    }

    /// Builds a [`WidgetActionRow`] ready to attach onto a `NodeStore` node.
    #[inline]
    fn to_action_row(&self) -> WidgetActionRow {
        let s = self.spec();
        WidgetActionRow {
            action_id: s.action_id,
            schema_hash: s.schema_hash,
            flags: s.flags,
            codec: s.codec,
            route: s.route.to_owned(),
            payload: self.payload_bytes().to_vec(),
        }
    }
}

/// Function pointer decoding a canonical action payload + optional toggle state into a typed value.
pub type WidgetDispatchFn<T> = fn(&[u8], Option<bool>) -> Result<T, DispatchError>;

/// Typed press-action call handle produced by a non-toggle `#[widget_action]` function.
pub struct WidgetActionCall<Op> {
    spec: WidgetActionSpec,
    payload: Vec<u8>,
    dispatch: WidgetDispatchFn<Op>,
}

impl<Op> Clone for WidgetActionCall<Op> {
    #[inline]
    fn clone(&self) -> Self {
        Self::new(self.spec, self.payload.clone(), self.dispatch)
    }
}

impl<Op> WidgetActionCall<Op> {
    #[inline]
    pub const fn new(
        spec: WidgetActionSpec,
        payload: Vec<u8>,
        dispatch: WidgetDispatchFn<Op>,
    ) -> Self {
        Self {
            spec,
            payload,
            dispatch,
        }
    }

    /// Evaluates the pure op constructor in-process (used in app mode or unit tests).
    #[inline]
    pub fn invoke(&self) -> Result<Op, DispatchError> {
        (self.dispatch)(&self.payload, None)
    }

    /// Consumes this call handle into `(spec, payload, dispatch)` without cloning `payload`.
    #[inline]
    pub fn into_parts(self) -> (WidgetActionSpec, Vec<u8>, WidgetDispatchFn<Op>) {
        (self.spec, self.payload, self.dispatch)
    }
}

impl<Op> WidgetActionBinding for WidgetActionCall<Op> {
    #[inline]
    fn spec(&self) -> WidgetActionSpec {
        self.spec
    }

    #[inline]
    fn payload_bytes(&self) -> &[u8] {
        &self.payload
    }
}

/// Typed toggle-action call handle produced by a `#[widget_action]` with a `#[toggle_value]` param.
pub struct WidgetToggleActionCall<Op> {
    spec: WidgetActionSpec,
    payload: Vec<u8>,
    dispatch: WidgetDispatchFn<Op>,
}

impl<Op> Clone for WidgetToggleActionCall<Op> {
    #[inline]
    fn clone(&self) -> Self {
        Self::new(self.spec, self.payload.clone(), self.dispatch)
    }
}

impl<Op> WidgetToggleActionCall<Op> {
    #[inline]
    pub const fn new(
        spec: WidgetActionSpec,
        payload: Vec<u8>,
        dispatch: WidgetDispatchFn<Op>,
    ) -> Self {
        Self {
            spec,
            payload,
            dispatch,
        }
    }

    /// Evaluates the pure op constructor with the runtime `toggle_value`.
    #[inline]
    pub fn invoke(&self, toggle_value: bool) -> Result<Op, DispatchError> {
        (self.dispatch)(&self.payload, Some(toggle_value))
    }

    /// Consumes this toggle call handle into `(spec, payload, dispatch)` without cloning `payload`.
    #[inline]
    pub fn into_parts(self) -> (WidgetActionSpec, Vec<u8>, WidgetDispatchFn<Op>) {
        (self.spec, self.payload, self.dispatch)
    }
}

impl<Op> WidgetActionBinding for WidgetToggleActionCall<Op> {
    #[inline]
    fn spec(&self) -> WidgetActionSpec {
        self.spec
    }

    #[inline]
    fn payload_bytes(&self) -> &[u8] {
        &self.payload
    }
}

/// Typed press-action call handle produced by a non-toggle `#[widget_rpc]` function.
pub struct WidgetRpcCall<I> {
    spec: WidgetActionSpec,
    http_prefix: &'static str,
    payload: Vec<u8>,
    dispatch: WidgetDispatchFn<I>,
}

impl<I> Clone for WidgetRpcCall<I> {
    #[inline]
    fn clone(&self) -> Self {
        Self::new(
            self.spec,
            self.http_prefix,
            self.payload.clone(),
            self.dispatch,
        )
    }
}

impl<I> WidgetRpcCall<I> {
    #[inline]
    pub const fn new(
        spec: WidgetActionSpec,
        http_prefix: &'static str,
        payload: Vec<u8>,
        dispatch: WidgetDispatchFn<I>,
    ) -> Self {
        Self {
            spec,
            http_prefix,
            payload,
            dispatch,
        }
    }

    #[inline]
    pub const fn http_prefix(&self) -> &'static str {
        self.http_prefix
    }

    #[inline]
    pub fn invoke(&self) -> Result<I, DispatchError> {
        (self.dispatch)(&self.payload, None)
    }

    /// Consumes this RPC call handle into `(spec, payload, dispatch)` without cloning `payload`.
    #[inline]
    pub fn into_parts(self) -> (WidgetActionSpec, Vec<u8>, WidgetDispatchFn<I>) {
        (self.spec, self.payload, self.dispatch)
    }
}

impl<I> WidgetActionBinding for WidgetRpcCall<I> {
    #[inline]
    fn spec(&self) -> WidgetActionSpec {
        self.spec
    }

    #[inline]
    fn payload_bytes(&self) -> &[u8] {
        &self.payload
    }
}

/// Typed toggle-action call handle produced by a `#[widget_rpc]` with a `#[toggle_value]` param.
pub struct WidgetToggleRpcCall<I> {
    spec: WidgetActionSpec,
    http_prefix: &'static str,
    payload: Vec<u8>,
    dispatch: WidgetDispatchFn<I>,
}

impl<I> Clone for WidgetToggleRpcCall<I> {
    #[inline]
    fn clone(&self) -> Self {
        Self::new(
            self.spec,
            self.http_prefix,
            self.payload.clone(),
            self.dispatch,
        )
    }
}

impl<I> WidgetToggleRpcCall<I> {
    #[inline]
    pub const fn new(
        spec: WidgetActionSpec,
        http_prefix: &'static str,
        payload: Vec<u8>,
        dispatch: WidgetDispatchFn<I>,
    ) -> Self {
        Self {
            spec,
            http_prefix,
            payload,
            dispatch,
        }
    }

    #[inline]
    pub const fn http_prefix(&self) -> &'static str {
        self.http_prefix
    }

    #[inline]
    pub fn invoke(&self, toggle_value: bool) -> Result<I, DispatchError> {
        (self.dispatch)(&self.payload, Some(toggle_value))
    }

    /// Consumes this toggle RPC call handle into `(spec, payload, dispatch)` without cloning `payload`.
    #[inline]
    pub fn into_parts(self) -> (WidgetActionSpec, Vec<u8>, WidgetDispatchFn<I>) {
        (self.spec, self.payload, self.dispatch)
    }
}

impl<I> WidgetActionBinding for WidgetToggleRpcCall<I> {
    #[inline]
    fn spec(&self) -> WidgetActionSpec {
        self.spec
    }

    #[inline]
    fn payload_bytes(&self) -> &[u8] {
        &self.payload
    }
}
