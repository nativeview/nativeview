//! Dart (`dart:ffi`) Direct-First `impl = "rust"` client emitter:
//! - Emits `abstract interface class Hybrid<Pascal>Spec`, `<Pascal>DirectClient`
//!   supporting both synchronous calls (via hoisted isolate-local `DirectBytesSink`) and
//!   asynchronous `Future<T>` calls (via thread-safe `DirectAsyncBridge` + `<method>Cancel`)
//! - Delegates `impl = "host"` modules to [`super::host`] and wire/event helpers to
//!   [`super::codec`].

mod methods;

use std::collections::BTreeSet;

use crate::naming::{to_pascal_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind};
use crate::schema::hybrid::{HybridFileSpec, HybridImpl, HybridModuleSpec};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{DirectClientModel, DirectOkKind, DirectReturnSpec, mod_c_fn_name};
use crate::writer::CodeWriter;

use super::super::pod_abi::pod_opt_struct_name;
use super::super::type_helpers::{
    dart_direct_method_sig, dart_key64_const, emit_dart_bytes_param_doc,
};
use super::batch::{
    emit_dart_batch_builder, emit_dart_client_submit_batch_lookup,
    emit_dart_client_submit_batch_method, emit_dart_client_submit_batch_typedefs,
};
use super::client::{emit_dart_host_to_client_adapter, emit_dart_unified_client};
use super::codec::{
    dart_direct_c_scalar_dart, dart_direct_c_scalar_native, emit_dart_module_event,
    push_dart_direct_param_types,
};
use super::host::emit_dart_direct_host_module;
use methods::{emit_dart_direct_async_method, emit_dart_direct_sync_method};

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
    if !m.stateless {
        writeln!(out, "typedef _{pascal}CreateNative = ffi.Pointer<ffi.Void> Function();");
        writeln!(out, "typedef _{pascal}CreateDart = ffi.Pointer<ffi.Void> Function();");
        writeln!(out, "typedef _{pascal}DestroyNative = ffi.Void Function(ffi.Pointer<ffi.Void>);");
        writeln!(out, "typedef _{pascal}DestroyDart = void Function(ffi.Pointer<ffi.Void>);");
    }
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
        emit_dart_bytes_param_doc(out, "  ", &method.params);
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
        writeln!(out, "  final _{pascal}DestroyDart _destroy;");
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
            "    final _create = library.lookupFunction<_{pascal}CreateNative, _{pascal}CreateDart>('{0}');",
            mod_c_fn_name(&m.name, "create")
        );
        writeln!(
            out,
            "    final _destroy = library.lookupFunction<_{pascal}DestroyNative, _{pascal}DestroyDart>('{0}');",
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
