//! Swift 6 `wireToDirect` bridge emitter for `<Pascal>HostRegistration` so native Swift hosts
//! registering `NvMod<Name>HostOps` can also serve inbound `nv pair` wire RPCs.

use crate::naming::{c_field_ident, to_pascal_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectOkKind, DirectParamKind, DirectReturnSpec, WirePayloadShape, classify_direct_param,
    classify_wire_params, mod_host_ops_name,
};
use crate::writer::CodeWriter;

use super::super::codec_emitter::swift_type;
use super::batch::emit_swift_wire_batch_case;
use super::codec::{
    emit_swift_wire_read, emit_swift_wire_write, swift_wire_write_can_throw,
};
use super::emitter::{
    swift_c_scalar_type, swift_c_zero, swift_from_c_scalar, swift_from_c_scalar_throws,
    swift_param_encode_throws, swift_to_c_scalar,
};
use super::super::swift_member;

pub(crate) fn emit_swift_wire_to_direct(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    if !m.emit_wire {
        return;
    }
    let pascal = to_pascal_case(&m.name);
    let ops = mod_host_ops_name(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);

    writeln!(
        out,
        "    public static let wireToDirect: NvDirectWireBridgeFn = {{ rawOps, surface, requestId, methodId, reqPtr, reqLen, onDone, doneCtx in"
    );
    writeln!(out, "        guard let rawOps else {{ return ModStatus.nullHandle.rawValue }}");
    writeln!(out, "        if reqLen < 0 || (reqLen > 0 && reqPtr == nil) {{ return ModStatus.invalidArg.rawValue }}");
    writeln!(out, "        let ops = rawOps.assumingMemoryBound(to: {ops}.self).pointee");
    writeln!(
        out,
        "        if ops.abi_version != UInt32(NV_DIRECT_ABI_VERSION) || ops.struct_size < UInt32(MemoryLayout<{ops}>.stride) || ops.interface_id != {pascal}DirectConstants.serviceId || ops.schema_hash != {pascal}DirectConstants.schemaHash {{ return ModStatus.schemaMismatch.rawValue }}"
    );
    writeln!(out, "        let _canon = surface.surface_id == 0 ? NvSurfaceToken(surface_id: 0, reload_gen: 0) : surface");
    writeln!(out, "        let _reqBuf = UnsafeBufferPointer(start: reqLen > 0 ? reqPtr : nil, count: reqLen)");
    writeln!(out, "        if methodId == 0 {{");
    writeln!(out, "            guard _reqBuf.count == 8 else {{ return ModStatus.invalidArg.rawValue }}");
    writeln!(out, "            var _cancelId: UInt64 = 0");
    writeln!(out, "            for _i in 0..<8 {{ _cancelId |= UInt64(_reqBuf[_i]) << (UInt64(_i) * 8) }}");
    writeln!(out, "            DirectWireOptionAsyncRegistry.shared.cancel(requestId: _cancelId)");
    if has_async {
        writeln!(out, "            ops.cancel?(ops.host_ctx, _canon, _cancelId)");
    }
    writeln!(out, "            return ModStatus.ok.rawValue");
    writeln!(out, "        }}");
    writeln!(out, "        guard let _onDone = onDone else {{ return ModStatus.invalidArg.rawValue }}");
    if m.methods.is_empty() {
        writeln!(out, "        _ = (_canon, requestId, _onDone, doneCtx)");
        writeln!(out, "        return ModStatus.unsupported.rawValue");
    } else {
        writeln!(out, "        switch methodId {{");
        for method in &m.methods {
            emit_swift_wire_method_case(out, &pascal, method, spec);
        }
        if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
            emit_swift_wire_batch_case(out, b);
        }
        writeln!(out, "        default: return ModStatus.unsupported.rawValue");
        writeln!(out, "        }}");
    }
    writeln!(out, "    }}");
}

fn case_can_throw(
    method: &HybridMethodSpec,
    req_shape: &WirePayloadShape,
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) -> bool {
    let decode_throws = matches!(
        req_shape,
        WirePayloadShape::FixedScalar(_)
            | WirePayloadShape::FixedStruct { .. }
            | WirePayloadShape::Positional
    );
    let encode_throws = method
        .params
        .iter()
        .any(|p| swift_param_encode_throws(&p.ty, spec));
    let reply_throws = if method.is_async {
        false
    } else {
        match &ret.ok {
            DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => {
                swift_from_c_scalar_throws(ty) || swift_wire_write_can_throw(ty)
            }
            _ => false,
        }
    };
    decode_throws || encode_throws || reply_throws
}

