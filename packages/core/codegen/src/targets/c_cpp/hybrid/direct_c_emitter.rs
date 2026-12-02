//! Pure C11 Direct-First Hybrid ABI emitter (`<Stem>HybridAbi.generated.h` additions):
//! - `NVE_MOD_<UPPER>_{SERVICE_ID,SCHEMA_HASH,METHOD_*,EVENT_*}` constants
//! - `impl = "rust"` direct `NVE_API nve_mod_<snake>_*` prototypes
//! - `impl = "host"` `NveMod<Name>HostOps` structs + `NVE_STATIC_ASSERT` offset locks +
//!   header-only `static inline` register / event / async-completion helpers.

use crate::naming::{c_field_ident, to_snake_case};
use crate::schema::hybrid::{HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param, mod_c_fn_name,
    mod_event_id_const, mod_host_ops_name, mod_method_id_const, mod_schema_hash_const,
    mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::direct_batch::{emit_c11_host_submit_batch_slot, emit_c11_rust_submit_batch_proto};
use super::type_helpers::c_value_type;

fn c11_direct_scalar_type(ty: &HybridType, spec: &HybridFileSpec) -> String {
    match ty {
        HybridType::Bool => "uint8_t".to_owned(),
        HybridType::ModStatus => "int32_t".to_owned(),
        other => c_value_type(other, spec).unwrap_or_else(|| "uint32_t".to_owned()),
    }
}

pub(crate) fn push_c11_direct_params(
    out: &mut Vec<String>,
    name: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) {
    let pn = c_field_ident(name);
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => {
            out.push(format!("{} {pn}", c11_direct_scalar_type(ty, spec)));
        }
        DirectParamKind::OptPod { suffix, .. } => {
            out.push(format!("NveHybridOpt{suffix} {pn}"));
        }
        DirectParamKind::Str | DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
            out.push(format!("const uint8_t* {pn}_ptr"));
            out.push(format!("size_t {pn}_len"));
        }
        DirectParamKind::OptStr | DirectParamKind::OptBytes => {
            out.push(format!("uint8_t {pn}_is_some"));
            out.push(format!("const uint8_t* {pn}_ptr"));
            out.push(format!("size_t {pn}_len"));
        }
    }
}

fn c11_method_tail_params(out: &mut Vec<String>, ret: &DirectReturnSpec, spec: &HybridFileSpec) {
    if ret.is_async {
        out.push("NveAsyncBytesDone on_done".to_owned());
        out.push("void* done_ctx".to_owned());
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            out.push(format!("{}* out_ok", c11_direct_scalar_type(pod, spec)));
        }
        if ret.uses_sync_ok_sink() {
            out.push("NveBytesSink on_ok".to_owned());
            out.push("void* ok_ctx".to_owned());
        }
        if ret.uses_sync_err_sink() {
            out.push("NveBytesSink on_err".to_owned());
            out.push("void* err_ctx".to_owned());
        }
    }
}

fn c11_return_type(ret: &DirectReturnSpec, spec: &HybridFileSpec) -> String {
    if ret.returns_status_i32() {
        return "int32_t".to_owned();
    }
    match &ret.ok {
        DirectOkKind::Void => "void".to_owned(),
        DirectOkKind::Scalar(ty) => c11_direct_scalar_type(ty, spec),
        DirectOkKind::OptPod { suffix, .. } => format!("NveHybridOpt{suffix}"),
        _ => "int32_t".to_owned(),
    }
}

pub(super) fn emit_c11_direct_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    writeln!(
        out,
        "#define {svc_const} UINT32_C(0x{:08X})",
        m.interface_id().raw()
    );
    writeln!(
        out,
        "#define {hash_const} UINT64_C(0x{:016X})",
        m.schema_hash(spec)
    );
    for (idx, method) in m.methods.iter().enumerate() {
        writeln!(
            out,
            "#define {} UINT32_C({})",
            mod_method_id_const(&m.name, &method.name),
            idx + 1
        );
    }
    for (idx, ev) in m.events.iter().enumerate() {
        writeln!(
            out,
            "#define {} UINT32_C({})",
            mod_event_id_const(&m.name, &ev.name),
            idx + 1
        );
    }
    writeln!(out);

    match m.implementation {
        HybridImpl::Rust => emit_c11_direct_rust_protos(out, m, spec),
        HybridImpl::Host => emit_c11_direct_host_ops(out, m, spec),
    }
}

