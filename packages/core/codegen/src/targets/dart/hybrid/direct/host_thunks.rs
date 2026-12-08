//! Dart (`dart:ffi`) Direct-First `impl = "host"` per-method thunk emitters
//! (split from `direct_host.rs` to keep every emitter module focused and <= 650 lines).

use crate::naming::{dart_ident, to_camel_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridType};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
};
use crate::writer::CodeWriter;

use super::codec::{
    dart_direct_c_scalar_dart, dart_direct_c_scalar_native, emit_dart_wire_read,
    emit_dart_wire_write,
};
use std::collections::BTreeSet;

use super::host::async_request_id_param;
use super::super::pod_abi::pod_opt_struct_name;
use super::super::type_helpers::dart_type;

pub(crate) fn emit_dart_host_thunk(
    out: &mut CodeWriter,
    idx: usize,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    let ret = DirectReturnSpec::classify(method, spec);
    let mname = dart_ident(&to_camel_case(&method.name));
    let mut params = vec![
        "ffi.Pointer<ffi.Void> _ctx".to_owned(),
        "NvSurfaceToken _surf".to_owned(),
    ];
    if method.is_async {
        params.push("int _reqId".to_owned());
    }
    for (pidx, p) in method.params.iter().enumerate() {
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => {
                params.push(format!("{} _p{pidx}", dart_direct_c_scalar_dart(&p.ty, spec)));
            }
            DirectParamKind::OptPod { suffix, .. } => {
                let opt_ty = pod_opt_struct_name(&suffix, used_opt_pods);
                params.push(format!("{opt_ty} _p{pidx}"));
            }
            DirectParamKind::Str | DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
                params.push(format!("ffi.Pointer<ffi.Uint8> _p{pidx}Ptr"));
                params.push(format!("int _p{pidx}Len"));
            }
            DirectParamKind::OptStr | DirectParamKind::OptBytes => {
                params.push(format!("int _p{pidx}IsSome"));
                params.push(format!("ffi.Pointer<ffi.Uint8> _p{pidx}Ptr"));
                params.push(format!("int _p{pidx}Len"));
            }
        }
    }
    if method.is_async {
        params.push("ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>> _onDone".to_owned());
        params.push("ffi.Pointer<ffi.Void> _doneCtx".to_owned());
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            params.push(format!(
                "ffi.Pointer<{}> _outOk",
                dart_direct_c_scalar_native(pod, spec)
            ));
        }
        if ret.uses_sync_ok_sink() {
            params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>> _onOk".to_owned());
            params.push("ffi.Pointer<ffi.Void> _okCtx".to_owned());
        }
        if ret.uses_sync_err_sink() {
            params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>> _onErr".to_owned());
            params.push("ffi.Pointer<ffi.Void> _errCtx".to_owned());
        }
    }

    writeln!(out, "  int _thunk{idx}({}) {{", params.join(", "));
    writeln!(out, "    if (_closed) return ModStatus.nullHandle.code;");
    writeln!(out, "    try {{");
    if method.is_async {
        writeln!(out, "      if (_onDone == ffi.nullptr) return ModStatus.invalidArg.code;");
    }
    let mut call_args = vec!["_surf".to_owned()];
    for (pidx, p) in method.params.iter().enumerate() {
        let local = format!("_arg{pidx}");
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => match &p.ty {
                HybridType::Bool => {
                    writeln!(out, "      if (_p{pidx} != 0 && _p{pidx} != 1) return ModStatus.invalidArg.code;");
                    writeln!(out, "      final {local} = _p{pidx} != 0;");
                }
                HybridType::Enum(e) => writeln!(out, "      final {local} = {e}.fromRaw(_p{pidx});"),
                HybridType::ModStatus => writeln!(out, "      final {local} = ModStatus.decodeCode(_p{pidx}).code;"),
                HybridType::Struct(_) => writeln!(out, "      final {local} = _p{pidx}.toDart();"),
                _ => writeln!(out, "      final {local} = _p{pidx};"),
            },
            DirectParamKind::OptPod { inner, .. } => {
                writeln!(out, "      if (_p{pidx}.isSome != 0 && _p{pidx}.isSome != 1) return ModStatus.invalidArg.code;");
                if inner == HybridType::Bool {
                    writeln!(out, "      if (_p{pidx}.isSome != 0 && _p{pidx}.value != 0 && _p{pidx}.value != 1) return ModStatus.invalidArg.code;");
                }
                let val_expr = match &inner {
                    HybridType::Bool => format!("_p{pidx}.value != 0"),
                    HybridType::Enum(e) => format!("{e}.fromRaw(_p{pidx}.value)"),
                    HybridType::ModStatus => format!("ModStatus.decodeCode(_p{pidx}.value).code"),
                    HybridType::Struct(_) => format!("_p{pidx}.value.toDart()"),
                    _ => format!("_p{pidx}.value"),
                };
                writeln!(out, "      final {local} = _p{pidx}.isSome == 0 ? null : {val_expr};");
            }
            DirectParamKind::Str => {
                writeln!(out, "      final {local} = directTryReadBorrowedUtf8(_p{pidx}Ptr, _p{pidx}Len);");
                writeln!(out, "      if ({local} == null) return ModStatus.invalidArg.code;");
            }
            DirectParamKind::Bytes => {
                writeln!(out, "      final {local} = directTryReadBorrowedBytes(_p{pidx}Ptr, _p{pidx}Len);");
                writeln!(out, "      if ({local} == null) return ModStatus.invalidArg.code;");
            }
            DirectParamKind::OptStr => {
                writeln!(out, "      if (_p{pidx}IsSome != 0 && _p{pidx}IsSome != 1) return ModStatus.invalidArg.code;");
                writeln!(out, "      final String? {local};");
                writeln!(out, "      if (_p{pidx}IsSome == 0) {{");
                writeln!(out, "        {local} = null;");
                writeln!(out, "      }} else {{");
                writeln!(out, "        final _s = directTryReadBorrowedUtf8(_p{pidx}Ptr, _p{pidx}Len);");
                writeln!(out, "        if (_s == null) return ModStatus.invalidArg.code;");
                writeln!(out, "        {local} = _s;");
                writeln!(out, "      }}");
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "      if (_p{pidx}IsSome != 0 && _p{pidx}IsSome != 1) return ModStatus.invalidArg.code;");
                writeln!(out, "      final Uint8List? {local};");
                writeln!(out, "      if (_p{pidx}IsSome == 0) {{");
                writeln!(out, "        {local} = null;");
                writeln!(out, "      }} else {{");
                writeln!(out, "        final _b = directTryReadBorrowedBytes(_p{pidx}Ptr, _p{pidx}Len);");
                writeln!(out, "        if (_b == null) return ModStatus.invalidArg.code;");
                writeln!(out, "        {local} = _b;");
                writeln!(out, "      }}");
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "      final _raw{pidx} = directTryReadBorrowedBytes(_p{pidx}Ptr, _p{pidx}Len);");
                writeln!(out, "      if (_raw{pidx} == null) return ModStatus.invalidArg.code;");
                writeln!(out, "      final _r{pidx} = WireReader(_raw{pidx});");
                writeln!(out, "      late final {} {local};", dart_type(&p.ty));
                emit_dart_wire_read(out, "      ", &format!("_r{pidx}"), &local, &p.ty, spec);
                writeln!(out, "      _r{pidx}.requireEnd();");
            }
        }
        call_args.push(local);
    }

    if method.is_async {
        emit_dart_host_async_body(out, method, &mname, &call_args, &ret, spec);
    } else {
        emit_dart_host_sync_body(out, &mname, &call_args, &ret, spec);
    }

    writeln!(out, "    }} on DirectException catch (e) {{");
    if ret.uses_sync_err_sink() {
        writeln!(out, "      if (_onErr != ffi.nullptr && e.message.isNotEmpty) {{");
        writeln!(out, "        try {{");
        writeln!(out, "          HybridArena.using<void>((_a) {{");
        writeln!(out, "            final _s = _a.strSlice(e.message);");
        writeln!(out, "            _onErr.asFunction<NvBytesSinkDart>()(_errCtx, _s.ptr, _s.len);");
        writeln!(out, "          }});");
        writeln!(out, "        }} on Object catch (_) {{}}");
        writeln!(out, "      }}");
    }
    writeln!(out, "      return e.statusCode < 0 ? e.statusCode : ModStatus.codec.code;");
    writeln!(out, "    }} on ArgumentError catch (_) {{");
    writeln!(out, "      return ModStatus.invalidArg.code;");
    writeln!(out, "    }} on WireCodecException catch (_) {{");
    writeln!(out, "      return ModStatus.invalidArg.code;");
    writeln!(out, "    }} on Object catch (_) {{");
    writeln!(out, "      return ModStatus.internalError.code;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);
}

