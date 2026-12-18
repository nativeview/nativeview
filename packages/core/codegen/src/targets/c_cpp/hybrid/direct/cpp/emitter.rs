//! C++20 Direct-First Hybrid emitter (`<Stem>HybridSpec.generated.hpp` additions):
//! - Module `#[event]` structs (`<Pascal><Event>Event`) + `encode_wire` / `decode_wire`
//! - `impl = "rust"` `<Pascal>DirectClient` (zero `free_bytes`, stack `BytesSinkCollector`)
//! - Delegates `impl = "host"` to [`super::host`].

use crate::naming::{cpp_ident, to_camel_case, to_pascal_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectClientModel, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    mod_c_fn_name, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::batch::{emit_cpp_batch_builder, emit_cpp_direct_client_submit_batch};
use super::client::emit_cpp_unified_client;
use super::host::emit_cpp_direct_host;
use super::super::codec::{emit_cpp_wire_read, emit_cpp_wire_write};
use super::super::super::type_helpers::{cpp_method_signature, cpp_owned_type, cpp_param_type};

pub(crate) fn emit_cpp_direct_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    for ev in &m.events {
        emit_cpp_module_event(out, api, &pascal, ev, spec);
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_cpp_batch_builder(out, b, spec);
    }
    match m.implementation {
        HybridImpl::Rust => emit_cpp_direct_rust_client(out, m, spec),
        HybridImpl::Host => {
            emit_cpp_direct_host(out, m, spec);
            api.push(
                format!("{pascal}Provider"),
                GeneratedApiKind::HostProtocol,
                format!("class {pascal}Provider"),
                m.doc.as_deref(),
            );
        }
    }
    if let Some(model) = DirectClientModel::from_module(m, spec) {
        emit_cpp_unified_client(out, api, &model, spec);
    }
}

fn emit_cpp_module_event(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    pascal: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    let ev_name = format!("{pascal}{}Event", to_pascal_case(&ev.name));
    write_triple_slash_doc(out, "", ev.doc.as_deref());
    writeln!(out, "struct {ev_name} {{");
    api.push(&ev_name, GeneratedApiKind::Struct, format!("struct {ev_name}"), ev.doc.as_deref());
    for p in &ev.params {
        let pty = cpp_owned_type(&p.ty);
        let pname = cpp_ident(&p.name);
        writeln!(out, "  {pty} {pname}{{}};");
        api.push_member(
            &ev_name,
            &pname,
            GeneratedApiKind::Field,
            format!("{pty} {pname}"),
            None,
        );
    }
    let w_arg = if ev.params.is_empty() { "/*w*/" } else { "w" };
    let r_arg = if ev.params.is_empty() { "/*r*/" } else { "r" };
    writeln!(out, "  void encode_wire(WireWriter& {w_arg}) const {{");
    for p in &ev.params {
        emit_cpp_wire_write(out, "    ", "w", &format!("this->{}", cpp_ident(&p.name)), &p.ty, spec);
    }
    writeln!(out, "  }}");
    writeln!(out, "  static {ev_name} decode_wire(WireReader& {r_arg}) {{");
    writeln!(out, "    {ev_name} out{{}};");
    for p in &ev.params {
        emit_cpp_wire_read(out, "    ", "r", &format!("out.{}", cpp_ident(&p.name)), &p.ty, spec);
    }
    writeln!(out, "    return out;");
    writeln!(out, "  }}");
    writeln!(out, "}};");
    writeln!(out);
}

pub(crate) fn cpp_direct_async_sig(method: &HybridMethodSpec, with_surface: bool) -> String {
    let mname = cpp_ident(&to_camel_case(&method.name));
    let ret = match &method.return_type {
        HybridType::Result { ok, .. } => cpp_owned_type(ok),
        other => cpp_owned_type(other),
    };
    let mut params = Vec::new();
    if with_surface {
        params.push("NvSurfaceToken surface".to_owned());
    }
    params.push("uint64_t request_id".to_owned());
    for p in &method.params {
        params.push(format!("{} {}", cpp_param_type(&p.ty), cpp_ident(&p.name)));
    }
    let cb = if ret == "void" {
        "std::function<void(int32_t)> on_done".to_owned()
    } else {
        format!("std::function<void(int32_t, {ret})> on_done")
    };
    params.push(cb);
    format!("void {mname}({})", params.join(", "))
}

