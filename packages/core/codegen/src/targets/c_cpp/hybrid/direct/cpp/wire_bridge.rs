//! C++20 `wire_to_direct_<snake>` bridge emitter for `<Pascal>HostRegistration` so native C++
//! hosts registering `NvMod<Name>HostOps` can also serve inbound `nv pair` wire RPCs.

use crate::naming::{c_field_ident, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectOkKind, DirectParamKind, DirectReturnSpec, WirePayloadShape, classify_direct_param,
    classify_wire_params, classify_wire_single, mod_host_ops_name, mod_method_id_const,
    mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::batch::emit_cpp_wire_batch_case;
use super::super::codec::{emit_cpp_wire_read, emit_cpp_wire_write};
use super::emitter::{c11_pod_type, cpp_from_c11_scalar, cpp_to_c11_scalar};
use super::super::super::type_helpers::cpp_owned_type;

pub(crate) fn emit_cpp_wire_to_direct_method(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    if !m.emit_wire {
        return;
    }
    let snake = to_snake_case(&m.name);
    let ops = mod_host_ops_name(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);

    writeln!(
        out,
        "  static int32_t wire_to_direct_{snake}(const void* raw_ops, NvSurfaceToken surface, uint64_t request_id, uint32_t method_id, const uint8_t* req_ptr, size_t req_len, NvAsyncBytesDone on_done, void* done_ctx) noexcept {{"
    );
    writeln!(out, "    if (!raw_ops) return NV_MOD_NULL_HANDLE;");
    writeln!(out, "    if (!nv::host::valid_slice(req_ptr, req_len)) return NV_MOD_INVALID_ARG;");
    writeln!(out, "    const auto* ops = static_cast<const {ops}*>(raw_ops);");
    writeln!(
        out,
        "    if (ops->abi_version != NV_DIRECT_ABI_VERSION || ops->struct_size < static_cast<uint32_t>(sizeof({ops})) || ops->interface_id != {svc_const} || ops->schema_hash != {hash_const}) return NV_MOD_SCHEMA_MISMATCH;"
    );
    writeln!(out, "    const NvSurfaceToken canon = nv::host::canonicalize_surface_token(surface);");
    writeln!(out, "    const std::span<const uint8_t> req(req_len ? req_ptr : nullptr, req_len);");
    writeln!(out, "    if (method_id == 0u) {{");
    writeln!(out, "      if (req.size() != 8u) return NV_MOD_INVALID_ARG;");
    writeln!(out, "      uint64_t cancel_id = 0u;");
    writeln!(out, "      for (size_t i = 0u; i < 8u; ++i) cancel_id |= static_cast<uint64_t>(req[i]) << (i * 8u);");
    writeln!(out, "      nv::host::WireOptionAsyncRegistry::global().cancel(cancel_id);");
    if has_async {
        writeln!(out, "      if (ops->cancel) ops->cancel(ops->host_ctx, canon, cancel_id);");
    }
    writeln!(out, "      return NV_MOD_OK;");
    writeln!(out, "    }}");
    writeln!(out, "    if (!on_done) return NV_MOD_INVALID_ARG;");
    writeln!(out, "    const uint64_t req_id = request_id;");
    writeln!(out, "    try {{");
    writeln!(out, "      switch (method_id) {{");
    for method in &m.methods {
        emit_cpp_wire_method_case(out, m, method, spec);
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_cpp_wire_batch_case(out, b);
    }
    writeln!(out, "        default: return NV_MOD_UNSUPPORTED;");
    writeln!(out, "      }}");
    writeln!(out, "    }} catch (...) {{");
    writeln!(out, "      return NV_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    let _ = to_pascal_case(&m.name);
}

fn emit_cpp_wire_method_case(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let mid = mod_method_id_const(&m.name, &method.name);
    let f = c_field_ident(&method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let req_shape = classify_wire_params(&method.params, spec);

    writeln!(out, "        case {mid}: {{");
    writeln!(out, "          if (!ops->{f}) return NV_MOD_UNSUPPORTED;");
    let mut decoded_names = Vec::with_capacity(method.params.len());
    match &req_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "          if (!req.empty()) return NV_MOD_CODEC;");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "          if (!req.empty() && !nv_utf8_valid(req.data(), req.size())) return NV_MOD_CODEC;");
            writeln!(out, "          const std::string_view _p0(req.empty() ? \"\" : reinterpret_cast<const char*>(req.data()), req.size());");
            decoded_names.push("_p0".to_owned());
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "          const std::span<const uint8_t> _p0 = req;");
            decoded_names.push("_p0".to_owned());
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "          if (req.empty()) return NV_MOD_CODEC;");
            writeln!(out, "          std::optional<std::string_view> _p0;");
            writeln!(out, "          if (req[0] == 0u) {{ if (req.size() != 1u) return NV_MOD_CODEC; }}");
            writeln!(out, "          else if (req[0] == 1u) {{ if (req.size() > 1u && !nv_utf8_valid(req.data() + 1u, req.size() - 1u)) return NV_MOD_CODEC; _p0.emplace(req.size() > 1u ? reinterpret_cast<const char*>(req.data() + 1u) : \"\", req.size() - 1u); }}");
            writeln!(out, "          else {{ return NV_MOD_CODEC; }}");
            decoded_names.push("_p0".to_owned());
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "          if (req.empty()) return NV_MOD_CODEC;");
            writeln!(out, "          std::optional<std::span<const uint8_t>> _p0;");
            writeln!(out, "          if (req[0] == 0u) {{ if (req.size() != 1u) return NV_MOD_CODEC; }}");
            writeln!(out, "          else if (req[0] == 1u) {{ _p0 = req.subspan(1u); }}");
            writeln!(out, "          else {{ return NV_MOD_CODEC; }}");
            decoded_names.push("_p0".to_owned());
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "          WireReader _wr(req);");
            for (idx, p) in method.params.iter().enumerate() {
                writeln!(out, "          {} _p{idx}{{}};", cpp_owned_type(&p.ty));
                emit_cpp_wire_read(out, "          ", "_wr", &format!("_p{idx}"), &p.ty, spec);
                decoded_names.push(format!("_p{idx}"));
            }
            writeln!(out, "          if (!_wr.require_end()) return NV_MOD_CODEC;");
        }
    }

    let mut args = vec!["ops->host_ctx".to_owned(), "canon".to_owned()];
    if method.is_async {
        args.push("req_id".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        let pn = &decoded_names[idx];
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => args.push(cpp_to_c11_scalar(pn, &p.ty)),
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(out, "          NvHybridOpt{suffix} _opt{idx}{{}};");
                writeln!(
                    out,
                    "          if ({pn}.has_value()) {{ _opt{idx}.is_some = 1u; _opt{idx}.value = {}; }}",
                    cpp_to_c11_scalar(&format!("(*{pn})"), &inner)
                );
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
                writeln!(out, "          WireWriter _pw{idx};");
                emit_cpp_wire_write(out, "          ", &format!("_pw{idx}"), pn, &p.ty, spec);
                writeln!(out, "          if (!_pw{idx}.ok()) return NV_MOD_CODEC;");
                args.push(format!("_pw{idx}.bytes().empty() ? nullptr : _pw{idx}.bytes().data()"));
                args.push(format!("_pw{idx}.bytes().size()"));
            }
        }
    }

    if method.is_async {
        if ret.is_option_ok() {
            writeln!(out, "          nv::host::WireOptionAsyncRegistry::global().insert(req_id, on_done, done_ctx);");
            args.push("&nv::host::WireOptionAsyncRegistry::trampoline".to_owned());
            args.push("nullptr".to_owned());
            writeln!(out, "          const int32_t _rc = ops->{f}({});", args.join(", "));
            writeln!(out, "          if (_rc != NV_MOD_OK) {{");
            writeln!(out, "            nv::host::WireOptionAsyncRegistry::global().cancel(req_id);");
            writeln!(out, "            return _rc < 0 ? _rc : NV_MOD_CODEC;");
            writeln!(out, "          }}");
            writeln!(out, "          return NV_MOD_OK;");
        } else {
            args.push("on_done".to_owned());
            args.push("done_ctx".to_owned());
            writeln!(out, "          const int32_t _rc = ops->{f}({});", args.join(", "));
            writeln!(out, "          return _rc == NV_MOD_OK ? NV_MOD_OK : (_rc < 0 ? _rc : NV_MOD_CODEC);");
        }
        writeln!(out, "        }}");
        return;
    }

    // Sync method: invoke ops-><f>, convert result to canonical wire framing, call on_done.
    let ok_ty = ret.ok_hybrid_type(method);
    let reply_shape = classify_wire_single(ok_ty, spec);
    if let Some(pod) = ret.sync_out_pod() {
        writeln!(out, "          {} _out_raw{{}};", c11_pod_type(pod));
        args.push("&_out_raw".to_owned());
    }
    if ret.uses_sync_ok_sink() {
        writeln!(out, "          BytesSinkCollector _ok_sink;");
        args.push("&BytesSinkCollector::callback".to_owned());
        args.push("&_ok_sink".to_owned());
    }
    if ret.uses_sync_err_sink() {
        writeln!(out, "          BytesSinkCollector _err_sink;");
        args.push("&BytesSinkCollector::callback".to_owned());
        args.push("&_err_sink".to_owned());
    }
    writeln!(out, "          const int32_t _st = ops->{f}({});", args.join(", "));
    if ret.uses_sync_ok_sink() {
        writeln!(out, "          if (_ok_sink.violated()) return NV_MOD_CODEC;");
    }
    if ret.uses_sync_err_sink() {
        writeln!(out, "          if (_err_sink.violated()) return NV_MOD_CODEC;");
    }
    writeln!(out, "          if (_st < 0) return _st;");
    if ret.is_option_ok() {
        writeln!(out, "          if (_st == NV_MOD_OK_NONE) {{");
        writeln!(out, "            static constexpr uint8_t kNone = 0u;");
        writeln!(out, "            nv::host::invoke_async_done(on_done, done_ctx, req_id, NV_MOD_OK, {{&kNone, 1u}});");
        writeln!(out, "            return NV_MOD_OK;");
        writeln!(out, "          }}");
    }
    writeln!(out, "          if (_st != NV_MOD_OK) return NV_MOD_CODEC;");
    if ret.uses_sync_ok_sink() {
        writeln!(out, "          if (!_ok_sink.called()) return NV_MOD_CODEC;");
    }
    match &ret.ok {
        DirectOkKind::Void => {
            writeln!(out, "          nv::host::invoke_async_done(on_done, done_ctx, req_id, NV_MOD_OK, {{}});");
        }
        DirectOkKind::Scalar(ty) => {
            writeln!(out, "          WireWriter _rw;");
            writeln!(out, "          const auto _val = {};", cpp_from_c11_scalar("_out_raw", ty));
            emit_cpp_wire_write(out, "          ", "_rw", "_val", ty, spec);
            writeln!(out, "          if (!_rw.ok()) return NV_MOD_CODEC;");
            writeln!(out, "          nv::host::invoke_async_done(on_done, done_ctx, req_id, NV_MOD_OK, _rw.bytes());");
        }
        DirectOkKind::OptPod { inner, .. } => {
            writeln!(out, "          WireWriter _rw;");
            writeln!(out, "          _rw.put_bool(true);");
            writeln!(out, "          const auto _val = {};", cpp_from_c11_scalar("_out_raw", inner));
            emit_cpp_wire_write(out, "          ", "_rw", "_val", inner, spec);
            writeln!(out, "          if (!_rw.ok()) return NV_MOD_CODEC;");
            writeln!(out, "          nv::host::invoke_async_done(on_done, done_ctx, req_id, NV_MOD_OK, _rw.bytes());");
        }
        DirectOkKind::Str | DirectOkKind::Bytes | DirectOkKind::WireEncoded(_) => {
            writeln!(out, "          nv::host::invoke_async_done(on_done, done_ctx, req_id, NV_MOD_OK, _ok_sink.bytes());");
        }
        DirectOkKind::OptStr | DirectOkKind::OptBytes | DirectOkKind::OptWireEncoded(_) => {
            let _ = reply_shape;
            writeln!(out, "          const auto _ob = _ok_sink.bytes();");
            writeln!(out, "          if (1u + _ob.size() <= 256u) {{");
            writeln!(out, "            uint8_t _sbuf[256]; _sbuf[0] = 1u;");
            writeln!(out, "            if (!_ob.empty()) std::memcpy(_sbuf + 1u, _ob.data(), _ob.size());");
            writeln!(out, "            nv::host::invoke_async_done(on_done, done_ctx, req_id, NV_MOD_OK, {{_sbuf, 1u + _ob.size()}});");
            writeln!(out, "          }} else {{");
            writeln!(out, "            std::vector<uint8_t> _framed(1u + _ob.size());");
            writeln!(out, "            _framed[0] = 1u;");
            writeln!(out, "            if (!_ob.empty()) std::memcpy(_framed.data() + 1u, _ob.data(), _ob.size());");
            writeln!(out, "            nv::host::invoke_async_done(on_done, done_ctx, req_id, NV_MOD_OK, _framed);");
            writeln!(out, "          }}");
        }
    }
    writeln!(out, "          return NV_MOD_OK;");
    writeln!(out, "        }}");
    let _ = HybridType::Void;
}