fn emit_c11_direct_rust_protos(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    writeln!(
        out,
        "NVE_API uint32_t {}(void);",
        mod_c_fn_name(&m.name, "abi_version")
    );
    writeln!(
        out,
        "NVE_API uint64_t {}(void);",
        mod_c_fn_name(&m.name, "schema_hash")
    );
    if !m.stateless {
        writeln!(
            out,
            "NVE_API NveAppHandle {}(void);",
            mod_c_fn_name(&m.name, "create")
        );
        writeln!(
            out,
            "NVE_API void {}(NveAppHandle handle);",
            mod_c_fn_name(&m.name, "destroy")
        );
    }
    for method in &m.methods {
        let ret = DirectReturnSpec::classify(method, spec);
        let c_name = mod_c_fn_name(&m.name, &method.name);
        let mut params = Vec::new();
        if !m.stateless {
            params.push("NveAppHandle handle".to_owned());
        }
        if method.is_async {
            params.push("uint64_t request_id".to_owned());
        }
        for p in &method.params {
            push_c11_direct_params(&mut params, &p.name, &p.ty, spec);
        }
        c11_method_tail_params(&mut params, &ret, spec);
        let plist = if params.is_empty() {
            "void".to_owned()
        } else {
            params.join(", ")
        };
        writeln!(
            out,
            "NVE_API {} {c_name}({plist});",
            c11_return_type(&ret, spec)
        );
        if method.is_async {
            let cancel_p = if m.stateless {
                "uint64_t request_id"
            } else {
                "NveAppHandle handle, uint64_t request_id"
            };
            writeln!(out, "NVE_API void {c_name}_cancel({cancel_p});");
        }
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_c11_rust_submit_batch_proto(out, b);
    }
    writeln!(out);
}