fn emit_cpp_direct_rust_client(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    writeln!(out, "class Hybrid{pascal}Spec {{");
    writeln!(out, " public:");
    writeln!(out, "  virtual ~Hybrid{pascal}Spec() = default;");
    for method in &m.methods {
        if method.is_async {
            let mname = cpp_ident(&to_camel_case(&method.name));
            writeln!(out, "  virtual {} = 0;", cpp_direct_async_sig(method, false));
            writeln!(out, "  virtual void {mname}Cancel(uint64_t /*request_id*/) noexcept {{}}");
        } else {
            writeln!(out, "  virtual {} = 0;", cpp_method_signature(method));
        }
    }
    writeln!(out, "}};");
    writeln!(out);

    writeln!(out, "class {pascal}DirectClient final : public Hybrid{pascal}Spec {{");
    writeln!(out, " public:");
    writeln!(out, "  static constexpr uint32_t kServiceId = {svc_const};");
    writeln!(out, "  static constexpr uint64_t kSchemaHash = {hash_const};");
    writeln!(out, "  {pascal}DirectClient() {{");
    writeln!(
        out,
        "    if ({}() != NV_DIRECT_ABI_VERSION || {}() != kSchemaHash) throw DirectError(NV_MOD_SCHEMA_MISMATCH, \"direct schema hash mismatch for {pascal}\");",
        mod_c_fn_name(&m.name, "abi_version"),
        mod_c_fn_name(&m.name, "schema_hash")
    );
    if !m.stateless {
        writeln!(out, "    handle_ = {}();", mod_c_fn_name(&m.name, "create"));
        writeln!(out, "    if (!handle_) throw DirectError(NV_MOD_NULL_HANDLE, \"failed to create {pascal}\");");
    }
    writeln!(out, "  }}");
    if !m.stateless {
        writeln!(out, "  {pascal}DirectClient(const {pascal}DirectClient&) = delete;");
        writeln!(out, "  {pascal}DirectClient& operator=(const {pascal}DirectClient&) = delete;");
        writeln!(out, "  ~{pascal}DirectClient() override {{ if (handle_) {{ {}(handle_); handle_ = nullptr; }} }}", mod_c_fn_name(&m.name, "destroy"));
    }
    for method in &m.methods {
        emit_cpp_direct_client_method(out, m, method, spec);
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_cpp_direct_client_submit_batch(out, b);
    }
    if !m.stateless {
        writeln!(out, "  [[nodiscard]] NvAppHandle rawHandle() const noexcept {{ return handle_; }}");
        writeln!(out, " private:");
        writeln!(out, "  NvAppHandle handle_ = nullptr;");
    }
    writeln!(out, "}};");
    writeln!(out);
}

