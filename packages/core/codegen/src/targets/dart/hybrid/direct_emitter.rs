//! Dart (`dart:ffi`) Direct-First `impl = "rust"` client emitter:
//! - Emits `abstract interface class Hybrid<Pascal>Spec`, `<Pascal>DirectClient`
//!   supporting both synchronous calls (via hoisted isolate-local `DirectBytesSink`) and
//!   asynchronous `Future<T>` calls (via thread-safe `DirectAsyncBridge` + `<method>Cancel`)
//! - Delegates `impl = "host"` modules to [`super::direct_host`] and wire/event helpers to
//!   [`super::direct_codec`].

use crate::naming::{dart_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{
    HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    mod_c_fn_name,
};
use crate::writer::CodeWriter;

use super::client_emitter::dart_read_ptr_expr;
use super::direct_codec::{
    dart_direct_c_scalar_dart, dart_direct_c_scalar_native, emit_dart_module_event,
    emit_dart_scalar_return, emit_dart_wire_read, emit_dart_wire_write,
    push_dart_direct_param_types,
};
use super::direct_host::emit_dart_direct_host_module;
use super::type_helpers::{dart_direct_method_sig, dart_key64_const, dart_type};

pub(super) fn emit_dart_direct_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    for (idx, ev) in m.events.iter().enumerate() {
        emit_dart_module_event(out, m, &pascal, idx + 1, ev, spec);
    }
    if m.implementation == HybridImpl::Host {
        emit_dart_direct_host_module(out, m, &pascal, spec);
        return;
    }
    emit_dart_direct_rust_client(out, m, &pascal, spec);
}

