//! Dart (`dart:ffi`) Direct-First `impl = "rust"` client emitter:
//! - Emits `abstract interface class Hybrid<Pascal>Spec`, `<Pascal>DirectClient`
//!   supporting both synchronous calls (via hoisted isolate-local `DirectBytesSink`) and
//!   asynchronous `Future<T>` calls (via thread-safe `DirectAsyncBridge` + `<method>Cancel`)
//! - Delegates `impl = "host"` modules to [`super::host`] and wire/event helpers to
//!   [`super::codec`].

use std::collections::BTreeSet;

use crate::naming::{dart_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind};
use crate::schema::hybrid::{
    HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectClientModel, DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec,
    classify_direct_param, mod_c_fn_name,
};
use crate::writer::CodeWriter;

use super::super::client_emitter::dart_read_ptr_expr;
use super::batch::{
    emit_dart_batch_builder, emit_dart_client_submit_batch_lookup,
    emit_dart_client_submit_batch_method, emit_dart_client_submit_batch_typedefs,
};
use super::client::{emit_dart_host_to_client_adapter, emit_dart_unified_client};
use super::codec::{
    dart_direct_c_scalar_dart, dart_direct_c_scalar_native, emit_dart_direct_call_params,
    emit_dart_module_event, emit_dart_scalar_return, emit_dart_wire_read,
    push_dart_direct_param_types,
};
use super::host::emit_dart_direct_host_module;
use super::super::pod_abi::pod_opt_struct_name;
use super::super::type_helpers::{dart_direct_method_sig, dart_key64_const, dart_type};

pub(crate) fn emit_dart_direct_host_ffi_only(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    let pascal = to_pascal_case(&m.name);
    if let Some(ref batch) = DirectBatchSpec::from_module(m, spec) {
        emit_dart_batch_builder(out, batch, spec);
    }
    emit_dart_direct_host_module(out, m, &pascal, spec, used_opt_pods);
    if let Some(model) = DirectClientModel::from_module(m, spec) {
        emit_dart_host_to_client_adapter(out, &model);
    }
}

pub(crate) fn emit_dart_direct_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    let pascal = to_pascal_case(&m.name);
    for (idx, ev) in m.events.iter().enumerate() {
        emit_dart_module_event(out, m, &pascal, idx + 1, ev, spec);
    }
    if let Some(ref batch) = DirectBatchSpec::from_module(m, spec) {
        emit_dart_batch_builder(out, batch, spec);
    }
    if m.implementation == HybridImpl::Host {
        emit_dart_direct_host_module(out, m, &pascal, spec, used_opt_pods);
        api.push(
            format!("{pascal}Provider"),
            GeneratedApiKind::HostProtocol,
            format!("abstract class {pascal}Provider"),
            m.doc.as_deref(),
        );
        if let Some(model) = DirectClientModel::from_module(m, spec) {
            emit_dart_unified_client(out, api, &model, spec);
            emit_dart_host_to_client_adapter(out, &model);
        }
        return;
    }
    emit_dart_direct_rust_client(out, m, &pascal, spec, used_opt_pods);
    if let Some(model) = DirectClientModel::from_module(m, spec) {
        emit_dart_unified_client(out, api, &model, spec);
    }
}

