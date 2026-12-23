//! Unified Kotlin `<Pascal>Client` emitter over transport ([`NvTransport`], in-process
//! `<Pascal>Provider`, or direct JNI for `impl = "rust"`) + structured [`GeneratedApi`]
//! recording. Shared across every `binding = "direct"` module regardless of `impl`.

use crate::naming::{kotlin_ident, to_camel_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_block_doc};
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape, handle_closed_by,
    type_has_bound_handle,
};
use crate::writer::CodeWriter;

use super::super::type_helpers::{
    kotlin_bytes_overload_masks, kotlin_param_type_for_mask, kotlin_type,
};
use super::codec::{emit_kotlin_decode_reply, emit_kotlin_encode_req};

fn emit_kotlin_bind_returned_handles(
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
            writeln!(out, "{ind}_nvBind{name}({expr})");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{ind}if ({expr} != null) {{");
            emit_kotlin_bind_returned_handles(out, &format!("{ind}    "), expr, inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{ind}for (_nvBh in {expr}) {{");
            emit_kotlin_bind_returned_handles(out, &format!("{ind}    "), "_nvBh", inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        _ => {}
    }
}

/// Renders the idiomatic Kotlin method signature for `<Pascal>Client`.
pub(crate) fn kotlin_client_method_sig_with_mask(cm: &DirectClientMethod<'_>, mask: &[bool]) -> String {
    let mname = kotlin_ident(&cm.camel_name);
    let params: Vec<String> = cm
        .spec
        .params
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            format!(
                "{}: {}",
                kotlin_ident(&p.name),
                kotlin_param_type_for_mask(&p.ty, mask.get(idx).copied().unwrap_or(false))
            )
        })
        .collect();
    let ok_kt = kotlin_type(cm.ok_ty);
    let ret_part = if cm.is_void_ok {
        String::new()
    } else {
        format!(": {ok_kt}")
    };
    let suspend_kw = if cm.is_async { "suspend " } else { "" };
    format!("{suspend_kw}fun {mname}({}){ret_part}", params.join(", "))
}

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

fn emit_kotlin_client_method(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
    mask: &[bool],
    record_api: bool,
) {
    let pascal = &model.pascal;
    let mname = kotlin_ident(&cm.camel_name);
    let m_upper = to_snake_case(&cm.spec.name).to_ascii_uppercase();
    let ok_kt = kotlin_type(cm.ok_ty);
    let sig = kotlin_client_method_sig_with_mask(cm, mask);
    let closed_handle = handle_closed_by(cm, spec);
    let has_bound_ret = !cm.is_void_ok && type_has_bound_handle(cm.ok_ty, model, spec);

    write_sdk_block_doc(out, "    ", cm.spec.doc.as_deref(), "kotlin");
    writeln!(out, "    {sig} {{");
    if record_api {
        api.push_member(
            &model.client_name,
            &mname,
            GeneratedApiKind::Method,
            sig,
            cm.spec.doc.as_deref(),
        );
    }

    let consumed_param = closed_handle.and_then(|alias| {
        cm.spec.params.first().map(|p| (kotlin_ident(&p.name), alias.name.clone()))
    });
    if let Some((ref pn, ref hname)) = consumed_param {
        writeln!(out, "        val _nvTakenId = {pn}.takeRawValue()");
        writeln!(out, "        val _nvUnmanagedH = {hname}(_nvTakenId)");
    }

    if model.has_in_process_host {
        writeln!(out, "        val _nvHost = inProcessHost");
        writeln!(out, "        if (_nvHost != null) {{");
        let args: Vec<String> = cm
            .spec
            .params
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                let pn = kotlin_ident(&p.name);
                if mask.get(idx).copied().unwrap_or(false) {
                    format!("WireCodec.rawBytes({pn})")
                } else {
                    pn
                }
            })
            .collect();
        if cm.is_async {
            writeln!(
                out,
                "            val _nvReqId = next{}RequestId.getAndIncrement()",
                model.client_name
            );
            writeln!(
                out,
                "            return suspendCancellableCoroutine {{ _nvCont ->"
            );
            writeln!(out, "                if (!_nvCont.isActive) return@suspendCancellableCoroutine");
            writeln!(
                out,
                "                val _nvSt = java.util.concurrent.atomic.AtomicInteger(0)"
            );
            writeln!(out, "                _nvCont.invokeOnCancellation {{");
            writeln!(out, "                    while (true) {{");
            writeln!(out, "                        when (_nvSt.get()) {{");
            writeln!(out, "                            0 -> if (_nvSt.compareAndSet(0, 2)) break");
            writeln!(out, "                            1 -> {{ if (_nvSt.compareAndSet(1, 3)) _nvHost.cancel(surfaceToken, _nvReqId); break }}");
            writeln!(out, "                            else -> break");
            writeln!(out, "                        }}");
            writeln!(out, "                    }}");
            writeln!(out, "                }}");
            let mut call_args = vec!["surfaceToken".to_owned(), "_nvReqId".to_owned()];
            call_args.extend(args);
            if cm.is_void_ok {
                writeln!(
                    out,
                    "                _nvHost.{mname}({}) {{ _nvStatus ->",
                    call_args.join(", ")
                );
                writeln!(out, "                    if (_nvSt.getAndSet(3) < 2) {{");
                writeln!(
                    out,
                    "                        if (_nvStatus == 0) _nvCont.resumeWith(Result.success(Unit))"
                );
                writeln!(
                    out,
                    "                        else _nvCont.resumeWith(Result.failure(DirectException(_nvStatus, \"{pascal}.{mname} failed\")))"
                );
                writeln!(out, "                    }}");
                writeln!(out, "                }}");
            } else {
                writeln!(
                    out,
                    "                _nvHost.{mname}({}) {{ _nvStatus, _nvVal ->",
                    call_args.join(", ")
                );
                writeln!(out, "                    if (_nvSt.getAndSet(3) < 2) {{");
                writeln!(out, "                        if (_nvStatus == 0) {{");
                if ok_kt.ends_with('?') {
                    writeln!(
                        out,
                        "                            _nvCont.resumeWith(Result.success(_nvVal))"
                    );
                } else {
                    writeln!(
                        out,
                        "                            if (_nvVal != null) _nvCont.resumeWith(Result.success(_nvVal))"
                    );
                    writeln!(
                        out,
                        "                            else _nvCont.resumeWith(Result.failure(DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, \"missing async result\")))"
                    );
                }
                writeln!(out, "                        }} else {{");
                writeln!(
                    out,
                    "                            _nvCont.resumeWith(Result.failure(DirectException(_nvStatus, \"{pascal}.{mname} failed\")))"
                );
                writeln!(out, "                        }}");
                writeln!(out, "                    }}");
                writeln!(out, "                }}");
            }
            writeln!(out, "                if (!_nvSt.compareAndSet(0, 1) && _nvSt.compareAndSet(2, 3)) _nvHost.cancel(surfaceToken, _nvReqId)");
            writeln!(out, "            }}");
        } else {
            let mut call_args = vec!["surfaceToken".to_owned()];
            call_args.extend(args);
            if cm.is_void_ok {
                writeln!(out, "            _nvHost.{mname}({})", call_args.join(", "));
                writeln!(out, "            return");
            } else {
                writeln!(
                    out,
                    "            return _nvHost.{mname}({})",
                    call_args.join(", ")
                );
            }
        }
        writeln!(out, "        }}");
    }

    if model.is_rust_impl {
        writeln!(out, "        val _nvDirect = directClient");
        writeln!(out, "        if (_nvDirect != null) {{");
        let args: Vec<String> = cm
            .spec
            .params
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                if idx == 0 && consumed_param.is_some() {
                    "_nvUnmanagedH".to_owned()
                } else {
                    kotlin_ident(&p.name)
                }
            })
            .collect();
        if cm.is_void_ok {
            writeln!(out, "            _nvDirect.{mname}({})", args.join(", "));
            writeln!(out, "            return");
        } else if has_bound_ret {
            writeln!(out, "            val _nvRes = _nvDirect.{mname}({})", args.join(", "));
            emit_kotlin_bind_returned_handles(out, "            ", "_nvRes", cm.ok_ty, model, spec);
            writeln!(out, "            return _nvRes");
        } else {
            writeln!(
                out,
                "            return _nvDirect.{mname}({})",
                args.join(", ")
            );
        }
        writeln!(out, "        }}");
    }

    let kebab = to_snake_case(&model.module.name).replace('_', "-");
    writeln!(
        out,
        "        val _nvTx = transport ?: throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, \"{pascal} is not available: add the io.github.nativeview:nativeview-{kebab}-android dependency or attach a Native View runtime.\")"
    );
        writeln!(
            out,
            "        _nvTx.verifySchema({pascal}DirectConstants.SERVICE_ID, {pascal}DirectConstants.SCHEMA_HASH, \"{}\")",
            model.module.name
        );
    if consumed_param.is_some() {
        writeln!(out, "        val _nvW = WireCodec.Writer(); _nvW.putU64(_nvTakenId)");
        writeln!(out, "        val _nvReqBytes = _nvW.toByteArray()");
    } else {
        emit_kotlin_encode_req(out, "        ", cm, spec, mask);
    }

    if cm.is_async {
        let dec_ty = if cm.is_void_ok { "Unit" } else { ok_kt.as_str() };
        if cm.is_void_ok {
            writeln!(out, "        return suspendCancellableCoroutine {{ _nvCont ->");
        } else {
            writeln!(out, "        val _nvOut: {ok_kt} = suspendCancellableCoroutine {{ _nvCont ->");
        }
        writeln!(out, "            if (!_nvCont.isActive) return@suspendCancellableCoroutine");
        writeln!(out, "            val _nvDone = java.util.concurrent.atomic.AtomicBoolean(false)");
        writeln!(
            out,
            "            val _nvHandle = _nvTx.invokeAsyncDecoded<{dec_ty}>({pascal}DirectConstants.SERVICE_ID, {pascal}DirectConstants.METHOD_{m_upper}, _nvReqBytes, {{ _nvReply ->"
        );
        if cm.is_void_ok {
            writeln!(out, "                // no payload");
        } else {
            emit_kotlin_decode_reply(out, "                ", cm, spec);
            writeln!(out, "                _nvDec");
        }
        writeln!(out, "            }}) {{ _nvStatus, _nvVal, _nvErr ->");
        writeln!(out, "                if (_nvDone.compareAndSet(false, true)) {{");
        writeln!(out, "                    if (_nvErr != null) _nvCont.resumeWith(Result.failure(_nvErr))");
        writeln!(out, "                    else if (_nvStatus == 0) _nvCont.resumeWith(Result.success(_nvVal))");
        writeln!(
            out,
            "                    else _nvCont.resumeWith(Result.failure(DirectException(_nvStatus, \"{pascal}.{mname} failed\")))"
        );
        writeln!(out, "                }}");
        writeln!(out, "            }}");
        writeln!(out, "            _nvCont.invokeOnCancellation {{");
        writeln!(out, "                if (_nvDone.compareAndSet(false, true)) _nvHandle.cancel()");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
    } else if cm.is_void_ok {
        writeln!(
            out,
            "        _nvTx.invokeSyncDecoded<Unit>({pascal}DirectConstants.SERVICE_ID, {pascal}DirectConstants.METHOD_{m_upper}, _nvReqBytes) {{ }}"
        );
    } else {
        writeln!(
            out,
            "        val _nvOut: {ok_kt} = _nvTx.invokeSyncDecoded({pascal}DirectConstants.SERVICE_ID, {pascal}DirectConstants.METHOD_{m_upper}, _nvReqBytes) {{ _nvReply ->"
        );
        emit_kotlin_decode_reply(out, "            ", cm, spec);
        writeln!(out, "            _nvDec");
        writeln!(out, "        }}");
    }

    if !cm.is_void_ok {
        emit_kotlin_bind_returned_handles(out, "        ", "_nvOut", cm.ok_ty, model, spec);
        writeln!(out, "        return _nvOut");
    }
    writeln!(out, "    }}");
    writeln!(out);
}

