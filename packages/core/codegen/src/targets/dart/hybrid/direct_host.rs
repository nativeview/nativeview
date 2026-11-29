//! Dart (`dart:ffi`) Direct-First `impl = "host"` emitter:
//! - Emits `NveMod<Pascal>HostOps extends ffi.Struct` (matching C11/Rust 24-byte header + ops)
//! - Emits `abstract class Hybrid<Pascal>Host` & isolate-bound `<Pascal>HostRegistration`
//!   using `NativeCallable.isolateLocal`, RAII-safe `close()` (unregisters before closing callables
//!   and freeing ops), and full slice/enum/option/error validation.

use crate::naming::{dart_ident, to_camel_case, to_pascal_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
};
use crate::writer::CodeWriter;

use super::direct_codec::{
    dart_direct_c_scalar_dart, dart_direct_c_scalar_native, emit_dart_wire_read,
    emit_dart_wire_write, push_dart_direct_param_types,
};
use super::type_helpers::{dart_direct_method_sig, dart_key64_const, dart_type};

fn dart_direct_host_method_sig(method: &HybridMethodSpec) -> String {
    if !method.is_async {
        return dart_direct_method_sig(method);
    }
    let mname = dart_ident(&to_camel_case(&method.name));
    let ok_ty = match &method.return_type {
        HybridType::Result { ok, .. } => dart_type(ok),
        other => dart_type(other),
    };
    let req_param = async_request_id_param(method);
    let mut params: Vec<String> = method
        .params
        .iter()
        .map(|p| format!("{} {}", dart_type(&p.ty), dart_ident(&p.name)))
        .collect();
    params.push(format!("{{int {req_param} = 0}}"));
    format!("Future<{ok_ty}> {mname}({})", params.join(", "))
}

fn async_request_id_param(method: &HybridMethodSpec) -> &'static str {
    if method.params.iter().any(|p| dart_ident(&p.name) == "requestId") {
        "directRequestId"
    } else {
        "requestId"
    }
}

