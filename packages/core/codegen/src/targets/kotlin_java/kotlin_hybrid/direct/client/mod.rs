//! Unified Kotlin `<Pascal>Client` emitter over transport ([`NvTransport`], in-process
//! `<Pascal>Provider`, or direct JNI for `impl = "rust"`) + structured [`GeneratedApi`]
//! recording. Shared across every `binding = "direct"` module regardless of `impl`.

mod methods;

use crate::naming::{kotlin_ident, to_camel_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_block_doc};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::direct_model::DirectClientModel;
use crate::writer::CodeWriter;

use super::super::type_helpers::kotlin_bytes_overload_masks;
use methods::{emit_kotlin_client_event, emit_kotlin_client_method};

/// Emits the unified `<Pascal>Client` class for any `binding = "direct"` module (`impl = "host"`
/// or `impl = "rust"`) and records its public API surface into `api`.
pub(crate) fn emit_kotlin_unified_client(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let provider = &model.provider_name;
    let has_async = model.methods.iter().any(|m| m.is_async);

    if model.has_in_process_host && has_async {
        // Shared by every instance: clients of one host must never reuse each other's ids.
        writeln!(out, "private val next{client}RequestId = java.util.concurrent.atomic.AtomicLong(1L)");
        writeln!(out);
    }
    write_sdk_block_doc(out, "", model.module.doc.as_deref(), "kotlin");
    writeln!(out, "class {client} private constructor(");
    if model.has_in_process_host {
        writeln!(out, "    private val inProcessHost: {provider}?,");
        writeln!(out, "    private val surfaceToken: Long,");
    }
    if model.is_rust_impl {
        writeln!(out, "    private val directClient: {pascal}DirectClient?,");
    }
    writeln!(out, "    private val transport: NvTransport?,");
    if !model.events.is_empty() {
        writeln!(out, "    private val useRegistryEvents: Boolean,");
    }
    writeln!(out, "    @Suppress(\"UNUSED_PARAMETER\") _nvInternal: Boolean,");
    writeln!(out, ") : AutoCloseable {{");
    api.push(
        client,
        GeneratedApiKind::Client,
        format!("class {client} : AutoCloseable"),
        model.module.doc.as_deref(),
    );

    let default_sig = "constructor()".to_owned();
    let reg_ev_true = if model.events.is_empty() { "" } else { "true, " };
    let reg_ev_false = if model.events.is_empty() { "" } else { "false, " };
    let snake = to_snake_case(&model.module.name);
    let upper = snake.to_ascii_uppercase();
    writeln!(out, "    /** Uses the app's registered provider or default runtime transport. */");
    match (model.has_in_process_host, model.is_rust_impl) {
        (true, true) => writeln!(
            out,
            "    {default_sig} : this(io.github.nativeview.host.NvServiceRegistry.resolveProvider({pascal}DirectConstants.SERVICE_ID, {provider}::class.java), 0L, null, io.github.nativeview.host.NvDefaultTransportFactory.resolveRustTransport({pascal}DirectConstants.SERVICE_ID, \"nativeview_{snake}\", \"NV_{upper}_LIB\"), {reg_ev_true}true)"
        ),
        (true, false) => writeln!(
            out,
            "    {default_sig} : this(io.github.nativeview.host.NvServiceRegistry.resolveProvider({pascal}DirectConstants.SERVICE_ID, {provider}::class.java), 0L, io.github.nativeview.host.NvServiceRegistry.defaultTransport(), {reg_ev_true}true)"
        ),
        (false, true) => writeln!(
            out,
            "    {default_sig} : this(null, io.github.nativeview.host.NvDefaultTransportFactory.resolveRustTransport({pascal}DirectConstants.SERVICE_ID, \"nativeview_{snake}\", \"NV_{upper}_LIB\"), {reg_ev_true}true)"
        ),
        (false, false) => writeln!(
            out,
            "    {default_sig} : this(io.github.nativeview.host.NvServiceRegistry.resolveDefaultTransport({pascal}DirectConstants.SERVICE_ID), {reg_ev_true}true)"
        ),
    }
    writeln!(out);
    api.push_member(
        client,
        "constructor()",
        GeneratedApiKind::Method,
        default_sig,
        Some("Uses the app's registered provider or default runtime transport."),
    );

    if model.has_in_process_host {
        let sig = if model.events.is_empty() {
            format!("constructor(provider: {provider}, surfaceToken: Long = 0L)")
        } else {
            format!("constructor(provider: {provider}, surfaceToken: Long = 0L, events: NvTransport? = null)")
        };
        writeln!(out, "    /** Uses an explicit in-process provider (tests and custom setups). */");
        let ev_arg = if model.events.is_empty() { "null" } else { "events" };
        if model.is_rust_impl {
            writeln!(out, "    {sig} : this(provider, surfaceToken, null, {ev_arg}, {reg_ev_false}true)");
        } else {
            writeln!(out, "    {sig} : this(provider, surfaceToken, {ev_arg}, {reg_ev_false}true)");
        }
        writeln!(out);
        api.push_member(
            client,
            if model.events.is_empty() {
                "constructor(provider:surfaceToken:)"
            } else {
                "constructor(provider:surfaceToken:events:)"
            },
            GeneratedApiKind::Method,
            sig,
            Some("Uses an explicit in-process provider (tests and custom setups)."),
        );
    }

    let transport_sig = "constructor(transport: NvTransport)".to_owned();
    writeln!(
        out,
        "    /** Calls through an explicit transport. */"
    );
    match (model.has_in_process_host, model.is_rust_impl) {
        (true, true) => writeln!(out, "    {transport_sig} : this(null, 0L, null, transport, {reg_ev_false}true)"),
        (true, false) => writeln!(out, "    {transport_sig} : this(null, 0L, transport, {reg_ev_false}true)"),
        (false, true) => writeln!(out, "    {transport_sig} : this(null, transport, {reg_ev_false}true)"),
        (false, false) => writeln!(out, "    {transport_sig} : this(transport, {reg_ev_false}true)"),
    }
    writeln!(out);
    api.push_member(
        client,
        "constructor(transport:)",
        GeneratedApiKind::Method,
        transport_sig,
        Some("Calls through an explicit transport."),
    );

    if model.is_rust_impl {
        writeln!(out, "    companion object {{");
        let sig = format!("fun direct(): {client}");
        writeln!(out, "        /** Connects directly to the bundled JNI module implementation. */");
        if model.has_in_process_host {
            writeln!(out, "        {sig} = {client}(null, 0L, {pascal}DirectClient.create(), io.github.nativeview.host.NvServiceRegistry.defaultTransport(), {reg_ev_true}true)");
        } else {
            writeln!(out, "        {sig} = {client}({pascal}DirectClient.create(), io.github.nativeview.host.NvServiceRegistry.defaultTransport(), {reg_ev_true}true)");
        }
        writeln!(out, "    }}");
        writeln!(out);
        api.push_member(
            client,
            "direct",
            GeneratedApiKind::Method,
            sig,
            Some("Connects directly to the bundled JNI module implementation."),
        );
    }

    writeln!(out, "    override fun close() {{");
    if model.is_rust_impl {
        writeln!(out, "        directClient?.close()");
    }
    writeln!(out, "    }}");
    writeln!(out);

    for cm in &model.methods {
        for (mask_idx, mask) in kotlin_bytes_overload_masks(&cm.spec.params).iter().enumerate() {
            emit_kotlin_client_method(out, api, model, cm, spec, mask, mask_idx == 0);
        }
    }

    if let Some(batch) = model.batch.as_ref().filter(|_| model.is_rust_impl) {
        let batch_ty = format!("{pascal}Batch");
        let (ret, kw) = if batch.has_replies { (": BatchRuntime.BatchReplyTable", "return ") } else { ("", "") };
        let sig = format!("fun submitBatch(batch: {batch_ty}){ret}");
        writeln!(out, "    {sig} {{");
        writeln!(out, "        val _nvDirect = directClient ?: throw BatchRuntime.BatchException(WireCodec.ModStatus.UNSUPPORTED.code, null, \"submitBatch requires direct JNI backend\", false)");
        writeln!(out, "        {kw}_nvDirect.submitBatch(batch)");
        writeln!(out, "    }}");
        writeln!(out);
        api.push_member(
            client,
            "submitBatch",
            GeneratedApiKind::Method,
            sig,
            Some("Submits a coalesced batch directly to the linked Rust module over JNI."),
        );
    }

    for ev in &model.events {
        emit_kotlin_client_event(out, api, model, ev, spec);
    }

    for alias in spec.serializable_handles() {
        let Some(close_name) = alias.close_method.as_deref() else {
            continue;
        };
        if !model.module.methods.iter().any(|mt| mt.name == close_name) {
            continue;
        }
        let hname = &alias.name;
        let close_camel = kotlin_ident(&to_camel_case(close_name));
        let close_upper = to_snake_case(close_name).to_ascii_uppercase();
        writeln!(out, "    private fun _nvBind{hname}(_h: {hname}) {{");
        writeln!(out, "        _h.bindCloser {{ _id ->");
        if model.is_rust_impl {
            writeln!(out, "            val _nvDirect = directClient");
            writeln!(out, "            if (_nvDirect != null) {{");
            writeln!(out, "                _nvDirect.{close_camel}({hname}(_id))");
            writeln!(out, "                return@bindCloser");
            writeln!(out, "            }}");
        }
        writeln!(out, "            val _nvTx = transport");
        writeln!(out, "            if (_nvTx != null) {{");
        writeln!(out, "                val _w = WireCodec.Writer(); _w.putU64(_id)");
        writeln!(out, "                _nvTx.invokeSync({pascal}DirectConstants.SERVICE_ID, {pascal}DirectConstants.METHOD_{close_upper}, _w.toByteArray())");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "    }}");
        writeln!(out);
    }

    writeln!(out, "}}");
    writeln!(out);
}
