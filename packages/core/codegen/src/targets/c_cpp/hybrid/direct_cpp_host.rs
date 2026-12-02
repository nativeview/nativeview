//! C++20 Direct-First `impl = "host"` emitter: abstract `Hybrid<Pascal>Host` + RAII
//! `<Pascal>HostRegistration` filling `NveMod<Pascal>HostOps` with `static extern "C"` thunks
//! and typed `push<Event>()` helpers (never naming any member `emit` so Qt `-Demit=` compiles).

use crate::naming::{c_field_ident, cpp_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, WirePayloadShape,
    classify_direct_param, classify_wire_params, mod_event_id_const, mod_host_ops_name,
    mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::direct_batch::emit_cpp_host_submit_batch_thunk;
use super::direct_c_emitter::push_c11_direct_params;
use super::direct_cpp_emitter::{
    c11_pod_type, cpp_direct_async_sig, cpp_from_c11_scalar, cpp_to_c11_scalar,
};
use super::direct_cpp_wire_bridge::emit_cpp_wire_to_direct_method;
use super::direct_codec::{emit_cpp_wire_read, emit_cpp_wire_write};
use super::type_helpers::{cpp_owned_type, cpp_param_type};

pub(super) fn emit_cpp_direct_host(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let ops = mod_host_ops_name(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);

    writeln!(out, "class Hybrid{pascal}Host {{");
    writeln!(out, " public:");
    writeln!(out, "  virtual ~Hybrid{pascal}Host() = default;");
    for method in &m.methods {
        if method.is_async {
            writeln!(out, "  virtual {} = 0;", cpp_direct_async_sig(method, true));
        } else {
            let mname = cpp_ident(&to_camel_case(&method.name));
            let ret = cpp_owned_type(&method.return_type);
            let mut params = vec!["NveSurfaceToken surface".to_owned()];
            for p in &method.params {
                params.push(format!("{} {}", cpp_param_type(&p.ty), cpp_ident(&p.name)));
            }
            writeln!(out, "  virtual {ret} {mname}({}) = 0;", params.join(", "));
        }
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if m.surface_scoped {
        writeln!(out, "  virtual void onSurfaceTeardown(NveSurfaceToken /*surface*/) noexcept {{}}");
    }
    if has_async {
        writeln!(out, "  virtual void cancel(NveSurfaceToken /*surface*/, uint64_t /*request_id*/) {{}}");
    }
    if batch.is_some() {
        writeln!(out, "  virtual void beginBatch(NveSurfaceToken /*surface*/) {{}}");
        writeln!(out, "  virtual void endBatch(NveSurfaceToken /*surface*/, bool /*committed*/) {{}}");
    }
    writeln!(out, "}};");
    writeln!(out);

    writeln!(out, "class {pascal}HostRegistration final {{");
    writeln!(out, " public:");
    writeln!(out, "  explicit {pascal}HostRegistration(Hybrid{pascal}Host& host) noexcept : ops_{{}} {{");
    writeln!(out, "    ops_.abi_version = NVE_DIRECT_ABI_VERSION;");
    writeln!(out, "    ops_.struct_size = static_cast<uint32_t>(sizeof({ops}));");
    writeln!(out, "    ops_.interface_id = {svc_const};");
    let reserved_val = if m.surface_scoped {
        "NVE_DIRECT_OPS_FLAG_SURFACE_SCOPED"
    } else {
        "0u"
    };
    writeln!(out, "    ops_.reserved = {reserved_val};");
    writeln!(out, "    ops_.schema_hash = {hash_const};");
    writeln!(out, "    ops_.host_ctx = &host;");
    if m.surface_scoped {
        writeln!(out, "    ops_.on_surface_teardown = &thunk_on_surface_teardown;");
    }
    for method in &m.methods {
        let f = c_field_ident(&method.name);
        writeln!(out, "    ops_.{f} = &thunk_{f};");
    }
    if has_async {
        writeln!(out, "    ops_.cancel = &thunk_cancel;");
    }
    if batch.is_some() {
        writeln!(out, "    ops_.submit_batch = &thunk_submit_batch;");
    }
    writeln!(out, "  }}");
    writeln!(out, "  {pascal}HostRegistration(const {pascal}HostRegistration&) = delete;");
    writeln!(out, "  {pascal}HostRegistration& operator=(const {pascal}HostRegistration&) = delete;");
    writeln!(out, "  {pascal}HostRegistration({pascal}HostRegistration&&) = delete;");
    writeln!(out, "  {pascal}HostRegistration& operator=({pascal}HostRegistration&&) = delete;");
    writeln!(out, "  ~{pascal}HostRegistration() noexcept {{ unregister(); }}");
    writeln!(out, "  const {ops}* ops() const noexcept {{ return &ops_; }}");
    writeln!(out, "  int32_t register_with(NveDirectRegisterOpsFn reg_fn, NveDirectUnregisterOpsFn unreg_fn = nullptr, NveDirectRegisterWireBridgeFn wire_reg_fn = nullptr) noexcept {{");
    writeln!(out, "    const int32_t rc = nve_mod_{snake}_register(reg_fn, &ops_);");
    if m.emit_wire {
        writeln!(out, "    if (rc >= 0) {{ unreg_fn_ = unreg_fn; registered_ = true; if (wire_reg_fn != nullptr) {{ (void)wire_reg_fn({svc_const}, {hash_const}, &wire_to_direct_{snake}); }} }}");
    } else {
        writeln!(out, "    (void)wire_reg_fn;");
        writeln!(out, "    if (rc >= 0) {{ unreg_fn_ = unreg_fn; registered_ = true; }}");
    }
    writeln!(out, "    return rc;");
    writeln!(out, "  }}");
    emit_cpp_wire_to_direct_method(out, m, spec);
    writeln!(out, "  void unregister() noexcept {{");
    writeln!(out, "    if (registered_ && unreg_fn_) {{ (void)nve_mod_{snake}_unregister(unreg_fn_, &ops_); }}");
    writeln!(out, "    registered_ = false;");
    writeln!(out, "    unreg_fn_ = nullptr;");
    writeln!(out, "  }}");

    for ev in &m.events {
        let ev_pascal = to_pascal_case(&ev.name);
        let ev_const = mod_event_id_const(&m.name, &ev.name);
        let retained = if ev.retained { "true" } else { "false" };
        let mut params = vec!["NveDirectEventSink sink".to_owned(), "NveSurfaceToken target".to_owned()];
        for p in &ev.params {
            params.push(format!("{} {}", cpp_param_type(&p.ty), cpp_ident(&p.name)));
        }
        writeln!(out, "  static int32_t push{ev_pascal}({}) noexcept {{", params.join(", "));
        let shape = classify_wire_params(&ev.params, spec);
        match shape {
            WirePayloadShape::Empty => {
                writeln!(out, "    return nve::host::push_direct_event(sink, target, {svc_const}, {ev_const}, {retained}, {{}});");
            }
            WirePayloadShape::RawStr => {
                let pn = cpp_ident(&ev.params[0].name);
                writeln!(out, "    return nve::host::push_direct_event(sink, target, {svc_const}, {ev_const}, {retained}, {{reinterpret_cast<const uint8_t*>({pn}.data()), {pn}.size()}});");
            }
            WirePayloadShape::RawBytes => {
                let pn = cpp_ident(&ev.params[0].name);
                writeln!(out, "    return nve::host::push_direct_event(sink, target, {svc_const}, {ev_const}, {retained}, {pn});");
            }
            WirePayloadShape::OptRawStr => {
                let pn = cpp_ident(&ev.params[0].name);
                writeln!(out, "    try {{");
                writeln!(out, "      if (!{pn}.has_value()) {{ static constexpr uint8_t kNone = 0u; return nve::host::push_direct_event(sink, target, {svc_const}, {ev_const}, {retained}, {{&kNone, 1u}}); }}");
                writeln!(out, "      std::vector<uint8_t> _buf(1u + {pn}->size());");
                writeln!(out, "      _buf[0] = 1u;");
                writeln!(out, "      if (!{pn}->empty()) std::memcpy(_buf.data() + 1u, {pn}->data(), {pn}->size());");
                writeln!(out, "      return nve::host::push_direct_event(sink, target, {svc_const}, {ev_const}, {retained}, _buf);");
                writeln!(out, "    }} catch (...) {{ return NVE_MOD_INTERNAL_ERROR; }}");
            }
            WirePayloadShape::OptRawBytes => {
                let pn = cpp_ident(&ev.params[0].name);
                writeln!(out, "    try {{");
                writeln!(out, "      if (!{pn}.has_value()) {{ static constexpr uint8_t kNone = 0u; return nve::host::push_direct_event(sink, target, {svc_const}, {ev_const}, {retained}, {{&kNone, 1u}}); }}");
                writeln!(out, "      std::vector<uint8_t> _buf(1u + {pn}->size());");
                writeln!(out, "      _buf[0] = 1u;");
                writeln!(out, "      if (!{pn}->empty()) std::memcpy(_buf.data() + 1u, {pn}->data(), {pn}->size());");
                writeln!(out, "      return nve::host::push_direct_event(sink, target, {svc_const}, {ev_const}, {retained}, _buf);");
                writeln!(out, "    }} catch (...) {{ return NVE_MOD_INTERNAL_ERROR; }}");
            }
            _ => {
                writeln!(out, "    try {{");
                writeln!(out, "      WireWriter w;");
                for p in &ev.params {
                    emit_cpp_wire_write(out, "      ", "w", &cpp_ident(&p.name), &p.ty, spec);
                }
                writeln!(out, "      if (!w.ok()) return NVE_MOD_CODEC;");
                writeln!(out, "      return nve::host::push_direct_event(sink, target, {svc_const}, {ev_const}, {retained}, w.bytes());");
                writeln!(out, "    }} catch (...) {{ return NVE_MOD_INTERNAL_ERROR; }}");
            }
        }
        writeln!(out, "  }}");
    }

    writeln!(out, " private:");
    for method in &m.methods {
        emit_cpp_host_thunk(out, &pascal, method, spec);
    }
    if m.surface_scoped {
        writeln!(out, "  static void thunk_on_surface_teardown(void* host_ctx, NveSurfaceToken surface) noexcept {{");
        writeln!(out, "    if (!host_ctx) return;");
        writeln!(out, "    try {{ static_cast<Hybrid{pascal}Host*>(host_ctx)->onSurfaceTeardown(nve::host::canonicalize_surface_token(surface)); }} catch (...) {{}}");
        writeln!(out, "  }}");
    }
    if has_async {
        writeln!(out, "  static void thunk_cancel(void* host_ctx, NveSurfaceToken surface, uint64_t request_id) noexcept {{");
        writeln!(out, "    if (!host_ctx) return;");
        writeln!(out, "    try {{ static_cast<Hybrid{pascal}Host*>(host_ctx)->cancel(nve::host::canonicalize_surface_token(surface), request_id); }} catch (...) {{}}");
        writeln!(out, "  }}");
    }
    if let Some(ref b) = batch {
        emit_cpp_host_submit_batch_thunk(out, b, spec);
    }
    writeln!(out, "  {ops} ops_;");
    writeln!(out, "  NveDirectUnregisterOpsFn unreg_fn_ = nullptr;");
    writeln!(out, "  bool registered_ = false;");
    writeln!(out, "}};");
    writeln!(out);
}

fn emit_cpp_host_thunk(
    out: &mut CodeWriter,
    pascal: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let f = c_field_ident(&method.name);
    let mname = cpp_ident(&to_camel_case(&method.name));
    let ret = DirectReturnSpec::classify(method, spec);
    let mut params = vec!["void* host_ctx".to_owned(), "NveSurfaceToken surface".to_owned()];
    if method.is_async {
        params.push("uint64_t request_id".to_owned());
    }
    for p in &method.params {
        push_c11_direct_params(&mut params, &p.name, &p.ty, spec);
    }
    if method.is_async {
        params.push("NveAsyncBytesDone on_done".to_owned());
        params.push("void* done_ctx".to_owned());
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            params.push(format!("{}* out_ok", c11_pod_type(pod)));
        }
        if ret.uses_sync_ok_sink() {
            params.push("NveBytesSink on_ok".to_owned());
            params.push("void* ok_ctx".to_owned());
        }
        if ret.uses_sync_err_sink() {
            params.push("NveBytesSink on_err".to_owned());
            params.push("void* err_ctx".to_owned());
        }
    }
    writeln!(out, "  static int32_t thunk_{f}({}) noexcept {{", params.join(", "));
    writeln!(out, "    if (!host_ctx) return NVE_MOD_NULL_HANDLE;");
    writeln!(out, "    const NveSurfaceToken canon = nve::host::canonicalize_surface_token(surface);");
    writeln!(out, "    try {{");
    let mut call_args = vec!["canon".to_owned()];
    if method.is_async {
        call_args.push("request_id".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        let pn = c_field_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => {
                match &p.ty {
                    HybridType::Bool => writeln!(out, "      if ({pn} > 1u) return NVE_MOD_INVALID_ARG;"),
                    HybridType::Enum(e) => writeln!(out, "      if (!is_valid_{e}({pn})) return NVE_MOD_INVALID_ARG;"),
                    HybridType::ModStatus => writeln!(out, "      if (!nve::host::is_valid_mod_status({pn})) return NVE_MOD_INVALID_ARG;"),
                    _ => {}
                }
                call_args.push(cpp_from_c11_scalar(&pn, &p.ty));
            }
            DirectParamKind::OptPod { inner, .. } => {
                writeln!(out, "      if ({pn}.is_some > 1u) return NVE_MOD_INVALID_ARG;");
                match &inner {
                    HybridType::Bool => writeln!(out, "      if ({pn}.is_some && {pn}.value > 1u) return NVE_MOD_INVALID_ARG;"),
                    HybridType::Enum(e) => writeln!(out, "      if ({pn}.is_some && !is_valid_{e}({pn}.value)) return NVE_MOD_INVALID_ARG;"),
                    HybridType::ModStatus => writeln!(out, "      if ({pn}.is_some && !nve::host::is_valid_mod_status({pn}.value)) return NVE_MOD_INVALID_ARG;"),
                    _ => {}
                }
                writeln!(out, "      std::optional<{}> _a{idx} = {pn}.is_some ? std::optional<{}>({}) : std::nullopt;", cpp_owned_type(&inner), cpp_owned_type(&inner), cpp_from_c11_scalar(&format!("{pn}.value"), &inner));
                call_args.push(format!("_a{idx}"));
            }
            DirectParamKind::Str => {
                writeln!(out, "      if (!nve::host::valid_slice({pn}_ptr, {pn}_len) || ({pn}_len > 0u && !nve_utf8_valid({pn}_ptr, {pn}_len))) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      std::string_view _a{idx}({pn}_len ? reinterpret_cast<const char*>({pn}_ptr) : \"\", {pn}_len);");
                call_args.push(format!("_a{idx}"));
            }
            DirectParamKind::Bytes => {
                writeln!(out, "      if (!nve::host::valid_slice({pn}_ptr, {pn}_len)) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      std::span<const uint8_t> _a{idx}({pn}_len ? {pn}_ptr : nullptr, {pn}_len);");
                call_args.push(format!("_a{idx}"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "      if ({pn}_is_some > 1u) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      std::optional<std::string> _a{idx};");
                writeln!(out, "      if ({pn}_is_some) {{ if (!nve::host::valid_slice({pn}_ptr, {pn}_len) || ({pn}_len > 0u && !nve_utf8_valid({pn}_ptr, {pn}_len))) return NVE_MOD_INVALID_ARG; _a{idx}.emplace({pn}_len ? reinterpret_cast<const char*>({pn}_ptr) : \"\", {pn}_len); }}");
                call_args.push(format!("_a{idx}"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "      if ({pn}_is_some > 1u) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      std::optional<std::vector<uint8_t>> _a{idx};");
                writeln!(out, "      if ({pn}_is_some) {{ if (!nve::host::valid_slice({pn}_ptr, {pn}_len)) return NVE_MOD_INVALID_ARG; _a{idx}.emplace({pn}_len ? std::vector<uint8_t>({pn}_ptr, {pn}_ptr + {pn}_len) : std::vector<uint8_t>{{}}); }}");
                call_args.push(format!("_a{idx}"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "      if (!nve::host::valid_slice({pn}_ptr, {pn}_len)) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      WireReader _r{idx}({pn}_len ? std::span<const uint8_t>({pn}_ptr, {pn}_len) : std::span<const uint8_t>{{}});");
                writeln!(out, "      {} _a{idx}{{}};", cpp_owned_type(&p.ty));
                emit_cpp_wire_read(out, "      ", &format!("_r{idx}"), &format!("_a{idx}"), &p.ty, spec);
                writeln!(out, "      if (!_r{idx}.require_end()) return NVE_MOD_INVALID_ARG;");
                call_args.push(format!("_a{idx}"));
            }
        }
    }

    if method.is_async {
        let ok_ty = cpp_owned_type(ret.ok_hybrid_type(method));
        writeln!(out, "      if (!on_done) return NVE_MOD_INVALID_ARG;");
        if ok_ty == "void" {
            writeln!(out, "      auto _cb = [on_done, done_ctx, request_id](int32_t st) {{");
            writeln!(out, "        const int32_t _st = (st == NVE_MOD_OK || st < 0) ? st : NVE_MOD_CODEC;");
            writeln!(out, "        nve::host::invoke_async_done(on_done, done_ctx, request_id, _st, {{}});");
            writeln!(out, "      }};");
        } else {
            writeln!(out, "      auto _cb = [on_done, done_ctx, request_id](int32_t st, {ok_ty} val) {{");
            writeln!(out, "        if (st < 0) {{ nve::host::invoke_async_done(on_done, done_ctx, request_id, st, {{}}); return; }}");
            if ret.is_option_ok() {
                writeln!(out, "        if (st == NVE_MOD_OK_NONE) {{ nve::host::invoke_async_done(on_done, done_ctx, request_id, NVE_MOD_OK_NONE, {{}}); return; }}");
            }
            writeln!(out, "        if (st != NVE_MOD_OK) {{ nve::host::invoke_async_done(on_done, done_ctx, request_id, NVE_MOD_CODEC, {{}}); return; }}");
            match &ret.ok {
                DirectOkKind::Str => writeln!(out, "        nve::host::invoke_async_done(on_done, done_ctx, request_id, NVE_MOD_OK, {{reinterpret_cast<const uint8_t*>(val.data()), val.size()}});"),
                DirectOkKind::Bytes => writeln!(out, "        nve::host::invoke_async_done(on_done, done_ctx, request_id, NVE_MOD_OK, val);"),
                DirectOkKind::OptStr => {
                    writeln!(out, "        if (!val.has_value()) {{ nve::host::invoke_async_done(on_done, done_ctx, request_id, NVE_MOD_OK_NONE, {{}}); return; }}");
                    writeln!(out, "        nve::host::invoke_async_done(on_done, done_ctx, request_id, NVE_MOD_OK, {{reinterpret_cast<const uint8_t*>(val->data()), val->size()}});");
                }
                DirectOkKind::OptBytes => {
                    writeln!(out, "        if (!val.has_value()) {{ nve::host::invoke_async_done(on_done, done_ctx, request_id, NVE_MOD_OK_NONE, {{}}); return; }}");
                    writeln!(out, "        nve::host::invoke_async_done(on_done, done_ctx, request_id, NVE_MOD_OK, *val);");
                }
                DirectOkKind::Scalar(ty) | DirectOkKind::WireEncoded(ty) => {
                    writeln!(out, "        WireWriter w;");
                    emit_cpp_wire_write(out, "        ", "w", "val", ty, spec);
                    writeln!(out, "        nve::host::invoke_async_done(on_done, done_ctx, request_id, w.ok() ? NVE_MOD_OK : NVE_MOD_CODEC, w.ok() ? w.bytes() : std::span<const uint8_t>{{}});");
                }
                DirectOkKind::OptPod { inner: ty, .. } | DirectOkKind::OptWireEncoded(ty) => {
                    writeln!(out, "        if (!val.has_value()) {{ nve::host::invoke_async_done(on_done, done_ctx, request_id, NVE_MOD_OK_NONE, {{}}); return; }}");
                    writeln!(out, "        WireWriter w;");
                    emit_cpp_wire_write(out, "        ", "w", "(*val)", ty, spec);
                    writeln!(out, "        nve::host::invoke_async_done(on_done, done_ctx, request_id, w.ok() ? NVE_MOD_OK : NVE_MOD_CODEC, w.ok() ? w.bytes() : std::span<const uint8_t>{{}});");
                }
                DirectOkKind::Void => {}
            }
            writeln!(out, "      }};");
        }
        call_args.push("std::move(_cb)".to_owned());
        writeln!(out, "      static_cast<Hybrid{pascal}Host*>(host_ctx)->{mname}({});", call_args.join(", "));
        writeln!(out, "      return NVE_MOD_OK;");
    } else {
        let call = format!("static_cast<Hybrid{pascal}Host*>(host_ctx)->{mname}({})", call_args.join(", "));
        match &ret.ok {
            DirectOkKind::Void => {
                writeln!(out, "      {call};");
                writeln!(out, "      return NVE_MOD_OK;");
            }
            DirectOkKind::Scalar(ty) => {
                writeln!(out, "      if (!out_ok) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      const auto _res = {call};");
                writeln!(out, "      *out_ok = {};", cpp_to_c11_scalar("_res", ty));
                writeln!(out, "      return NVE_MOD_OK;");
            }
            DirectOkKind::OptPod { inner, .. } => {
                writeln!(out, "      const auto _res = {call};");
                writeln!(out, "      if (!_res.has_value()) return NVE_MOD_OK_NONE;");
                writeln!(out, "      if (!out_ok) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      *out_ok = {};", cpp_to_c11_scalar("(*_res)", inner));
                writeln!(out, "      return NVE_MOD_OK;");
            }
            DirectOkKind::Str => {
                writeln!(out, "      const auto _res = {call};");
                writeln!(out, "      return nve::host::invoke_str_sink(on_ok, ok_ctx, _res);");
            }
            DirectOkKind::Bytes => {
                writeln!(out, "      const auto _res = {call};");
                writeln!(out, "      return nve::host::invoke_bytes_sink(on_ok, ok_ctx, _res);");
            }
            DirectOkKind::OptStr => {
                writeln!(out, "      const auto _res = {call};");
                writeln!(out, "      if (!_res.has_value()) return NVE_MOD_OK_NONE;");
                writeln!(out, "      return nve::host::invoke_str_sink(on_ok, ok_ctx, *_res);");
            }
            DirectOkKind::OptBytes => {
                writeln!(out, "      const auto _res = {call};");
                writeln!(out, "      if (!_res.has_value()) return NVE_MOD_OK_NONE;");
                writeln!(out, "      return nve::host::invoke_bytes_sink(on_ok, ok_ctx, *_res);");
            }
            DirectOkKind::WireEncoded(ty) => {
                writeln!(out, "      const auto _res = {call};");
                writeln!(out, "      WireWriter w;");
                emit_cpp_wire_write(out, "      ", "w", "_res", ty, spec);
                writeln!(out, "      if (!w.ok()) return NVE_MOD_CODEC;");
                writeln!(out, "      return nve::host::invoke_bytes_sink(on_ok, ok_ctx, w.bytes());");
            }
            DirectOkKind::OptWireEncoded(ty) => {
                writeln!(out, "      const auto _res = {call};");
                writeln!(out, "      if (!_res.has_value()) return NVE_MOD_OK_NONE;");
                writeln!(out, "      WireWriter w;");
                emit_cpp_wire_write(out, "      ", "w", "(*_res)", ty, spec);
                writeln!(out, "      if (!w.ok()) return NVE_MOD_CODEC;");
                writeln!(out, "      return nve::host::invoke_bytes_sink(on_ok, ok_ctx, w.bytes());");
            }
        }
    }
    writeln!(out, "    }} catch (const DirectError& e) {{");
    if ret.err == DirectErrKind::String && !method.is_async {
        writeln!(out, "      (void)nve::host::invoke_str_sink(on_err, err_ctx, e.what());");
    }
    writeln!(out, "      return e.code() < 0 ? e.code() : NVE_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }} catch (const std::exception& e) {{");
    if ret.err == DirectErrKind::String && !method.is_async {
        writeln!(out, "      (void)nve::host::invoke_str_sink(on_err, err_ctx, e.what());");
        writeln!(out, "      return NVE_MOD_ERR_MESSAGE;");
    } else {
        writeln!(out, "      (void)e;");
        writeln!(out, "      return NVE_MOD_INTERNAL_ERROR;");
    }
    writeln!(out, "    }} catch (...) {{");
    writeln!(out, "      return NVE_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
}
