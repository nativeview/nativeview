//! Swift 6 Direct-First `impl = "host"` emitter: `protocol Hybrid<Name>Host: AnyObject, Sendable`
//! + `<Name>HostRegistration` using `Unmanaged.passRetained` + pure `@convention(c)` thunks.

use crate::naming::{c_field_ident, swift_ident, to_camel_case, to_pascal_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, WirePayloadShape,
    classify_direct_param, classify_wire_params, mod_host_ops_name,
};
use crate::writer::CodeWriter;

use super::codec_emitter::swift_type;
use super::direct_batch::{
    emit_swift_host_batch_extension, emit_swift_host_batch_protocol_members,
    emit_swift_host_submit_batch_thunk,
};
use super::direct_emitter::{
    swift_direct_async_sig, swift_direct_sync_sig, swift_from_c_scalar, swift_from_c_scalar_throws,
    swift_to_c_scalar,
};
use super::direct_codec::{
    emit_swift_wire_read, emit_swift_wire_write, swift_wire_write_can_throw,
};
use super::direct_swift_wire_bridge::emit_swift_wire_to_direct;
use super::{swift_label, swift_member};

pub(super) fn emit_swift_direct_host(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let ops = mod_host_ops_name(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);
    let batch = DirectBatchSpec::from_module(m, spec);

    writeln!(out, "public protocol Hybrid{pascal}Host: AnyObject, Sendable {{");
    for method in &m.methods {
        if method.is_async {
            writeln!(out, "    {}", swift_direct_async_sig(method, true));
        } else {
            writeln!(out, "    {}", swift_direct_sync_sig(method, true));
        }
    }
    if m.surface_scoped {
        writeln!(out, "    func onSurfaceTeardown(surface: NveSurfaceToken)");
    }
    if has_async {
        writeln!(out, "    func cancel(surface: NveSurfaceToken, requestId: UInt64)");
    }
    if let Some(ref b) = batch {
        emit_swift_host_batch_protocol_members(out, b);
    }
    writeln!(out, "}}");
    if m.surface_scoped {
        writeln!(out, "extension Hybrid{pascal}Host {{ public func onSurfaceTeardown(surface: NveSurfaceToken) {{}} }}");
    }
    if has_async {
        writeln!(out, "extension Hybrid{pascal}Host {{ public func cancel(surface: NveSurfaceToken, requestId: UInt64) {{}} }}");
    }
    if let Some(ref b) = batch {
        emit_swift_host_batch_extension(out, b, spec);
    }
    writeln!(out);

    writeln!(out, "public final class {pascal}HostRegistration: @unchecked Sendable {{");
    writeln!(out, "    private final class _Box: @unchecked Sendable {{ let impl: any Hybrid{pascal}Host; init(_ impl: any Hybrid{pascal}Host) {{ self.impl = impl }} }}");
    writeln!(out, "    private let opsPtr: UnsafeMutablePointer<{ops}>");
    writeln!(out, "    private var boxPtr: UnsafeMutableRawPointer?");
    writeln!(out, "    private var unregFn: NveDirectUnregisterOpsFn? = nil");
    writeln!(out, "    private var isRegistered: Bool = false");
    writeln!(out, "    public init(_ host: any Hybrid{pascal}Host) {{");
    writeln!(out, "        let _box = Unmanaged.passRetained(_Box(host)).toOpaque()");
    writeln!(out, "        self.boxPtr = _box");
    writeln!(out, "        let _ops = UnsafeMutablePointer<{ops}>.allocate(capacity: 1)");
    writeln!(out, "        var _v = {ops}()");
    writeln!(out, "        _v.abi_version = UInt32(NVE_DIRECT_ABI_VERSION)");
    writeln!(out, "        _v.struct_size = UInt32(MemoryLayout<{ops}>.stride)");
    writeln!(out, "        _v.interface_id = {pascal}DirectConstants.serviceId");
    let reserved_val = if m.surface_scoped {
        "UInt32(NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED)"
    } else {
        "0"
    };
    writeln!(out, "        _v.reserved = {reserved_val}");
    writeln!(out, "        _v.schema_hash = {pascal}DirectConstants.schemaHash");
    writeln!(out, "        _v.host_ctx = _box");
    if m.surface_scoped {
        writeln!(out, "        _v.on_surface_teardown = {{ hostCtx, surface in");
        writeln!(out, "            guard let hostCtx else {{ return }}");
        writeln!(out, "            let canon = surface.surface_id == 0 ? NveSurfaceToken(surface_id: 0, reload_gen: 0) : surface");
        writeln!(out, "            Unmanaged<_Box>.fromOpaque(hostCtx).takeUnretainedValue().impl.onSurfaceTeardown(surface: canon)");
        writeln!(out, "        }}");
    }
    for method in &m.methods {
        emit_swift_host_thunk_assign(out, method, spec);
    }
    if has_async {
        writeln!(out, "        _v.cancel = {{ hostCtx, surface, reqId in");
        writeln!(out, "            guard let hostCtx else {{ return }}");
        writeln!(out, "            let canon = surface.surface_id == 0 ? NveSurfaceToken(surface_id: 0, reload_gen: 0) : surface");
        writeln!(out, "            Unmanaged<_Box>.fromOpaque(hostCtx).takeUnretainedValue().impl.cancel(surface: canon, requestId: reqId)");
        writeln!(out, "        }}");
    }
    if let Some(ref b) = batch {
        emit_swift_host_submit_batch_thunk(out, b);
    }
    writeln!(out, "        _ops.initialize(to: _v)");
    writeln!(out, "        self.opsPtr = _ops");
    writeln!(out, "    }}");
    writeln!(out, "    deinit {{");
    writeln!(out, "        unregister()");
    writeln!(out, "        opsPtr.deinitialize(count: 1)");
    writeln!(out, "        opsPtr.deallocate()");
    writeln!(out, "        if let b = boxPtr {{ Unmanaged<_Box>.fromOpaque(b).release(); boxPtr = nil }}");
    writeln!(out, "    }}");
    writeln!(out, "    public var opsPointer: UnsafePointer<{ops}> {{ UnsafePointer(opsPtr) }}");
    writeln!(out, "    public func register(with regFn: NveDirectRegisterOpsFn, unregister unregFn: NveDirectUnregisterOpsFn? = nil, wireRegister wireRegFn: NveDirectRegisterWireBridgeFn? = nil) -> Int32 {{");
    writeln!(out, "        let _rc = regFn({pascal}DirectConstants.serviceId, {pascal}DirectConstants.schemaHash, UnsafeRawPointer(opsPtr), MemoryLayout<{ops}>.stride)");
    if m.emit_wire {
        writeln!(out, "        if _rc >= 0 {{ self.unregFn = unregFn; self.isRegistered = true; if let _wf = wireRegFn {{ _ = _wf({pascal}DirectConstants.serviceId, {pascal}DirectConstants.schemaHash, Self.wireToDirect) }} }}");
    } else {
        writeln!(out, "        _ = wireRegFn");
        writeln!(out, "        if _rc >= 0 {{ self.unregFn = unregFn; self.isRegistered = true }}");
    }
    writeln!(out, "        return _rc");
    writeln!(out, "    }}");
    emit_swift_wire_to_direct(out, m, spec);
    writeln!(out, "    public func unregister() {{");
    writeln!(out, "        if isRegistered, let _u = unregFn {{ _ = _u({pascal}DirectConstants.serviceId, {pascal}DirectConstants.schemaHash, UnsafeRawPointer(opsPtr)) }}");
    writeln!(out, "        isRegistered = false");
    writeln!(out, "        unregFn = nil");
    writeln!(out, "    }}");

    for ev in &m.events {
        let ev_pascal = to_pascal_case(&ev.name);
        let ev_camel = to_camel_case(&ev.name);
        let flags = if ev.retained {
            "UInt32(NVE_DIRECT_EVENT_FLAG_RETAINED)"
        } else {
            "UInt32(0)"
        };
        let mut sig_p = vec!["sink: NveDirectEventSink".to_owned(), "target: NveSurfaceToken".to_owned()];
        for p in &ev.params {
            sig_p.push(format!("{}: {}", swift_ident(&p.name), swift_type(&p.ty)));
        }
        writeln!(out, "    public static func emit{ev_pascal}({}) -> Int32 {{", sig_p.join(", "));
        writeln!(out, "        guard let _fn = sink.emit_fn else {{ return ModStatus.unsupported.rawValue }}");
        writeln!(out, "        let _t = target.surface_id == 0 ? NveSurfaceToken(surface_id: 0, reload_gen: 0) : target");
        let shape = classify_wire_params(&ev.params, spec);
        match shape {
            WirePayloadShape::Empty => {
                writeln!(out, "        return _fn(sink.sink_ctx, _t, {pascal}DirectConstants.serviceId, {pascal}DirectConstants.event_{ev_camel}, {flags}, nil, 0)");
            }
            WirePayloadShape::RawStr => {
                let pn = swift_ident(&ev.params[0].name);
                writeln!(out, "        var _s = {pn}");
                writeln!(out, "        return _s.withUTF8 {{ _b in _fn(sink.sink_ctx, _t, {pascal}DirectConstants.serviceId, {pascal}DirectConstants.event_{ev_camel}, {flags}, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
            }
            WirePayloadShape::RawBytes => {
                let pn = swift_ident(&ev.params[0].name);
                writeln!(out, "        return {pn}.withUnsafeBufferPointer {{ _b in _fn(sink.sink_ctx, _t, {pascal}DirectConstants.serviceId, {pascal}DirectConstants.event_{ev_camel}, {flags}, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
            }
            WirePayloadShape::OptRawStr => {
                let pn = swift_ident(&ev.params[0].name);
                writeln!(out, "        guard let _v = {pn} else {{");
                writeln!(out, "            let _none: [UInt8] = [0]");
                writeln!(out, "            return _none.withUnsafeBufferPointer {{ _b in _fn(sink.sink_ctx, _t, {pascal}DirectConstants.serviceId, {pascal}DirectConstants.event_{ev_camel}, {flags}, _b.baseAddress, 1) }}");
                writeln!(out, "        }}");
                writeln!(out, "        var _buf: [UInt8] = [1]");
                writeln!(out, "        _buf.append(contentsOf: _v.utf8)");
                writeln!(out, "        return _buf.withUnsafeBufferPointer {{ _b in _fn(sink.sink_ctx, _t, {pascal}DirectConstants.serviceId, {pascal}DirectConstants.event_{ev_camel}, {flags}, _b.baseAddress, _b.count) }}");
            }
            WirePayloadShape::OptRawBytes => {
                let pn = swift_ident(&ev.params[0].name);
                writeln!(out, "        guard let _v = {pn} else {{");
                writeln!(out, "            let _none: [UInt8] = [0]");
                writeln!(out, "            return _none.withUnsafeBufferPointer {{ _b in _fn(sink.sink_ctx, _t, {pascal}DirectConstants.serviceId, {pascal}DirectConstants.event_{ev_camel}, {flags}, _b.baseAddress, 1) }}");
                writeln!(out, "        }}");
                writeln!(out, "        var _buf: [UInt8] = [1]");
                writeln!(out, "        _buf.append(contentsOf: _v)");
                writeln!(out, "        return _buf.withUnsafeBufferPointer {{ _b in _fn(sink.sink_ctx, _t, {pascal}DirectConstants.serviceId, {pascal}DirectConstants.event_{ev_camel}, {flags}, _b.baseAddress, _b.count) }}");
            }
            _ => {
                writeln!(out, "        var _w = WireWriter()");
                let throws_wire = ev.params.iter().any(|p| swift_wire_write_can_throw(&p.ty));
                if throws_wire {
                    writeln!(out, "        do {{");
                    for p in &ev.params {
                        emit_swift_wire_write(out, "            ", "_w", &swift_ident(&p.name), &p.ty, spec, 0);
                    }
                    writeln!(out, "        }} catch {{ return ModStatus.codec.rawValue }}");
                } else {
                    for p in &ev.params {
                        emit_swift_wire_write(out, "        ", "_w", &swift_ident(&p.name), &p.ty, spec, 0);
                    }
                }
                writeln!(out, "        return _w.bytes.withUnsafeBufferPointer {{ _b in _fn(sink.sink_ctx, _t, {pascal}DirectConstants.serviceId, {pascal}DirectConstants.event_{ev_camel}, {flags}, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
            }
        }
        writeln!(out, "    }}");
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn swift_host_param_decode_throws(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => swift_from_c_scalar_throws(ty),
        DirectParamKind::OptPod { inner, .. } => swift_from_c_scalar_throws(&inner),
        DirectParamKind::WireEncoded => true,
        _ => false,
    }
}

fn emit_swift_host_thunk_assign(
    out: &mut CodeWriter,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let slot = swift_member(&c_field_ident(&method.name));
    let mname = swift_ident(&to_camel_case(&method.name));
    let ret = DirectReturnSpec::classify(method, spec);
    let body_throws = !method.is_async
        || method
            .params
            .iter()
            .any(|p| swift_host_param_decode_throws(&p.ty, spec));
    let mut c_args = vec!["_ctx".to_owned(), "_surface".to_owned()];
    if method.is_async {
        c_args.push("_reqId".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar | DirectParamKind::OptPod { .. } => c_args.push(format!("_p{idx}")),
            DirectParamKind::Str | DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
                c_args.push(format!("_p{idx}Ptr"));
                c_args.push(format!("_p{idx}Len"));
            }
            DirectParamKind::OptStr | DirectParamKind::OptBytes => {
                c_args.push(format!("_p{idx}IsSome"));
                c_args.push(format!("_p{idx}Ptr"));
                c_args.push(format!("_p{idx}Len"));
            }
        }
    }
    if method.is_async {
        c_args.push("_onDone".to_owned());
        c_args.push("_doneCtx".to_owned());
    } else {
        if ret.sync_out_pod().is_some() {
            c_args.push("_outOk".to_owned());
        }
        if ret.uses_sync_ok_sink() {
            c_args.push("_onOk".to_owned());
            c_args.push("_okCtx".to_owned());
        }
        if ret.uses_sync_err_sink() {
            c_args.push("_onErr".to_owned());
            c_args.push("_errCtx".to_owned());
        }
    }

    writeln!(out, "        _v.{slot} = {{ {} in", c_args.join(", "));
    writeln!(out, "            guard let _ctx else {{ return ModStatus.nullHandle.rawValue }}");
    writeln!(out, "            let _canon = _surface.surface_id == 0 ? NveSurfaceToken(surface_id: 0, reload_gen: 0) : _surface");
    writeln!(out, "            let _impl = Unmanaged<_Box>.fromOpaque(_ctx).takeUnretainedValue().impl");
    if body_throws {
        writeln!(out, "            do {{");
    }
    let bi = if body_throws { "                " } else { "            " };
    let mut call_args = vec!["surface: _canon".to_owned()];
    if method.is_async {
        call_args.push("requestId: _reqId".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        let label = swift_label(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => {
                if p.ty == HybridType::Bool {
                    writeln!(out, "{bi}guard _p{idx} <= 1 else {{ return ModStatus.invalidArg.rawValue }}");
                }
                writeln!(out, "{bi}let _a{idx} = {}", swift_from_c_scalar(&format!("_p{idx}"), &p.ty));
                call_args.push(format!("{label}: _a{idx}"));
            }
            DirectParamKind::OptPod { inner, .. } => {
                writeln!(out, "{bi}guard _p{idx}.is_some <= 1 else {{ return ModStatus.invalidArg.rawValue }}");
                if inner == HybridType::Bool {
                    writeln!(out, "{bi}if _p{idx}.is_some != 0 {{ guard _p{idx}.value <= 1 else {{ return ModStatus.invalidArg.rawValue }} }}");
                }
                writeln!(out, "{bi}let _a{idx}: {} = (_p{idx}.is_some != 0) ? {} : nil", swift_type(&p.ty), swift_from_c_scalar(&format!("_p{idx}.value"), &inner));
                call_args.push(format!("{label}: _a{idx}"));
            }
            DirectParamKind::Str => {
                writeln!(out, "{bi}if _p{idx}Len < 0 || (_p{idx}Len > 0 && _p{idx}Ptr == nil) {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}let _b{idx}: [UInt8] = _p{idx}Len > 0 ? Array(UnsafeBufferPointer(start: _p{idx}Ptr!, count: _p{idx}Len)) : []");
                writeln!(out, "{bi}guard Utf8.isValid(_b{idx}) else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}let _a{idx} = String(decoding: _b{idx}, as: UTF8.self)");
                call_args.push(format!("{label}: _a{idx}"));
            }
            DirectParamKind::Bytes => {
                writeln!(out, "{bi}if _p{idx}Len < 0 || (_p{idx}Len > 0 && _p{idx}Ptr == nil) {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}let _a{idx}: [UInt8] = (_p{idx}Len > 0) ? Array(UnsafeBufferPointer(start: _p{idx}Ptr!, count: _p{idx}Len)) : []");
                call_args.push(format!("{label}: _a{idx}"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "{bi}guard _p{idx}IsSome <= 1 else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}let _a{idx}: String?");
                writeln!(out, "{bi}if _p{idx}IsSome == 0 {{ _a{idx} = nil }} else {{ if _p{idx}Len < 0 || (_p{idx}Len > 0 && _p{idx}Ptr == nil) {{ return ModStatus.invalidArg.rawValue }}; let _b{idx}: [UInt8] = _p{idx}Len > 0 ? Array(UnsafeBufferPointer(start: _p{idx}Ptr!, count: _p{idx}Len)) : []; guard Utf8.isValid(_b{idx}) else {{ return ModStatus.invalidArg.rawValue }}; _a{idx} = String(decoding: _b{idx}, as: UTF8.self) }}");
                call_args.push(format!("{label}: _a{idx}"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "{bi}guard _p{idx}IsSome <= 1 else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}let _a{idx}: [UInt8]?");
                writeln!(out, "{bi}if _p{idx}IsSome == 0 {{ _a{idx} = nil }} else {{ if _p{idx}Len < 0 || (_p{idx}Len > 0 && _p{idx}Ptr == nil) {{ return ModStatus.invalidArg.rawValue }}; _a{idx} = _p{idx}Len > 0 ? Array(UnsafeBufferPointer(start: _p{idx}Ptr!, count: _p{idx}Len)) : [] }}");
                call_args.push(format!("{label}: _a{idx}"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "{bi}if _p{idx}Len < 0 || (_p{idx}Len > 0 && _p{idx}Ptr == nil) {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}let _raw{idx}: [UInt8] = _p{idx}Len > 0 ? Array(UnsafeBufferPointer(start: _p{idx}Ptr!, count: _p{idx}Len)) : []");
                writeln!(out, "{bi}var _r{idx} = WireReader(_raw{idx})");
                writeln!(out, "{bi}let _a{idx}: {}", swift_type(&p.ty));
                emit_swift_wire_read(out, bi, &format!("_r{idx}"), &format!("_a{idx}"), &p.ty, spec, 0);
                writeln!(out, "{bi}try _r{idx}.requireEnd()");
                call_args.push(format!("{label}: _a{idx}"));
            }
        }
    }

    if method.is_async {
        writeln!(out, "{bi}guard let _done = _onDone else {{ return ModStatus.invalidArg.rawValue }}");
        writeln!(out, "{bi}let _ctxAddr = Int(bitPattern: _doneCtx)");
        writeln!(out, "{bi}let _reqCopy = _reqId");
        writeln!(out, "{bi}let _completion: @Sendable (Result<{}, DirectError>) -> Void = {{ _res in", swift_type(&method.return_type));
        writeln!(out, "{bi}    let _dc = UnsafeMutableRawPointer(bitPattern: _ctxAddr)");
        writeln!(out, "{bi}    switch _res {{");
        writeln!(out, "{bi}    case .failure(let _e):");
        writeln!(out, "{bi}        let _code: Int32 = {{ if case .status(let c) = _e {{ return c < 0 ? c : ModStatus.internalError.rawValue }}; return ModStatus.internalError.rawValue }}()");
        writeln!(out, "{bi}        _done(_dc, _reqCopy, _code, nil, 0)");
        if matches!(&ret.ok, DirectOkKind::Void) {
            writeln!(out, "{bi}    case .success:");
        } else {
            writeln!(out, "{bi}    case .success(let _val):");
        }
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "{bi}        _done(_dc, _reqCopy, ModStatus.ok.rawValue, nil, 0)"),
            DirectOkKind::Str => writeln!(out, "{bi}        var _s = _val; _s.withUTF8 {{ _b in _done(_dc, _reqCopy, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}"),
            DirectOkKind::Bytes => writeln!(out, "{bi}        _val.withUnsafeBufferPointer {{ _b in _done(_dc, _reqCopy, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}"),
            DirectOkKind::OptStr => writeln!(out, "{bi}        if var _s = _val {{ _s.withUTF8 {{ _b in _done(_dc, _reqCopy, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }} }} else {{ _done(_dc, _reqCopy, ModStatus.okNone.rawValue, nil, 0) }}"),
            DirectOkKind::OptBytes => writeln!(out, "{bi}        if let _arr = _val {{ _arr.withUnsafeBufferPointer {{ _b in _done(_dc, _reqCopy, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }} }} else {{ _done(_dc, _reqCopy, ModStatus.okNone.rawValue, nil, 0) }}"),
            DirectOkKind::Scalar(ty) | DirectOkKind::WireEncoded(ty) => {
                if swift_wire_write_can_throw(ty) {
                    writeln!(out, "{bi}        var _w = WireWriter(); do {{");
                    emit_swift_wire_write(out, &format!("{bi}            "), "_w", "_val", ty, spec, 0);
                    writeln!(out, "{bi}            _w.bytes.withUnsafeBufferPointer {{ _b in _done(_dc, _reqCopy, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                    writeln!(out, "{bi}        }} catch {{ _done(_dc, _reqCopy, ModStatus.codec.rawValue, nil, 0) }}");
                } else {
                    writeln!(out, "{bi}        var _w = WireWriter()");
                    emit_swift_wire_write(out, &format!("{bi}        "), "_w", "_val", ty, spec, 0);
                    writeln!(out, "{bi}        _w.bytes.withUnsafeBufferPointer {{ _b in _done(_dc, _reqCopy, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                }
            }
            DirectOkKind::OptPod { inner: ty, .. } | DirectOkKind::OptWireEncoded(ty) => {
                if swift_wire_write_can_throw(ty) {
                    writeln!(out, "{bi}        if let _inner = _val {{ var _w = WireWriter(); do {{");
                    emit_swift_wire_write(out, &format!("{bi}            "), "_w", "_inner", ty, spec, 0);
                    writeln!(out, "{bi}            _w.bytes.withUnsafeBufferPointer {{ _b in _done(_dc, _reqCopy, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                    writeln!(out, "{bi}        }} catch {{ _done(_dc, _reqCopy, ModStatus.codec.rawValue, nil, 0) }} }} else {{ _done(_dc, _reqCopy, ModStatus.okNone.rawValue, nil, 0) }}");
                } else {
                    writeln!(out, "{bi}        if let _inner = _val {{ var _w = WireWriter()");
                    emit_swift_wire_write(out, &format!("{bi}            "), "_w", "_inner", ty, spec, 0);
                    writeln!(out, "{bi}            _w.bytes.withUnsafeBufferPointer {{ _b in _done(_dc, _reqCopy, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                    writeln!(out, "{bi}        }} else {{ _done(_dc, _reqCopy, ModStatus.okNone.rawValue, nil, 0) }}");
                }
            }
        }
        writeln!(out, "{bi}    }}");
        writeln!(out, "{bi}}}");
        call_args.push("completion: _completion".to_owned());
        writeln!(out, "{bi}_impl.{mname}({})", call_args.join(", "));
        writeln!(out, "{bi}return ModStatus.ok.rawValue");
    } else {
        let call = format!("try _impl.{mname}({})", call_args.join(", "));
        match &ret.ok {
            DirectOkKind::Void => {
                writeln!(out, "{bi}{call}");
                writeln!(out, "{bi}return ModStatus.ok.rawValue");
            }
            DirectOkKind::Scalar(ty) => {
                writeln!(out, "{bi}guard let _outOk else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}let _res = {call}");
                writeln!(out, "{bi}_outOk.pointee = {}", swift_to_c_scalar("_res", ty));
                writeln!(out, "{bi}return ModStatus.ok.rawValue");
            }
            DirectOkKind::OptPod { inner, .. } => {
                writeln!(out, "{bi}guard let _res = {call} else {{ return ModStatus.okNone.rawValue }}");
                writeln!(out, "{bi}guard let _outOk else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}_outOk.pointee = {}", swift_to_c_scalar("_res", inner));
                writeln!(out, "{bi}return ModStatus.ok.rawValue");
            }
            DirectOkKind::Str => {
                writeln!(out, "{bi}guard let _onOk else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}var _res = {call}");
                writeln!(out, "{bi}_res.withUTF8 {{ _b in _onOk(_okCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                writeln!(out, "{bi}return ModStatus.ok.rawValue");
            }
            DirectOkKind::Bytes => {
                writeln!(out, "{bi}guard let _onOk else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}let _res = {call}");
                writeln!(out, "{bi}_res.withUnsafeBufferPointer {{ _b in _onOk(_okCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                writeln!(out, "{bi}return ModStatus.ok.rawValue");
            }
            DirectOkKind::OptStr => {
                writeln!(out, "{bi}guard var _res = {call} else {{ return ModStatus.okNone.rawValue }}");
                writeln!(out, "{bi}guard let _onOk else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}_res.withUTF8 {{ _b in _onOk(_okCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                writeln!(out, "{bi}return ModStatus.ok.rawValue");
            }
            DirectOkKind::OptBytes => {
                writeln!(out, "{bi}guard let _res = {call} else {{ return ModStatus.okNone.rawValue }}");
                writeln!(out, "{bi}guard let _onOk else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}_res.withUnsafeBufferPointer {{ _b in _onOk(_okCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                writeln!(out, "{bi}return ModStatus.ok.rawValue");
            }
            DirectOkKind::WireEncoded(ty) => {
                writeln!(out, "{bi}guard let _onOk else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}let _res = {call}");
                writeln!(out, "{bi}var _w = WireWriter()");
                emit_swift_wire_write(out, bi, "_w", "_res", ty, spec, 0);
                writeln!(out, "{bi}_w.bytes.withUnsafeBufferPointer {{ _b in _onOk(_okCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                writeln!(out, "{bi}return ModStatus.ok.rawValue");
            }
            DirectOkKind::OptWireEncoded(ty) => {
                writeln!(out, "{bi}guard let _res = {call} else {{ return ModStatus.okNone.rawValue }}");
                writeln!(out, "{bi}guard let _onOk else {{ return ModStatus.invalidArg.rawValue }}");
                writeln!(out, "{bi}var _w = WireWriter()");
                emit_swift_wire_write(out, bi, "_w", "_res", ty, spec, 0);
                writeln!(out, "{bi}_w.bytes.withUnsafeBufferPointer {{ _b in _onOk(_okCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                writeln!(out, "{bi}return ModStatus.ok.rawValue");
            }
        }
    }
    if body_throws {
        writeln!(out, "            }} catch let _e as DirectError {{");
        if ret.err == DirectErrKind::String && !method.is_async {
            writeln!(out, "                if case .remote(var _msg) = _e {{ if let _ef = _onErr {{ _msg.withUTF8 {{ _b in _ef(_errCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }} }}; return ModStatus.errMessage.rawValue }}");
        }
        writeln!(out, "                if case .status(let c) = _e {{ return c < 0 ? c : ModStatus.internalError.rawValue }}");
        writeln!(out, "                if case .invalidEnum = _e {{ return ModStatus.invalidArg.rawValue }}");
        writeln!(out, "                return ModStatus.internalError.rawValue");
        writeln!(out, "            }} catch let _e {{");
        if ret.err == DirectErrKind::String && !method.is_async {
            writeln!(out, "                if let _ef = _onErr {{ var _msg = String(describing: _e); _msg.withUTF8 {{ _b in _ef(_errCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }} }}");
            writeln!(out, "                return ModStatus.errMessage.rawValue");
        } else {
            writeln!(out, "                _ = _e");
            writeln!(out, "                return ModStatus.internalError.rawValue");
        }
        writeln!(out, "            }}");
    }
    writeln!(out, "        }}");
}