fn emit_cpp_direct_client_method(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let c_fn = mod_c_fn_name(&m.name, &method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    if method.is_async {
        writeln!(out, "  {} override {{", cpp_direct_async_sig(method, false));
        emit_cpp_direct_async_client_body(out, m, method, &c_fn, &ret, spec);
        writeln!(out, "  }}");
        let mname = cpp_ident(&to_camel_case(&method.name));
        writeln!(out, "  void {mname}Cancel(uint64_t request_id) noexcept override {{");
        if m.stateless {
            writeln!(out, "    {c_fn}_cancel(request_id);");
        } else {
            writeln!(out, "    {c_fn}_cancel(handle_, request_id);");
        }
        writeln!(out, "  }}");
        return;
    }

    writeln!(out, "  {} override {{", cpp_method_signature(method));
    let mut args = Vec::new();
    if !m.stateless {
        args.push("handle_".to_owned());
    }
    emit_cpp_direct_call_args(out, "    ", &method.params, &mut args, spec);

    if !ret.returns_status_i32() {
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "    {c_fn}({});", args.join(", ")),
            DirectOkKind::Scalar(ty) => {
                writeln!(out, "    const auto _raw = {c_fn}({});", args.join(", "));
                writeln!(out, "    return {};", cpp_from_c11_scalar("_raw", ty));
            }
            DirectOkKind::OptPod { inner, .. } => {
                writeln!(out, "    const auto _raw = {c_fn}({});", args.join(", "));
                writeln!(out, "    if (_raw.is_some > 1u) throw DirectError(NV_MOD_CODEC, \"invalid OptPod is_some byte\");");
                writeln!(out, "    if (_raw.is_some == 0u) return std::nullopt;");
                writeln!(out, "    return {};", cpp_from_c11_scalar("_raw.value", inner));
            }
            _ => {}
        }
        writeln!(out, "  }}");
        return;
    }

    if let Some(pod) = ret.sync_out_pod() {
        let c_pod = c11_pod_type(pod);
        writeln!(out, "    {c_pod} _out_raw{{}};");
        args.push("&_out_raw".to_owned());
    }
    if ret.uses_sync_ok_sink() {
        writeln!(out, "    BytesSinkCollector _ok_sink;");
        args.push("&BytesSinkCollector::callback".to_owned());
        args.push("&_ok_sink".to_owned());
    }
    if ret.uses_sync_err_sink() {
        writeln!(out, "    BytesSinkCollector _err_sink;");
        args.push("&BytesSinkCollector::callback".to_owned());
        args.push("&_err_sink".to_owned());
    }
    writeln!(out, "    const int32_t _st = {c_fn}({});", args.join(", "));
    if ret.uses_sync_ok_sink() {
        writeln!(out, "    if (_ok_sink.violated()) throw DirectError(NV_MOD_CODEC, \"direct FFI sink protocol violation\");");
    }
    if ret.uses_sync_err_sink() {
        writeln!(out, "    if (_err_sink.violated()) throw DirectError(NV_MOD_CODEC, \"direct FFI err sink protocol violation\");");
        writeln!(out, "    if (_st < 0) throw DirectError(_st, _err_sink.called() ? _err_sink.take_string() : \"direct FFI error\");");
    } else {
        writeln!(out, "    if (_st < 0) throw DirectError(_st, \"direct FFI status error\");");
    }
    if ret.is_option_ok() {
        writeln!(out, "    if (_st == NV_MOD_OK_NONE) {{");
        if ret.uses_sync_ok_sink() {
            writeln!(out, "      if (_ok_sink.called()) throw DirectError(NV_MOD_CODEC, \"OkNone with sink call\");");
        }
        writeln!(out, "      return std::nullopt;");
        writeln!(out, "    }}");
    }
    writeln!(out, "    if (_st != NV_MOD_OK) throw DirectError(NV_MOD_CODEC, \"unexpected direct FFI status\");");
    if ret.uses_sync_ok_sink() {
        writeln!(out, "    if (!_ok_sink.called()) throw DirectError(NV_MOD_CODEC, \"Ok without sink call\");");
    }
    match &ret.ok {
        DirectOkKind::Void => {}
        DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => {
            writeln!(out, "    return {};", cpp_from_c11_scalar("_out_raw", ty));
        }
        DirectOkKind::Str | DirectOkKind::OptStr => writeln!(out, "    return _ok_sink.take_string();"),
        DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "    return _ok_sink.take_bytes();"),
        DirectOkKind::WireEncoded(ty) | DirectOkKind::OptWireEncoded(ty) => {
            writeln!(out, "    WireReader _r(_ok_sink.bytes());");
            writeln!(out, "    {} _val{{}};", cpp_owned_type(ty));
            emit_cpp_wire_read(out, "    ", "_r", "_val", ty, spec);
            writeln!(out, "    if (!_r.require_end()) throw DirectError(NV_MOD_CODEC, \"wire decode failed\");");
            writeln!(out, "    return _val;");
        }
    }
    writeln!(out, "  }}");
}