fn emit_swift_wire_method_case(
    out: &mut CodeWriter,
    pascal: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let mpascal = to_pascal_case(&method.name);
    let slot = swift_member(&c_field_ident(&method.name));
    let ret = DirectReturnSpec::classify(method, spec);
    let req_shape = classify_wire_params(&method.params, spec);
    let throws = case_can_throw(method, &req_shape, &ret, spec);

    writeln!(out, "        case {pascal}DirectConstants.method{mpascal}:");
    writeln!(out, "            guard let _fn = ops.{slot} else {{ return ModStatus.unsupported.rawValue }}");
    if throws {
        writeln!(out, "            do {{");
    }
    let ind = if throws { "                " } else { "            " };

    let passthrough_raw = matches!(
        req_shape,
        WirePayloadShape::RawStr
            | WirePayloadShape::RawBytes
            | WirePayloadShape::OptRawStr
            | WirePayloadShape::OptRawBytes
    );
    let mut needs_pinning = false;
    // 1. Decode canonical wire request bytes directly from borrowed `_reqBuf` (zero copy for raw/opt-raw shapes).
    match &req_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}guard _reqBuf.isEmpty else {{ return ModStatus.codec.rawValue }}");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{ind}if !_reqBuf.isEmpty && !Utf8.isValid(UnsafeRawBufferPointer(_reqBuf)) {{ return ModStatus.codec.rawValue }}");
        }
        WirePayloadShape::RawBytes => {}
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{ind}guard !_reqBuf.isEmpty else {{ return ModStatus.codec.rawValue }}");
            writeln!(out, "{ind}let _optIs0 = _reqBuf[0]");
            writeln!(out, "{ind}if _optIs0 == 0 {{ guard _reqBuf.count == 1 else {{ return ModStatus.codec.rawValue }} }}");
            writeln!(out, "{ind}else if _optIs0 == 1 {{ if _reqBuf.count > 1 && !Utf8.isValid(UnsafeRawBufferPointer(UnsafeBufferPointer(rebasing: _reqBuf[1...]))) {{ return ModStatus.codec.rawValue }} }}");
            writeln!(out, "{ind}else {{ return ModStatus.codec.rawValue }}");
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{ind}guard !_reqBuf.isEmpty else {{ return ModStatus.codec.rawValue }}");
            writeln!(out, "{ind}let _optIs0 = _reqBuf[0]");
            writeln!(out, "{ind}if _optIs0 == 0 {{ guard _reqBuf.count == 1 else {{ return ModStatus.codec.rawValue }} }}");
            writeln!(out, "{ind}else if _optIs0 != 1 {{ return ModStatus.codec.rawValue }}");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{ind}var _wr = WireReader(unsafeBuffer: _reqBuf)");
            for (idx, p) in method.params.iter().enumerate() {
                writeln!(out, "{ind}let _p{idx}: {}", swift_type(&p.ty));
                emit_swift_wire_read(out, ind, "_wr", &format!("_p{idx}"), &p.ty, spec, 0);
            }
            writeln!(out, "{ind}try _wr.requireEnd()");
        }
    }

    // 2. Prepare all throwing/value parameter conversions before pinning buffers.
    if !passthrough_raw {
        for (idx, p) in method.params.iter().enumerate() {
            match classify_direct_param(&p.ty, spec) {
                DirectParamKind::Scalar => {
                    writeln!(out, "{ind}let _c{idx} = {}", swift_to_c_scalar(&format!("_p{idx}"), &p.ty));
                }
                DirectParamKind::OptPod { suffix, inner } => {
                    writeln!(out, "{ind}var _c{idx} = NvHybridOpt{suffix}()");
                    writeln!(
                        out,
                        "{ind}if let _v{idx} = _p{idx} {{ _c{idx}.is_some = 1; _c{idx}.value = {} }}",
                        swift_to_c_scalar(&format!("_v{idx}"), &inner)
                    );
                }
                DirectParamKind::WireEncoded => {
                    writeln!(out, "{ind}var _pw{idx} = WireWriter()");
                    emit_swift_wire_write(out, ind, &format!("_pw{idx}"), &format!("_p{idx}"), &p.ty, spec, 0);
                    writeln!(out, "{ind}let _pb{idx} = _pw{idx}.bytes");
                    needs_pinning = true;
                }
                DirectParamKind::Str
                | DirectParamKind::Bytes
                | DirectParamKind::OptStr
                | DirectParamKind::OptBytes => {
                    needs_pinning = true;
                }
            }
        }
    }

    let push_passthrough_args = |args: &mut Vec<String>| {
        match &req_shape {
            WirePayloadShape::RawStr | WirePayloadShape::RawBytes => {
                args.push("_reqBuf.isEmpty ? nil : _reqBuf.baseAddress".to_owned());
                args.push("_reqBuf.count".to_owned());
            }
            WirePayloadShape::OptRawStr | WirePayloadShape::OptRawBytes => {
                args.push("_optIs0".to_owned());
                args.push("(_optIs0 != 0 && _reqBuf.count > 1) ? _reqBuf.baseAddress!.advanced(by: 1) : nil".to_owned());
                args.push("_optIs0 != 0 ? (_reqBuf.count - 1) : 0".to_owned());
            }
            _ => {}
        }
    };

    if method.is_async {
        if ret.is_option_ok() {
            writeln!(
                out,
                "{ind}DirectWireOptionAsyncRegistry.shared.insert(requestId: requestId, onDone: _onDone, doneCtx: doneCtx)"
            );
        }
        let mut base = vec!["ops.host_ctx".to_owned(), "_canon".to_owned(), "requestId".to_owned()];
        let mut tail = Vec::new();
        if ret.is_option_ok() {
            tail.push("DirectWireOptionAsyncRegistry.trampoline".to_owned());
            tail.push("nil".to_owned());
        } else {
            tail.push("_onDone".to_owned());
            tail.push("doneCtx".to_owned());
        }
        if passthrough_raw {
            push_passthrough_args(&mut base);
            base.extend(tail);
            writeln!(out, "{ind}let _rc: Int32 = _fn({})", base.join(", "));
        } else {
            emit_pinned_fn_call(out, ind, "_rc", needs_pinning, method, spec, &mut base, &tail);
        }
        if ret.is_option_ok() {
            writeln!(out, "{ind}if _rc != ModStatus.ok.rawValue {{");
            writeln!(out, "{ind}    DirectWireOptionAsyncRegistry.shared.cancel(requestId: requestId)");
            writeln!(out, "{ind}    return _rc < 0 ? _rc : ModStatus.codec.rawValue");
            writeln!(out, "{ind}}}");
            writeln!(out, "{ind}return ModStatus.ok.rawValue");
        } else {
            writeln!(
                out,
                "{ind}return _rc == ModStatus.ok.rawValue ? ModStatus.ok.rawValue : (_rc < 0 ? _rc : ModStatus.codec.rawValue)"
            );
        }
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            writeln!(
                out,
                "{ind}var _outRaw: {} = {}",
                swift_c_scalar_type(pod, spec),
                swift_c_zero(pod)
            );
        }
        let uses_ok = ret.uses_sync_ok_sink();
        let uses_err = ret.uses_sync_err_sink();
        let ok_prefix = match &ret.ok {
            DirectOkKind::OptStr | DirectOkKind::OptBytes | DirectOkKind::OptWireEncoded(_) => Some(1u8),
            _ => None,
        };
        let mut base = vec!["ops.host_ctx".to_owned(), "_canon".to_owned()];
        let mut tail = Vec::new();
        if ret.sync_out_pod().is_some() {
            tail.push("&_outRaw".to_owned());
        }
        if uses_ok {
            tail.push("_okCb".to_owned());
            tail.push("_okCtx".to_owned());
        }
        if uses_err {
            tail.push("_errCb".to_owned());
            tail.push("_errCtx".to_owned());
        }

        if uses_ok {
            let prefix_arg = match ok_prefix {
                Some(p) => format!("prefix: {p}"),
                None => "prefix: nil".to_owned(),
            };
            writeln!(out, "{ind}return withDirectBufferedBytes({prefix_arg}, {{ _okCb, _okCtx in");
            let call_ind = if uses_err {
                writeln!(out, "{ind}    withDirectDiscardBytes {{ _errCb, _errCtx in");
                format!("{ind}        ")
            } else {
                format!("{ind}    ")
            };
            if passthrough_raw {
                push_passthrough_args(&mut base);
                base.extend(tail);
                writeln!(out, "{call_ind}return _fn({})", base.join(", "));
            } else {
                emit_pinned_fn_call(out, &call_ind, "_stCall", needs_pinning, method, spec, &mut base, &tail);
                writeln!(out, "{call_ind}return _stCall");
            }
            if uses_err {
                writeln!(out, "{ind}    }}");
            }
            writeln!(out, "{ind}}}, finish: {{ _rawRes, _okSink, _okBuf in");
            let fin_ind = format!("{ind}    ");
            if uses_err {
                writeln!(out, "{fin_ind}let (_st, _errSink) = _rawRes");
            } else {
                writeln!(out, "{fin_ind}let _st = _rawRes");
            }
            writeln!(out, "{fin_ind}if _okSink.violated {{ return ModStatus.codec.rawValue }}");
            if uses_err {
                writeln!(out, "{fin_ind}if _errSink.violated {{ return ModStatus.codec.rawValue }}");
            }
            writeln!(out, "{fin_ind}if _st < 0 {{ return _st }}");
            if ret.is_option_ok() {
                writeln!(out, "{fin_ind}if _st == ModStatus.okNone.rawValue {{");
                writeln!(out, "{fin_ind}    withStackByte(0) {{ _p in _onDone(doneCtx, requestId, ModStatus.ok.rawValue, _p, 1) }}");
                writeln!(out, "{fin_ind}    return ModStatus.ok.rawValue");
                writeln!(out, "{fin_ind}}}");
            }
            writeln!(out, "{fin_ind}if _st != ModStatus.ok.rawValue {{ return ModStatus.codec.rawValue }}");
            writeln!(out, "{fin_ind}if !_okSink.called {{ return ModStatus.codec.rawValue }}");
            writeln!(out, "{fin_ind}_onDone(doneCtx, requestId, ModStatus.ok.rawValue, _okBuf.isEmpty ? nil : _okBuf.baseAddress, _okBuf.count)");
            writeln!(out, "{fin_ind}return ModStatus.ok.rawValue");
            writeln!(out, "{ind}}})");
        } else {
            if uses_err {
                writeln!(out, "{ind}let (_st, _errSink) = withDirectDiscardBytes {{ _errCb, _errCtx in");
                let call_ind = format!("{ind}    ");
                if passthrough_raw {
                    push_passthrough_args(&mut base);
                    base.extend(tail);
                    writeln!(out, "{call_ind}return _fn({})", base.join(", "));
                } else {
                    emit_pinned_fn_call(out, &call_ind, "_stCall", needs_pinning, method, spec, &mut base, &tail);
                    writeln!(out, "{call_ind}return _stCall");
                }
                writeln!(out, "{ind}}}");
                writeln!(out, "{ind}if _errSink.violated {{ return ModStatus.codec.rawValue }}");
            } else if passthrough_raw {
                push_passthrough_args(&mut base);
                base.extend(tail);
                writeln!(out, "{ind}let _st: Int32 = _fn({})", base.join(", "));
            } else {
                emit_pinned_fn_call(out, ind, "_st", needs_pinning, method, spec, &mut base, &tail);
            }
            writeln!(out, "{ind}if _st < 0 {{ return _st }}");
            if ret.is_option_ok() {
                writeln!(out, "{ind}if _st == ModStatus.okNone.rawValue {{");
                writeln!(out, "{ind}    withStackByte(0) {{ _p in _onDone(doneCtx, requestId, ModStatus.ok.rawValue, _p, 1) }}");
                writeln!(out, "{ind}    return ModStatus.ok.rawValue");
                writeln!(out, "{ind}}}");
            }
            writeln!(out, "{ind}if _st != ModStatus.ok.rawValue {{ return ModStatus.codec.rawValue }}");
            match &ret.ok {
                DirectOkKind::Void => {
                    writeln!(out, "{ind}_onDone(doneCtx, requestId, ModStatus.ok.rawValue, nil, 0)");
                }
                DirectOkKind::Scalar(ty) => {
                    writeln!(out, "{ind}var _rw = WireWriter()");
                    writeln!(out, "{ind}let _val = {}", swift_from_c_scalar("_outRaw", ty));
                    emit_swift_wire_write(out, ind, "_rw", "_val", ty, spec, 0);
                    writeln!(out, "{ind}_rw.bytes.withUnsafeBufferPointer {{ _b in _onDone(doneCtx, requestId, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                }
                DirectOkKind::OptPod { inner, .. } => {
                    writeln!(out, "{ind}var _rw = WireWriter()");
                    writeln!(out, "{ind}_rw.putBool(true)");
                    writeln!(out, "{ind}let _val = {}", swift_from_c_scalar("_outRaw", inner));
                    emit_swift_wire_write(out, ind, "_rw", "_val", inner, spec, 0);
                    writeln!(out, "{ind}_rw.bytes.withUnsafeBufferPointer {{ _b in _onDone(doneCtx, requestId, ModStatus.ok.rawValue, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
                }
                _ => {}
            }
            writeln!(out, "{ind}return ModStatus.ok.rawValue");
        }
    }

    if throws {
        writeln!(out, "            }} catch {{");
        writeln!(out, "                return ModStatus.codec.rawValue");
        writeln!(out, "            }}");
    }
    let _ = HybridType::Void;
}

#[allow(clippy::too_many_arguments)]
fn emit_pinned_fn_call(
    out: &mut CodeWriter,
    ind: &str,
    res_name: &str,
    needs_pinning: bool,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    args: &mut Vec<String>,
    tail: &[String],
) {
    if !needs_pinning {
        for (idx, p) in method.params.iter().enumerate() {
            match classify_direct_param(&p.ty, spec) {
                DirectParamKind::Scalar | DirectParamKind::OptPod { .. } => {
                    args.push(format!("_c{idx}"));
                }
                _ => {}
            }
        }
        args.extend(tail.iter().cloned());
        writeln!(out, "{ind}let {res_name}: Int32 = _fn({})", args.join(", "));
        return;
    }

    writeln!(out, "{ind}let {res_name}: Int32 = {{ () -> Int32 in");
    let mut cur = format!("{ind}    ");
    let mut closes = Vec::new();
    for (idx, p) in method.params.iter().enumerate() {
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar | DirectParamKind::OptPod { .. } => {
                args.push(format!("_c{idx}"));
            }
            DirectParamKind::Str => {
                writeln!(out, "{cur}var _s{idx} = _p{idx}");
                writeln!(out, "{cur}return _s{idx}.withUTF8 {{ _b{idx} in");
                closes.push(cur.len());
                cur.push_str("    ");
                args.push(format!("_b{idx}.isEmpty ? nil : _b{idx}.baseAddress"));
                args.push(format!("_b{idx}.count"));
            }
            DirectParamKind::Bytes => {
                writeln!(out, "{cur}return _p{idx}.withUnsafeBufferPointer {{ _b{idx} in");
                closes.push(cur.len());
                cur.push_str("    ");
                args.push(format!("_b{idx}.isEmpty ? nil : _b{idx}.baseAddress"));
                args.push(format!("_b{idx}.count"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "{cur}return _pb{idx}.withUnsafeBufferPointer {{ _b{idx} in");
                closes.push(cur.len());
                cur.push_str("    ");
                args.push(format!("_b{idx}.isEmpty ? nil : _b{idx}.baseAddress"));
                args.push(format!("_b{idx}.count"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "{cur}let _is{idx}: UInt8 = _p{idx} == nil ? 0 : 1");
                writeln!(out, "{cur}var _s{idx} = _p{idx} ?? \"\"");
                writeln!(out, "{cur}return _s{idx}.withUTF8 {{ _b{idx} in");
                closes.push(cur.len());
                cur.push_str("    ");
                args.push(format!("_is{idx}"));
                args.push(format!("(_is{idx} != 0 && !_b{idx}.isEmpty) ? _b{idx}.baseAddress : nil"));
                args.push(format!("_is{idx} != 0 ? _b{idx}.count : 0"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "{cur}let _is{idx}: UInt8 = _p{idx} == nil ? 0 : 1");
                writeln!(out, "{cur}let _arr{idx}: [UInt8] = _p{idx} ?? []");
                writeln!(out, "{cur}return _arr{idx}.withUnsafeBufferPointer {{ _b{idx} in");
                closes.push(cur.len());
                cur.push_str("    ");
                args.push(format!("_is{idx}"));
                args.push(format!("(_is{idx} != 0 && !_b{idx}.isEmpty) ? _b{idx}.baseAddress : nil"));
                args.push(format!("_is{idx} != 0 ? _b{idx}.count : 0"));
            }
        }
    }
    args.extend(tail.iter().cloned());
    writeln!(out, "{cur}return _fn({})", args.join(", "));
    for col in closes.into_iter().rev() {
        writeln!(out, "{}}}", " ".repeat(col));
    }
    writeln!(out, "{ind}}}()");
}