fn emit_kotlin_client_event(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    ev: &DirectClientEvent<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let ev_prop = kotlin_ident(&ev.camel_name);
    let ev_type = &ev.event_struct_name;
    let e_upper = to_snake_case(&ev.spec.name).to_ascii_uppercase();
    let sig = format!("val {ev_prop}: Flow<{ev_type}>");

    let kebab = to_snake_case(&model.module.name).replace('_', "-");
    write_sdk_block_doc(out, "    ", ev.spec.doc.as_deref(), "kotlin");
    writeln!(out, "    {sig}");
    writeln!(out, "        get() {{");
    writeln!(
        out,
        "            val _nvTx = transport ?: if (useRegistryEvents) io.github.nativeview.host.NvServiceRegistry.eventTransport({pascal}DirectConstants.SERVICE_ID) else null"
    );
    writeln!(out, "            if (_nvTx == null) {{");
    if model.has_in_process_host {
        writeln!(
            out,
            "                val _nvMsg = if (inProcessHost != null) \"{pascal} events are not available: no event source or Native View runtime attached.\" else \"{pascal} is not available: add the io.github.nativeview:nativeview-{kebab}-android dependency or attach a Native View runtime.\""
        );
    } else {
        writeln!(
            out,
            "                val _nvMsg = \"{pascal} is not available: add the io.github.nativeview:nativeview-{kebab}-android dependency or attach a Native View runtime.\""
        );
    }
    writeln!(out, "                return flow {{ throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, _nvMsg) }}");
    writeln!(out, "            }}");
    writeln!(out, "            return callbackFlow {{");
    writeln!(
        out,
        "                val _nvSub = _nvTx.subscribeEventsDecoded({pascal}DirectConstants.SERVICE_ID) {{ _nvEventId, _, _nvPayload ->"
    );
    writeln!(
        out,
        "                    if (_nvEventId == {pascal}DirectConstants.EVENT_{e_upper}) {{"
    );
    writeln!(out, "                        try {{");
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "                            if (!_nvPayload.hasRemaining()) trySend({ev_type}())");
        }
        WirePayloadShape::RawStr => {
            let pname = kotlin_ident(&ev.spec.params[0].name);
            writeln!(
                out,
                "                            trySend({ev_type}({pname} = WireCodec.decodeRawStr(_nvPayload)))"
            );
        }
        WirePayloadShape::RawBytes => {
            let pname = kotlin_ident(&ev.spec.params[0].name);
            writeln!(
                out,
                "                            trySend({ev_type}({pname} = WireCodec.copyRemaining(_nvPayload)))"
            );
        }
        WirePayloadShape::OptRawStr => {
            let pname = kotlin_ident(&ev.spec.params[0].name);
            writeln!(
                out,
                "                            trySend({ev_type}({pname} = WireCodec.decodeOptRawStr(_nvPayload)))"
            );
        }
        WirePayloadShape::OptRawBytes => {
            let pname = kotlin_ident(&ev.spec.params[0].name);
            writeln!(
                out,
                "                            trySend({ev_type}({pname} = WireCodec.decodeOptRawBytes(_nvPayload)))"
            );
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(
                out,
                "                            val _nvR = WireCodec.Reader(_nvPayload)"
            );
            writeln!(
                out,
                "                            val _nvEv = {ev_type}.decodeWire(_nvR)"
            );
            writeln!(out, "                            _nvR.requireEnd()");
            writeln!(out, "                            trySend(_nvEv)");
        }
    }
    writeln!(out, "                        }} catch (_: DirectException) {{");
    writeln!(out, "                        }} catch (_: IllegalArgumentException) {{");
    writeln!(out, "                        }}");
    writeln!(out, "                    }}");
    writeln!(out, "                }}");
    writeln!(out, "                awaitClose {{ _nvSub.close() }}");
    writeln!(out, "            }}.buffer(capacity = 64, onBufferOverflow = BufferOverflow.DROP_OLDEST)");
    writeln!(out, "        }}");
    writeln!(out);

    let _ = spec;
    api.push_member(
        &model.client_name,
        &ev_prop,
        GeneratedApiKind::Event,
        sig,
        ev.spec.doc.as_deref(),
    );
}