fn emit_c11_direct_host_ops(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let ops = mod_host_ops_name(&m.name);
    let snake = to_snake_case(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);

    writeln!(out, "typedef struct {ops} {{");
    writeln!(out, "  uint32_t abi_version;");
    writeln!(out, "  uint32_t struct_size;");
    writeln!(out, "  NveInterfaceId interface_id;");
    writeln!(out, "  uint32_t reserved;");
    writeln!(out, "  uint64_t schema_hash;");
    writeln!(out, "  void* host_ctx;");
    if m.surface_scoped {
        writeln!(out, "  NveDirectSurfaceTeardownFn on_surface_teardown;");
    }
    for method in &m.methods {
        emit_c11_host_op_slot(out, method, spec);
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if has_async {
        writeln!(out, "  NveDirectCancelFn cancel;");
    }
    if let Some(ref b) = batch {
        emit_c11_host_submit_batch_slot(out, b);
    }
    writeln!(out, "}} {ops};");
    writeln!(
        out,
        "NVE_STATIC_ASSERT(offsetof({ops}, abi_version) == 0u, \"{ops}::abi_version offset\");"
    );
    writeln!(
        out,
        "NVE_STATIC_ASSERT(offsetof({ops}, struct_size) == 4u, \"{ops}::struct_size offset\");"
    );
    writeln!(
        out,
        "NVE_STATIC_ASSERT(offsetof({ops}, interface_id) == 8u, \"{ops}::interface_id offset\");"
    );
    writeln!(
        out,
        "NVE_STATIC_ASSERT(offsetof({ops}, schema_hash) == 16u, \"{ops}::schema_hash offset\");"
    );
    writeln!(
        out,
        "NVE_STATIC_ASSERT(offsetof({ops}, host_ctx) == 24u, \"{ops}::host_ctx offset\");"
    );
    let td_slots = usize::from(m.surface_scoped);
    if m.surface_scoped {
        writeln!(
            out,
            "NVE_STATIC_ASSERT(offsetof({ops}, on_surface_teardown) == 24u + sizeof(void*), \"{ops}::on_surface_teardown offset\");"
        );
    }
    let ptr_fields = 1usize + td_slots + m.methods.len() + usize::from(has_async) + usize::from(batch.is_some());
    if batch.is_some() {
        let sb_idx = 1usize + td_slots + m.methods.len() + usize::from(has_async);
        writeln!(
            out,
            "NVE_STATIC_ASSERT(offsetof({ops}, submit_batch) == 24u + {sb_idx}u * sizeof(void*), \"{ops}::submit_batch offset\");"
        );
    }
    writeln!(
        out,
        "NVE_STATIC_ASSERT(sizeof({ops}) == ((24u + {ptr_fields}u * sizeof(void*) + NVE_ALIGNOF({ops}) - 1u) & ~(NVE_ALIGNOF({ops}) - 1u)), \"{ops} total size\");"
    );
    writeln!(out);

    let expected_reserved = if m.surface_scoped {
        "NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED"
    } else {
        "0u"
    };
    writeln!(
        out,
        "static inline int32_t nve_mod_{snake}_register(NveDirectRegisterOpsFn reg_fn, const {ops}* ops) {{"
    );
    writeln!(out, "  if (!reg_fn || !ops) return NVE_MOD_INVALID_ARG;");
    writeln!(
        out,
        "  if (ops->abi_version != NVE_DIRECT_ABI_VERSION || ops->struct_size != (uint32_t)sizeof({ops}) || ops->interface_id != {svc_const} || ops->reserved != {expected_reserved} || ops->schema_hash != {hash_const}) return NVE_MOD_SCHEMA_MISMATCH;"
    );
    writeln!(
        out,
        "  return reg_fn({svc_const}, {hash_const}, (const void*)ops, sizeof({ops}));"
    );
    writeln!(out, "}}");
    writeln!(out);
    writeln!(
        out,
        "static inline uint32_t nve_mod_{snake}_unregister(NveDirectUnregisterOpsFn unreg_fn, const {ops}* ops) {{"
    );
    writeln!(out, "  if (!unreg_fn || !ops) return 0u;");
    writeln!(
        out,
        "  return unreg_fn({svc_const}, {hash_const}, (const void*)ops);"
    );
    writeln!(out, "}}");
    writeln!(out);

    for ev in &m.events {
        let ev_snake = to_snake_case(&ev.name);
        let ev_const = mod_event_id_const(&m.name, &ev.name);
        let flags = if ev.retained {
            "NVE_DIRECT_EVENT_FLAG_RETAINED"
        } else {
            "0u"
        };
        writeln!(
            out,
            "static inline int32_t nve_mod_{snake}_push_{ev_snake}_raw(NveDirectEventSink sink, NveSurfaceToken target, const uint8_t* ptr, size_t len) {{"
        );
        writeln!(out, "  if (!sink.emit_fn) return NVE_MOD_UNSUPPORTED;");
        writeln!(
            out,
            "  if (target.surface_id == 0u) target.reload_gen = 0u;"
        );
        writeln!(
            out,
            "  return sink.emit_fn(sink.sink_ctx, target, {svc_const}, {ev_const}, {flags}, len == 0u ? NULL : ptr, len);"
        );
        writeln!(out, "}}");
    }
    if !m.events.is_empty() {
        writeln!(out);
    }

    for method in m.methods.iter().filter(|mt| mt.is_async) {
        let m_snake = to_snake_case(&method.name);
        writeln!(
            out,
            "static inline void nve_mod_{snake}_{m_snake}_complete_raw(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id, int32_t status, const uint8_t* ptr, size_t len) {{"
        );
        writeln!(
            out,
            "  if (on_done) on_done(ctx, request_id, status, len == 0u ? NULL : ptr, len);"
        );
        writeln!(out, "}}");
        let ret = DirectReturnSpec::classify(method, spec);
        if ret.is_option_ok() {
            writeln!(
                out,
                "static inline void nve_mod_{snake}_{m_snake}_complete_none(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id) {{"
            );
            writeln!(
                out,
                "  if (on_done) on_done(ctx, request_id, NVE_MOD_OK_NONE, NULL, 0u);"
            );
            writeln!(out, "}}");
        }
        writeln!(
            out,
            "static inline void nve_mod_{snake}_{m_snake}_complete_err(NveAsyncBytesDone on_done, void* ctx, uint64_t request_id, int32_t err_code) {{"
        );
        writeln!(
            out,
            "  if (on_done) on_done(ctx, request_id, err_code < 0 ? err_code : NVE_MOD_INTERNAL_ERROR, NULL, 0u);"
        );
        writeln!(out, "}}");
    }
    if has_async {
        writeln!(out);
    }
}

fn emit_c11_host_op_slot(
    out: &mut CodeWriter,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let ret = DirectReturnSpec::classify(method, spec);
    let mut params = vec!["void* host_ctx".to_owned(), "NveSurfaceToken surface".to_owned()];
    if method.is_async {
        params.push("uint64_t request_id".to_owned());
    }
    for p in &method.params {
        push_c11_direct_params(&mut params, &p.name, &p.ty, spec);
    }
    c11_method_tail_params(&mut params, &ret, spec);
    writeln!(
        out,
        "  int32_t (*{})({});",
        c_field_ident(&method.name),
        params.join(", ")
    );
}
