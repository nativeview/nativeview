//! Unified C++20/C++23 `<Pascal>Client` emitter over transport (`nv::host::ServiceTransport`,
//! in-process `<Pascal>Provider`, or direct C ABI for `impl = "rust"`) using
//! `nv::host::Expected<T, DirectError>` (`std::expected` on C++23) + RAII `EventSubscription` +
//! structured [`GeneratedApi`] recording.

mod methods;

use crate::naming::{cpp_ident, to_camel_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_triple_slash_doc};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::direct_model::{
    DirectClientModel, mod_method_id_const, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use methods::{emit_cpp_client_event, emit_cpp_client_method};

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
