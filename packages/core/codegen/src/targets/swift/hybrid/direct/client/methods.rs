//! Method, handle-binding, wire request/reply codec, and event stream emitters for the
//! unified Swift 6 `<Pascal>Client`.

use crate::naming::{swift_ident, to_pascal_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_triple_slash_doc};
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape, handle_closed_by,
    type_has_bound_handle,
};
use crate::writer::CodeWriter;

use super::super::super::codec_emitter::{
    SwiftMethodHeader, emit_swift_borrowing_method_open, swift_type,
};
use super::super::super::swift_label;
use super::super::codec::{
    emit_swift_wire_read, emit_swift_wire_write, swift_wire_write_can_throw,
};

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

pub(super) fn emit_swift_client_method(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let mname = swift_ident(&cm.camel_name);
    let ok_ty = swift_type(cm.ok_ty);
    // Single-parameter methods omit the redundant external label (e.g. `writeText(_ text: String)`).
    let header = SwiftMethodHeader {
        is_mutating: false,
        name: &mname,
        params: &cm.spec.params,
        unlabeled: cm.spec.params.len() == 1,
        is_async: cm.is_async,
        throws: true,
        return_type: (!cm.is_void_ok).then_some(ok_ty.as_str()),
    };
    let sig = header.public_sig();
    let closed_handle = handle_closed_by(cm, spec);
    let has_bound_ret = !cm.is_void_ok && type_has_bound_handle(cm.ok_ty, model, spec);

    write_sdk_triple_slash_doc(out, "    ", cm.spec.doc.as_deref(), "swift");
    // An in-process Swift host takes `[UInt8]`, so that client keeps the caller's array instead.
    emit_swift_borrowing_method_open(out, &header, !cm.is_async && !model.has_in_process_host);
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

pub(super) fn emit_swift_client_event(out: &mut CodeWriter, api: &mut GeneratedApi, model: &DirectClientModel<'_>, ev: &DirectClientEvent<'_>, _spec: &HybridFileSpec) {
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
