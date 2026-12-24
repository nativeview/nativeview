//! Unified C++20/C++23 `<Pascal>Client` emitter over transport (`nv::host::ServiceTransport`,
//! in-process `<Pascal>Provider`, or direct C ABI for `impl = "rust"`) using
//! `nv::host::Expected<T, DirectError>` (`std::expected` on C++23) + RAII `EventSubscription` +
//! structured [`GeneratedApi`] recording.

use crate::naming::{cpp_ident, cpp_snake_ident, to_camel_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_triple_slash_doc};
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape, handle_closed_by,
    mod_event_id_const, mod_method_id_const, mod_schema_hash_const, mod_service_id_const,
    type_has_bound_handle,
};
use crate::writer::CodeWriter;

use super::super::codec::{emit_cpp_wire_read, emit_cpp_wire_write};
use super::super::super::type_helpers::{cpp_owned_type, cpp_param_type};

/// Emits statements binding RAII closers onto any returned handles inside `expr`.
fn emit_cpp_bind_returned_handles(
    out: &mut CodeWriter,
    ind: &str,
    expr: &str,
    ty: &HybridType,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    if !type_has_bound_handle(ty, model, spec) {
        return;
    }
    match ty {
        HybridType::Handle(name) => {
            writeln!(out, "{ind}this->_nv_bind_{}({expr});", to_snake_case(name));
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{ind}if ({expr}.has_value()) {{");
            emit_cpp_bind_returned_handles(
                out,
                &format!("{ind}  "),
                &format!("(*{expr})"),
                inner,
                model,
                spec,
            );
            writeln!(out, "{ind}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{ind}for (auto& _bh : {expr}) {{");
            emit_cpp_bind_returned_handles(out, &format!("{ind}  "), "_bh", inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        _ => {}
    }
}

/// Renders the idiomatic C++20/23 client method signature (`snake_case`, matching `nv::host`,
/// returning `Expected<T, DirectError>` for sync or `AsyncCallHandle` for async).
pub(crate) fn cpp_client_method_sig(
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) -> String {
    let mname = cpp_snake_ident(&cm.snake_name);
    let ok_ty = cpp_owned_type(cm.ok_ty);
    let closed_handle = handle_closed_by(cm, spec);
    let mut params: Vec<String> = cm
        .spec
        .params
        .iter()
        .map(|p| {
            let pty = match (&p.ty, closed_handle) {
                (HybridType::Handle(h), Some(alias)) if h == &alias.name => format!("{h}&"),
                _ => cpp_param_type(&p.ty),
            };
            format!("{pty} {}", cpp_snake_ident(&p.name))
        })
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
    let provider = &model.provider_name;
    let svc_const = mod_service_id_const(&model.module.name);
    let hash_const = mod_schema_hash_const(&model.module.name);

    write_sdk_triple_slash_doc(out, "", model.module.doc.as_deref(), "cpp");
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

    let default_sig = format!("{client}() noexcept");
    writeln!(out, "  /// Uses the app's registered provider or default runtime transport.");
    writeln!(out, "  {default_sig} {{");
    writeln!(out, "    try {{");
    writeln!(out, "      nv::host::ServiceRegistry::ensure_module_loaded(kServiceId);");
    if model.has_in_process_host {
        writeln!(out, "      host_ = nv::host::ServiceRegistry::provider<{provider}>(kServiceId);");
    }
    writeln!(out, "      transport_ = nv::host::ServiceRegistry::default_transport();");
    if model.is_rust_impl {
        writeln!(out, "      if (!transport_) transport_ = nv::host::ServiceRegistry::ensure_linked_runtime_transport();");
    }
    writeln!(out, "    }} catch (...) {{}}");
    if !model.events.is_empty() {
        writeln!(out, "    use_registry_events_ = true;");
    }
    writeln!(out, "  }}");
    writeln!(out);
    if model.has_in_process_host {
        writeln!(out, "  /// Type-safe registration of an in-process `{provider}` for default `{client}{{}}`.");
        writeln!(out, "  static void register_provider(std::shared_ptr<{provider}> provider) {{");
        writeln!(out, "    nv::host::ServiceRegistry::register_provider<{provider}>(kServiceId, std::move(provider));");
        writeln!(out, "  }}");
        writeln!(out, "  static void unregister_provider() {{");
        writeln!(out, "    nv::host::ServiceRegistry::unregister_provider(kServiceId);");
        writeln!(out, "  }}");
        writeln!(out);
    }
    api.push_member(
        client,
        client,
        GeneratedApiKind::Method,
        default_sig,
        Some("Uses the app's registered provider or default runtime transport."),
    );

    if model.has_in_process_host {
        let sig = if model.events.is_empty() {
            format!(
                "explicit {client}(std::shared_ptr<{provider}> provider, NvSurfaceToken surface = {{0u, 0u}}) noexcept"
            )
        } else {
            format!(
                "explicit {client}(std::shared_ptr<{provider}> provider, NvSurfaceToken surface = {{0u, 0u}}, std::shared_ptr<nv::host::ServiceTransport> events = nullptr) noexcept"
            )
        };
        writeln!(out, "  /// Uses an explicit in-process provider (tests and custom setups).");
        if model.events.is_empty() {
            writeln!(out, "  {sig} : host_(std::move(provider)), surface_(surface) {{}}");
        } else {
            writeln!(
                out,
                "  {sig} : host_(std::move(provider)), surface_(surface), transport_(std::move(events)) {{}}"
            );
        }
        writeln!(out);
        api.push_member(
            client,
            client,
            GeneratedApiKind::Method,
            sig,
            Some("Uses an explicit in-process provider (tests and custom setups)."),
        );
    }

    if model.is_rust_impl {
        let sig = format!("static {client} direct()");
        writeln!(out, "  /// Connects directly to the statically linked module implementation.");
        writeln!(out, "  template <class DirectT = {pascal}DirectClient>");
        writeln!(out, "  [[nodiscard]] {sig} {{");
        writeln!(out, "    {client} _c(nv::host::ServiceRegistry::default_transport());");
        writeln!(out, "    auto _d = std::make_shared<DirectT>();");
        if model.batch.is_some() {
            writeln!(out, "    _c.submit_batch_ = [_d](const {pascal}Batch& b) {{ return _d->submitBatch(b); }};");
        }
        writeln!(out, "    _c.direct_ = std::move(_d);");
        writeln!(out, "    return _c;");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "direct",
            GeneratedApiKind::Method,
            sig,
            Some("Connects directly to the statically linked module implementation."),
        );
    }

    let t_sig = format!("explicit {client}(std::shared_ptr<nv::host::ServiceTransport> transport) noexcept");
    writeln!(out, "  /// Calls through an explicit transport.");
    writeln!(out, "  {t_sig} : transport_(std::move(transport)) {{}}");
    writeln!(out);
    api.push_member(
        client,
        client,
        GeneratedApiKind::Method,
        t_sig,
        Some("Calls through an explicit transport."),
    );

    for cm in &model.methods {
        emit_cpp_client_method(out, api, model, cm, spec);
    }

    if let Some(batch) = model.batch.as_ref().filter(|_| model.is_rust_impl) {
        let ret = if batch.has_replies { "[[nodiscard]] OwnedBatchReplies" } else { "void" };
        let sig = format!("{ret} submit_batch(const {pascal}Batch& batch) const");
        writeln!(out, "  {sig} {{");
        writeln!(out, "    if (!submit_batch_) throw BatchError(NV_MOD_UNSUPPORTED, std::nullopt, \"submit_batch requires direct C-ABI backend\");");
        writeln!(out, "    return submit_batch_(batch);");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "submit_batch",
            GeneratedApiKind::Method,
            sig,
            Some("Submits a coalesced batch directly to the linked Rust module."),
        );
    }

    for ev in &model.events {
        emit_cpp_client_event(out, api, model, ev);
    }

    writeln!(out, " private:");
    for alias in spec.serializable_handles() {
        let Some(close_name) = alias.close_method.as_deref() else {
            continue;
        };
        if !model.module.methods.iter().any(|mt| mt.name == close_name) {
            continue;
        }
        let hname = &alias.name;
        let hsnake = to_snake_case(hname);
        let host_close = cpp_ident(&to_camel_case(close_name));
        let mid_const = mod_method_id_const(&model.module.name, close_name);
        writeln!(out, "  void _nv_bind_{hsnake}({hname}& _h) const noexcept {{");
        if model.is_rust_impl {
            writeln!(out, "    if (direct_) {{");
            writeln!(out, "      _h.bind_closer(direct_, +[](void* _o, uint64_t _id) noexcept {{");
            writeln!(out, "        try {{ static_cast<Hybrid{pascal}Spec*>(_o)->{host_close}({hname}(_id)); }} catch (...) {{}}");
            writeln!(out, "      }});");
            writeln!(out, "      return;");
            writeln!(out, "    }}");
        }
        writeln!(out, "    if (transport_) {{");
        writeln!(out, "      _h.bind_closer(transport_, +[](void* _o, uint64_t _id) noexcept {{");
        writeln!(out, "        WireWriter _w; _w.put_u64(_id);");
        writeln!(out, "        (void)static_cast<nv::host::ServiceTransport*>(_o)->invoke_sync(kServiceId, {mid_const}, _w.bytes());");
        writeln!(out, "      }});");
        writeln!(out, "    }}");
        writeln!(out, "  }}");
    }
    if model.has_in_process_host {
        writeln!(out, "  std::shared_ptr<{provider}> host_;");
        writeln!(out, "  NvSurfaceToken surface_{{0u, 0u}};");
    }
    if model.is_rust_impl {
        writeln!(out, "  std::shared_ptr<Hybrid{pascal}Spec> direct_;");
        if let Some(batch) = &model.batch {
            let ret = if batch.has_replies { "OwnedBatchReplies" } else { "void" };
            writeln!(out, "  std::function<{ret}(const {pascal}Batch&)> submit_batch_;");
        }
    }
    if (model.has_in_process_host || model.is_rust_impl) && model.methods.iter().any(|m| m.is_async) {
        writeln!(out, "  static uint64_t next_request_id() noexcept {{");
        writeln!(out, "    static std::atomic<uint64_t> counter{{1u}};");
        writeln!(out, "    return counter.fetch_add(1u, std::memory_order_relaxed);");
        writeln!(out, "  }}");
    }
    writeln!(out, "  std::shared_ptr<nv::host::ServiceTransport> transport_;");
    if !model.events.is_empty() {
        writeln!(out, "  bool use_registry_events_ = false;");
    }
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
    let mname = cpp_snake_ident(&cm.snake_name);
    let sig = cpp_client_method_sig(cm, spec);
    let ok_ty = cpp_owned_type(cm.ok_ty);
    let host_mname = cpp_ident(&to_camel_case(&cm.spec.name));
    let mid_const = mod_method_id_const(&model.module.name, &cm.spec.name);
    let closed_handle = handle_closed_by(cm, spec);
    let has_bound_ret = !cm.is_void_ok && type_has_bound_handle(cm.ok_ty, model, spec);

    write_sdk_triple_slash_doc(out, "  ", cm.spec.doc.as_deref(), "cpp");
    writeln!(out, "  {sig} {{");
    api.push_member(
        client,
        &mname,
        GeneratedApiKind::Method,
        sig,
        cm.spec.doc.as_deref(),
    );

    // If this is a handle's declared `close` method, atomically consume the handle ID up front
    // so `~Handle()` will not double-close and repeat calls return `NV_MOD_NULL_HANDLE`.
    let consumed_param = closed_handle.and_then(|alias| {
        cm.spec.params.first().map(|p| (cpp_snake_ident(&p.name), alias.name.clone()))
    });
    if let Some((ref pn, ref hname)) = consumed_param {
        writeln!(out, "    const auto _nv_taken_id = {pn}.take_raw();");
        writeln!(out, "    if (!_nv_taken_id) return nv::host::Unexpected<DirectError>(_nv_taken_id.error());");
        writeln!(out, "    const {hname} _nv_unmanaged_h(*_nv_taken_id);");
    }

    // 1. In-process host branch
    if model.has_in_process_host {
        writeln!(out, "    if (host_) {{");
        if cm.is_async {
            writeln!(out, "      const uint64_t _req_id = next_request_id();");
            let mut args = vec!["surface_".to_owned(), "_req_id".to_owned()];
            for p in &cm.spec.params {
                args.push(cpp_snake_ident(&p.name));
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
                args.push(cpp_snake_ident(&p.name));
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
            writeln!(out, "      const uint64_t _req_id = next_request_id();");
            let mut args = vec!["_req_id".to_owned()];
            for p in &cm.spec.params {
                args.push(cpp_snake_ident(&p.name));
            }
            if cm.is_void_ok {
                args.push("[cb = std::move(on_done)](int32_t _st) mutable { if (!cb) return; if (_st == NV_MOD_OK) cb(nv::host::Expected<void, DirectError>{}); else cb(nv::host::Unexpected<DirectError>(DirectError(_st < 0 ? _st : NV_MOD_INTERNAL_ERROR, \"direct async call failed\"))); }".to_owned());
            } else {
                args.push(format!("[cb = std::move(on_done)](int32_t _st, {ok_ty} _v) mutable {{ if (!cb) return; if (_st == NV_MOD_OK || _st == NV_MOD_OK_NONE) cb(std::move(_v)); else cb(nv::host::Unexpected<DirectError>(DirectError(_st < 0 ? _st : NV_MOD_INTERNAL_ERROR, \"direct async call failed\"))); }}"));
            }
            writeln!(out, "      direct_->{host_mname}({});", args.join(", "));
            writeln!(out, "      auto _d = direct_;");
            writeln!(out, "      return nv::host::AsyncCallHandle([_d = std::move(_d), _req_id]() {{ _d->{host_mname}Cancel(_req_id); }});");
        } else {
            writeln!(out, "      try {{");
            let args: Vec<String> = cm
                .spec
                .params
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    if idx == 0 && consumed_param.is_some() {
                        "_nv_unmanaged_h".to_owned()
                    } else {
                        cpp_snake_ident(&p.name)
                    }
                })
                .collect();
            if cm.is_void_ok {
                writeln!(out, "        direct_->{host_mname}({});", args.join(", "));
                writeln!(out, "        return {{}};");
            } else if has_bound_ret {
                writeln!(out, "        auto _res = direct_->{host_mname}({});", args.join(", "));
                emit_cpp_bind_returned_handles(out, "        ", "_res", cm.ok_ty, model, spec);
                writeln!(out, "        return _res;");
            } else {
                writeln!(out, "        return direct_->{host_mname}({});", args.join(", "));
            }
            writeln!(out, "      }} catch (const DirectError& _e) {{ return nv::host::Unexpected<DirectError>(_e); }}");
            writeln!(out, "      catch (const std::exception& _e) {{ return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_INTERNAL_ERROR, _e.what())); }}");
        }
        writeln!(out, "    }}");
    }

    // 3. Transport branch
    let pascal = &model.pascal;
    let snake = to_snake_case(&model.module.name);
    writeln!(out, "    if (!transport_) {{");
    if cm.is_async {
        writeln!(out, "      if (on_done) on_done(nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, \"{pascal} is not available: link the nv::{snake} target or attach a Native View runtime.\")));");
        writeln!(out, "      return {{}};");
    } else {
        writeln!(out, "      return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, \"{pascal} is not available: link the nv::{snake} target or attach a Native View runtime.\"));");
    }
    writeln!(out, "    }}");
    writeln!(
        out,
        "    if (auto _v = transport_->verify_schema(kServiceId, kSchemaHash, \"{}\"); !_v) {{",
        model.module.name
    );
    if cm.is_async {
        writeln!(out, "      if (on_done) on_done(nv::host::Unexpected<DirectError>(_v.error()));");
        writeln!(out, "      return {{}};");
    } else {
        writeln!(out, "      return nv::host::Unexpected<DirectError>(_v.error());");
    }
    writeln!(out, "    }}");

    if consumed_param.is_some() {
        writeln!(out, "    WireWriter _w; _w.put_u64(*_nv_taken_id);");
        writeln!(
            out,
            "    return transport_->invoke_sync_borrowed(kServiceId, {mid_const}, _w.bytes(), nullptr, nullptr);"
        );
    } else {
        writeln!(out, "    try {{");
        emit_cpp_req_encode(out, "      ", cm, spec);
        if cm.is_async {
            writeln!(
                out,
                "      return transport_->invoke_async_borrowed(kServiceId, {mid_const}, _req, [cb = std::move(on_done)](int32_t _st, std::span<const uint8_t> _reply, std::string_view _err) mutable {{"
            );
            writeln!(out, "        if (!cb) return;");
            writeln!(out, "        if (_st != NV_HOST_OK) {{ cb(nv::host::Unexpected<DirectError>(DirectError(_st, std::string(_err)))); return; }}");
            writeln!(out, "        try {{");
            emit_cpp_reply_decode(out, "          ", cm, model, spec, true);
            writeln!(out, "        }} catch (const DirectError& _e) {{ cb(nv::host::Unexpected<DirectError>(_e)); }}");
            writeln!(out, "        catch (const std::exception& _e) {{ cb(nv::host::Unexpected<DirectError>(DirectError(NV_MOD_CODEC, _e.what()))); }}");
            writeln!(out, "      }});");
        } else if cm.is_void_ok {
            writeln!(
                out,
                "      return transport_->invoke_sync_borrowed(kServiceId, {mid_const}, _req, nullptr, nullptr);"
            );
        } else {
            writeln!(out, "      std::optional<{ok_ty}> _out;");
            writeln!(
                out,
                "      auto _st = transport_->invoke_sync_borrowed(kServiceId, {mid_const}, _req, +[](void* _ctx, std::span<const uint8_t> _reply) -> nv::host::Expected<void, DirectError> {{"
            );
            writeln!(out, "        auto* _dst = static_cast<std::optional<{ok_ty}>*>(_ctx);");
            emit_cpp_reply_decode(out, "        ", cm, model, spec, false);
            writeln!(out, "      }}, &_out);");
            writeln!(out, "      if (!_st) return nv::host::Unexpected<DirectError>(std::move(_st.error()));");
            emit_cpp_bind_returned_handles(out, "      ", "(*_out)", cm.ok_ty, model, spec);
            writeln!(out, "      return std::move(*_out);");
        }
        writeln!(out, "    }} catch (const DirectError& _e) {{");
        if cm.is_async {
            writeln!(out, "      if (on_done) on_done(nv::host::Unexpected<DirectError>(_e));");
            writeln!(out, "      return {{}};");
        } else {
            writeln!(out, "      return nv::host::Unexpected<DirectError>(_e);");
        }
        writeln!(out, "    }} catch (const std::exception& _e) {{");
        if cm.is_async {
            writeln!(out, "      if (on_done) on_done(nv::host::Unexpected<DirectError>(DirectError(NV_MOD_CODEC, _e.what())));");
            writeln!(out, "      return {{}};");
        } else {
            writeln!(out, "      return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_CODEC, _e.what()));");
        }
        writeln!(out, "    }}");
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
            let pn = cpp_snake_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}if (!{pn}.empty() && !nv_utf8_valid(reinterpret_cast<const uint8_t*>({pn}.data()), {pn}.size())) throw DirectError(NV_MOD_CODEC, \"invalid UTF-8 argument\");");
            writeln!(out, "{ind}const std::span<const uint8_t> _req(reinterpret_cast<const uint8_t*>({pn}.data()), {pn}.size());");
        }
        WirePayloadShape::RawBytes => {
            let pn = cpp_snake_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}const std::span<const uint8_t> _req({pn}.data(), {pn}.size());");
        }
        WirePayloadShape::OptRawStr => {
            let pn = cpp_snake_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}WireWriter _w;");
            writeln!(out, "{ind}if (!nv::host::encode_opt_raw_str_into({pn}, _w)) throw DirectError(NV_MOD_CODEC, \"invalid UTF-8 argument\");");
            writeln!(out, "{ind}const std::span<const uint8_t> _req = _w.bytes();");
        }
        WirePayloadShape::OptRawBytes => {
            let pn = cpp_snake_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}WireWriter _w;");
            writeln!(out, "{ind}nv::host::encode_opt_raw_bytes_into({pn}, _w);");
            writeln!(out, "{ind}const std::span<const uint8_t> _req = _w.bytes();");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{ind}WireWriter _w;");
            for p in &cm.spec.params {
                let pn = cpp_snake_ident(&p.name);
                emit_cpp_wire_write(out, ind, "_w", &pn, &p.ty, spec);
            }
            writeln!(out, "{ind}if (!_w.ok()) throw DirectError(NV_MOD_CODEC, \"invalid wire argument\");");
            writeln!(out, "{ind}const std::span<const uint8_t> _req = _w.bytes();");
        }
    }
}

