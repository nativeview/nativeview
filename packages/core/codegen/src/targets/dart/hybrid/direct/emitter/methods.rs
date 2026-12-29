//! Direct `dart:ffi` client sync and async method emitters for `<Pascal>DirectClient`
//! (`impl = "rust"`).

use std::collections::BTreeSet;

use crate::naming::{dart_ident, to_camel_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
};
use crate::writer::CodeWriter;

use super::super::super::type_helpers::{
    dart_direct_method_sig, dart_param_type, dart_read_ptr_expr, dart_type,
};
use super::super::codec::{
    dart_direct_c_scalar_native, emit_dart_direct_call_params, emit_dart_scalar_return,
    emit_dart_wire_read,
};

pub(super) fn emit_dart_direct_async_method(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    idx: usize,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    let ret = DirectReturnSpec::classify(method, spec);
    let ok_ty = match &method.return_type {
        HybridType::Result { ok, .. } => dart_type(ok),
        other => dart_type(other),
    };
    let needs_arena = method.params.iter().any(|p| {
        !matches!(
            classify_direct_param(&p.ty, spec),
            DirectParamKind::Scalar | DirectParamKind::OptPod { .. }
        )
    });

    let tok = if method.params.iter().any(|p| dart_ident(&p.name) == "cancelToken") {
        "nvCancelToken"
    } else {
        "cancelToken"
    };
    let cancel_name = dart_ident(&format!("{}Cancel", to_camel_case(&method.name)));
    let mname = dart_ident(&to_camel_case(&method.name));
    let mut sig_params: Vec<String> = method
        .params
        .iter()
        .map(|p| format!("{} {}", dart_param_type(&p.ty), dart_ident(&p.name)))
        .collect();
    sig_params.push(format!("{{NvCancelToken? {tok}}}"));

    writeln!(out, "  @override");
    writeln!(out, "  Future<{ok_ty}> {mname}({}) {{", sig_params.join(", "));
    if !m.stateless {
        writeln!(
            out,
            "    if (_handle == ffi.nullptr) return Future<{ok_ty}>.error(const DirectException(-10, 'client disposed'));"
        );
    }
    writeln!(out, "    final _nvReqId = _nextRequestId++;");
    writeln!(out, "    return _asyncBridge.call<{ok_ty}>(");
    writeln!(out, "      _nvReqId,");
    writeln!(out, "      (_nvOnDone, _nvDoneCtx) {{");
    let indent = if needs_arena {
        writeln!(out, "        return HybridArena.using<int>((_nvArena) {{");
        "          "
    } else {
        "        "
    };
    let mut args = Vec::new();
    if !m.stateless {
        args.push("_handle".to_owned());
    }
    args.push("_nvReqId".to_owned());
    emit_dart_direct_call_params(out, indent, method, spec, &mut args, used_opt_pods);
    args.push("_nvOnDone".to_owned());
    args.push("_nvDoneCtx".to_owned());
    writeln!(out, "{indent}return _nvFn{idx}({});", args.join(", "));
    if needs_arena {
        writeln!(out, "        }});");
    }
    writeln!(out, "      }},");
    writeln!(out, "      (_nvSt, _nvBytes) {{");
    writeln!(out, "        if (_nvSt < 0) {{");
    if ret.err == DirectErrKind::String {
        writeln!(out, "          final _nvMsg = _nvBytes.isNotEmpty && isValidUtf8(_nvBytes) ? decodeUtf8PreserveBom(_nvBytes) : 'direct async error ($_nvSt)';");
        writeln!(out, "          throw DirectException(_nvSt, _nvMsg);");
    } else {
        writeln!(out, "          throw DirectException(_nvSt, 'direct async error ($_nvSt)');");
    }
    writeln!(out, "        }}");
    if ret.is_option_ok() {
        writeln!(out, "        if (_nvSt == ModStatus.okNone.code) {{");
        writeln!(out, "          if (_nvBytes.isNotEmpty) throw DirectException(ModStatus.codec.code, 'OkNone with non-empty payload');");
        writeln!(out, "          return null;");
        writeln!(out, "        }}");
    }
    writeln!(
        out,
        "        if (_nvSt != ModStatus.ok.code) throw DirectException(ModStatus.codec.code, 'unexpected direct async status ($_nvSt)');"
    );
    match &ret.ok {
        DirectOkKind::Void => {
            writeln!(out, "        if (_nvBytes.isNotEmpty) throw DirectException(ModStatus.codec.code, 'Void async reply has trailing bytes');");
        }
        DirectOkKind::Str | DirectOkKind::OptStr => {
            writeln!(out, "        if (_nvBytes.isNotEmpty && !isValidUtf8(_nvBytes)) throw DirectException(ModStatus.codec.code, 'invalid UTF-8');");
            writeln!(out, "        return _nvBytes.isEmpty ? '' : decodeUtf8PreserveBom(_nvBytes);");
        }
        DirectOkKind::Bytes | DirectOkKind::OptBytes => {
            writeln!(out, "        return _nvBytes;");
        }
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => {
            writeln!(out, "        final _nvR = WireReader(_nvBytes);");
            writeln!(out, "        late final {} _nvVal;", dart_type(ty));
            emit_dart_wire_read(out, "        ", "_nvR", "_nvVal", ty, spec);
            writeln!(out, "        _nvR.requireEnd();");
            writeln!(out, "        return _nvVal;");
        }
    }
    writeln!(out, "      }},");
    writeln!(out, "      cancelToken: {tok},");
    writeln!(out, "      onCancel: {cancel_name},");
    writeln!(out, "    );");
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(out, "  void {cancel_name}(int requestId) {{");
    if m.stateless {
        writeln!(out, "    _nvCancel{idx}(requestId);");
    } else {
        writeln!(out, "    if (_handle != ffi.nullptr) _nvCancel{idx}(_handle, requestId);");
    }
    writeln!(out, "  }}");
    writeln!(out);
}

