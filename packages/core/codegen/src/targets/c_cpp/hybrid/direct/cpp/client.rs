//! Unified C++20/C++23 `<Pascal>Client` emitter over transport (`nv::host::ServiceTransport`,
//! in-process `Hybrid<Pascal>Host`, or direct C ABI for `impl = "rust"`) using
//! `nv::host::Expected<T, DirectError>` (`std::expected` on C++23) + RAII `EventSubscription` +
//! structured [`GeneratedApi`] recording.

use crate::naming::{cpp_ident, to_camel_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_triple_slash_doc};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape,
    mod_event_id_const, mod_method_id_const, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::codec::{emit_cpp_wire_read, emit_cpp_wire_write};
use super::super::super::type_helpers::{cpp_owned_type, cpp_param_type};

/// Renders the idiomatic C++20/23 client method signature (`Expected<T, DirectError>` for sync,
/// `AsyncCallHandle` + `std::function<void(Expected<T, DirectError>)>` for async).
pub(crate) fn cpp_client_method_sig(cm: &DirectClientMethod<'_>) -> String {
    let mname = cpp_ident(&cm.snake_name);
    let ok_ty = cpp_owned_type(cm.ok_ty);
    let mut params: Vec<String> = cm
        .spec
        .params
        .iter()
        .map(|p| format!("{} {}", cpp_param_type(&p.ty), cpp_ident(&p.name)))
        .collect();
    if cm.is_async {
        params.push(format!(
            "std::function<void(nv::host::Expected<{ok_ty}, DirectError>)> on_done"
        ));
        format!("nv::host::AsyncCallHandle {mname}({}) const", params.join(", "))
    } else {
        format!(
            "[[nodiscard]] nv::host::Expected<{ok_ty}, DirectError> {mname}({}) const",
            params.join(", ")
        )
    }
}

/// Emits the unified C++20/23 `<Pascal>Client` class for any `binding = "direct"` module and
/// records its public API surface into `api`.
pub(crate) fn emit_cpp_unified_client(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let host = &model.host_name;
    let svc_const = mod_service_id_const(&model.module.name);
    let hash_const = mod_schema_hash_const(&model.module.name);

    write_triple_slash_doc(out, "", model.module.doc.as_deref());
    writeln!(out, "class {client} final {{");
    writeln!(out, " public:");
    writeln!(out, "  static constexpr uint32_t kServiceId = {svc_const};");
    writeln!(out, "  static constexpr uint64_t kSchemaHash = {hash_const};");
    writeln!(out);
    api.push(
        client,
        GeneratedApiKind::Client,
        format!("class {client}"),
        model.module.doc.as_deref(),
    );

    if model.has_in_process_host {
        let sig = if model.events.is_empty() {
            format!(
                "explicit {client}(std::shared_ptr<{host}> host, NvSurfaceToken surface = {{0u, 0u}}) noexcept"
            )
        } else {
            format!(
                "explicit {client}(std::shared_ptr<{host}> host, NvSurfaceToken surface = {{0u, 0u}}, std::shared_ptr<nv::host::ServiceTransport> events = nullptr) noexcept"
            )
        };
        writeln!(out, "  /// Calls `host` directly in process with zero FFI overhead.");
        if model.events.is_empty() {
            writeln!(out, "  {sig} : host_(std::move(host)), surface_(surface) {{}}");
        } else {
            writeln!(
                out,
                "  {sig} : host_(std::move(host)), surface_(surface), transport_(std::move(events)) {{}}"
            );
        }
        writeln!(out);
        api.push_member(
            client,
            client,
            GeneratedApiKind::Method,
            sig,
            Some("Calls a same-language C++ host directly in process with zero FFI hop."),
        );
    }

    if model.is_rust_impl {
        let sig = format!("{client}()");
        writeln!(out, "  /// Connects directly to the linked Rust C-ABI module.");
        if model.batch.is_some() {
            writeln!(out, "  template <class DirectT = {pascal}DirectClient>");
            writeln!(out, "  {sig} {{");
            writeln!(out, "    auto _d = std::make_shared<DirectT>();");
            writeln!(out, "    submit_batch_ = [_d](const {pascal}Batch& b) -> OwnedBatchReplies {{ return _d->submitBatch(b); }};");
            writeln!(out, "    direct_ = std::move(_d);");
            writeln!(out, "  }}");
        } else {
            writeln!(out, "  template <class DirectT = {pascal}DirectClient>");
            writeln!(out, "  {sig} : direct_(std::make_shared<DirectT>()) {{}}");
        }
        writeln!(out);
        api.push_member(
            client,
            client,
            GeneratedApiKind::Method,
            sig,
            Some("Connects directly to the linked Rust module over its C ABI."),
        );
    }

    let t_sig = format!("explicit {client}(std::shared_ptr<nv::host::ServiceTransport> transport) noexcept");
    writeln!(out, "  /// Routes calls through `transport` (e.g. `nv::host::RuntimeRouterTransport`).");
    writeln!(out, "  {t_sig} : transport_(std::move(transport)) {{}}");
    writeln!(out);
    api.push_member(
        client,
        client,
        GeneratedApiKind::Method,
        t_sig,
        Some("Routes calls through an nv::host::ServiceTransport."),
    );

    for cm in &model.methods {
        emit_cpp_client_method(out, api, model, cm, spec);
    }

    if model.is_rust_impl && model.batch.is_some() {
        let batch_ty = format!("{pascal}Batch");
        let sig = format!("[[nodiscard]] OwnedBatchReplies submitBatch(const {batch_ty}& batch) const");
        writeln!(out, "  {sig} {{");
        writeln!(out, "    if (!submit_batch_) throw BatchError(NV_MOD_UNSUPPORTED, std::nullopt, \"submitBatch requires direct C-ABI backend\");");
        writeln!(out, "    return submit_batch_(batch);");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "submitBatch",
            GeneratedApiKind::Method,
            sig,
            Some("Submits a coalesced batch directly to the linked Rust module."),
        );
    }

    for ev in &model.events {
        emit_cpp_client_event(out, api, model, ev);
    }

    writeln!(out, " private:");
    if model.has_in_process_host {
        writeln!(out, "  std::shared_ptr<{host}> host_;");
        writeln!(out, "  NvSurfaceToken surface_{{0u, 0u}};");
        if model.methods.iter().any(|m| m.is_async) {
            writeln!(out, "  mutable std::atomic<uint64_t> next_req_id_{{1u}};");
        }
    }
    if model.is_rust_impl {
        writeln!(out, "  std::shared_ptr<Hybrid{pascal}Spec> direct_;");
        if model.batch.is_some() {
            writeln!(out, "  std::function<OwnedBatchReplies(const {pascal}Batch&)> submit_batch_;");
        }
    }
    writeln!(out, "  std::shared_ptr<nv::host::ServiceTransport> transport_;");
    writeln!(out, "}};");
    writeln!(out);
}