fn emit_cpp_direct_async_client_body(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    c_fn: &str,
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) {
    let ok_ty = cpp_owned_type(ret.ok_hybrid_type(method));
    let mut args = Vec::new();
    if !m.stateless {
        args.push("handle_".to_owned());
    }
    args.push("request_id".to_owned());
    // Encode all arguments BEFORE allocating DirectAsyncBox so encode errors throw cleanly with zero leaks.
    emit_cpp_direct_call_args(out, "    ", &method.params, &mut args, spec);
    writeln!(
        out,
        "    auto _deliver = [cb = std::move(on_done)](uint64_t, int32_t st, const uint8_t* ptr, size_t len) mutable {{"
    );
    writeln!(out, "      if (!cb) return;");
    writeln!(out, "      if (!nv::host::valid_slice(ptr, len)) {{ st = NV_MOD_CODEC; len = 0u; ptr = nullptr; }}");
    if ok_ty == "void" {
        writeln!(out, "      if (st == NV_MOD_OK && len != 0u) {{ st = NV_MOD_CODEC; }}");
        writeln!(out, "      else if (st > 0) {{ st = NV_MOD_CODEC; }}");
        writeln!(out, "      cb(st);");
    } else {
        writeln!(out, "      {ok_ty} val{{}};");
        if ret.is_option_ok() {
            writeln!(out, "      if (st == NV_MOD_OK_NONE) {{");
            writeln!(out, "        if (len != 0u) {{ st = NV_MOD_CODEC; }}");
            writeln!(out, "        cb(st, std::nullopt);");
            writeln!(out, "        return;");
            writeln!(out, "      }}");
        }
        writeln!(out, "      if (st == NV_MOD_OK) {{");
        match &ret.ok {
            DirectOkKind::Str | DirectOkKind::OptStr => {
                writeln!(out, "        if (len > 0u && !nv_utf8_valid(ptr, len)) {{ st = NV_MOD_CODEC; }} else {{ val = std::string(len ? reinterpret_cast<const char*>(ptr) : \"\", len); }}");
            }
            DirectOkKind::Bytes | DirectOkKind::OptBytes => {
                writeln!(out, "        if (len > 0u) val = std::vector<uint8_t>(ptr, ptr + len);");
            }
            DirectOkKind::Scalar(ty)
            | DirectOkKind::WireEncoded(ty)
            | DirectOkKind::OptPod { inner: ty, .. }
            | DirectOkKind::OptWireEncoded(ty) => {
                writeln!(out, "        WireReader r(len == 0u ? std::span<const uint8_t>{{}} : std::span<const uint8_t>(ptr, len));");
                writeln!(out, "        {} inner{{}};", cpp_owned_type(ty));
                emit_cpp_wire_read(out, "        ", "r", "inner", ty, spec);
                writeln!(out, "        if (!r.require_end()) {{ st = NV_MOD_CODEC; }} else {{ val = std::move(inner); }}");
            }
            DirectOkKind::Void => {}
        }
        writeln!(out, "      }} else if (st > 0) {{");
        writeln!(out, "        st = NV_MOD_CODEC;");
        writeln!(out, "      }}");
        writeln!(out, "      cb(st, std::move(val));");
    }
    writeln!(out, "    }};");
    writeln!(out, "    using _BoxTy = DirectAsyncBox<decltype(_deliver)>;");
    writeln!(out, "    auto _box = _BoxTy::create(std::move(_deliver));");
    writeln!(out, "    void* _raw_ctx = _BoxTy::retain_raw(_box);");
    args.push("&_BoxTy::trampoline".to_owned());
    args.push("_raw_ctx".to_owned());
    writeln!(out, "    const int32_t _st = {c_fn}({});", args.join(", "));
    writeln!(out, "    _box->finish_start(_raw_ctx, request_id, _st);");
}

pub(crate) fn c11_pod_type(ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => "uint8_t".to_owned(),
        HybridType::ModStatus => "int32_t".to_owned(),
        HybridType::Handle(_) => "uint64_t".to_owned(),
        HybridType::Enum(e) => format!("NvHybrid{e}"),
        HybridType::Struct(s) => format!("NvHybrid{s}"),
        other => cpp_owned_type(other),
    }
}