fn emit_cpp_reply_decode(
    out: &mut CodeWriter,
    ind: &str,
    cm: &DirectClientMethod<'_>,
    _model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
    via_cb: bool,
) {
    let finish_val = |expr: &str| {
        if via_cb {
            format!("cb({expr});")
        } else {
            format!("_dst->emplace({expr}); return {{}};")
        }
    };
    let fail_codec = |msg: &str| {
        if via_cb {
            format!("throw DirectError(NV_MOD_CODEC, \"{msg}\");")
        } else {
            format!("return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_CODEC, \"{msg}\"));")
        }
    };
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}(void)_reply;");
            if via_cb {
                writeln!(out, "{ind}cb(nv::host::Expected<void, DirectError>{{}});");
            } else {
                writeln!(out, "{ind}return {{}};");
            }
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{ind}std::string _s;");
            writeln!(out, "{ind}if (!nv::host::decode_raw_str(_reply, _s)) {}", fail_codec("invalid UTF-8 reply"));
            writeln!(out, "{ind}{}", finish_val("std::move(_s)"));
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{ind}{}", finish_val("std::vector<uint8_t>(_reply.begin(), _reply.end())"));
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{ind}std::optional<std::string> _s;");
            writeln!(out, "{ind}if (!nv::host::decode_opt_raw_str(_reply, _s)) {}", fail_codec("invalid Option<String> reply"));
            writeln!(out, "{ind}{}", finish_val("std::move(_s)"));
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{ind}std::optional<std::vector<uint8_t>> _b;");
            writeln!(out, "{ind}if (!nv::host::decode_opt_raw_bytes(_reply, _b)) {}", fail_codec("invalid Option<Bytes> reply"));
            writeln!(out, "{ind}{}", finish_val("std::move(_b)"));
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            let ok_ty = cpp_owned_type(cm.ok_ty);
            writeln!(out, "{ind}WireReader _r(_reply);");
            writeln!(out, "{ind}{ok_ty} _val{{}};");
            emit_cpp_wire_read(out, ind, "_r", "_val", cm.ok_ty, spec);
            writeln!(out, "{ind}if (!_r.ok() || !_r.require_end()) {}", fail_codec("malformed wire reply"));
            writeln!(out, "{ind}{}", finish_val("std::move(_val)"));
        }
    }
}