fn emit_cpp_client_method(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    let client = &model.client_name;
    let mname = cpp_ident(&cm.snake_name);
    let sig = cpp_client_method_sig(cm);
    let ok_ty = cpp_owned_type(cm.ok_ty);
    let host_mname = cpp_ident(&to_camel_case(&cm.spec.name));
    let mid_const = mod_method_id_const(&model.module.name, &cm.spec.name);

    write_triple_slash_doc(out, "  ", cm.spec.doc.as_deref());
    writeln!(out, "  {sig} {{");
    api.push_member(
        client,
        &mname,
        GeneratedApiKind::Method,
        sig,
        cm.spec.doc.as_deref(),
    );

    // 1. In-process host branch
    if model.has_in_process_host {
        writeln!(out, "    if (host_) {{");
        if cm.is_async {
            writeln!(out, "      const uint64_t _req_id = next_req_id_.fetch_add(1u, std::memory_order_relaxed);");
            let mut args = vec!["surface_".to_owned(), "_req_id".to_owned()];
            for p in &cm.spec.params {
                args.push(cpp_ident(&p.name));
            }
            if cm.is_void_ok {
                args.push("[cb = std::move(on_done)](int32_t _st) mutable { if (!cb) return; if (_st == NV_MOD_OK) cb(nv::host::Expected<void, DirectError>{}); else cb(nv::host::Unexpected<DirectError>(DirectError(_st < 0 ? _st : NV_MOD_INTERNAL_ERROR, \"host async call failed\"))); }".to_owned());
            } else {
                args.push(format!("[cb = std::move(on_done)](int32_t _st, {ok_ty} _v) mutable {{ if (!cb) return; if (_st == NV_MOD_OK || _st == NV_MOD_OK_NONE) cb(std::move(_v)); else cb(nv::host::Unexpected<DirectError>(DirectError(_st < 0 ? _st : NV_MOD_INTERNAL_ERROR, \"host async call failed\"))); }}"));
            }
            writeln!(out, "      host_->{host_mname}({});", args.join(", "));
            writeln!(out, "      auto _h = host_; const auto _s = surface_;");
            writeln!(out, "      return nv::host::AsyncCallHandle([_h = std::move(_h), _s, _req_id]() {{ _h->cancel(_s, _req_id); }});");
        } else {
            writeln!(out, "      try {{");
            let mut args = vec!["surface_".to_owned()];
            for p in &cm.spec.params {
                args.push(cpp_ident(&p.name));
            }
            if cm.is_void_ok {
                writeln!(out, "        host_->{host_mname}({});", args.join(", "));
                writeln!(out, "        return {{}};");
            } else {
                writeln!(out, "        return host_->{host_mname}({});", args.join(", "));
            }
            writeln!(out, "      }} catch (const DirectError& _e) {{ return nv::host::Unexpected<DirectError>(_e); }}");
            writeln!(out, "      catch (const std::exception& _e) {{ return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_INTERNAL_ERROR, _e.what())); }}");
        }
        writeln!(out, "    }}");
    }

    // 2. Direct C ABI branch (`impl = "rust"`)
    if model.is_rust_impl {
        writeln!(out, "    if (direct_) {{");
        if cm.is_async {
            let mut args = vec!["1u".to_owned()];
            for p in &cm.spec.params {
                args.push(cpp_ident(&p.name));
            }
            if cm.is_void_ok {
                args.push("[cb = std::move(on_done)](int32_t _st) mutable { if (!cb) return; if (_st == NV_MOD_OK) cb(nv::host::Expected<void, DirectError>{}); else cb(nv::host::Unexpected<DirectError>(DirectError(_st < 0 ? _st : NV_MOD_INTERNAL_ERROR, \"direct async call failed\"))); }".to_owned());
            } else {
                args.push(format!("[cb = std::move(on_done)](int32_t _st, {ok_ty} _v) mutable {{ if (!cb) return; if (_st == NV_MOD_OK || _st == NV_MOD_OK_NONE) cb(std::move(_v)); else cb(nv::host::Unexpected<DirectError>(DirectError(_st < 0 ? _st : NV_MOD_INTERNAL_ERROR, \"direct async call failed\"))); }}"));
            }
            writeln!(out, "      direct_->{host_mname}({});", args.join(", "));
            writeln!(out, "      return {{}};");
        } else {
            writeln!(out, "      try {{");
            let args: Vec<String> = cm.spec.params.iter().map(|p| cpp_ident(&p.name)).collect();
            if cm.is_void_ok {
                writeln!(out, "        direct_->{host_mname}({});", args.join(", "));
                writeln!(out, "        return {{}};");
            } else {
                writeln!(out, "        return direct_->{host_mname}({});", args.join(", "));
            }
            writeln!(out, "      }} catch (const DirectError& _e) {{ return nv::host::Unexpected<DirectError>(_e); }}");
            writeln!(out, "      catch (const std::exception& _e) {{ return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_INTERNAL_ERROR, _e.what())); }}");
        }
        writeln!(out, "    }}");
    }

    // 3. Transport branch
    writeln!(out, "    if (!transport_) {{");
    if cm.is_async {
        writeln!(out, "      if (on_done) on_done(nv::host::Unexpected<DirectError>(DirectError(NV_MOD_NULL_HANDLE, \"{client} has no transport\")));");
        writeln!(out, "      return {{}};");
    } else {
        writeln!(out, "      return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_NULL_HANDLE, \"{client} has no transport\"));");
    }
    writeln!(out, "    }}");

    emit_cpp_req_encode(out, "    ", cm, spec);
    if cm.is_async {
        writeln!(
            out,
            "    return transport_->invoke_async(kServiceId, {mid_const}, _req, [cb = std::move(on_done)](nv::host::Expected<std::vector<uint8_t>, DirectError> _raw) mutable {{"
        );
        writeln!(out, "      if (!cb) return;");
        writeln!(out, "      if (!_raw) {{ cb(nv::host::Unexpected<DirectError>(_raw.error())); return; }}");
        writeln!(out, "      const auto& _reply = *_raw;");
        writeln!(out, "      try {{");
        emit_cpp_reply_decode(out, "        ", cm, spec, true);
        writeln!(out, "      }} catch (const DirectError& _e) {{ cb(nv::host::Unexpected<DirectError>(_e)); }}");
        writeln!(out, "      catch (const std::exception& _e) {{ cb(nv::host::Unexpected<DirectError>(DirectError(NV_MOD_CODEC, _e.what()))); }}");
        writeln!(out, "    }});");
    } else {
        writeln!(
            out,
            "    auto _raw = transport_->invoke_sync(kServiceId, {mid_const}, _req);"
        );
        writeln!(out, "    if (!_raw) return nv::host::Unexpected<DirectError>(_raw.error());");
        writeln!(out, "    const auto& _reply = *_raw;");
        writeln!(out, "    try {{");
        emit_cpp_reply_decode(out, "      ", cm, spec, false);
        writeln!(out, "    }} catch (const DirectError& _e) {{ return nv::host::Unexpected<DirectError>(_e); }}");
        writeln!(out, "    catch (const std::exception& _e) {{ return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_CODEC, _e.what())); }}");
    }
    writeln!(out, "  }}");
    writeln!(out);
}