fn emit_dart_direct_rust_client(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    let snake = to_snake_case(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);
    let batch = DirectBatchSpec::from_module(m, spec);

    writeln!(out, "typedef _{pascal}AbiVerNative = ffi.Uint32 Function();");
    writeln!(out, "typedef _{pascal}AbiVerDart = int Function();");
    writeln!(out, "typedef _{pascal}HashNative = ffi.Uint64 Function();");
    writeln!(out, "typedef _{pascal}HashDart = int Function();");
    for method in &m.methods {
        let mp = to_pascal_case(&method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let mut native_params = Vec::new();
        let mut dart_params = Vec::new();
        if !m.stateless {
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
        }
        if method.is_async {
            native_params.push("ffi.Uint64".to_owned());
            dart_params.push("int".to_owned());
        }
        for p in &method.params {
            push_dart_direct_param_types(
                &p.ty,
                spec,
                &mut native_params,
                Some(&mut dart_params),
                used_opt_pods,
            );
        }
        if method.is_async {
            native_params.push("ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>>".to_owned());
            dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
            writeln!(
                out,
                "typedef _{pascal}{mp}DirectNative = ffi.Int32 Function({});",
                native_params.join(", ")
            );
            writeln!(
                out,
                "typedef _{pascal}{mp}DirectDart = int Function({});",
                dart_params.join(", ")
            );
            if m.stateless {
                writeln!(out, "typedef _{pascal}{mp}CancelNative = ffi.Void Function(ffi.Uint64);");
                writeln!(out, "typedef _{pascal}{mp}CancelDart = void Function(int);");
            } else {
                writeln!(
                    out,
                    "typedef _{pascal}{mp}CancelNative = ffi.Void Function(ffi.Pointer<ffi.Void>, ffi.Uint64);"
                );
                writeln!(
                    out,
                    "typedef _{pascal}{mp}CancelDart = void Function(ffi.Pointer<ffi.Void>, int);"
                );
            }
            continue;
        }
        if let Some(pod) = ret.sync_out_pod() {
            let ptr = format!("ffi.Pointer<{}>", dart_direct_c_scalar_native(pod, spec));
            native_params.push(ptr.clone());
            dart_params.push(ptr);
        }
        if ret.uses_sync_ok_sink() {
            native_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
            dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
        }
        if ret.uses_sync_err_sink() {
            native_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
            dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
        }
        let (nret, dret) = if ret.returns_status_i32() {
            ("ffi.Int32".to_owned(), "int".to_owned())
        } else {
            match &ret.ok {
                DirectOkKind::Void => ("ffi.Void".to_owned(), "void".to_owned()),
                DirectOkKind::Scalar(ty) => (
                    dart_direct_c_scalar_native(ty, spec),
                    dart_direct_c_scalar_dart(ty, spec),
                ),
                DirectOkKind::OptPod { suffix, .. } => {
                    let s = pod_opt_struct_name(suffix, used_opt_pods);
                    (s.clone(), s)
                }
                _ => ("ffi.Int32".to_owned(), "int".to_owned()),
            }
        };
        writeln!(
            out,
            "typedef _{pascal}{mp}DirectNative = {nret} Function({});",
            native_params.join(", ")
        );
        writeln!(
            out,
            "typedef _{pascal}{mp}DirectDart = {dret} Function({});",
            dart_params.join(", ")
        );
    }
    if let Some(ref b) = batch {
        emit_dart_client_submit_batch_typedefs(out, b);
    }
    writeln!(out);

    writeln!(out, "abstract interface class Hybrid{pascal}Spec {{");
    for method in &m.methods {
        writeln!(out, "  {};", dart_direct_method_sig(method));
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "class {pascal}DirectClient implements Hybrid{pascal}Spec {{");
    writeln!(out, "  static const int abiVersion = nvDirectAbiVersion;");
    writeln!(out, "  static const int serviceId = 0x{:08X};", m.interface_id());
    writeln!(out, "  static const Key64 schemaHash = {};", dart_key64_const(m.schema_hash(spec)));
    writeln!(out);
    if !m.stateless {
        writeln!(out, "  ffi.Pointer<ffi.Void> _handle;");
        writeln!(out, "  final HybridDestroyDart _destroy;");
    }
    if has_async {
        writeln!(out, "  final DirectAsyncBridge _asyncBridge;");
        writeln!(out, "  int _nextRequestId = 1;");
    }
    for (idx, method) in m.methods.iter().enumerate() {
        let mp = to_pascal_case(&method.name);
        writeln!(out, "  final _{pascal}{mp}DirectDart _nvFn{idx};");
        if method.is_async {
            writeln!(out, "  final _{pascal}{mp}CancelDart _nvCancel{idx};");
        }
    }
    if batch.is_some() {
        writeln!(out, "  final _{pascal}SubmitBatchDart _nvSubmitBatch;");
    }
    writeln!(out);

    let mut ctor_fields = Vec::new();
    if !m.stateless {
        ctor_fields.push("this._handle".to_owned());
        ctor_fields.push("this._destroy".to_owned());
    }
    if has_async {
        ctor_fields.push("this._asyncBridge".to_owned());
    }
    for (idx, method) in m.methods.iter().enumerate() {
        ctor_fields.push(format!("this._nvFn{idx}"));
        if method.is_async {
            ctor_fields.push(format!("this._nvCancel{idx}"));
        }
    }
    if batch.is_some() {
        ctor_fields.push("this._nvSubmitBatch".to_owned());
    }
    writeln!(out, "  {pascal}DirectClient._({});", ctor_fields.join(", "));
    writeln!(out);

    writeln!(out, "  factory {pascal}DirectClient.resolve(ffi.DynamicLibrary library) {{");
    writeln!(
        out,
        "    final _ver = library.lookupFunction<_{pascal}AbiVerNative, _{pascal}AbiVerDart>('{0}')();",
        mod_c_fn_name(&m.name, "abi_version")
    );
    writeln!(out, "    if (_ver != abiVersion) {{");
    writeln!(
        out,
        "      throw DirectException(ModStatus.schemaMismatch.code, 'ABI version mismatch for {pascal}: $_ver');"
    );
    writeln!(out, "    }}");
    writeln!(
        out,
        "    final _rawHash = library.lookupFunction<_{pascal}HashNative, _{pascal}HashDart>('{0}')();",
        mod_c_fn_name(&m.name, "schema_hash")
    );
    writeln!(out, "    if (Key64.fromInt(_rawHash) != schemaHash) {{");
    writeln!(
        out,
        "      throw DirectException(ModStatus.schemaMismatch.code, 'schema hash mismatch for {pascal}');"
    );
    writeln!(out, "    }}");
    // Resolve every symbol BEFORE calling `_create()` so a missing symbol never leaks `_handle`.
    if !m.stateless {
        writeln!(
            out,
            "    final _create = library.lookupFunction<HybridCreateNative, HybridCreateDart>('{0}');",
            mod_c_fn_name(&m.name, "create")
        );
        writeln!(
            out,
            "    final _destroy = library.lookupFunction<HybridDestroyNative, HybridDestroyDart>('{0}');",
            mod_c_fn_name(&m.name, "destroy")
        );
    }
    if has_async {
        writeln!(
            out,
            "    final _asyncBridge = DirectAsyncBridge.resolve(library, 'nv_mod_{snake}');"
        );
    }
    let mut ctor_args = Vec::new();
    if !m.stateless {
        ctor_args.push("_handle".to_owned());
        ctor_args.push("_destroy".to_owned());
    }
    if has_async {
        ctor_args.push("_asyncBridge".to_owned());
    }
    for (idx, method) in m.methods.iter().enumerate() {
        let mp = to_pascal_case(&method.name);
        let sym = mod_c_fn_name(&m.name, &method.name);
        writeln!(
            out,
            "    final _fn{idx} = library.lookupFunction<_{pascal}{mp}DirectNative, _{pascal}{mp}DirectDart>('{sym}');"
        );
        ctor_args.push(format!("_fn{idx}"));
        if method.is_async {
            writeln!(
                out,
                "    final _cancel{idx} = library.lookupFunction<_{pascal}{mp}CancelNative, _{pascal}{mp}CancelDart>('{sym}_cancel');"
            );
            ctor_args.push(format!("_cancel{idx}"));
        }
    }
    if let Some(ref b) = batch {
        emit_dart_client_submit_batch_lookup(out, b);
        ctor_args.push("_submitBatch".to_owned());
    }
    if !m.stateless {
        writeln!(out, "    final _handle = _create();");
        writeln!(out, "    if (_handle == ffi.nullptr) {{");
        writeln!(
            out,
            "      throw const DirectException(-10, 'failed to create {pascal}');"
        );
        writeln!(out, "    }}");
    }
    writeln!(out, "    return {pascal}DirectClient._({});", ctor_args.join(", "));
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(out, "  void dispose() {{");
    if !m.stateless {
        writeln!(out, "    if (_handle != ffi.nullptr) {{");
        writeln!(out, "      _destroy(_handle);");
        writeln!(out, "      _handle = ffi.nullptr;");
        writeln!(out, "    }}");
    }
    writeln!(out, "  }}");
    writeln!(out);

    for (idx, method) in m.methods.iter().enumerate() {
        if method.is_async {
            emit_dart_direct_async_method(out, m, idx, method, spec, used_opt_pods);
        } else {
            emit_dart_direct_sync_method(out, m, idx, method, spec, used_opt_pods);
        }
    }
    if let Some(ref b) = batch {
        emit_dart_client_submit_batch_method(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_dart_direct_async_method(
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
        .map(|p| format!("{} {}", dart_type(&p.ty), dart_ident(&p.name)))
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

fn emit_dart_direct_sync_method(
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
            writeln!(
                out,
                "{indent}final _nvOutPtr = _nvArena.allocBytes(ffi.sizeOf<{native_ty}>()).cast<{native_ty}>();"
            );
            args.push("_nvOutPtr".to_owned());
        }
        let has_sinks = ret.uses_sync_ok_sink() || ret.uses_sync_err_sink();
        let borrow_ok_sink = ret.uses_sync_ok_sink()
            && matches!(
                ret.ok,
                DirectOkKind::Str
                    | DirectOkKind::OptStr
                    | DirectOkKind::WireEncoded(_)
                    | DirectOkKind::OptWireEncoded(_)
            );
        if ret.uses_sync_ok_sink() {
            if borrow_ok_sink {
                writeln!(out, "{indent}Object? _nvOkDecodeErr;");
                writeln!(out, "{indent}StackTrace? _nvOkDecodeSt;");
                match &ret.ok {
                    DirectOkKind::Str | DirectOkKind::OptStr => {
                        writeln!(out, "{indent}String? _nvOkVal;");
                        writeln!(out, "{indent}final _nvOkSink = DirectBytesSink((_nvView) {{");
                        writeln!(out, "{indent}  try {{");
                        writeln!(out, "{indent}    if (_nvView.isEmpty) {{ _nvOkVal = ''; }} else {{");
                        writeln!(out, "{indent}      if (!isValidUtf8(_nvView)) throw const DirectException(-11, 'peer returned invalid UTF-8');");
                        writeln!(out, "{indent}      _nvOkVal = decodeUtf8PreserveBom(_nvView);");
                        writeln!(out, "{indent}    }}");
                        writeln!(out, "{indent}  }} on Object catch (e, st) {{ _nvOkDecodeErr = e; _nvOkDecodeSt = st; }}");
                        writeln!(out, "{indent}}});");
                    }
                    DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) => {
                        writeln!(out, "{indent}late final {} _nvOkVal;", dart_type(ty));
                        writeln!(out, "{indent}final _nvOkSink = DirectBytesSink((_nvView) {{");
                        writeln!(out, "{indent}  try {{");
                        writeln!(out, "{indent}    final _nvR = WireReader(_nvView, borrowed: true);");
                        emit_dart_wire_read(out, &format!("{indent}    "), "_nvR", "_nvOkVal", ty, spec);
                        writeln!(out, "{indent}    _nvR.requireEnd();");
                        writeln!(out, "{indent}  }} on Object catch (e, st) {{ _nvOkDecodeErr = e; _nvOkDecodeSt = st; }}");
                        writeln!(out, "{indent}}});");
                    }
                    _ => unreachable!(),
                }
            } else {
                writeln!(out, "{indent}final _nvOkSink = DirectBytesSink();");
            }
            args.push("_nvOkSink.nativeFunction".to_owned());
            args.push("_nvOkSink.context".to_owned());
        }
        if ret.uses_sync_err_sink() {
            writeln!(out, "{indent}final _nvErrSink = DirectBytesSink();");
            args.push("_nvErrSink.nativeFunction".to_owned());
            args.push("_nvErrSink.context".to_owned());
        }
        let inner_indent = if has_sinks {
            writeln!(out, "{indent}try {{");
            format!("{indent}  ")
        } else {
            indent.to_owned()
        };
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
            writeln!(out, "{inner_indent}  return null;");
            writeln!(out, "{inner_indent}}}");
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
                let read = dart_read_ptr_expr("_nvOutPtr", ty);
                writeln!(out, "{inner_indent}final _raw = {read};");
                emit_dart_scalar_return(out, &inner_indent, "_raw", ty);
            }
            DirectOkKind::Str | DirectOkKind::OptStr => {
                writeln!(out, "{inner_indent}return _nvOkVal!;");
            }
            DirectOkKind::Bytes | DirectOkKind::OptBytes => {
                writeln!(out, "{inner_indent}return _nvOkSink.bytes;");
            }
            DirectOkKind::WireEncoded(_) | DirectOkKind::OptWireEncoded(_) => {
                writeln!(out, "{inner_indent}return _nvOkVal;");
            }
        }
        if has_sinks {
            writeln!(out, "{indent}}} finally {{");
            if ret.uses_sync_ok_sink() {
                writeln!(out, "{indent}  _nvOkSink.close();");
            }
            if ret.uses_sync_err_sink() {
                writeln!(out, "{indent}  _nvErrSink.close();");
            }
            writeln!(out, "{indent}}}");
        }
    }

    if needs_arena {
        writeln!(out, "    }});");
    }
    writeln!(out, "  }}");
    writeln!(out);
}