fn emit_cpp_client_event(out: &mut CodeWriter, api: &mut GeneratedApi, model: &DirectClientModel<'_>, ev: &DirectClientEvent<'_>) {
    let (pascal, snake, client) = (&model.pascal, to_snake_case(&model.module.name), &model.client_name);
    let (fn_name, ev_struct) = (format!("on_{}", ev.snake_name), &ev.event_struct_name);
    let ev_const = mod_event_id_const(&model.module.name, &ev.spec.name);
    let sig = format!("[[nodiscard]] nv::host::Expected<nv::host::EventSubscription, DirectError> {fn_name}(std::function<void(const {ev_struct}&)> on_event) const");
    write_sdk_triple_slash_doc(out, "  ", ev.spec.doc.as_deref(), "cpp");
    writeln!(out, "  {sig} {{");
    api.push_member(client, &fn_name, GeneratedApiKind::Event, sig, ev.spec.doc.as_deref());
    writeln!(out, "    if (!on_event) return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_INVALID_ARG, \"event callback must not be empty\"));");
    writeln!(out, "    auto _tx = transport_ ? transport_ : (use_registry_events_ ? nv::host::ServiceRegistry::event_transport(kServiceId) : nullptr);");
    writeln!(out, "    if (!_tx) {{");
    if model.has_in_process_host {
        writeln!(out, "      if (host_) return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, \"{pascal} events are not available: no event source or Native View runtime attached.\"));");
    }
    writeln!(out, "      return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, \"{pascal} is not available: link the nv::{snake} target or attach a Native View runtime.\"));");
    writeln!(out, "    }}");
    writeln!(out, "    return _tx->subscribe_events(kServiceId, [cb = std::move(on_event)](uint32_t _eid, uint32_t /*flags*/, std::span<const uint8_t> _payload) {{");
    writeln!(out, "      if (_eid != {ev_const}) return;");
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "      if (!_payload.empty()) return;");
            writeln!(out, "      {ev_struct} _v{{}}; cb(_v);");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "      {ev_struct} _v{{}}; if (nv::host::decode_raw_str(_payload, _v.{})) cb(_v);", cpp_ident(&ev.spec.params[0].name));
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "      {ev_struct} _v{{}}; _v.{0}.assign(_payload.begin(), _payload.end()); cb(_v);", cpp_ident(&ev.spec.params[0].name));
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "      {ev_struct} _v{{}}; if (nv::host::decode_opt_raw_str(_payload, _v.{})) cb(_v);", cpp_ident(&ev.spec.params[0].name));
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "      {ev_struct} _v{{}}; if (nv::host::decode_opt_raw_bytes(_payload, _v.{})) cb(_v);", cpp_ident(&ev.spec.params[0].name));
        }
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional => {
            writeln!(out, "      WireReader _r(_payload);");
            writeln!(out, "      auto _v = {ev_struct}::decode_wire(_r);");
            writeln!(out, "      if (_r.ok() && _r.require_end()) cb(_v);");
        }
    }
    writeln!(out, "    }});");
    writeln!(out, "  }}");
    writeln!(out);
}