pub(super) fn emit_dart_direct_sync_method(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    idx: usize,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    let ret = DirectReturnSpec::classify(method, spec);
    let ret_dart_ty = match &method.return_type {
        HybridType::Result { ok, .. } => dart_type(ok),
        other => dart_type(other),
    };
    let is_void = ret_dart_ty == "void";
    let needs_arena = ret.sync_out_pod().is_some()
        || method.params.iter().any(|p| {
            !matches!(
                classify_direct_param(&p.ty, spec),
                DirectParamKind::Scalar | DirectParamKind::OptPod { .. }
            )
        });

    writeln!(out, "  @override");
    writeln!(out, "  {} {{", dart_direct_method_sig(method));
    let indent = if needs_arena {
        if is_void {
            writeln!(out, "    HybridArena.using<void>((_nvArena) {{");
        } else {
            writeln!(out, "    return HybridArena.using<{ret_dart_ty}>((_nvArena) {{");
        }
        "      "
    } else {
        "    "
    };

    let mut args = Vec::new();
    if !m.stateless {
        writeln!(
            out,
            "{indent}if (_handle == ffi.nullptr) throw const DirectException(-10, 'client disposed');"
        );
        args.push("_handle".to_owned());
    }
    emit_dart_direct_call_params(out, indent, method, spec, &mut args, used_opt_pods);

    if !ret.returns_status_i32() {
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "{indent}_nvFn{idx}({});", args.join(", ")),
            DirectOkKind::Scalar(ty) => {
                writeln!(out, "{indent}final _raw = _nvFn{idx}({});", args.join(", "));
                emit_dart_scalar_return(out, indent, "_raw", ty);
            }
            DirectOkKind::OptPod { inner, .. } => {
                writeln!(out, "{indent}final _raw = _nvFn{idx}({});", args.join(", "));
                writeln!(out, "{indent}if (_raw.isSome == 0) return null;");
                writeln!(out, "{indent}if (_raw.isSome != 1) throw DirectException(ModStatus.codec.code, 'invalid option tag: ${{_raw.isSome}}');");
                emit_dart_scalar_return(out, indent, "_raw.value", inner);
            }
            _ => {}
        }
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            let native_ty = dart_direct_c_scalar_native(pod, spec);
            writeln!(out, "{indent}final _nvOutPtr = _nvArena.allocBytes(ffi.sizeOf<{native_ty}>()).cast<{native_ty}>();");
            args.push("_nvOutPtr".to_owned());
        }
        let has_sinks = ret.uses_sync_ok_sink() || ret.uses_sync_err_sink();
        let borrow_ok_sink = ret.uses_sync_ok_sink()
            && matches!(ret.ok, DirectOkKind::Str | DirectOkKind::OptStr | DirectOkKind::WireEncoded(_) | DirectOkKind::OptWireEncoded(_));
        if ret.uses_sync_ok_sink() {
            if borrow_ok_sink {
                writeln!(out, "{indent}Object? _nvOkDecodeErr; StackTrace? _nvOkDecodeSt;");
                match &ret.ok {
                    DirectOkKind::Str | DirectOkKind::OptStr => {
                        writeln!(out, "{indent}String? _nvOkVal;");
                        writeln!(out, "{indent}final _nvOkSink = DirectBytesSink((_nvView) {{");
                        writeln!(out, "{indent}  try {{ _nvOkVal = _nvView.isEmpty ? '' : (isValidUtf8(_nvView) ? decodeUtf8PreserveBom(_nvView) : throw const DirectException(-11, 'peer returned invalid UTF-8')); }}");
                        writeln!(out, "{indent}  on Object catch (e, st) {{ _nvOkDecodeErr = e; _nvOkDecodeSt = st; }}");
                        writeln!(out, "{indent}}});");
                    }
                    DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) => {
                        writeln!(out, "{indent}late final {} _nvOkVal;", dart_type(ty));
                        writeln!(out, "{indent}final _nvOkSink = DirectBytesSink((_nvView) {{");
                        writeln!(out, "{indent}  try {{ final _nvR = WireReader(_nvView, borrowed: true);");
                        emit_dart_wire_read(out, &format!("{indent}    "), "_nvR", "_nvOkVal", ty, spec);
                        writeln!(out, "{indent}    _nvR.requireEnd(); }} on Object catch (e, st) {{ _nvOkDecodeErr = e; _nvOkDecodeSt = st; }}");
                        writeln!(out, "{indent}}});");
                    }
                    _ => unreachable!(),
                }
            } else {
                writeln!(out, "{indent}final _nvOkSink = DirectBytesSink();");
            }
            args.extend(["_nvOkSink.nativeFunction".to_owned(), "_nvOkSink.context".to_owned()]);
        }
        if ret.uses_sync_err_sink() {
            writeln!(out, "{indent}final _nvErrSink = DirectBytesSink();");
            args.extend(["_nvErrSink.nativeFunction".to_owned(), "_nvErrSink.context".to_owned()]);
        }
        let inner_indent = if has_sinks { writeln!(out, "{indent}try {{"); format!("{indent}  ") } else { indent.to_owned() };
        writeln!(out, "{inner_indent}final _nvSt = _nvFn{idx}({});", args.join(", "));
        if ret.uses_sync_ok_sink() {
            writeln!(out, "{inner_indent}if (_nvOkSink.violated) throw DirectException(ModStatus.codec.code, 'direct FFI sink protocol violation');");
        }
        if ret.uses_sync_err_sink() {
            writeln!(out, "{inner_indent}if (_nvErrSink.violated) throw DirectException(ModStatus.codec.code, 'direct FFI err sink protocol violation');");
            writeln!(out, "{inner_indent}if (_nvSt < 0) throw DirectException(_nvSt, _nvErrSink.called ? _nvErrSink.takeString() : 'direct FFI error');");
        } else {
            writeln!(out, "{inner_indent}if (_nvSt < 0) throw DirectException(_nvSt, 'direct FFI error ($_nvSt)');");
        }
        if ret.is_option_ok() {
            writeln!(out, "{inner_indent}if (_nvSt == ModStatus.okNone.code) {{");
            if ret.uses_sync_ok_sink() {
                writeln!(out, "{inner_indent}  if (_nvOkSink.called) throw DirectException(ModStatus.codec.code, 'OkNone with sink call');");
            }
            writeln!(out, "{inner_indent}  return null;\n{inner_indent}}}");
        }
        writeln!(out, "{inner_indent}if (_nvSt != ModStatus.ok.code) throw DirectException(ModStatus.codec.code, 'unexpected direct FFI status ($_nvSt)');");
        if ret.uses_sync_ok_sink() {
            writeln!(out, "{inner_indent}if (!_nvOkSink.called) throw DirectException(ModStatus.codec.code, 'Ok without sink call');");
        }
        if borrow_ok_sink {
            writeln!(out, "{inner_indent}if (_nvOkDecodeErr != null) Error.throwWithStackTrace(_nvOkDecodeErr!, _nvOkDecodeSt!);");
        }
        match &ret.ok {
            DirectOkKind::Void => {}
            DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => {
                writeln!(out, "{inner_indent}final _raw = {};", dart_read_ptr_expr("_nvOutPtr", ty));
                emit_dart_scalar_return(out, &inner_indent, "_raw", ty);
            }
            DirectOkKind::Str | DirectOkKind::OptStr => writeln!(out, "{inner_indent}return _nvOkVal!;"),
            DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "{inner_indent}return _nvOkSink.bytes;"),
            DirectOkKind::WireEncoded(_) | DirectOkKind::OptWireEncoded(_) => writeln!(out, "{inner_indent}return _nvOkVal;"),
        }
        if has_sinks {
            writeln!(out, "{indent}}} finally {{");
            if ret.uses_sync_ok_sink() { writeln!(out, "{indent}  _nvOkSink.close();"); }
            if ret.uses_sync_err_sink() { writeln!(out, "{indent}  _nvErrSink.close();"); }
            writeln!(out, "{indent}}}");
        }
    }

    if needs_arena { writeln!(out, "    }});"); }
    writeln!(out, "  }}\n");
}