fn emit_dart_direct_rust_client(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
) {
    let snake = to_snake_case(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);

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
            push_dart_direct_param_types(&p.ty, spec, &mut native_params, Some(&mut dart_params));
        }
        if method.is_async {
            native_params.push("ffi.Pointer<ffi.NativeFunction<NveAsyncBytesDoneNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.NativeFunction<NveAsyncBytesDoneNative>>".to_owned());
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
            native_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
            dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
        }
        if ret.uses_sync_err_sink() {
            native_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            dart_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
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
                    let s = format!("_NveHybridOpt{suffix}");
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
    writeln!(out);

    writeln!(out, "abstract interface class Hybrid{pascal}Spec {{");
    for method in &m.methods {
        writeln!(out, "  {};", dart_direct_method_sig(method));
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "class {pascal}DirectClient implements Hybrid{pascal}Spec {{");
    writeln!(out, "  static const int abiVersion = nveDirectAbiVersion;");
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
        writeln!(out, "  final _{pascal}{mp}DirectDart _nveFn{idx};");
        if method.is_async {
            writeln!(out, "  final _{pascal}{mp}CancelDart _nveCancel{idx};");
        }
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
        ctor_fields.push(format!("this._nveFn{idx}"));
        if method.is_async {
            ctor_fields.push(format!("this._nveCancel{idx}"));
        }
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
            "    final _asyncBridge = DirectAsyncBridge.resolve(library, 'nve_mod_{snake}');"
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
            emit_dart_direct_async_method(out, m, idx, method, spec);
        } else {
            emit_dart_direct_sync_method(out, m, idx, method, spec);
        }
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_dart_direct_call_params(
    out: &mut CodeWriter,
    indent: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    args: &mut Vec<String>,
) {
    for (pidx, p) in method.params.iter().enumerate() {
        let pn = dart_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => match &p.ty {
                HybridType::Bool => args.push(format!("{pn} ? 1 : 0")),
                HybridType::Enum(_) => args.push(format!("{pn}.rawValue")),
                HybridType::Struct(_) => args.push(format!("{pn}.toAbi()")),
                _ => args.push(pn),
            },
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(
                    out,
                    "{indent}final _nveOpt{pidx} = ffi.Struct.create<_NveHybridOpt{suffix}>();"
                );
                writeln!(out, "{indent}if ({pn} != null) {{");
                writeln!(out, "{indent}  _nveOpt{pidx}.isSome = 1;");
                match inner {
                    HybridType::Bool => {
                        writeln!(out, "{indent}  _nveOpt{pidx}.value = {pn} ? 1 : 0;");
                    }
                    HybridType::Enum(_) => {
                        writeln!(out, "{indent}  _nveOpt{pidx}.value = {pn}.rawValue;");
                    }
                    HybridType::Struct(_) => {
                        writeln!(out, "{indent}  {pn}._writeAbi(_nveOpt{pidx}.value);");
                    }
                    _ => writeln!(out, "{indent}  _nveOpt{pidx}.value = {pn};"),
                }
                writeln!(out, "{indent}}}");
                args.push(format!("_nveOpt{pidx}"));
            }
            DirectParamKind::Str => {
                writeln!(out, "{indent}final _nveS{pidx} = _nveArena.strSlice({pn});");
                args.push(format!("_nveS{pidx}.ptr"));
                args.push(format!("_nveS{pidx}.len"));
            }
            DirectParamKind::Bytes => {
                writeln!(out, "{indent}final _nveB{pidx} = _nveArena.bufferSlice({pn});");
                args.push(format!("_nveB{pidx}.ptr"));
                args.push(format!("_nveB{pidx}.len"));
            }
            DirectParamKind::OptStr => {
                writeln!(
                    out,
                    "{indent}final _nveS{pidx} = {pn} == null ? ffi.Struct.create<NveStrSlice>() : _nveArena.strSlice({pn});"
                );
                args.push(format!("{pn} != null ? 1 : 0"));
                args.push(format!("_nveS{pidx}.ptr"));
                args.push(format!("_nveS{pidx}.len"));
            }
            DirectParamKind::OptBytes => {
                writeln!(
                    out,
                    "{indent}final _nveB{pidx} = {pn} == null ? ffi.Struct.create<NveBufferSlice>() : _nveArena.bufferSlice({pn});"
                );
                args.push(format!("{pn} != null ? 1 : 0"));
                args.push(format!("_nveB{pidx}.ptr"));
                args.push(format!("_nveB{pidx}.len"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "{indent}final _nveW{pidx} = WireWriter();");
                emit_dart_wire_write(out, indent, &format!("_nveW{pidx}"), &pn, &p.ty, spec);
                writeln!(
                    out,
                    "{indent}final _nveB{pidx} = _nveArena.bufferSlice(_nveW{pidx}.toBytes());"
                );
                args.push(format!("_nveB{pidx}.ptr"));
                args.push(format!("_nveB{pidx}.len"));
            }
        }
    }
}

