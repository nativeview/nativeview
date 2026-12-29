//! Direct C-ABI client method emitters (`<Name>DirectClient`) for Swift 6 (`impl = "rust"`).

use crate::naming::{swift_ident, to_camel_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    mod_c_fn_name,
};
use crate::writer::CodeWriter;

use super::super::super::codec_emitter::{
    SwiftMethodHeader, emit_swift_borrowing_method_open, swift_type,
};
use super::super::codec::{
    emit_swift_wire_read, emit_swift_wire_write, swift_wire_write_can_throw,
};
use super::{
    swift_c_scalar_type, swift_c_zero, swift_direct_async_sig, swift_from_c_scalar,
    swift_from_c_scalar_throws, swift_to_c_scalar,
};

pub(super) fn emit_swift_direct_client_method(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let c_fn = mod_c_fn_name(&m.name, &method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    if method.is_async {
        let ok_ty = swift_type(&method.return_type);
        let mname_camel = swift_ident(&to_camel_case(&method.name));
        writeln!(out, "    public {} {{", swift_direct_async_sig(method, false));
        let mut base_args = Vec::new();
        if !m.stateless {
            writeln!(out, "        guard let _h = self.handle else {{ completion(.failure(.status(ModStatus.nullHandle.rawValue))); return }}");
            base_args.push("_h".to_owned());
        }
        base_args.push("requestId".to_owned());
        let invoke_throws = method
            .params
            .iter()
            .any(|p| swift_param_encode_throws(&p.ty, spec));
        writeln!(out, "        let _tramp: @convention(c) (UnsafeMutableRawPointer?, UInt64, Int32, UnsafePointer<UInt8>?, Int) -> Void = {{ ctx, _, st, ptr, len in");
        writeln!(out, "            guard let ctx, let b = DirectAsyncBox<{ok_ty}>.takeFromRaw(ctx) else {{ return }}");
        writeln!(out, "            if len < 0 || (len > 0 && ptr == nil) {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
        writeln!(out, "            let _bytes: [UInt8] = (len > 0 && ptr != nil) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []");
        if ret.err == DirectErrKind::String {
            writeln!(out, "            if st < 0 {{ if !_bytes.isEmpty && Utf8.isValid(_bytes) {{ b.resolve(.failure(.remote(String(decoding: _bytes, as: UTF8.self)))) }} else {{ b.resolve(.failure(.status(st))) }}; return }}");
        } else {
            writeln!(out, "            if st < 0 {{ b.resolve(.failure(.status(st))); return }}");
        }
        if ret.is_option_ok() {
            writeln!(out, "            if st == ModStatus.okNone.rawValue {{");
            writeln!(out, "                if len != 0 {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
            writeln!(out, "                b.resolve(.success(nil))");
            writeln!(out, "                return");
            writeln!(out, "            }}");
        }
        writeln!(out, "            guard st == ModStatus.ok.rawValue else {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
        match &ret.ok {
            DirectOkKind::Void => {
                writeln!(out, "            guard len == 0 else {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
                writeln!(out, "            b.resolve(.success(()))");
            }
            DirectOkKind::Str | DirectOkKind::OptStr => {
                writeln!(out, "            guard Utf8.isValid(_bytes) else {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))); return }}");
                writeln!(out, "            b.resolve(.success(String(decoding: _bytes, as: UTF8.self)))");
            }
            DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "            b.resolve(.success(_bytes))"),
            DirectOkKind::Scalar(ty)
            | DirectOkKind::WireEncoded(ty)
            | DirectOkKind::OptPod { inner: ty, .. }
            | DirectOkKind::OptWireEncoded(ty) => {
                writeln!(out, "            do {{");
                writeln!(out, "                var _r = WireReader(_bytes)");
                writeln!(out, "                let _v: {}", swift_type(ty));
                emit_swift_wire_read(out, "                ", "_r", "_v", ty, spec, 0);
                writeln!(out, "                try _r.requireEnd()");
                writeln!(out, "                b.resolve(.success(_v))");
                writeln!(out, "            }} catch {{ b.resolve(.failure(.status(ModStatus.codec.rawValue))) }}");
            }
        }
        writeln!(out, "        }}");
        if invoke_throws {
            writeln!(out, "        do {{");
        }
        let ii = if invoke_throws { "            " } else { "        " };
        emit_swift_direct_invoke(
            out,
            ii,
            &method.params,
            base_args,
            spec,
            invoke_throws,
            false,
            false,
            |out, indent, mut call_args| {
                writeln!(out, "{indent}let _box = DirectAsyncBox<{ok_ty}>(completion)");
                writeln!(out, "{indent}let _rawCtx = _box.retainRaw()");
                call_args.push("_tramp".to_owned());
                call_args.push("_rawCtx".to_owned());
                writeln!(out, "{indent}let _st = {c_fn}({})", call_args.join(", "));
                writeln!(out, "{indent}_box.finishStart(rawCtx: _rawCtx, status: _st)");
            },
        );
        if invoke_throws {
            writeln!(out, "        }} catch {{ completion(.failure(.codec(\"direct async argument encode failed\"))) }}");
        }
        writeln!(out, "    }}");
        writeln!(out, "    public func {mname_camel}Cancel(requestId: UInt64) {{");
        if m.stateless {
            writeln!(out, "        {c_fn}_cancel(requestId)");
        } else {
            writeln!(out, "        if let _h = self.handle {{ {c_fn}_cancel(_h, requestId) }}");
        }
        writeln!(out, "    }}");
        return;
    }

    let mname = swift_ident(&to_camel_case(&method.name));
    let ret_ty = swift_type(&method.return_type);
    emit_swift_borrowing_method_open(
        out,
        &SwiftMethodHeader {
            is_mutating: false,
            name: &mname,
            params: &method.params,
            unlabeled: false,
            is_async: false,
            throws: true,
            return_type: Some(&ret_ty),
        },
        true,
    );
    let mut base_args = Vec::new();
    if !m.stateless {
        writeln!(out, "        guard let _h = self.handle else {{ throw DirectError.status(ModStatus.nullHandle.rawValue) }}");
        base_args.push("_h".to_owned());
    }
    if !ret.returns_status_i32() {
        let ret_decode_throws = match &ret.ok {
            DirectOkKind::Scalar(ty) => swift_from_c_scalar_throws(ty),
            DirectOkKind::OptPod { .. } => true,
            _ => false,
        };
        emit_swift_direct_invoke(
            out,
            "        ",
            &method.params,
            base_args,
            spec,
            true,
            ret_decode_throws,
            !matches!(ret.ok, DirectOkKind::Void),
            |out, indent, call_args| {
                match &ret.ok {
                    DirectOkKind::Void => writeln!(out, "{indent}{c_fn}({})", call_args.join(", ")),
                    DirectOkKind::Scalar(ty) => {
                        writeln!(out, "{indent}let _raw = {c_fn}({})", call_args.join(", "));
                        writeln!(out, "{indent}return {}", swift_from_c_scalar("_raw", ty));
                    }
                    DirectOkKind::OptPod { inner, .. } => {
                        writeln!(out, "{indent}let _raw = {c_fn}({})", call_args.join(", "));
                        writeln!(out, "{indent}guard _raw.is_some <= 1 else {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
                        writeln!(out, "{indent}if _raw.is_some == 0 {{ return nil }}");
                        writeln!(out, "{indent}return {}", swift_from_c_scalar("_raw.value", inner));
                    }
                    _ => {}
                }
            },
        );
        writeln!(out, "    }}");
        return;
    }

    if let Some(pod) = ret.sync_out_pod() {
        writeln!(out, "        var _outRaw: {} = {}", swift_c_scalar_type(pod, spec), swift_c_zero(pod));
    }
    let uses_ok = ret.uses_sync_ok_sink();
    let uses_err = ret.uses_sync_err_sink();
    let invoke_throws = method
        .params
        .iter()
        .any(|p| swift_param_encode_throws(&p.ty, spec));
    let try_kw = if invoke_throws { "try " } else { "" };

    let emit_call = |out: &mut CodeWriter, indent: &str| {
        emit_swift_direct_invoke(out, indent, &method.params, base_args, spec, invoke_throws, false, true, |out, ind, mut call_args| {
            if ret.sync_out_pod().is_some() { call_args.push("&_outRaw".to_owned()); }
            if uses_ok { call_args.push("_okCb".to_owned()); call_args.push("_okCtx".to_owned()); }
            if uses_err { call_args.push("_errCb".to_owned()); call_args.push("_errCtx".to_owned()); }
            writeln!(out, "{ind}return {c_fn}({})", call_args.join(", "));
        });
    };

    if let DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) = &ret.ok {
        writeln!(out, "        return try withDirectBufferedBytes(prefix: nil, {{ _okCb, _okCtx in");
        if uses_err {
            writeln!(out, "            {try_kw}withDirectStringBytes {{ _errCb, _errCtx in");
            emit_call(out, "                ");
            writeln!(out, "            }}");
        } else {
            emit_call(out, "            ");
        }
        writeln!(out, "        }}, finish: {{ _rawRes, _okSink, _okBuf in");
        writeln!(out, "            {}", if uses_err { "let (_st, _errSink, _errMsg, _errBadUtf8) = _rawRes" } else { "let _st = _rawRes" });
        writeln!(out, "            if _okSink.violated {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
        if uses_err {
            writeln!(out, "            if _errSink.violated {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
            writeln!(out, "            if _st < 0 {{ if _errSink.called {{ if _errBadUtf8 {{ throw DirectError.codec(\"direct FFI sink returned invalid UTF-8\") }}; throw DirectError.remote(_errMsg) }}; throw DirectError.status(_st) }}");
        } else {
            writeln!(out, "            if _st < 0 {{ throw DirectError.status(_st) }}");
        }
        if ret.is_option_ok() {
            writeln!(out, "            if _st == ModStatus.okNone.rawValue {{ if _okSink.called {{ throw DirectError.status(ModStatus.codec.rawValue) }}; return nil }}");
        }
        writeln!(out, "            guard _st == ModStatus.ok.rawValue, _okSink.called else {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
        writeln!(out, "            var _r = WireReader(unsafeBuffer: _okBuf); let _val: {}", swift_type(ty));
        emit_swift_wire_read(out, "            ", "_r", "_val", ty, spec, 0);
        writeln!(out, "            try _r.requireEnd(); return _val");
        writeln!(out, "        }})");
        writeln!(out, "    }}");
        return;
    }

    let ok_is_str = matches!(&ret.ok, DirectOkKind::Str | DirectOkKind::OptStr);
    let helper = if ok_is_str { "withDirectStringBytes" } else { "withDirectOwnedBytes" };
    if uses_ok && uses_err {
        let ok_bind = if ok_is_str { "(_rawRes, _okSink, _okStr, _okBadUtf8)" } else { "(_rawRes, _okSink, _okBytes)" };
        writeln!(out, "        let {ok_bind} = {try_kw}{helper} {{ _okCb, _okCtx in");
        writeln!(out, "            {try_kw}withDirectStringBytes {{ _errCb, _errCtx in");
        emit_call(out, "                ");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "        let (_st, _errSink, _errMsg, _errBadUtf8) = _rawRes");
    } else if uses_ok {
        let ok_bind = if ok_is_str { "(_st, _okSink, _okStr, _okBadUtf8)" } else { "(_st, _okSink, _okBytes)" };
        writeln!(out, "        let {ok_bind} = {try_kw}{helper} {{ _okCb, _okCtx in");
        emit_call(out, "            ");
        writeln!(out, "        }}");
    } else if uses_err {
        writeln!(out, "        let (_st, _errSink, _errMsg, _errBadUtf8) = {try_kw}withDirectStringBytes {{ _errCb, _errCtx in");
        emit_call(out, "            ");
        writeln!(out, "        }}");
    } else {
        writeln!(out, "        let _st: Int32 = {try_kw}{{ () {}-> Int32 in", if invoke_throws { "throws " } else { "" });
        emit_call(out, "            ");
        writeln!(out, "        }}()");
    }
    if uses_ok { writeln!(out, "        if _okSink.violated {{ throw DirectError.status(ModStatus.codec.rawValue) }}"); }
    if uses_err {
        writeln!(out, "        if _errSink.violated {{ throw DirectError.status(ModStatus.codec.rawValue) }}");
        writeln!(out, "        if _st < 0 {{ if _errSink.called {{ if _errBadUtf8 {{ throw DirectError.codec(\"direct FFI sink returned invalid UTF-8\") }}; throw DirectError.remote(_errMsg) }}; throw DirectError.status(_st) }}");
    } else {
        writeln!(out, "        if _st < 0 {{ throw DirectError.status(_st) }}");
    }
    if ret.is_option_ok() {
        writeln!(out, "        if _st == ModStatus.okNone.rawValue {{ {}return nil }}", if uses_ok { "if _okSink.called { throw DirectError.status(ModStatus.codec.rawValue) }; " } else { "" });
    }
    writeln!(out, "        guard _st == ModStatus.ok.rawValue{} else {{ throw DirectError.status(ModStatus.codec.rawValue) }}", if uses_ok { ", _okSink.called" } else { "" });
    match &ret.ok {
        DirectOkKind::Void | DirectOkKind::WireEncoded(_) | DirectOkKind::OptWireEncoded(_) => {}
        DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => writeln!(out, "        return {}", swift_from_c_scalar("_outRaw", ty)),
        DirectOkKind::Str | DirectOkKind::OptStr => writeln!(out, "        if _okBadUtf8 {{ throw DirectError.codec(\"direct FFI sink returned invalid UTF-8\") }}; return _okStr"),
        DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "        return _okBytes"),
    }
    writeln!(out, "    }}");
}

pub(crate) fn swift_param_encode_throws(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => matches!(ty, HybridType::Struct(_) | HybridType::Handle(_)),
        DirectParamKind::OptPod { inner, .. } => matches!(inner, HybridType::Struct(_)),
        DirectParamKind::WireEncoded => swift_wire_write_can_throw(ty),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_direct_invoke(
    out: &mut CodeWriter,
    indent: &str,
    params: &[crate::schema::hybrid::HybridParamSpec],
    mut args: Vec<String>,
    spec: &HybridFileSpec,
    can_throw: bool,
    body_throws: bool,
    returns_value: bool,
    emit_call: impl FnOnce(&mut CodeWriter, &str, Vec<String>),
) {
    let mut closes = Vec::new();
    let mut cur_indent = indent.to_owned();
    let ret_kw = if returns_value { "return " } else { "" };
    for (idx, p) in params.iter().enumerate() {
        let pn = swift_ident(&p.name);
        let prior_scalar_throws = params[..idx].iter().any(|q| {
            matches!(classify_direct_param(&q.ty, spec), DirectParamKind::Scalar)
                && swift_param_encode_throws(&q.ty, spec)
        });
        let inner_throws = (can_throw
            && (prior_scalar_throws
                || params[idx + 1..]
                    .iter()
                    .any(|q| swift_param_encode_throws(&q.ty, spec))))
            || body_throws;
        let try_kw = if inner_throws { "try " } else { "" };
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => {
                args.push(swift_to_c_scalar(&pn, &p.ty));
            }
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(out, "{cur_indent}var _opt{idx} = NvHybridOpt{suffix}()");
                writeln!(out, "{cur_indent}if let _v{idx} = {pn} {{ _opt{idx}.is_some = 1; _opt{idx}.value = {} }}", swift_to_c_scalar(&format!("_v{idx}"), &inner));
                args.push(format!("_opt{idx}"));
            }
            DirectParamKind::Str => {
                writeln!(out, "{cur_indent}var _s{idx} = {pn}");
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}_s{idx}.withUTF8 {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_b{idx}.isEmpty ? nil : _b{idx}.baseAddress"));
                args.push(format!("_b{idx}.count"));
            }
            DirectParamKind::Bytes => {
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}{pn}.withWireByteBuffer {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_b{idx}.isEmpty ? nil : _b{idx}.baseAddress"));
                args.push(format!("_b{idx}.count"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "{cur_indent}let _is{idx}: UInt8 = {pn} == nil ? 0 : 1");
                writeln!(out, "{cur_indent}var _s{idx} = {pn} ?? \"\"");
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}_s{idx}.withUTF8 {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_is{idx}"));
                args.push(format!("(_is{idx} != 0 && !_b{idx}.isEmpty) ? _b{idx}.baseAddress : nil"));
                args.push(format!("_is{idx} != 0 ? _b{idx}.count : 0"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "{cur_indent}let _is{idx}: UInt8 = {pn} == nil ? 0 : 1");
                writeln!(out, "{cur_indent}let _arr{idx}: [UInt8] = {pn} ?? []");
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}_arr{idx}.withUnsafeBufferPointer {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_is{idx}"));
                args.push(format!("(_is{idx} != 0 && !_b{idx}.isEmpty) ? _b{idx}.baseAddress : nil"));
                args.push(format!("_is{idx} != 0 ? _b{idx}.count : 0"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "{cur_indent}var _w{idx} = WireWriter()");
                emit_swift_wire_write(out, &cur_indent, &format!("_w{idx}"), &pn, &p.ty, spec, 0);
                writeln!(out, "{cur_indent}{ret_kw}{try_kw}_w{idx}.bytes.withUnsafeBufferPointer {{ _b{idx} in");
                cur_indent.push_str("    ");
                closes.push(cur_indent.len() - 4);
                args.push(format!("_b{idx}.isEmpty ? nil : _b{idx}.baseAddress"));
                args.push(format!("_b{idx}.count"));
            }
        }
    }
    emit_call(out, &cur_indent, args);
    for col in closes.into_iter().rev() {
        writeln!(out, "{}}}", " ".repeat(col));
    }
}
