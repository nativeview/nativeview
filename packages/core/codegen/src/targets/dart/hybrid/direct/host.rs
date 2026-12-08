//! Dart (`dart:ffi`) Direct-First `impl = "host"` emitter:
//! - Emits `NvMod<Pascal>HostOps extends ffi.Struct` (matching C11/Rust 24-byte header + ops)
//! - Emits `abstract class Hybrid<Pascal>Host` & isolate-bound `<Pascal>HostRegistration`
//!   using `NativeCallable.isolateLocal`, non-null `hostCtx` pinning for `DirectHostRegistry` /
//!   `DirectAsyncSlab`, RAII-safe `close()` (cancels/settles in-flight async ops and unregisters
//!   before closing callables and freeing ops), and full slice/enum/option/error validation.

use std::collections::BTreeSet;

use crate::naming::{dart_ident, to_camel_case, to_pascal_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::DirectReturnSpec;
use crate::writer::CodeWriter;

use super::batch::{
    emit_dart_host_batch_methods, emit_dart_host_submit_batch_thunk,
    emit_dart_host_submit_batch_typedef,
};
use super::codec::{dart_direct_c_scalar_native, push_dart_direct_param_types};
use super::host_thunks::emit_dart_host_thunk;
use super::super::type_helpers::{dart_key64_const, dart_type};

/// Host-side signature: like every other host language (C++/Swift/Kotlin), each op receives the
/// calling surface first.
fn dart_direct_host_method_sig(method: &HybridMethodSpec) -> String {
    let mname = dart_ident(&to_camel_case(&method.name));
    let ok_ty = match &method.return_type {
        HybridType::Result { ok, .. } => dart_type(ok),
        other => dart_type(other),
    };
    let mut params = vec!["NvSurfaceToken surface".to_owned()];
    params.extend(
        method
            .params
            .iter()
            .map(|p| format!("{} {}", dart_type(&p.ty), dart_ident(&p.name))),
    );
    if !method.is_async {
        return format!("{ok_ty} {mname}({})", params.join(", "));
    }
    params.push(format!("{{int {} = 0}}", async_request_id_param(method)));
    format!("Future<{ok_ty}> {mname}({})", params.join(", "))
}

pub(crate) fn async_request_id_param(method: &HybridMethodSpec) -> &'static str {
    if method.params.iter().any(|p| dart_ident(&p.name) == "requestId") {
        "directRequestId"
    } else {
        "requestId"
    }
}