fn emit_cpp_req_encode(
    out: &mut CodeWriter,
    ind: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    match &cm.req_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}std::span<const uint8_t> _req{{}};");
        }
        WirePayloadShape::RawStr => {
            let pn = cpp_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}const std::span<const uint8_t> _req(reinterpret_cast<const uint8_t*>({pn}.data()), {pn}.size());");
        }
        WirePayloadShape::RawBytes => {
            let pn = cpp_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}const std::span<const uint8_t> _req({pn}.data(), {pn}.size());");
        }
        WirePayloadShape::OptRawStr => {
            let pn = cpp_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}std::vector<uint8_t> _req_buf;");
            writeln!(out, "{ind}if (!{pn}.has_value()) {{ _req_buf.push_back(0u); }} else {{ _req_buf.reserve(1u + {pn}->size()); _req_buf.push_back(1u); _req_buf.insert(_req_buf.end(), reinterpret_cast<const uint8_t*>({pn}->data()), reinterpret_cast<const uint8_t*>({pn}->data()) + {pn}->size()); }}");
            writeln!(out, "{ind}const std::span<const uint8_t> _req(_req_buf.data(), _req_buf.size());");
        }
        WirePayloadShape::OptRawBytes => {
            let pn = cpp_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}std::vector<uint8_t> _req_buf;");
            writeln!(out, "{ind}if (!{pn}.has_value()) {{ _req_buf.push_back(0u); }} else {{ _req_buf.reserve(1u + {pn}->size()); _req_buf.push_back(1u); _req_buf.insert(_req_buf.end(), {pn}->begin(), {pn}->end()); }}");
            writeln!(out, "{ind}const std::span<const uint8_t> _req(_req_buf.data(), _req_buf.size());");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{ind}WireWriter _w;");
            for p in &cm.spec.params {
                let pn = cpp_ident(&p.name);
                emit_cpp_wire_write(out, ind, "_w", &pn, &p.ty, spec);
            }
            writeln!(out, "{ind}const std::span<const uint8_t> _req = _w.bytes();");
        }
    }
}