pub(super) fn emit_dart_direct_host_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
) {
    let has_async = m.methods.iter().any(|mt| mt.is_async);

    for method in &m.methods {
        let mp = to_pascal_case(&method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let mut native_params = vec![
            "ffi.Pointer<ffi.Void>".to_owned(),
            "NveSurfaceToken".to_owned(),
        ];
        if method.is_async {
            native_params.push("ffi.Uint64".to_owned());
        }
        for p in &method.params {
            push_dart_direct_param_types(&p.ty, spec, &mut native_params, None);
        }
        if method.is_async {
            native_params.push("ffi.Pointer<ffi.NativeFunction<NveAsyncBytesDoneNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
        } else {
            if let Some(pod) = ret.sync_out_pod() {
                native_params.push(format!("ffi.Pointer<{}>", dart_direct_c_scalar_native(pod, spec)));
            }
            if ret.uses_sync_ok_sink() {
                native_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
                native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            }
            if ret.uses_sync_err_sink() {
                native_params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
                native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            }
        }
        writeln!(
            out,
            "typedef _{pascal}Host{mp}Native = ffi.Int32 Function({});",
            native_params.join(", ")
        );
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if let Some(ref b) = batch {
        let mut bparams = vec![
            "ffi.Pointer<ffi.Void>".to_owned(),
            "NveSurfaceToken".to_owned(),
            "ffi.Pointer<ffi.Uint8>".to_owned(),
            "ffi.Size".to_owned(),
            "ffi.Pointer<ffi.Uint32>".to_owned(),
        ];
        if b.has_replies {
            bparams.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
            bparams.push("ffi.Pointer<ffi.Void>".to_owned());
        }
        if b.uses_err_sink() {
            bparams.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>>".to_owned());
            bparams.push("ffi.Pointer<ffi.Void>".to_owned());
        }
        writeln!(
            out,
            "typedef _{pascal}HostSubmitBatchNative = ffi.Int32 Function({});",
            bparams.join(", ")
        );
    }
    writeln!(out);

    writeln!(out, "final class NveMod{pascal}HostOps extends ffi.Struct {{");
    writeln!(out, "  external NveDirectOpsHeader header;");
    writeln!(out, "  external ffi.Pointer<ffi.Void> hostCtx;");
    for method in &m.methods {
        let mp = to_pascal_case(&method.name);
        let field = dart_ident(&to_camel_case(&method.name));
        writeln!(
            out,
            "  external ffi.Pointer<ffi.NativeFunction<_{pascal}Host{mp}Native>> {field};"
        );
    }
    if has_async {
        writeln!(
            out,
            "  external ffi.Pointer<ffi.NativeFunction<NveDirectCancelNative>> cancel;"
        );
    }
    if batch.is_some() {
        writeln!(
            out,
            "  external ffi.Pointer<ffi.NativeFunction<_{pascal}HostSubmitBatchNative>> submitBatch;"
        );
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "abstract class Hybrid{pascal}Host {{");
    for method in &m.methods {
        if method.optional {
            writeln!(
                out,
                "  {} => throw DirectException(ModStatus.unsupported.code, '{} is optional');",
                dart_direct_host_method_sig(method),
                method.name
            );
        } else {
            writeln!(out, "  {};", dart_direct_host_method_sig(method));
        }
    }
    if has_async {
        writeln!(out, "  void cancel(int requestId) {{}}");
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "/// Isolate-bound registration of a Dart [Hybrid{pascal}Host] into `NveMod{pascal}HostOps`."
    );
    writeln!(out, "///");
    writeln!(
        out,
        "/// Sync and async-start thunks use `NativeCallable.isolateLocal` and MUST only be invoked"
    );
    writeln!(
        out,
        "/// on the owning isolate thread (the isolate driving `libnve_runtime`)."
    );
    if has_async {
        writeln!(
            out,
            "/// `cancel` uses `NativeCallable.listener` and is safe from any OS thread."
        );
    }
    writeln!(
        out,
        "/// Call [close] on the owning isolate: it unregisters before closing callables and suppresses late completions."
    );
    writeln!(out, "final class {pascal}HostRegistration {{");
    writeln!(out, "  static const int serviceId = 0x{:08X};", m.interface_id());
    writeln!(out, "  static const Key64 schemaHash = {};", dart_key64_const(m.schema_hash(spec)));
    writeln!(out);
    writeln!(out, "  final Isolate _ownerIsolate = Isolate.current;");
    writeln!(out, "  final Hybrid{pascal}Host _impl;");
    writeln!(out, "  final ffi.Pointer<NveMod{pascal}HostOps> _ops;");
    for (idx, method) in m.methods.iter().enumerate() {
        let mp = to_pascal_case(&method.name);
        writeln!(out, "  late final ffi.NativeCallable<_{pascal}Host{mp}Native> _cb{idx};");
    }
    if has_async {
        writeln!(out, "  late final ffi.NativeCallable<NveDirectCancelNative> _cbCancel;");
        writeln!(out, "  final Map<int, void Function(bool)> _inFlight = <int, void Function(bool)>{{}};");
    }
    writeln!(out, "  NveDirectUnregisterOpsDart? _unregFn;");
    writeln!(out, "  bool _registered = false;");
    writeln!(out, "  bool _closed = false;");
    writeln!(out);

    writeln!(out, "  {pascal}HostRegistration(this._impl) : _ops = NativeHeap.zeroed<NveMod{pascal}HostOps>(ffi.sizeOf<NveMod{pascal}HostOps>()) {{");
    writeln!(out, "    _ops.ref.header");
    writeln!(out, "      ..abiVersion = nveDirectAbiVersion");
    writeln!(out, "      ..structSize = ffi.sizeOf<NveMod{pascal}HostOps>()");
    writeln!(out, "      ..interfaceId = serviceId");
    writeln!(out, "      ..reserved = 0");
    writeln!(out, "      ..schemaHash = schemaHash.toSignedInt();");
    writeln!(out, "    _ops.ref.hostCtx = ffi.nullptr;");
    for (idx, method) in m.methods.iter().enumerate() {
        let mp = to_pascal_case(&method.name);
        let field = dart_ident(&to_camel_case(&method.name));
        writeln!(
            out,
            "    _cb{idx} = ffi.NativeCallable<_{pascal}Host{mp}Native>.isolateLocal(_thunk{idx}, exceptionalReturn: -8);"
        );
        writeln!(out, "    _ops.ref.{field} = _cb{idx}.nativeFunction;");
    }
    if has_async {
        writeln!(
            out,
            "    _cbCancel = ffi.NativeCallable<NveDirectCancelNative>.listener(_thunkCancel)..keepIsolateAlive = false;"
        );
        writeln!(out, "    _ops.ref.cancel = _cbCancel.nativeFunction;");
    }
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(out, "  ffi.Pointer<NveMod{pascal}HostOps> get opsPointer => _ops;");
    writeln!(out, "  bool get isClosed => _closed;");
    writeln!(out, "  bool get isRegistered => !_closed && _registered;");
    writeln!(out);
    writeln!(
        out,
        "  int registerWith(NveDirectRegisterOpsDart regFn, {{NveDirectUnregisterOpsDart? unregFn}}) {{"
    );
    writeln!(out, "    if (Isolate.current != _ownerIsolate) {{");
    writeln!(
        out,
        "      throw StateError('{pascal}HostRegistration.registerWith called from non-owning isolate');"
    );
    writeln!(out, "    }}");
    writeln!(out, "    if (_closed) return ModStatus.nullHandle.code;");
    writeln!(
        out,
        "    final rc = regFn(serviceId, schemaHash.toSignedInt(), _ops.cast<ffi.Void>(), ffi.sizeOf<NveMod{pascal}HostOps>());"
    );
    writeln!(out, "    if (rc >= 0) {{");
    writeln!(out, "      _unregFn = unregFn;");
    writeln!(out, "      _registered = true;");
    writeln!(out, "    }}");
    writeln!(out, "    return rc;");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  void close() {{");
    writeln!(out, "    if (_closed) return;");
    writeln!(out, "    if (Isolate.current != _ownerIsolate) {{");
    writeln!(
        out,
        "      throw StateError('{pascal}HostRegistration.close called from non-owning isolate');"
    );
    writeln!(out, "    }}");
    writeln!(out, "    _closed = true;");
    writeln!(out, "    _registered = false;");
    writeln!(out, "    final unreg = _unregFn;");
    writeln!(out, "    _unregFn = null;");
    if has_async {
        writeln!(out, "    final _pending = _inFlight.values.toList(growable: false);");
        writeln!(out, "    _inFlight.clear();");
        writeln!(out, "    for (final _abort in _pending) {{");
        writeln!(out, "      _abort(unreg != null);");
        writeln!(out, "    }}");
    }
    writeln!(out, "    if (unreg != null) {{");
    writeln!(out, "      unreg(serviceId, schemaHash.toSignedInt(), _ops.cast<ffi.Void>());");
    writeln!(out, "    }}");
    for idx in 0..m.methods.len() {
        writeln!(out, "    _cb{idx}.close();");
    }
    if has_async {
        writeln!(out, "    _cbCancel.close();");
    }
    writeln!(out, "    NativeHeap.free(_ops);");
    writeln!(out, "  }}");
    writeln!(out);

    for (idx, method) in m.methods.iter().enumerate() {
        emit_dart_host_thunk(out, idx, method, spec);
    }
    if has_async {
        writeln!(
            out,
            "  void _thunkCancel(ffi.Pointer<ffi.Void> _, NveSurfaceToken _s, int requestId) {{"
        );
        writeln!(out, "    if (_closed) return;");
        writeln!(out, "    _inFlight.remove(requestId);");
        writeln!(out, "    try {{ _impl.cancel(requestId); }} on Object catch (_) {{}}");
        writeln!(out, "  }}");
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_dart_host_thunk(
    out: &mut CodeWriter,
    idx: usize,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let ret = DirectReturnSpec::classify(method, spec);
    let mname = dart_ident(&to_camel_case(&method.name));
    let mut params = vec![
        "ffi.Pointer<ffi.Void> _ctx".to_owned(),
        "NveSurfaceToken _surf".to_owned(),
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
                params.push(format!("_NveHybridOpt{suffix} _p{pidx}"));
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
        params.push("ffi.Pointer<ffi.NativeFunction<NveAsyncBytesDoneNative>> _onDone".to_owned());
        params.push("ffi.Pointer<ffi.Void> _doneCtx".to_owned());
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            params.push(format!(
                "ffi.Pointer<{}> _outOk",
                dart_direct_c_scalar_native(pod, spec)
            ));
        }
        if ret.uses_sync_ok_sink() {
            params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>> _onOk".to_owned());
            params.push("ffi.Pointer<ffi.Void> _okCtx".to_owned());
        }
        if ret.uses_sync_err_sink() {
            params.push("ffi.Pointer<ffi.NativeFunction<NveBytesSinkNative>> _onErr".to_owned());
            params.push("ffi.Pointer<ffi.Void> _errCtx".to_owned());
        }
    }

    writeln!(out, "  int _thunk{idx}({}) {{", params.join(", "));
    writeln!(out, "    if (_closed) return ModStatus.nullHandle.code;");
    writeln!(out, "    try {{");
    if method.is_async {
        writeln!(out, "      if (_onDone == ffi.nullptr) return ModStatus.invalidArg.code;");
    }
    let mut call_args = Vec::new();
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
                HybridType::Struct(s) => writeln!(out, "      final {local} = {s}.fromAbi(_p{pidx});"),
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
                    HybridType::Struct(s) => format!("{s}.fromAbi(_p{pidx}.value)"),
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
        writeln!(out, "            _onErr.asFunction<NveBytesSinkDart>()(_errCtx, _s.ptr, _s.len);");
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
            writeln!(out, "        _onOk.asFunction<NveBytesSinkDart>()(_okCtx, _s.ptr, _s.len);");
            writeln!(out, "      }});");
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::Bytes => {
            writeln!(out, "      if (_onOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      HybridArena.using<void>((_a) {{");
            writeln!(out, "        final _b = _a.bufferSlice(_res);");
            writeln!(out, "        _onOk.asFunction<NveBytesSinkDart>()(_okCtx, _b.ptr, _b.len);");
            writeln!(out, "      }});");
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::OptStr => {
            writeln!(out, "      if (_onOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      if (_res == null) return ModStatus.okNone.code;");
            writeln!(out, "      HybridArena.using<void>((_a) {{");
            writeln!(out, "        final _s = _a.strSlice(_res);");
            writeln!(out, "        _onOk.asFunction<NveBytesSinkDart>()(_okCtx, _s.ptr, _s.len);");
            writeln!(out, "      }});");
            writeln!(out, "      return ModStatus.ok.code;");
        }
        DirectOkKind::OptBytes => {
            writeln!(out, "      if (_onOk == ffi.nullptr) return ModStatus.invalidArg.code;");
            writeln!(out, "      final _res = {call};");
            writeln!(out, "      if (_res == null) return ModStatus.okNone.code;");
            writeln!(out, "      HybridArena.using<void>((_a) {{");
            writeln!(out, "        final _b = _a.bufferSlice(_res);");
            writeln!(out, "        _onOk.asFunction<NveBytesSinkDart>()(_okCtx, _b.ptr, _b.len);");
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
            writeln!(out, "        _onOk.asFunction<NveBytesSinkDart>()(_okCtx, _b.ptr, _b.len);");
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
            writeln!(out, "        _onOk.asFunction<NveBytesSinkDart>()(_okCtx, _b.ptr, _b.len);");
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
    writeln!(out, "      final _doneFn = _onDone.asFunction<NveAsyncBytesDoneDart>();");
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