pub(crate) fn cpp_from_c11_scalar(expr: &str, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => format!("nv::host::decode_bool_abi({expr})"),
        HybridType::Enum(e) => format!("decode_{e}({expr})"),
        HybridType::ModStatus => format!("nv::host::decode_mod_status_abi({expr})"),
        HybridType::Struct(s) => format!("{s}::from_abi({expr})"),
        HybridType::Handle(h) => format!(
            "([](uint64_t _nv_h) {{ if (_nv_h == 0u) throw DirectError(NV_MOD_CODEC, \"zero {h} returned from FFI\"); return {h}(_nv_h); }})({expr})"
        ),
        _ => expr.to_owned(),
    }
}

pub(crate) fn cpp_to_c11_scalar(expr: &str, ty: &HybridType) -> String {
    match ty {
        HybridType::Bool => format!("static_cast<uint8_t>({expr} ? 1u : 0u)"),
        HybridType::Enum(e) => format!("static_cast<NvHybrid{e}>({expr})"),
        HybridType::ModStatus => format!("static_cast<int32_t>({expr})"),
        HybridType::Struct(_) => format!("{expr}.to_abi()"),
        HybridType::Handle(_) => format!(
            "([](const auto& _nv_h) {{ const auto _nv_r = _nv_h.require_raw(); if (!_nv_r) throw _nv_r.error(); return *_nv_r; }})({expr})"
        ),
        _ => expr.to_owned(),
    }
}

fn emit_cpp_direct_call_args(
    out: &mut CodeWriter,
    indent: &str,
    params: &[crate::schema::hybrid::HybridParamSpec],
    args: &mut Vec<String>,
    spec: &HybridFileSpec,
) {
    for (idx, p) in params.iter().enumerate() {
        let pn = cpp_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => args.push(cpp_to_c11_scalar(&pn, &p.ty)),
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(out, "{indent}NvHybridOpt{suffix} _opt{idx}{{}};");
                writeln!(out, "{indent}if ({pn}.has_value()) {{ _opt{idx}.is_some = 1u; _opt{idx}.value = {}; }}", cpp_to_c11_scalar(&format!("(*{pn})"), &inner));
                args.push(format!("_opt{idx}"));
            }
            DirectParamKind::Str => {
                args.push(format!("{pn}.empty() ? nullptr : reinterpret_cast<const uint8_t*>({pn}.data())"));
                args.push(format!("{pn}.size()"));
            }
            DirectParamKind::Bytes => {
                args.push(format!("{pn}.empty() ? nullptr : {pn}.data()"));
                args.push(format!("{pn}.size()"));
            }
            DirectParamKind::OptStr => {
                args.push(format!("static_cast<uint8_t>({pn}.has_value() ? 1u : 0u)"));
                args.push(format!("({pn}.has_value() && !{pn}->empty()) ? reinterpret_cast<const uint8_t*>({pn}->data()) : nullptr"));
                args.push(format!("{pn}.has_value() ? {pn}->size() : 0u"));
            }
            DirectParamKind::OptBytes => {
                args.push(format!("static_cast<uint8_t>({pn}.has_value() ? 1u : 0u)"));
                args.push(format!("({pn}.has_value() && !{pn}->empty()) ? {pn}->data() : nullptr"));
                args.push(format!("{pn}.has_value() ? {pn}->size() : 0u"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "{indent}WireWriter _w{idx};");
                emit_cpp_wire_write(out, indent, &format!("_w{idx}"), &pn, &p.ty, spec);
                writeln!(out, "{indent}if (!_w{idx}.ok()) throw DirectError(NV_MOD_CODEC, \"wire encode failed\");");
                args.push(format!("_w{idx}.bytes().empty() ? nullptr : _w{idx}.bytes().data()"));
                args.push(format!("_w{idx}.bytes().size()"));
            }
        }
    }
}
