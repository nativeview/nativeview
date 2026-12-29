//! Unified Swift 6 `<Pascal>Client` emitter over transport (`NvServiceTransport`, in-process
//! `<Pascal>Provider`, or direct C ABI for `impl = "rust"`) + structured [`GeneratedApi`]
//! recording. Shared across every `binding = "direct"` module regardless of `impl`.

mod methods;

use crate::naming::{swift_ident, to_camel_case, to_pascal_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_triple_slash_doc};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::direct_model::DirectClientModel;
use crate::writer::CodeWriter;

use super::super::swift_label;
use methods::{emit_swift_client_event, emit_swift_client_method};

/// Emits the unified `<Pascal>Client` class for any `binding = "direct"` module (`impl = "host"`
/// or `impl = "rust"`) and records its public API surface into `api`.
pub(crate) fn emit_swift_unified_client(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let provider = &model.provider_name;
    let needs_req_id = (model.has_in_process_host || model.is_rust_impl)
        && model.methods.iter().any(|m| m.is_async);

    write_sdk_triple_slash_doc(out, "", model.module.doc.as_deref(), "swift");
    writeln!(out, "public final class {client}: Sendable {{");
    api.push(
        client,
        GeneratedApiKind::Client,
        format!("public final class {client}: Sendable"),
        model.module.doc.as_deref(),
    );

    writeln!(out, "    private enum _Transport: Sendable {{");
    if model.has_in_process_host {
        writeln!(out, "        case inProcess(any {provider}, NvSurfaceToken)");
    }
    if model.is_rust_impl {
        writeln!(out, "#if !NV_NO_DIRECT_C_CLIENT");
        writeln!(out, "        case directC({pascal}DirectClient)");
        writeln!(out, "#endif");
    }
    writeln!(out, "        case router(any NvServiceTransport)");
    writeln!(out, "        case unconfigured");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    private let _transport: _Transport");
    if !model.events.is_empty() {
        writeln!(out, "    private let _eventTransport: (any NvServiceTransport)?");
        writeln!(out, "    private let _useRegistryEvents: Bool");
    }
    if needs_req_id {
        // Shared by every instance: clients of one host must never reuse each other's ids.
        writeln!(out, "    private static let _nextReqId = NvLockedState<UInt64>(1)");
    }
    writeln!(out);

    let default_sig = "public init()".to_owned();
    writeln!(out, "    /// Uses the app's registered provider or default runtime transport.");
    writeln!(out, "    {default_sig} {{");
    writeln!(out, "#if NV_MODULE_AUTOREGISTER");
    writeln!(out, "        _nvEnsure{pascal}Registered()");
    writeln!(out, "#endif");
    writeln!(out, "        NvServiceRegistry.shared.ensureModuleLoaded(for: {pascal}DirectConstants.serviceId)");
    writeln!(out, "        let _tx = NvServiceRegistry.shared.defaultTransport()");
    if model.has_in_process_host {
        writeln!(out, "        if let _p = NvServiceRegistry.shared.provider(for: {pascal}DirectConstants.serviceId, as: (any {provider}).self) {{");
        writeln!(out, "            self._transport = .inProcess(_p, NvSurfaceToken(surface_id: 0, reload_gen: 0))");
        if !model.events.is_empty() {
            writeln!(out, "            self._eventTransport = _tx");
            writeln!(out, "            self._useRegistryEvents = true");
        }
        writeln!(out, "        }} else if let _tx {{");
        writeln!(out, "            self._transport = .router(_tx)");
        if !model.events.is_empty() {
            writeln!(out, "            self._eventTransport = _tx");
            writeln!(out, "            self._useRegistryEvents = true");
        }
        writeln!(out, "        }} else {{");
        writeln!(out, "            self._transport = .unconfigured");
        if !model.events.is_empty() {
            writeln!(out, "            self._eventTransport = nil");
            writeln!(out, "            self._useRegistryEvents = true");
        }
        writeln!(out, "        }}");
    } else {
        writeln!(out, "        if let _tx {{");
        writeln!(out, "            self._transport = .router(_tx)");
        if !model.events.is_empty() {
            writeln!(out, "            self._eventTransport = _tx");
            writeln!(out, "            self._useRegistryEvents = true");
        }
        writeln!(out, "        }} else {{");
        writeln!(out, "            self._transport = .unconfigured");
        if !model.events.is_empty() {
            writeln!(out, "            self._eventTransport = nil");
            writeln!(out, "            self._useRegistryEvents = true");
        }
        writeln!(out, "        }}");
    }
    writeln!(out, "    }}");
    writeln!(out);
    api.push_member(
        client,
        "init()",
        GeneratedApiKind::Method,
        default_sig,
        Some("Uses the app's registered provider or default runtime transport."),
    );

    if model.has_in_process_host {
        let has_events = !model.events.is_empty();
        let sig = if has_events {
            format!(
                "public init(provider: any {provider}, surface: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0), events: (any NvServiceTransport)? = nil)"
            )
        } else {
            format!(
                "public init(provider: any {provider}, surface: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0))"
            )
        };
        writeln!(out, "    /// Uses an explicit in-process provider (tests and custom setups).");
        writeln!(out, "    {sig} {{");
        writeln!(out, "        self._transport = .inProcess(provider, surface)");
        if has_events {
            writeln!(out, "        self._eventTransport = events");
            writeln!(out, "        self._useRegistryEvents = false");
        }
        writeln!(out, "    }}");
        writeln!(out);
        api.push_member(
            client,
            if has_events {
                "init(provider:surface:events:)"
            } else {
                "init(provider:surface:)"
            },
            GeneratedApiKind::Method,
            sig,
            Some("Uses an explicit in-process provider (tests and custom setups)."),
        );
    }

    if model.is_rust_impl {
        let sig = format!("public static func direct() throws -> {client}");
        writeln!(out, "#if !NV_NO_DIRECT_C_CLIENT");
        writeln!(out, "    private init(_direct: {pascal}DirectClient) {{");
        writeln!(out, "        self._transport = .directC(_direct)");
        if !model.events.is_empty() {
            writeln!(out, "        self._eventTransport = NvServiceRegistry.shared.defaultTransport()");
            writeln!(out, "        self._useRegistryEvents = true");
        }
        writeln!(out, "    }}");
        writeln!(out);
        writeln!(out, "    /// Connects directly to the statically linked module implementation.");
        writeln!(out, "    {sig} {{");
        writeln!(out, "        return {client}(_direct: try {pascal}DirectClient())");
        writeln!(out, "    }}");
        writeln!(out, "#endif");
        writeln!(out);
        api.push_member(
            client,
            "direct",
            GeneratedApiKind::Method,
            sig,
            Some("Connects directly to the statically linked module implementation."),
        );
    }

    let transport_sig = "public init(transport: any NvServiceTransport)".to_owned();
    writeln!(out, "    /// Calls through an explicit transport.");
    writeln!(out, "    {transport_sig} {{");
    writeln!(out, "        self._transport = .router(transport)");
    if !model.events.is_empty() {
        writeln!(out, "        self._eventTransport = transport");
        writeln!(out, "        self._useRegistryEvents = false");
    }
    writeln!(out, "    }}");
    writeln!(out);
    api.push_member(
        client,
        "init(transport:)",
        GeneratedApiKind::Method,
        transport_sig,
        Some("Calls through an explicit transport."),
    );

    if needs_req_id {
        writeln!(out, "    private func _allocReqId() -> UInt64 {{");
        writeln!(out, "        Self._nextReqId.withLock {{ v in let id = v; v &+= 1; if v == 0 {{ v = 1 }}; return id }}");
        writeln!(out, "    }}");
        writeln!(out);
    }

    for cm in &model.methods {
        emit_swift_client_method(out, api, model, cm, spec);
    }

    if let Some(batch) = model.batch.as_ref().filter(|_| model.is_rust_impl) {
        let batch_ty = format!("{pascal}Batch");
        let ret = if batch.has_replies { " -> BatchReplyTable" } else { "" };
        let sig = format!("public func submitBatch(_ batch: {batch_ty}) throws(BatchError){ret}");
        writeln!(out, "    {sig} {{");
        writeln!(out, "        switch _transport {{");
        writeln!(out, "#if !NV_NO_DIRECT_C_CLIENT");
        writeln!(out, "        case .directC(let _direct):");
        writeln!(out, "            return try _direct.submitBatch(batch)");
        writeln!(out, "#endif");
        writeln!(out, "        case .router(_), .unconfigured:");
        writeln!(out, "            throw .protocolError(opIndex: nil, status: ModStatus.unsupported.rawValue, detail: \"submitBatch requires direct C-ABI backend\")");
        writeln!(out, "        }}");
        writeln!(out, "    }}");
        writeln!(out);
        api.push_member(
            client,
            "submitBatch",
            GeneratedApiKind::Method,
            sig,
            Some("Submits a coalesced batch directly to the linked Rust module."),
        );
    }

    for ev in &model.events {
        emit_swift_client_event(out, api, model, ev, spec);
    }

    for alias in spec.serializable_handles() {
        let Some(close_name) = alias.close_method.as_deref() else {
            continue;
        };
        let Some(close_method) = model.module.methods.iter().find(|mt| mt.name == close_name) else {
            continue;
        };
        let hname = &alias.name;
        let close_camel = swift_ident(&to_camel_case(close_name));
        let close_label = swift_label(&close_method.params[0].name);
        let close_const = format!("{pascal}DirectConstants.method{}", to_pascal_case(close_name));
        writeln!(out, "    private func _nvBind{hname}(_ _h: {hname}) {{");
        writeln!(out, "        _h.bindCloser {{ [self] _id in");
        writeln!(out, "            switch self._transport {{");
        if model.is_rust_impl {
            writeln!(out, "#if !NV_NO_DIRECT_C_CLIENT");
            writeln!(out, "            case .directC(let _direct):");
            writeln!(out, "                try _direct.{close_camel}({close_label}: {hname}(rawValue: _id))");
            writeln!(out, "#endif");
        }
        writeln!(out, "            case .router(let _router):");
        writeln!(out, "                var _w = WireWriter(); _w.putU64(_id)");
        writeln!(out, "                _ = try _router.invokeSync(serviceId: {pascal}DirectConstants.serviceId, methodId: {close_const}, request: _w.bytes)");
        writeln!(out, "            default:");
        writeln!(out, "                break");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "    }}");
        writeln!(out);
    }

    writeln!(out, "}}");
    writeln!(out);
}