fn emit_cpp_reply_decode(
    out: &mut CodeWriter,
    ind: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
    via_cb: bool,
) {
    let finish_void = if via_cb {
        "cb(nv::host::Expected<void, DirectError>{});"
    } else {
        "return {};"
    };
    let finish_val = |expr: &str| {
        if via_cb {
            format!("cb({expr});")
        } else {
            format!("return {expr};")
        }
    };
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}(void)_reply;");
            writeln!(out, "{ind}{finish_void}");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{ind}std::string _s(reinterpret_cast<const char*>(_reply.data()), _reply.size());");
            writeln!(out, "{ind}{}", finish_val("std::move(_s)"));
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{ind}std::vector<uint8_t> _b = _reply;");
            writeln!(out, "{ind}{}", finish_val("std::move(_b)"));
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{ind}if (_reply.empty()) throw DirectError(NV_MOD_CODEC, \"empty Option<String> reply\");");
            writeln!(out, "{ind}if (_reply[0] == 0u) {{ if (_reply.size() != 1u) throw DirectError(NV_MOD_CODEC, \"trailing bytes\"); {} }}", finish_val("std::optional<std::string>{std::nullopt}"));
            writeln!(out, "{ind}else if (_reply[0] == 1u) {{ std::optional<std::string> _s(std::in_place, reinterpret_cast<const char*>(_reply.data() + 1u), _reply.size() - 1u); {} }}", finish_val("std::move(_s)"));
            writeln!(out, "{ind}else {{ throw DirectError(NV_MOD_CODEC, \"invalid Option tag\"); }}");
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{ind}if (_reply.empty()) throw DirectError(NV_MOD_CODEC, \"empty Option<Bytes> reply\");");
            writeln!(out, "{ind}if (_reply[0] == 0u) {{ if (_reply.size() != 1u) throw DirectError(NV_MOD_CODEC, \"trailing bytes\"); {} }}", finish_val("std::optional<std::vector<uint8_t>>{std::nullopt}"));
            writeln!(out, "{ind}else if (_reply[0] == 1u) {{ std::optional<std::vector<uint8_t>> _b(std::in_place, _reply.begin() + 1, _reply.end()); {} }}", finish_val("std::move(_b)"));
            writeln!(out, "{ind}else {{ throw DirectError(NV_MOD_CODEC, \"invalid Option tag\"); }}");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            let ok_ty = cpp_owned_type(cm.ok_ty);
            writeln!(out, "{ind}WireReader _r(_reply);");
            writeln!(out, "{ind}{ok_ty} _val{{}};");
            emit_cpp_wire_read(out, ind, "_r", "_val", cm.ok_ty, spec);
            writeln!(out, "{ind}if (!_r.ok() || !_r.require_end()) throw DirectError(NV_MOD_CODEC, \"malformed wire reply\");");
            writeln!(out, "{ind}{}", finish_val("std::move(_val)"));
        }
    }
}