fn emit_dart_direct_async_method(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    idx: usize,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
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

    writeln!(out, "  @override");
    writeln!(out, "  {} {{", dart_direct_method_sig(method));
    if !m.stateless {
        writeln!(
            out,
            "    if (_handle == ffi.nullptr) return Future<{ok_ty}>.error(const DirectException(-10, 'client disposed'));"
        );
    }
    writeln!(out, "    final _nveReqId = _nextRequestId++;");
    writeln!(out, "    return _asyncBridge.call<{ok_ty}>(");
    writeln!(out, "      _nveReqId,");
    writeln!(out, "      (_nveOnDone, _nveDoneCtx) {{");
    let indent = if needs_arena {
        writeln!(out, "        return HybridArena.using<int>((_nveArena) {{");
        "          "
    } else {
        "        "
    };
    let mut args = Vec::new();
    if !m.stateless {
        args.push("_handle".to_owned());
    }
    args.push("_nveReqId".to_owned());
    emit_dart_direct_call_params(out, indent, method, spec, &mut args);
    args.push("_nveOnDone".to_owned());
    args.push("_nveDoneCtx".to_owned());
    writeln!(out, "{indent}return _nveFn{idx}({});", args.join(", "));
    if needs_arena {
        writeln!(out, "        }});");
    }
    writeln!(out, "      }},");
    writeln!(out, "      (_nveSt, _nveBytes) {{");
    writeln!(out, "        if (_nveSt < 0) {{");
    if ret.err == DirectErrKind::String {
        writeln!(out, "          final _nveMsg = _nveBytes.isNotEmpty && isValidUtf8(_nveBytes) ? decodeUtf8PreserveBom(_nveBytes) : 'direct async error ($_nveSt)';");
        writeln!(out, "          throw DirectException(_nveSt, _nveMsg);");
    } else {
        writeln!(out, "          throw DirectException(_nveSt, 'direct async error ($_nveSt)');");
    }
    writeln!(out, "        }}");
    if ret.is_option_ok() {
        writeln!(out, "        if (_nveSt == ModStatus.okNone.code) {{");
        writeln!(out, "          if (_nveBytes.isNotEmpty) throw DirectException(ModStatus.codec.code, 'OkNone with non-empty payload');");
        writeln!(out, "          return null;");
        writeln!(out, "        }}");
    }
    writeln!(
        out,
        "        if (_nveSt != ModStatus.ok.code) throw DirectException(ModStatus.codec.code, 'unexpected direct async status ($_nveSt)');"
    );
    match &ret.ok {
        DirectOkKind::Void => {
            writeln!(out, "        if (_nveBytes.isNotEmpty) throw DirectException(ModStatus.codec.code, 'Void async reply has trailing bytes');");
        }
        DirectOkKind::Str | DirectOkKind::OptStr => {
            writeln!(out, "        if (_nveBytes.isNotEmpty && !isValidUtf8(_nveBytes)) throw DirectException(ModStatus.codec.code, 'invalid UTF-8');");
            writeln!(out, "        return _nveBytes.isEmpty ? '' : decodeUtf8PreserveBom(_nveBytes);");
        }
        DirectOkKind::Bytes | DirectOkKind::OptBytes => {
            writeln!(out, "        return _nveBytes;");
        }
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => {
            writeln!(out, "        final _nveR = WireReader(_nveBytes);");
            writeln!(out, "        late final {} _nveVal;", dart_type(ty));
            emit_dart_wire_read(out, "        ", "_nveR", "_nveVal", ty, spec);
            writeln!(out, "        _nveR.requireEnd();");
            writeln!(out, "        return _nveVal;");
        }
    }
    writeln!(out, "      }},");
    writeln!(out, "    );");
    writeln!(out, "  }}");
    writeln!(out);

    let cancel_name = dart_ident(&format!("{}Cancel", to_camel_case(&method.name)));
    writeln!(out, "  void {cancel_name}(int requestId) {{");
    if m.stateless {
        writeln!(out, "    _nveCancel{idx}(requestId);");
    } else {
        writeln!(out, "    if (_handle != ffi.nullptr) _nveCancel{idx}(_handle, requestId);");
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
            writeln!(out, "    HybridArena.using<void>((_nveArena) {{");
        } else {
            writeln!(out, "    return HybridArena.using<{ret_dart_ty}>((_nveArena) {{");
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
    emit_dart_direct_call_params(out, indent, method, spec, &mut args);

    if !ret.returns_status_i32() {
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "{indent}_nveFn{idx}({});", args.join(", ")),
            DirectOkKind::Scalar(ty) => {
                writeln!(out, "{indent}final _raw = _nveFn{idx}({});", args.join(", "));
                emit_dart_scalar_return(out, indent, "_raw", ty);
            }
            DirectOkKind::OptPod { inner, .. } => {
                writeln!(out, "{indent}final _raw = _nveFn{idx}({});", args.join(", "));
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
                "{indent}final _nveOutPtr = _nveArena.allocBytes(ffi.sizeOf<{native_ty}>()).cast<{native_ty}>();"
            );
            args.push("_nveOutPtr".to_owned());
        }
        let has_sinks = ret.uses_sync_ok_sink() || ret.uses_sync_err_sink();
        if ret.uses_sync_ok_sink() {
            writeln!(out, "{indent}final _nveOkSink = DirectBytesSink();");
            args.push("_nveOkSink.nativeFunction".to_owned());
            args.push("_nveOkSink.context".to_owned());
        }
        if ret.uses_sync_err_sink() {
            writeln!(out, "{indent}final _nveErrSink = DirectBytesSink();");
            args.push("_nveErrSink.nativeFunction".to_owned());
            args.push("_nveErrSink.context".to_owned());
        }
        let inner_indent = if has_sinks {
            writeln!(out, "{indent}try {{");
            format!("{indent}  ")
        } else {
            indent.to_owned()
        };
        writeln!(out, "{inner_indent}final _nveSt = _nveFn{idx}({});", args.join(", "));
        if ret.uses_sync_ok_sink() {
            writeln!(out, "{inner_indent}if (_nveOkSink.violated) throw DirectException(ModStatus.codec.code, 'direct FFI sink protocol violation');");
        }
        if ret.uses_sync_err_sink() {
            writeln!(out, "{inner_indent}if (_nveErrSink.violated) throw DirectException(ModStatus.codec.code, 'direct FFI err sink protocol violation');");
            writeln!(out, "{inner_indent}if (_nveSt < 0) throw DirectException(_nveSt, _nveErrSink.called ? _nveErrSink.takeString() : 'direct FFI error');");
        } else {
            writeln!(out, "{inner_indent}if (_nveSt < 0) throw DirectException(_nveSt, 'direct FFI error ($_nveSt)');");
        }
        if ret.is_option_ok() {
            writeln!(out, "{inner_indent}if (_nveSt == ModStatus.okNone.code) {{");
            if ret.uses_sync_ok_sink() {
                writeln!(out, "{inner_indent}  if (_nveOkSink.called) throw DirectException(ModStatus.codec.code, 'OkNone with sink call');");
            }
            writeln!(out, "{inner_indent}  return null;");
            writeln!(out, "{inner_indent}}}");
        }
        writeln!(out, "{inner_indent}if (_nveSt != ModStatus.ok.code) throw DirectException(ModStatus.codec.code, 'unexpected direct FFI status ($_nveSt)');");
        if ret.uses_sync_ok_sink() {
            writeln!(out, "{inner_indent}if (!_nveOkSink.called) throw DirectException(ModStatus.codec.code, 'Ok without sink call');");
        }
        match &ret.ok {
            DirectOkKind::Void => {}
            DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => {
                let read = dart_read_ptr_expr("_nveOutPtr", ty);
                writeln!(out, "{inner_indent}final _raw = {read};");
                emit_dart_scalar_return(out, &inner_indent, "_raw", ty);
            }
            DirectOkKind::Str | DirectOkKind::OptStr => {
                writeln!(out, "{inner_indent}return _nveOkSink.takeString();");
            }
            DirectOkKind::Bytes | DirectOkKind::OptBytes => {
                writeln!(out, "{inner_indent}return _nveOkSink.bytes;");
            }
            DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) => {
                writeln!(out, "{inner_indent}final _nveR = WireReader(_nveOkSink.bytes);");
                writeln!(out, "{inner_indent}late final {} _nveVal;", dart_type(ty));
                emit_dart_wire_read(out, &inner_indent, "_nveR", "_nveVal", ty, spec);
                writeln!(out, "{inner_indent}_nveR.requireEnd();");
                writeln!(out, "{inner_indent}return _nveVal;");
            }
        }
        if has_sinks {
            writeln!(out, "{indent}}} finally {{");
            if ret.uses_sync_ok_sink() {
                writeln!(out, "{indent}  _nveOkSink.close();");
            }
            if ret.uses_sync_err_sink() {
                writeln!(out, "{indent}  _nveErrSink.close();");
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
