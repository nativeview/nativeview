//! Target-neutral caller-client lowering model ([`DirectClientModel`]) shared across all five
//! foreign-language emitters (Swift, Kotlin, Dart, C++, TypeScript) so every target produces the
//! same unified `<Pascal>Client` over transport shape without duplicating wire/return logic.

use crate::model::batch::DirectBatchSpec;
use crate::model::direct::{
    DirectErrKind, DirectReturnSpec, WirePayloadShape, classify_wire_params, classify_wire_single,
};
use crate::naming::{to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::{
    HybridBinding, HybridEventSpec, HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec,
    HybridType,
};

/// Transport mechanisms supported by a generated `<Pascal>Client`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DirectTransportKind {
    /// Direct in-process call to a same-language `Hybrid<Pascal>Host` implementation (zero FFI hop).
    InProcess,
    /// Cross-language / host-runtime call routed through `NvRuntimeApi::invoke_host_service`.
    RuntimeRouter,
    /// Direct WASM export call through `DirectWasmHost` (`impl = "rust"` on TypeScript).
    WasmExports,
    /// Direct C ABI call to statically/dynamically linked Rust `nv_mod_*` symbols (`impl = "rust"`).
    DirectC,
}

/// Lowered description of one callable method on `<Pascal>Client`.
#[derive(Debug, Clone)]
pub struct DirectClientMethod<'a> {
    /// Source method specification (params, return type, `///` doc comments).
    pub spec: &'a HybridMethodSpec,
    /// 1-based canonical wire method opcode (`NV_MOD_<UPPER>_METHOD_<NAME>`).
    pub method_id: u32,
    /// Lowered camelCase method name (Swift, Kotlin, Dart, TypeScript).
    pub camel_name: String,
    /// Lowered snake_case method name (C++).
    pub snake_name: String,
    /// Return classification (Ok kind, error kind).
    pub ret: DirectReturnSpec,
    /// Unwrapped Ok payload type (`T` from `Result<T, E>`, or the raw return type).
    pub ok_ty: &'a HybridType,
    /// Canonical wire request payload encoding shape (matches `wire_to_direct_<snake>`).
    pub req_wire_shape: WirePayloadShape,
    /// Canonical wire reply payload decoding shape (matches `wire_to_direct_<snake>`).
    pub reply_wire_shape: WirePayloadShape,
    /// `true` when the method is asynchronous.
    pub is_async: bool,
    /// `true` when the unwrapped Ok value is `()` / void.
    pub is_void_ok: bool,
    /// `true` when the method returns `Result<_, _>`.
    pub is_fallible: bool,
}

/// Lowered description of one typed event stream on `<Pascal>Client`.
#[derive(Debug, Clone)]
pub struct DirectClientEvent<'a> {
    /// Source event specification (params, retained flag, `///` doc comments).
    pub spec: &'a HybridEventSpec,
    /// 1-based canonical event opcode (`NV_MOD_<UPPER>_EVENT_<NAME>`).
    pub event_id: u32,
    /// Lowered camelCase event stream property/method name.
    pub camel_name: String,
    /// Lowered snake_case event subscription name.
    pub snake_name: String,
    /// Generated event payload struct name (`<Pascal><EventPascal>Event`).
    pub event_struct_name: String,
    /// Canonical wire payload decoding shape (matches `DirectEventHub` emit framing).
    pub wire_shape: WirePayloadShape,
}

/// Complete target-neutral caller-client model for one `binding = "direct"` module (both
/// `impl = "host"` and `impl = "rust"`).
#[derive(Debug, Clone)]
pub struct DirectClientModel<'a> {
    /// Underlying module spec.
    pub module: &'a HybridModuleSpec,
    /// PascalCase module name (e.g. `"Clipboard"`).
    pub pascal: String,
    /// snake_case module name (e.g. `"clipboard"`).
    pub snake: String,
    /// Unified caller client type name (e.g. `"ClipboardClient"`).
    pub client_name: String,
    /// Host implementer interface/protocol name (e.g. `"HybridClipboardHost"`).
    pub host_name: String,
    /// Canonical 32-bit `HostServiceId` / `InterfaceId`.
    pub service_id: u32,
    /// Canonical 64-bit XXH64 schema hash.
    pub schema_hash: u64,
    /// `true` when `impl = "host"` (supports in-process same-language host calls with zero FFI hop).
    pub has_in_process_host: bool,
    /// `true` when `impl = "rust"` (supports direct Rust exports / WASM exports transport).
    pub is_rust_impl: bool,
    /// Lowered methods in declaration order.
    pub methods: Vec<DirectClientMethod<'a>>,
    /// Lowered events in declaration order.
    pub events: Vec<DirectClientEvent<'a>>,
    /// Optional `#[batchable]` command-buffer batch model.
    pub batch: Option<DirectBatchSpec<'a>>,
}

impl<'a> DirectClientModel<'a> {
    /// Lowers `m` into a target-neutral [`DirectClientModel`]. Returns `None` for non-direct
    /// (`binding = "vtable"`) modules.
    #[must_use]
    pub fn from_module(m: &'a HybridModuleSpec, spec: &'a HybridFileSpec) -> Option<Self> {
        if m.binding != HybridBinding::Direct {
            return None;
        }
        let pascal = to_pascal_case(&m.name);
        let snake = to_snake_case(&m.name);
        let client_name = format!("{pascal}Client");
        let host_name = format!("Hybrid{pascal}Host");
        let methods = m
            .methods
            .iter()
            .enumerate()
            .map(|(idx, mt)| {
                let ret = DirectReturnSpec::classify(mt, spec);
                let ok_ty = ret.ok_hybrid_type(mt);
                let req_wire_shape = classify_wire_params(&mt.params, spec);
                let reply_wire_shape = classify_wire_single(ok_ty, spec);
                let is_void_ok = matches!(ok_ty, HybridType::Void);
                let is_fallible = ret.err != DirectErrKind::None;
                DirectClientMethod {
                    spec: mt,
                    method_id: (idx + 1) as u32,
                    camel_name: to_camel_case(&mt.name),
                    snake_name: to_snake_case(&mt.name),
                    ret,
                    ok_ty,
                    req_wire_shape,
                    reply_wire_shape,
                    is_async: mt.is_async,
                    is_void_ok,
                    is_fallible,
                }
            })
            .collect();
        let events = m
            .events
            .iter()
            .enumerate()
            .map(|(idx, ev)| DirectClientEvent {
                spec: ev,
                event_id: (idx + 1) as u32,
                camel_name: to_camel_case(&ev.name),
                snake_name: to_snake_case(&ev.name),
                event_struct_name: format!("{pascal}{}Event", to_pascal_case(&ev.name)),
                wire_shape: classify_wire_params(&ev.params, spec),
            })
            .collect();
        Some(Self {
            module: m,
            pascal,
            snake,
            client_name,
            host_name,
            service_id: m.interface_id().raw(),
            schema_hash: m.schema_hash(spec),
            has_in_process_host: m.implementation == HybridImpl::Host,
            is_rust_impl: m.implementation == HybridImpl::Rust,
            methods,
            events,
            batch: DirectBatchSpec::from_module(m, spec),
        })
    }
}