fn emit_cpp_client_event(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    ev: &DirectClientEvent<'_>,
) {
    let client = &model.client_name;
    let fn_name = format!("on_{}", ev.snake_name);
    let ev_struct = &ev.event_struct_name;
    let ev_const = mod_event_id_const(&model.module.name, &ev.spec.name);
    let sig = format!(
        "[[nodiscard]] nv::host::EventSubscription {fn_name}(std::function<void(const {ev_struct}&)> on_event) const"
    );

    write_triple_slash_doc(out, "  ", ev.spec.doc.as_deref());
    writeln!(out, "  {sig} {{");
    api.push_member(
        client,
        &fn_name,
        GeneratedApiKind::Event,
        sig,
        ev.spec.doc.as_deref(),
    );
    writeln!(out, "    if (!transport_ || !on_event) return {{}};");
    writeln!(
        out,
        "    return transport_->subscribe_events(kServiceId, [cb = std::move(on_event)](uint32_t _eid, uint32_t /*flags*/, std::span<const uint8_t> _payload) {{"
    );
    writeln!(out, "      if (_eid != {ev_const}) return;");
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "      if (!_payload.empty()) return;");
            writeln!(out, "      {ev_struct} _v{{}}; cb(_v);");
        }
        WirePayloadShape::RawStr => {
            let f = cpp_ident(&ev.spec.params[0].name);
            writeln!(out, "      {ev_struct} _v{{}}; _v.{f}.assign(reinterpret_cast<const char*>(_payload.data()), _payload.size()); cb(_v);");
        }
        WirePayloadShape::RawBytes => {
            let f = cpp_ident(&ev.spec.params[0].name);
            writeln!(out, "      {ev_struct} _v{{}}; _v.{f}.assign(_payload.begin(), _payload.end()); cb(_v);");
        }
        WirePayloadShape::OptRawStr => {
            let f = cpp_ident(&ev.spec.params[0].name);
            writeln!(out, "      {ev_struct} _v{{}};");
            writeln!(out, "      if (_payload.size() == 1u && _payload[0] == 0u) {{ _v.{f} = std::nullopt; cb(_v); }}");
            writeln!(out, "      else if (!_payload.empty() && _payload[0] == 1u) {{ _v.{f}.emplace(reinterpret_cast<const char*>(_payload.data() + 1u), _payload.size() - 1u); cb(_v); }}");
        }
        WirePayloadShape::OptRawBytes => {
            let f = cpp_ident(&ev.spec.params[0].name);
            writeln!(out, "      {ev_struct} _v{{}};");
            writeln!(out, "      if (_payload.size() == 1u && _payload[0] == 0u) {{ _v.{f} = std::nullopt; cb(_v); }}");
            writeln!(out, "      else if (!_payload.empty() && _payload[0] == 1u) {{ _v.{f}.emplace(_payload.begin() + 1, _payload.end()); cb(_v); }}");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "      WireReader _r(_payload);");
            writeln!(out, "      auto _v = {ev_struct}::decode_wire(_r);");
            writeln!(out, "      if (_r.ok() && _r.require_end()) cb(_v);");
        }
    }
    writeln!(out, "    }});");
    writeln!(out, "  }}");
    writeln!(out);
}