pub(crate) fn emit_dart_direct_host_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
    used_opt_pods: &mut BTreeSet<String>,
) {
    let has_async = m.methods.iter().any(|mt| mt.is_async);

    for method in &m.methods {
        let mp = to_pascal_case(&method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let mut native_params = vec![
            "ffi.Pointer<ffi.Void>".to_owned(),
            "NvSurfaceToken".to_owned(),
        ];
        if method.is_async {
            native_params.push("ffi.Uint64".to_owned());
        }
        for p in &method.params {
            push_dart_direct_param_types(&p.ty, spec, &mut native_params, None, used_opt_pods);
        }
        if method.is_async {
            native_params.push("ffi.Pointer<ffi.NativeFunction<NvAsyncBytesDoneNative>>".to_owned());
            native_params.push("ffi.Pointer<ffi.Void>".to_owned());
        } else {
            if let Some(pod) = ret.sync_out_pod() {
                native_params.push(format!("ffi.Pointer<{}>", dart_direct_c_scalar_native(pod, spec)));
            }
            if ret.uses_sync_ok_sink() {
                native_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
                native_params.push("ffi.Pointer<ffi.Void>".to_owned());
            }
            if ret.uses_sync_err_sink() {
                native_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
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
        emit_dart_host_submit_batch_typedef(out, b);
    }
    writeln!(out);

    writeln!(out, "final class NvMod{pascal}HostOps extends ffi.Struct {{");
    writeln!(out, "  external NvDirectOpsHeader header;");
    writeln!(out, "  external ffi.Pointer<ffi.Void> hostCtx;");
    if m.surface_scoped {
        writeln!(
            out,
            "  external ffi.Pointer<ffi.NativeFunction<NvDirectSurfaceTeardownNative>> onSurfaceTeardown;"
        );
    }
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
            "  external ffi.Pointer<ffi.NativeFunction<NvDirectCancelNative>> cancel;"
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
    if m.surface_scoped {
        writeln!(out, "  void onSurfaceTeardown(NvSurfaceToken surface) {{}}");
    }
    if has_async {
        writeln!(out, "  void cancel(int requestId) {{}}");
    }
    if let Some(ref b) = batch {
        emit_dart_host_batch_methods(out, b, spec);
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "/// Isolate-bound registration of a Dart [Hybrid{pascal}Host] into `NvMod{pascal}HostOps`."
    );
    writeln!(out, "///");
    writeln!(
        out,
        "/// Sync and async-start thunks use `NativeCallable.isolateLocal` and MUST only be invoked"
    );
    writeln!(
        out,
        "/// on the owning isolate thread (the isolate driving `libnv_runtime`)."
    );
    if m.surface_scoped {
        writeln!(
            out,
            "/// `onSurfaceTeardown` uses `NativeCallable.listener` and delivers asynchronously on the owning isolate (safe from any OS thread)."
        );
    }
    if has_async {
        writeln!(
            out,
            "/// `cancel` uses `NativeCallable.listener` and is safe from any OS thread."
        );
    }
    writeln!(
        out,
        "/// Call [close] on the owning isolate: it settles in-flight async ops, unregisters before closing callables, and suppresses late completions."
    );
    writeln!(out, "final class {pascal}HostRegistration {{");
    writeln!(out, "  static const int serviceId = 0x{:08X};", m.interface_id());
    writeln!(out, "  static const Key64 schemaHash = {};", dart_key64_const(m.schema_hash(spec)));
    writeln!(out);
    writeln!(out, "  final Isolate _ownerIsolate = Isolate.current;");
    writeln!(out, "  final Hybrid{pascal}Host _impl;");
    writeln!(out, "  final ffi.Pointer<NvMod{pascal}HostOps> _ops;");
    for (idx, method) in m.methods.iter().enumerate() {
        let mp = to_pascal_case(&method.name);
        writeln!(out, "  ffi.NativeCallable<_{pascal}Host{mp}Native>? _cb{idx};");
    }
    if m.surface_scoped {
        writeln!(out, "  ffi.NativeCallable<NvDirectSurfaceTeardownNative>? _cbTeardown;");
    }
    if has_async {
        writeln!(out, "  ffi.NativeCallable<NvDirectCancelNative>? _cbCancel;");
        writeln!(out, "  final Map<int, void Function(bool)> _inFlight = <int, void Function(bool)>{{}};");
    }
    if batch.is_some() {
        writeln!(out, "  ffi.NativeCallable<_{pascal}HostSubmitBatchNative>? _cbSubmitBatch;");
    }
    writeln!(out, "  NvDirectUnregisterOpsDart? _unregFn;");
    writeln!(out, "  bool _registered = false;");
    writeln!(out, "  bool _closed = false;");
    writeln!(out);

    writeln!(out, "  {pascal}HostRegistration(this._impl) : _ops = NativeHeap.zeroed<NvMod{pascal}HostOps>(ffi.sizeOf<NvMod{pascal}HostOps>()) {{");
    writeln!(out, "    try {{");
    writeln!(out, "      _ops.ref.header");
    writeln!(out, "        ..abiVersion = nvDirectAbiVersion");
    writeln!(out, "        ..structSize = ffi.sizeOf<NvMod{pascal}HostOps>()");
    writeln!(out, "        ..interfaceId = serviceId");
    let reserved_val = if m.surface_scoped {
        "nvDirectOpsFlagSurfaceScoped"
    } else {
        "0"
    };
    writeln!(out, "        ..reserved = {reserved_val}");
    writeln!(out, "        ..schemaHash = schemaHash.toSignedInt();");
    writeln!(out, "      _ops.ref.hostCtx = _ops.cast<ffi.Void>();");
    if m.surface_scoped {
        writeln!(
            out,
            "      final _teardownCallable = ffi.NativeCallable<NvDirectSurfaceTeardownNative>.listener(_thunkSurfaceTeardown)..keepIsolateAlive = false;"
        );
        writeln!(out, "      _cbTeardown = _teardownCallable;");
        writeln!(out, "      _ops.ref.onSurfaceTeardown = _teardownCallable.nativeFunction;");
    }
    for (idx, method) in m.methods.iter().enumerate() {
        let mp = to_pascal_case(&method.name);
        let field = dart_ident(&to_camel_case(&method.name));
        writeln!(
            out,
            "      final _callable{idx} = ffi.NativeCallable<_{pascal}Host{mp}Native>.isolateLocal(_thunk{idx}, exceptionalReturn: -8);"
        );
        writeln!(out, "      _cb{idx} = _callable{idx};");
        writeln!(out, "      _ops.ref.{field} = _callable{idx}.nativeFunction;");
    }
    if has_async {
        writeln!(
            out,
            "      final _cancelCallable = ffi.NativeCallable<NvDirectCancelNative>.listener(_thunkCancel)..keepIsolateAlive = false;"
        );
        writeln!(out, "      _cbCancel = _cancelCallable;");
        writeln!(out, "      _ops.ref.cancel = _cancelCallable.nativeFunction;");
    }
    if batch.is_some() {
        writeln!(
            out,
            "      final _batchCallable = ffi.NativeCallable<_{pascal}HostSubmitBatchNative>.isolateLocal(_thunkSubmitBatch, exceptionalReturn: -8);"
        );
        writeln!(out, "      _cbSubmitBatch = _batchCallable;");
        writeln!(out, "      _ops.ref.submitBatch = _batchCallable.nativeFunction;");
    }
    writeln!(out, "    }} on Object {{");
    writeln!(out, "      _closeNativeResources();");
    writeln!(out, "      rethrow;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);

    writeln!(out, "  ffi.Pointer<NvMod{pascal}HostOps> get opsPointer => _ops;");
    writeln!(out, "  bool get isClosed => _closed;");
    writeln!(out, "  bool get isRegistered => !_closed && _registered;");
    writeln!(out);
    writeln!(
        out,
        "  int registerWith(NvDirectRegisterOpsDart regFn, {{NvDirectUnregisterOpsDart? unregFn}}) {{"
    );
    writeln!(out, "    if (Isolate.current != _ownerIsolate) {{");
    writeln!(
        out,
        "      throw StateError('{pascal}HostRegistration.registerWith called from non-owning isolate');"
    );
    writeln!(out, "    }}");
    writeln!(out, "    if (_closed) return ModStatus.nullHandle.code;");
    writeln!(out, "    if (_registered) return ModStatus.invalidArg.code;");
    writeln!(
        out,
        "    final rc = regFn(serviceId, schemaHash.toSignedInt(), _ops.cast<ffi.Void>(), ffi.sizeOf<NvMod{pascal}HostOps>());"
    );
    writeln!(out, "    if (rc >= 0) {{");
    writeln!(out, "      _unregFn = unregFn;");
    writeln!(out, "      _registered = true;");
    writeln!(out, "    }}");
    writeln!(out, "    return rc;");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  void _closeNativeResources() {{");
    for idx in 0..m.methods.len() {
        writeln!(out, "    _cb{idx}?.close();");
        writeln!(out, "    _cb{idx} = null;");
    }
    if m.surface_scoped {
        writeln!(out, "    _cbTeardown?.close();");
        writeln!(out, "    _cbTeardown = null;");
    }
    if has_async {
        writeln!(out, "    _cbCancel?.close();");
        writeln!(out, "    _cbCancel = null;");
    }
    if batch.is_some() {
        writeln!(out, "    _cbSubmitBatch?.close();");
        writeln!(out, "    _cbSubmitBatch = null;");
    }
    writeln!(out, "    NativeHeap.free(_ops);");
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
    writeln!(out, "    _closeNativeResources();");
    writeln!(out, "  }}");
    writeln!(out);

    for (idx, method) in m.methods.iter().enumerate() {
        emit_dart_host_thunk(out, idx, method, spec, used_opt_pods);
    }
    if m.surface_scoped {
        writeln!(
            out,
            "  void _thunkSurfaceTeardown(ffi.Pointer<ffi.Void> _, NvSurfaceToken surface) {{"
        );
        writeln!(out, "    if (_closed || surface.surfaceId == 0) return;");
        writeln!(out, "    try {{ _impl.onSurfaceTeardown(surface); }} on Object catch (_) {{}}");
        writeln!(out, "  }}");
    }
    if has_async {
        writeln!(
            out,
            "  void _thunkCancel(ffi.Pointer<ffi.Void> _, NvSurfaceToken _s, int requestId) {{"
        );
        writeln!(out, "    if (_closed) return;");
        writeln!(out, "    final _abort = _inFlight.remove(requestId);");
        writeln!(out, "    if (_abort != null) {{");
        writeln!(out, "      _abort(false);");
        writeln!(out, "    }} else {{");
        writeln!(out, "      try {{ _impl.cancel(requestId); }} on Object catch (_) {{}}");
        writeln!(out, "    }}");
        writeln!(out, "  }}");
    }
    if let Some(ref b) = batch {
        emit_dart_host_submit_batch_thunk(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);
}
