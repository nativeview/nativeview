//! Unified Kotlin `<Pascal>Client` emitter over transport ([`NvTransport`], in-process
//! `<Pascal>Provider`, or direct JNI for `impl = "rust"`) + structured [`GeneratedApi`]
//! recording. Shared across every `binding = "direct"` module regardless of `impl`.

use crate::naming::{kotlin_ident, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_block_doc};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape,
};
use crate::writer::CodeWriter;

use super::super::type_helpers::kotlin_type;
use super::codec::{emit_kotlin_wire_read, emit_kotlin_wire_write};

/// Renders the idiomatic Kotlin method signature for `<Pascal>Client`.
pub(crate) fn kotlin_client_method_sig(cm: &DirectClientMethod<'_>) -> String {
    let mname = kotlin_ident(&cm.camel_name);
    let params: Vec<String> = cm
        .spec
        .params
        .iter()
        .map(|p| format!("{}: {}", kotlin_ident(&p.name), kotlin_type(&p.ty)))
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
    writeln!(out, "    @Suppress(\"UNUSED_PARAMETER\") _nvInternal: Boolean,");
    writeln!(out, ") : AutoCloseable {{");
    api.push(
        client,
        GeneratedApiKind::Client,
        format!("class {client} : AutoCloseable"),
        model.module.doc.as_deref(),
    );

    if model.has_in_process_host && has_async {
        writeln!(
            out,
            "    private val nextRequestId = java.util.concurrent.atomic.AtomicLong(1L)"
        );
        writeln!(out);
    }

    let default_sig = "constructor()".to_owned();
    writeln!(out, "    /** Uses the app's registered provider or default runtime transport. */");
    match (model.has_in_process_host, model.is_rust_impl) {
        (true, true) => writeln!(
            out,
            "    {default_sig} : this(io.github.nativeview.host.NvServiceRegistry.provider({pascal}DirectConstants.SERVICE_ID, {provider}::class.java), 0L, null, io.github.nativeview.host.NvServiceRegistry.defaultTransport(), true)"
        ),
        (true, false) => writeln!(
            out,
            "    {default_sig} : this(io.github.nativeview.host.NvServiceRegistry.provider({pascal}DirectConstants.SERVICE_ID, {provider}::class.java), 0L, io.github.nativeview.host.NvServiceRegistry.defaultTransport(), true)"
        ),
        (false, true) => writeln!(
            out,
            "    {default_sig} : this(null, io.github.nativeview.host.NvServiceRegistry.defaultTransport(), true)"
        ),
        (false, false) => writeln!(
            out,
            "    {default_sig} : this(io.github.nativeview.host.NvServiceRegistry.defaultTransport(), true)"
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
            writeln!(out, "    {sig} : this(provider, surfaceToken, null, {ev_arg}, true)");
        } else {
            writeln!(out, "    {sig} : this(provider, surfaceToken, {ev_arg}, true)");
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
        (true, true) => writeln!(out, "    {transport_sig} : this(null, 0L, null, transport, true)"),
        (true, false) => writeln!(out, "    {transport_sig} : this(null, 0L, transport, true)"),
        (false, true) => writeln!(out, "    {transport_sig} : this(null, transport, true)"),
        (false, false) => writeln!(out, "    {transport_sig} : this(transport, true)"),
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
            writeln!(out, "        {sig} = {client}(null, 0L, {pascal}DirectClient.create(), io.github.nativeview.host.NvServiceRegistry.defaultTransport(), true)");
        } else {
            writeln!(out, "        {sig} = {client}({pascal}DirectClient.create(), io.github.nativeview.host.NvServiceRegistry.defaultTransport(), true)");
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
        emit_kotlin_client_method(out, api, model, cm, spec);
    }

    if model.is_rust_impl && model.batch.is_some() {
        let batch_ty = format!("{pascal}Batch");
        let sig = format!("fun submitBatch(batch: {batch_ty}): BatchRuntime.BatchReplyTable");
        writeln!(out, "    {sig} {{");
        writeln!(out, "        val _nvDirect = directClient ?: throw BatchRuntime.BatchException(WireCodec.ModStatus.UNSUPPORTED.code, null, \"submitBatch requires direct JNI backend\", false)");
        writeln!(out, "        return _nvDirect.submitBatch(batch)");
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

    writeln!(out, "}}");
    writeln!(out);
}

fn emit_kotlin_client_method(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let mname = kotlin_ident(&cm.camel_name);
    let m_upper = to_snake_case(&cm.spec.name).to_ascii_uppercase();
    let ok_kt = kotlin_type(cm.ok_ty);
    let sig = kotlin_client_method_sig(cm);

    write_sdk_block_doc(out, "    ", cm.spec.doc.as_deref(), "kotlin");
    writeln!(out, "    {sig} {{");
    api.push_member(
        &model.client_name,
        &mname,
        GeneratedApiKind::Method,
        sig,
        cm.spec.doc.as_deref(),
    );

    if model.has_in_process_host {
        writeln!(out, "        val _nvHost = inProcessHost");
        writeln!(out, "        if (_nvHost != null) {{");
        let args: Vec<String> = cm
            .spec
            .params
            .iter()
            .map(|p| kotlin_ident(&p.name))
            .collect();
        if cm.is_async {
            writeln!(
                out,
                "            val _nvReqId = nextRequestId.getAndIncrement()"
            );
            writeln!(
                out,
                "            return suspendCancellableCoroutine {{ _nvCont ->"
            );
            writeln!(
                out,
                "                val _nvDone = java.util.concurrent.atomic.AtomicBoolean(false)"
            );
            writeln!(out, "                _nvCont.invokeOnCancellation {{");
            writeln!(out, "                    if (_nvDone.compareAndSet(false, true)) {{");
            writeln!(out, "                        _nvHost.cancel(surfaceToken, _nvReqId)");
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
                writeln!(out, "                    if (_nvDone.compareAndSet(false, true)) {{");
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
                writeln!(out, "                    if (_nvDone.compareAndSet(false, true)) {{");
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
            .map(|p| kotlin_ident(&p.name))
            .collect();
        if cm.is_void_ok {
            writeln!(out, "            _nvDirect.{mname}({})", args.join(", "));
            writeln!(out, "            return");
        } else {
            writeln!(
                out,
                "            return _nvDirect.{mname}({})",
                args.join(", ")
            );
        }
        writeln!(out, "        }}");
    }

    writeln!(
        out,
        "        val _nvTx = transport ?: throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, \"{pascal}Client has no active transport\")"
    );
    emit_kotlin_encode_req(out, "        ", cm, spec);

    if cm.is_async {
        writeln!(
            out,
            "        val _nvReply: ByteArray = suspendCancellableCoroutine {{ _nvCont ->"
        );
        writeln!(
            out,
            "            val _nvDone = java.util.concurrent.atomic.AtomicBoolean(false)"
        );
        writeln!(
            out,
            "            val _nvHandle = _nvTx.invokeAsync({pascal}DirectConstants.SERVICE_ID, {pascal}DirectConstants.METHOD_{m_upper}, _nvReqBytes) {{ _nvStatus, _nvPayload ->"
        );
        writeln!(out, "                if (_nvDone.compareAndSet(false, true)) {{");
        writeln!(out, "                    if (_nvStatus == 0) {{");
        writeln!(
            out,
            "                        _nvCont.resumeWith(Result.success(_nvPayload ?: ByteArray(0)))"
        );
        writeln!(out, "                    }} else {{");
        writeln!(
            out,
            "                        _nvCont.resumeWith(Result.failure(DirectException(_nvStatus, \"{pascal}.{mname} failed\")))"
        );
        writeln!(out, "                    }}");
        writeln!(out, "                }}");
        writeln!(out, "            }}");
        writeln!(out, "            _nvCont.invokeOnCancellation {{");
        writeln!(out, "                if (_nvDone.compareAndSet(false, true)) {{");
        writeln!(out, "                    _nvHandle.cancel()");
        writeln!(out, "                }}");
        writeln!(out, "            }}");
        writeln!(out, "        }}");
    } else {
        writeln!(
            out,
            "        val _nvReply = _nvTx.invokeSync({pascal}DirectConstants.SERVICE_ID, {pascal}DirectConstants.METHOD_{m_upper}, _nvReqBytes)"
        );
    }

    if !cm.is_void_ok {
        emit_kotlin_decode_reply(out, "        ", cm, spec);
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

    write_sdk_block_doc(out, "    ", ev.spec.doc.as_deref(), "kotlin");
    writeln!(out, "    {sig}");
    writeln!(out, "        get() {{");
    writeln!(out, "            val _nvTx = transport ?: return emptyFlow()");
    writeln!(out, "            return callbackFlow {{");
    writeln!(
        out,
        "                val _nvSub = _nvTx.subscribeEvents({pascal}DirectConstants.SERVICE_ID) {{ _nvEventId, _, _nvPayload ->"
    );
    writeln!(
        out,
        "                    if (_nvEventId == {pascal}DirectConstants.EVENT_{e_upper}) {{"
    );
    writeln!(out, "                        try {{");
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "                            if (_nvPayload.isEmpty()) trySend({ev_type}())");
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
                "                            trySend({ev_type}({pname} = _nvPayload))"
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
    writeln!(out, "            }}");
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

fn emit_kotlin_encode_req(
    out: &mut CodeWriter,
    indent: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    match &cm.req_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}val _nvReqBytes = ByteArray(0)");
        }
        WirePayloadShape::RawStr => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(
                out,
                "{indent}val _nvReqBytes = WireCodec.utf8BytesStrict({p})"
            );
        }
        WirePayloadShape::RawBytes => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(out, "{indent}val _nvReqBytes = {p}");
        }
        WirePayloadShape::OptRawStr => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(
                out,
                "{indent}val _nvReqBytes = WireCodec.encodeOptRawStr({p})"
            );
        }
        WirePayloadShape::OptRawBytes => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(
                out,
                "{indent}val _nvReqBytes = WireCodec.encodeOptRawBytes({p})"
            );
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{indent}val _nvW = WireCodec.Writer()");
            for p in &cm.spec.params {
                let pname = kotlin_ident(&p.name);
                emit_kotlin_wire_write(out, indent, "_nvW", &pname, &p.ty, spec, 0);
            }
            writeln!(out, "{indent}val _nvReqBytes = _nvW.toByteArray()");
        }
    }
}

fn emit_kotlin_decode_reply(
    out: &mut CodeWriter,
    indent: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    let ok_kt = kotlin_type(cm.ok_ty);
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => {}
        WirePayloadShape::RawStr => {
            writeln!(
                out,
                "{indent}val _nvOut: {ok_kt} = WireCodec.decodeRawStr(_nvReply)"
            );
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{indent}val _nvOut: {ok_kt} = _nvReply");
        }
        WirePayloadShape::OptRawStr => {
            writeln!(
                out,
                "{indent}val _nvOut: {ok_kt} = WireCodec.decodeOptRawStr(_nvReply)"
            );
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(
                out,
                "{indent}val _nvOut: {ok_kt} = WireCodec.decodeOptRawBytes(_nvReply)"
            );
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{indent}val _nvR = WireCodec.Reader(_nvReply)");
            writeln!(out, "{indent}val _nvOut: {ok_kt}");
            emit_kotlin_wire_read(out, indent, "_nvR", "_nvOut", cm.ok_ty, spec, 0);
            writeln!(out, "{indent}_nvR.requireEnd()");
        }
    }
}
