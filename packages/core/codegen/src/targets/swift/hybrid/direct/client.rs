//! Unified Swift 6 `<Pascal>Client` emitter over transport (`NvServiceTransport`, in-process
//! `<Pascal>Provider`, or direct C ABI for `impl = "rust"`) + structured [`GeneratedApi`]
//! recording. Shared across every `binding = "direct"` module regardless of `impl`.

use crate::naming::{swift_ident, to_camel_case, to_pascal_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_triple_slash_doc};
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape, handle_closed_by,
    type_has_bound_handle,
};
use crate::writer::CodeWriter;

use super::super::codec_emitter::{emit_swift_borrowing_method_open, swift_param_type, swift_type};
use super::super::swift_label;
use super::codec::{emit_swift_wire_read, emit_swift_wire_write, swift_wire_write_can_throw};

fn emit_swift_bind_returned_handles(
    out: &mut CodeWriter,
    ind: &str,
    expr: &str,
    ty: &HybridType,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    if !type_has_bound_handle(ty, model, spec) {
        return;
    }
    match ty {
        HybridType::Handle(name) => {
            writeln!(out, "{ind}self._nvBind{name}({expr})");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{ind}if let _nvBh = {expr} {{");
            emit_swift_bind_returned_handles(out, &format!("{ind}    "), "_nvBh", inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{ind}for _nvBh in {expr} {{");
            emit_swift_bind_returned_handles(out, &format!("{ind}    "), "_nvBh", inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        _ => {}
    }
}

/// Renders the idiomatic Swift client method signature (`async throws` for async, `throws` for sync).
/// Single-parameter methods omit the redundant external label (e.g. `writeText(_ text: String)`).
pub(crate) fn swift_client_method_sig(cm: &DirectClientMethod<'_>) -> String {
    let mname = swift_ident(&cm.camel_name);
    let unlabeled_single = cm.spec.params.len() == 1;
    let params: Vec<String> = cm
        .spec
        .params
        .iter()
        .map(|p| {
            let pn = swift_ident(&p.name);
            let pty = swift_param_type(&p.ty);
            if unlabeled_single {
                format!("_ {pn}: {pty}")
            } else {
                format!("{pn}: {pty}")
            }
        })
        .collect();
    let ok_ty = swift_type(cm.ok_ty);
    let ret_part = if cm.is_void_ok {
        String::new()
    } else {
        format!(" -> {ok_ty}")
    };
    let async_kw = if cm.is_async { "async " } else { "" };
    format!("public func {mname}({}) {async_kw}throws{ret_part}", params.join(", "))
}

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

fn emit_swift_client_method(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let mname = swift_ident(&cm.camel_name);
    let sig = swift_client_method_sig(cm);
    let ok_ty = swift_type(cm.ok_ty);
    let closed_handle = handle_closed_by(cm, spec);
    let has_bound_ret = !cm.is_void_ok && type_has_bound_handle(cm.ok_ty, model, spec);

    write_sdk_triple_slash_doc(out, "    ", cm.spec.doc.as_deref(), "swift");
    // An in-process Swift host takes `[UInt8]`, so that client keeps the caller's array instead.
    emit_swift_borrowing_method_open(
        out,
        sig.strip_prefix("public ").unwrap_or(&sig),
        &cm.spec.params,
        cm.spec.params.len() == 1,
        !cm.is_async && !model.has_in_process_host,
    );
    api.push_member(
        client,
        &cm.camel_name,
        GeneratedApiKind::Method,
        sig,
        cm.spec.doc.as_deref(),
    );

    let consumed_param = closed_handle.and_then(|alias| {
        cm.spec.params.first().map(|p| (swift_ident(&p.name), alias.name.clone()))
    });
    if let Some((ref pn, ref hname)) = consumed_param {
        writeln!(out, "        let _nvTakenId = try {pn}.takeRawValue()");
        writeln!(out, "        let _nvUnmanagedH = {hname}(rawValue: _nvTakenId)");
    }

    writeln!(out, "        switch _transport {{");

    // 1. In-process host branch (zero FFI hop)
    if model.has_in_process_host {
        writeln!(out, "        case .inProcess(let _host, let _surface):");
        let mut call_args = vec!["surface: _surface".to_owned()];
        if cm.is_async {
            writeln!(out, "            let _reqId = _allocReqId()");
            writeln!(out, "            let _cancelState = NvLockedState<(started: Bool, cancelled: Bool)>((false, false))");
            call_args.push("requestId: _reqId".to_owned());
        }
        for (idx, p) in cm.spec.params.iter().enumerate() {
            let label = swift_label(&p.name);
            let pn = swift_ident(&p.name);
            if matches!(p.ty, HybridType::Bytes) {
                if cm.is_async {
                    writeln!(out, "            let _nvBytes{idx} = {pn}.copyWireBytes()");
                    call_args.push(format!("{label}: _nvBytes{idx}"));
                } else {
                    call_args.push(format!("{label}: {pn}.copyWireBytes()"));
                }
            } else {
                call_args.push(format!("{label}: {pn}"));
            }
        }
        if cm.is_async {
            writeln!(out, "            return try await withTaskCancellationHandler {{");
            writeln!(out, "                try await withCheckedThrowingContinuation {{ (_cont: CheckedContinuation<{ok_ty}, Error>) in");
            writeln!(out, "                    let _preCancelled = _cancelState.withLock {{ s -> Bool in");
            writeln!(out, "                        if s.cancelled || Task.isCancelled {{ s.cancelled = true; return true }}");
            writeln!(out, "                        return false");
            writeln!(out, "                    }}");
            writeln!(out, "                    if _preCancelled {{ _cont.resume(throwing: DirectError.status(ModStatus.cancelled.rawValue)); return }}");
            call_args.push("completion: { _res in _cont.resume(with: _res) }".to_owned());
            writeln!(out, "                    _host.{mname}({})", call_args.join(", "));
            writeln!(out, "                    if _cancelState.withLock({{ s -> Bool in s.started = true; return s.cancelled }}) {{ _host.cancel(surface: _surface, requestId: _reqId) }}");
            writeln!(out, "                }}");
            writeln!(out, "            }} onCancel: {{");
            writeln!(out, "                if _cancelState.withLock({{ s -> Bool in s.cancelled = true; return s.started }}) {{ _host.cancel(surface: _surface, requestId: _reqId) }}");
            writeln!(out, "            }}");
        } else if cm.is_void_ok {
            writeln!(out, "            try _host.{mname}({})", call_args.join(", "));
        } else {
            writeln!(out, "            return try _host.{mname}({})", call_args.join(", "));
        }
    }

    // 2. Direct C ABI branch (`impl = "rust"`)
    if model.is_rust_impl {
        writeln!(out, "#if !NV_NO_DIRECT_C_CLIENT");
        writeln!(out, "        case .directC(let _direct):");
        let mut call_args = Vec::new();
        if cm.is_async {
            writeln!(out, "            let _reqId = _allocReqId()");
            writeln!(out, "            let _cancelState = NvLockedState<(started: Bool, cancelled: Bool)>((false, false))");
            call_args.push("requestId: _reqId".to_owned());
        }
        for (idx, p) in cm.spec.params.iter().enumerate() {
            let label = swift_label(&p.name);
            let pn = if idx == 0 && consumed_param.is_some() {
                "_nvUnmanagedH".to_owned()
            } else {
                swift_ident(&p.name)
            };
            call_args.push(format!("{label}: {pn}"));
        }
        if cm.is_async {
            writeln!(out, "            let _nvRes: {ok_ty} = try await withTaskCancellationHandler {{");
            writeln!(out, "                try await withCheckedThrowingContinuation {{ (_cont: CheckedContinuation<{ok_ty}, Error>) in");
            writeln!(out, "                    let _preCancelled = _cancelState.withLock {{ s -> Bool in");
            writeln!(out, "                        if s.cancelled || Task.isCancelled {{ s.cancelled = true; return true }}");
            writeln!(out, "                        return false");
            writeln!(out, "                    }}");
            writeln!(out, "                    if _preCancelled {{ _cont.resume(throwing: DirectError.status(ModStatus.cancelled.rawValue)); return }}");
            call_args.push("completion: { _res in _cont.resume(with: _res) }".to_owned());
            writeln!(out, "                    _direct.{mname}({})", call_args.join(", "));
            writeln!(out, "                    if _cancelState.withLock({{ s -> Bool in s.started = true; return s.cancelled }}) {{ _direct.{mname}Cancel(requestId: _reqId) }}");
            writeln!(out, "                }}");
            writeln!(out, "            }} onCancel: {{");
            writeln!(out, "                if _cancelState.withLock({{ s -> Bool in s.cancelled = true; return s.started }}) {{ _direct.{mname}Cancel(requestId: _reqId) }}");
            writeln!(out, "            }}");
            if has_bound_ret {
                emit_swift_bind_returned_handles(out, "            ", "_nvRes", cm.ok_ty, model, spec);
            }
            if !cm.is_void_ok {
                writeln!(out, "            return _nvRes");
            }
        } else if cm.is_void_ok {
            writeln!(out, "            try _direct.{mname}({})", call_args.join(", "));
        } else if has_bound_ret {
            writeln!(out, "            let _nvRes = try _direct.{mname}({})", call_args.join(", "));
            emit_swift_bind_returned_handles(out, "            ", "_nvRes", cm.ok_ty, model, spec);
            writeln!(out, "            return _nvRes");
        } else {
            writeln!(out, "            return try _direct.{mname}({})", call_args.join(", "));
        }
        writeln!(out, "#endif");
    }

    // 3. Transport router branch (canonical wire format, zero-copy borrow)
    writeln!(out, "        case .router(let _router):");
    writeln!(out, "            try _router.verifySchema(serviceId: {pascal}DirectConstants.serviceId, schemaHash: {pascal}DirectConstants.schemaHash, serviceName: \"{}\")", model.module.name);
    let method_const = format!("{pascal}DirectConstants.method{}", to_pascal_case(&cm.spec.name));
    let call_hdr = |bind_res: bool, is_async: bool| -> String {
        if bind_res { format!("let _nvRes: {ok_ty} = try ") + if is_async { "await " } else { "" } }
        else if cm.is_void_ok { "try ".to_string() + if is_async { "await " } else { "" } }
        else { "return try ".to_string() + if is_async { "await " } else { "" } }
    };
    if cm.is_async {
        let hdr = call_hdr(has_bound_ret, true);
        if consumed_param.is_none() && matches!(cm.req_wire_shape, WirePayloadShape::RawStr | WirePayloadShape::RawBytes) {
            let pn = swift_ident(&cm.spec.params[0].name);
            writeln!(out, "            {hdr}_router.invokeAsyncDecoded(serviceId: {pascal}DirectConstants.serviceId, methodId: {method_const}, request: {pn}) {{ _replyBuf in");
        } else {
            if consumed_param.is_some() {
                writeln!(out, "            var _w = WireWriter(); _w.putU64(_nvTakenId); let _req = _w.bytes");
            } else {
                emit_swift_req_encode(out, "            ", cm, spec);
            }
            writeln!(out, "            {hdr}_router.invokeAsyncDecoded(serviceId: {pascal}DirectConstants.serviceId, methodId: {method_const}, request: _req) {{ _replyBuf in");
        }
        emit_swift_reply_decode_borrowed(out, "                ", cm, spec);
        writeln!(out, "            }}");
        if has_bound_ret {
            emit_swift_bind_returned_handles(out, "            ", "_nvRes", cm.ok_ty, model, spec);
            writeln!(out, "            return _nvRes");
        }
    } else {
        let hdr = call_hdr(has_bound_ret, false);
        let emit_sync = |out: &mut CodeWriter, ind: &str, buf_expr: &str| {
            writeln!(out, "{ind}{hdr}_router.invokeSyncDecoded(serviceId: {pascal}DirectConstants.serviceId, methodId: {method_const}, request: {buf_expr}) {{ _replyBuf in");
            emit_swift_reply_decode_borrowed(out, &format!("{ind}    "), cm, spec);
            writeln!(out, "{ind}}}");
            if has_bound_ret {
                emit_swift_bind_returned_handles(out, ind, "_nvRes", cm.ok_ty, model, spec);
                writeln!(out, "{ind}return _nvRes");
            }
        };
        let outer_ret = if cm.is_void_ok { "" } else { "return " };
        if consumed_param.is_some() {
            writeln!(out, "            var _w = WireWriter(); _w.putU64(_nvTakenId)");
            writeln!(out, "            {outer_ret}try _w.bytes.withUnsafeBufferPointer {{ _reqBuf in");
            emit_sync(out, "                ", "_reqBuf");
            writeln!(out, "            }}");
        } else if matches!(cm.req_wire_shape, WirePayloadShape::Empty) {
            emit_sync(out, "            ", "UnsafeBufferPointer(start: nil, count: 0)");
        } else if matches!(cm.req_wire_shape, WirePayloadShape::RawStr) {
            writeln!(out, "            var _reqStr = {}", swift_ident(&cm.spec.params[0].name));
            writeln!(out, "            {outer_ret}try _reqStr.withUTF8 {{ _reqBuf in");
            emit_sync(out, "                ", "_reqBuf");
            writeln!(out, "            }}");
        } else if matches!(cm.req_wire_shape, WirePayloadShape::RawBytes) {
            writeln!(out, "            {outer_ret}try {}.withWireByteBuffer {{ _reqBuf in", swift_ident(&cm.spec.params[0].name));
            emit_sync(out, "                ", "_reqBuf");
            writeln!(out, "            }}");
        } else {
            emit_swift_req_encode(out, "            ", cm, spec);
            writeln!(out, "            {outer_ret}try _req.withUnsafeBufferPointer {{ _reqBuf in");
            emit_sync(out, "                ", "_reqBuf");
            writeln!(out, "            }}");
        }
    }
    let pkg_name = if model.is_rust_impl { format!("NativeView{pascal}Direct") } else { format!("NativeView{pascal}Apple") };
    writeln!(out, "        case .unconfigured:");
    writeln!(out, "            throw DirectError.unavailable(\"{pascal} is not available: add the {pkg_name} dependency or attach a Native View runtime.\")");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out);
}

fn emit_swift_req_encode(out: &mut CodeWriter, ind: &str, cm: &DirectClientMethod<'_>, spec: &HybridFileSpec) {
    match &cm.req_wire_shape {
        WirePayloadShape::Empty => writeln!(out, "{ind}let _req: [UInt8] = []"),
        WirePayloadShape::RawStr => writeln!(out, "{ind}let _req = Array({}.utf8)", swift_ident(&cm.spec.params[0].name)),
        WirePayloadShape::RawBytes => writeln!(out, "{ind}let _req = {}.copyWireBytes()", swift_ident(&cm.spec.params[0].name)),
        WirePayloadShape::OptRawStr => writeln!(out, "{ind}let _req = nvEncodeOptRawStr({})", swift_ident(&cm.spec.params[0].name)),
        WirePayloadShape::OptRawBytes => writeln!(out, "{ind}let _req = nvEncodeOptRawBytes({})", swift_ident(&cm.spec.params[0].name)),
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional => {
            writeln!(out, "{ind}var _w = WireWriter()");
            for p in &cm.spec.params {
                let pn = swift_ident(&p.name);
                if swift_wire_write_can_throw(&p.ty) {
                    writeln!(out, "{ind}do {{");
                    emit_swift_wire_write(out, &format!("{ind}    "), "_w", &pn, &p.ty, spec, 0);
                    writeln!(out, "{ind}}} catch WireCodecError.invalidHandle(_) {{ throw DirectError.status(ModStatus.nullHandle.rawValue) }} catch {{ throw DirectError.codec(String(describing: error)) }}");
                } else {
                    emit_swift_wire_write(out, ind, "_w", &pn, &p.ty, spec, 0);
                }
            }
            writeln!(out, "{ind}let _req = _w.bytes");
        }
    }
}

fn emit_swift_reply_decode_borrowed(out: &mut CodeWriter, ind: &str, cm: &DirectClientMethod<'_>, spec: &HybridFileSpec) {
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => writeln!(out, "{ind}guard _replyBuf.isEmpty else {{ throw DirectError.codec(\"expected empty reply\") }}"),
        WirePayloadShape::RawStr => writeln!(out, "{ind}return try nvDecodeRawStr(_replyBuf)"),
        WirePayloadShape::RawBytes => writeln!(out, "{ind}return _replyBuf.isEmpty ? [] : Array(_replyBuf)"),
        WirePayloadShape::OptRawStr => writeln!(out, "{ind}return try nvDecodeOptRawStr(_replyBuf)"),
        WirePayloadShape::OptRawBytes => writeln!(out, "{ind}return try nvDecodeOptRawBytes(_replyBuf)"),
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional => {
            writeln!(out, "{ind}var _r = WireReader(unsafeBuffer: _replyBuf)");
            writeln!(out, "{ind}let _val: {}", swift_type(cm.ok_ty));
            writeln!(out, "{ind}do {{");
            emit_swift_wire_read(out, &format!("{ind}    "), "_r", "_val", cm.ok_ty, spec, 0);
            writeln!(out, "{ind}    try _r.requireEnd()");
            writeln!(out, "{ind}}} catch {{ throw DirectError.codec(String(describing: error)) }}");
            writeln!(out, "{ind}return _val");
        }
    }
}

fn emit_swift_client_event(out: &mut CodeWriter, api: &mut GeneratedApi, model: &DirectClientModel<'_>, ev: &DirectClientEvent<'_>, _spec: &HybridFileSpec) {
    let (pascal, client, ev_prop, ev_struct) = (&model.pascal, &model.client_name, swift_ident(&ev.camel_name), &ev.event_struct_name);
    let ev_const = format!("{pascal}DirectConstants.event{}", to_pascal_case(&ev.spec.name));
    let sig = format!("public var {ev_prop}: AsyncThrowingStream<{ev_struct}, Error>");
    let pkg_name = if model.is_rust_impl { format!("NativeView{pascal}Direct") } else { format!("NativeView{pascal}Apple") };
    write_sdk_triple_slash_doc(out, "    ", ev.spec.doc.as_deref(), "swift");
    writeln!(out, "    {sig} {{");
    api.push_member(client, &ev.camel_name, GeneratedApiKind::Event, sig, ev.spec.doc.as_deref());
    writeln!(out, "        guard let _router = _eventTransport ?? (_useRegistryEvents ? NvServiceRegistry.shared.eventTransport(for: {pascal}DirectConstants.serviceId) : nil) else {{");
    writeln!(out, "            let _msg: String");
    writeln!(out, "            if case .unconfigured = _transport {{");
    writeln!(out, "                _msg = \"{pascal} is not available: add the {pkg_name} dependency or attach a Native View runtime.\"");
    writeln!(out, "            }} else {{");
    writeln!(out, "                _msg = \"{pascal} events are not available: no event source or Native View runtime attached.\"");
    writeln!(out, "            }}");
    writeln!(out, "            return AsyncThrowingStream {{ $0.finish(throwing: DirectError.unavailable(_msg)) }}");
    writeln!(out, "        }}");
    writeln!(out, "        return _router.subscribeEventsDecoded(serviceId: {pascal}DirectConstants.serviceId, eventId: {ev_const}) {{ _buf in");
    emit_swift_event_decode_borrowed(out, "            ", ev);
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out);
}

fn emit_swift_event_decode_borrowed(out: &mut CodeWriter, ind: &str, ev: &DirectClientEvent<'_>) {
    let ev_struct = &ev.event_struct_name;
    match &ev.wire_shape {
        WirePayloadShape::Empty => writeln!(out, "{ind}return _buf.isEmpty ? {ev_struct}() : nil"),
        WirePayloadShape::RawStr => writeln!(out, "{ind}guard let _s = try? nvDecodeRawStr(_buf) else {{ return nil }}; return {ev_struct}({}: _s)", swift_label(&ev.spec.params[0].name)),
        WirePayloadShape::RawBytes => writeln!(out, "{ind}return {ev_struct}({}: _buf.isEmpty ? [] : Array(_buf))", swift_label(&ev.spec.params[0].name)),
        WirePayloadShape::OptRawStr => writeln!(out, "{ind}guard let _s = try? nvDecodeOptRawStr(_buf) else {{ return nil }}; return {ev_struct}({}: _s)", swift_label(&ev.spec.params[0].name)),
        WirePayloadShape::OptRawBytes => writeln!(out, "{ind}guard let _b = try? nvDecodeOptRawBytes(_buf) else {{ return nil }}; return {ev_struct}({}: _b)", swift_label(&ev.spec.params[0].name)),
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional => {
            writeln!(out, "{ind}var _r = WireReader(unsafeBuffer: _buf)");
            writeln!(out, "{ind}guard let _v = try? {ev_struct}.decodeWire(from: &_r), (try? _r.requireEnd()) != nil else {{ return nil }}; return _v");
        }
    }
}