fn emit_dart_host_sync_body(
    out: &mut CodeWriter,
    mname: &str,
    call_args: &[String],
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) {
    let call = format!("_impl.{mname}({})", call_args.join(", "));
    match &ret.ok {
        DirectOkKind::Void => {
            writeln!(out, "      {call};");
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::Scalar(ty) => {
            writeln!(out, "      if (_outOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            emit_dart_out_ptr_write(out, "      ", "_outOk", "_res", ty);
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::OptPod { inner, .. } => {
            writeln!(out, "      if (_outOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      if (_res == null) return ModStatus.okNone.code;");
            emit_dart_out_ptr_write(out, "      ", "_outOk", "_res", inner);
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::Str => {
            writeln!(out, "      if (_onOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      HybridArena.using<void>((_a) {{");
            writeln!(out, "        final _s = _a.strSlice(_res);");
            writeln!(out, "        _onOk.asFunction<NvBytesSinkDart>()(_okCtx, _s.ptr, _s.len);");
            writeln!(out, "      }});");
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::Bytes => {
            writeln!(out, "      if (_onOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      HybridArena.using<void>((_a) {{");
            writeln!(out, "        final _b = _a.bufferSlice(_res);");
            writeln!(out, "        _onOk.asFunction<NvBytesSinkDart>()(_okCtx, _b.ptr, _b.len);");
            writeln!(out, "      }});");
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::OptStr => {
            writeln!(out, "      if (_onOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      if (_res == null) return ModStatus.okNone.code;");
            writeln!(out, "      HybridArena.using<void>((_a) {{");
            writeln!(out, "        final _s = _a.strSlice(_res);");
            writeln!(out, "        _onOk.asFunction<NvBytesSinkDart>()(_okCtx, _s.ptr, _s.len);");
            writeln!(out, "      }});");
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::OptBytes => {
            writeln!(out, "      if (_onOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      if (_res == null) return ModStatus.okNone.code;");
            writeln!(out, "      HybridArena.using<void>((_a) {{");
            writeln!(out, "        final _b = _a.bufferSlice(_res);");
            writeln!(out, "        _onOk.asFunction<NvBytesSinkDart>()(_okCtx, _b.ptr, _b.len);");
            writeln!(out, "      }});");
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::WireEncoded(ty) => {
            writeln!(out, "      if (_onOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      final _w = WireWriter();");
            emit_dart_wire_write(out, "      ", "_w", "_res", ty, spec);
            writeln!(out, "      HybridArena.using<void>((_a) {{");
            writeln!(out, "        final _b = _a.bufferSlice(_w.toBytes());");
            writeln!(out, "        _onOk.asFunction<NvBytesSinkDart>()(_okCtx, _b.ptr, _b.len);");
            writeln!(out, "      }});");
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::OptWireEncoded(ty) => {
            writeln!(out, "      if (_onOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      if (_res == null) return ModStatus.okNone.code;");
            writeln!(out, "      final _w = WireWriter();");
            emit_dart_wire_write(out, "      ", "_w", "_res", ty, spec);
            writeln!(out, "      HybridArena.using<void>((_a) {{");
            writeln!(out, "        final _b = _a.bufferSlice(_w.toBytes());");
            writeln!(out, "        _onOk.asFunction<NvBytesSinkDart>()(_okCtx, _b.ptr, _b.len);");
            writeln!(out, "      }});");
            writeln!(out, "      return ModStatus.ok.code;");
        }
    }
}

fn emit_dart_host_async_body(
    out: &mut CodeWriter,
    method: &HybridMethodSpec,
    mname: &str,
    call_args: &[String],
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) {
    let req_param = async_request_id_param(method);
    let mut all_args = call_args.to_vec();
    all_args.push(format!("{req_param}: _reqId"));
    let call = format!("_impl.{mname}({})", all_args.join(", "));
    writeln!(out, "      final _doneFn = _onDone.asFunction<NvAsyncBytesDoneDart>();");
    writeln!(out, "      var _settled = false;");
    writeln!(out, "      _inFlight[_reqId] = (bool _notifyNative) {{");
    writeln!(out, "        if (_settled) return;");
    writeln!(out, "        _settled = true;");
    writeln!(out, "        try {{ _impl.cancel(_reqId); }} on Object catch (_) {{}}");
    writeln!(out, "        if (_notifyNative) {{");
    writeln!(out, "          try {{ _doneFn(_doneCtx, _reqId, ModStatus.cancelled.code, ffi.nullptr, 0); }} on Object catch (_) {{}}");
    writeln!(out, "        }}");
    writeln!(out, "      }};");
    writeln!(out, "      try {{");
    writeln!(out, "        {call}.then((_res) {{");
    writeln!(out, "          _inFlight.remove(_reqId);");
    writeln!(out, "          if (_closed || _settled) return;");
    writeln!(out, "          _settled = true;");
    writeln!(out, "          try {{");
    match &ret.ok {
        DirectOkKind::Void => {
            writeln!(out, "            _doneFn(_doneCtx, _reqId, ModStatus.ok.code, ffi.nullptr, 0);");
        }
        DirectOkKind::Str | DirectOkKind::Bytes => {
            let slice_call = if matches!(ret.ok, DirectOkKind::Str) { "strSlice" } else { "bufferSlice" };
            writeln!(out, "            HybridArena.using<void>((_a) {{ final _s = _a.{slice_call}(_res); _doneFn(_doneCtx, _reqId, ModStatus.ok.code, _s.ptr, _s.len); }});");
        }
        DirectOkKind::OptStr | DirectOkKind::OptBytes => {
            let slice_call = if matches!(ret.ok, DirectOkKind::OptStr) { "strSlice" } else { "bufferSlice" };
            writeln!(out, "            if (_res == null) {{ _doneFn(_doneCtx, _reqId, ModStatus.okNone.code, ffi.nullptr, 0); }} else {{ HybridArena.using<void>((_a) {{ final _s = _a.{slice_call}(_res); _doneFn(_doneCtx, _reqId, ModStatus.ok.code, _s.ptr, _s.len); }}); }}");
        }
        DirectOkKind::Scalar(ty) | DirectOkKind::WireEncoded(ty) => {
            writeln!(out, "            final _w = WireWriter();");
            emit_dart_wire_write(out, "            ", "_w", "_res", ty, spec);
            writeln!(out, "            HybridArena.using<void>((_a) {{ final _b = _a.bufferSlice(_w.toBytes()); _doneFn(_doneCtx, _reqId, ModStatus.ok.code, _b.ptr, _b.len); }});");
        }
        DirectOkKind::OptPod { inner: ty, .. } | DirectOkKind::OptWireEncoded(ty) => {
            writeln!(out, "            if (_res == null) {{");
            writeln!(out, "              _doneFn(_doneCtx, _reqId, ModStatus.okNone.code, ffi.nullptr, 0);");
            writeln!(out, "            }} else {{");
            writeln!(out, "              final _w = WireWriter();");
            emit_dart_wire_write(out, "              ", "_w", "_res", ty, spec);
            writeln!(out, "              HybridArena.using<void>((_a) {{ final _b = _a.bufferSlice(_w.toBytes()); _doneFn(_doneCtx, _reqId, ModStatus.ok.code, _b.ptr, _b.len); }});");
            writeln!(out, "            }}");
        }
    }
    writeln!(out, "          }} on Object catch (_) {{ _doneFn(_doneCtx, _reqId, ModStatus.codec.code, ffi.nullptr, 0); }}");
    writeln!(out, "        }}, onError: (Object _err) {{");
    writeln!(out, "          _inFlight.remove(_reqId);");
    writeln!(out, "          if (_closed || _settled) return;");
    writeln!(out, "          _settled = true;");
    writeln!(out, "          if (_err is DirectException) {{");
    writeln!(out, "            final _code = _err.statusCode < 0 ? _err.statusCode : ModStatus.codec.code;");
    if ret.err == DirectErrKind::String {
        writeln!(out, "            try {{ HybridArena.using<void>((_a) {{ final _s = _a.strSlice(_err.message); _doneFn(_doneCtx, _reqId, _code, _s.ptr, _s.len); }}); }} on Object catch (_) {{ _doneFn(_doneCtx, _reqId, _code, ffi.nullptr, 0); }}");
    } else {
        writeln!(out, "            _doneFn(_doneCtx, _reqId, _code, ffi.nullptr, 0);");
    }
    writeln!(out, "          }} else if (_err is ArgumentError || _err is WireCodecException) {{");
    writeln!(out, "            _doneFn(_doneCtx, _reqId, ModStatus.invalidArg.code, ffi.nullptr, 0);");
    writeln!(out, "          }} else {{");
    writeln!(out, "            _doneFn(_doneCtx, _reqId, ModStatus.internalError.code, ffi.nullptr, 0);");
    writeln!(out, "          }}");
    writeln!(out, "        }});");
    writeln!(out, "      }} on Object {{");
    writeln!(out, "        _inFlight.remove(_reqId);");
    writeln!(out, "        rethrow;");
    writeln!(out, "      }}");
    writeln!(out, "      return ModStatus.ok.code;");
}

fn emit_dart_out_ptr_write(
    out: &mut CodeWriter,
    indent: &str,
    ptr: &str,
    val: &str,
    ty: &HybridType,
) {
    match ty {
        HybridType::Bool => writeln!(out, "{indent}{ptr}.value = {val} ? 1 : 0;"),
        HybridType::Enum(_) => writeln!(out, "{indent}{ptr}.value = {val}.rawValue;"),
        HybridType::Struct(_) => writeln!(out, "{indent}{val}._writeAbi({ptr}.ref);"),
        _ => writeln!(out, "{indent}{ptr}.value = {val};"),
    }
}
