//! Unified Kotlin `<Pascal>Client` emitter over transport ([`NvTransport`], in-process
//! `Hybrid<Pascal>Host`, or direct JNI for `impl = "rust"`) + structured [`GeneratedApi`]
//! recording. Shared across every `binding = "direct"` module regardless of `impl`.

use crate::naming::{kotlin_ident, to_pascal_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_block_doc};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape, enum_repr,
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
    let host = &model.host_name;
    let has_async = model.methods.iter().any(|m| m.is_async);

    write_block_doc(out, "", model.module.doc.as_deref());
    writeln!(out, "class {client} private constructor(");
    if model.has_in_process_host {
        writeln!(out, "    private val inProcessHost: {host}?,");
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

    if !model.events.is_empty() {
        emit_kotlin_event_flow_class(out);
    }

    if model.has_in_process_host {
        let sig = if model.events.is_empty() {
            format!("constructor(host: {host}, surfaceToken: Long = 0L)")
        } else {
            format!("constructor(host: {host}, surfaceToken: Long = 0L, events: NvTransport? = null)")
        };
        writeln!(out, "    /** Calls `host` directly in process with zero FFI overhead. */");
        let ev_arg = if model.events.is_empty() { "null" } else { "events" };
        if model.is_rust_impl {
            writeln!(out, "    {sig} : this(host, surfaceToken, null, {ev_arg}, true)");
        } else {
            writeln!(out, "    {sig} : this(host, surfaceToken, {ev_arg}, true)");
        }
        writeln!(out);
        api.push_member(
            client,
            if model.events.is_empty() {
                "constructor(host:surfaceToken:)"
            } else {
                "constructor(host:surfaceToken:events:)"
            },
            GeneratedApiKind::Method,
            sig,
            Some("Calls a same-language host implementation directly in process with zero FFI hop."),
        );
    }

    let transport_sig = "constructor(transport: NvTransport)".to_owned();
    writeln!(
        out,
        "    /** Routes calls through `transport` (e.g. `JniNvTransport`). */"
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
        Some("Routes calls through an NvTransport implementation (JNI or test transport)."),
    );

    if model.is_rust_impl {
        writeln!(out, "    companion object {{");
        let sig = format!("fun create(): {client}");
        writeln!(out, "        /** Connects directly to the linked Rust module over JNI. */");
        if model.has_in_process_host {
            writeln!(out, "        {sig} = {client}(null, 0L, {pascal}DirectClient.create(), null, true)");
        } else {
            writeln!(out, "        {sig} = {client}({pascal}DirectClient.create(), null, true)");
        }
        writeln!(out, "    }}");
        writeln!(out);
        api.push_member(
            client,
            "create",
            GeneratedApiKind::Method,
            sig,
            Some("Connects directly to the linked Rust module over JNI."),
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

fn emit_kotlin_event_flow_class(out: &mut CodeWriter) {
    writeln!(
        out,
        "    /** Zero-dependency cold event stream supporting callback subscription, bounded buffering, and `suspend fun collect`. */"
    );
    writeln!(
        out,
        "    class EventFlow<T> private constructor(private val maxBuffer: Int, private val subscribeFn: ((T) -> Unit) -> NvTransport.EventSubscription) {{"
    );
    writeln!(
        out,
        "        constructor(subscribeFn: ((T) -> Unit) -> NvTransport.EventSubscription) : this(0, subscribeFn)"
    );
    writeln!(out);
    writeln!(
        out,
        "        fun buffered(capacity: Int): EventFlow<T> = EventFlow(capacity.coerceAtLeast(0), subscribeFn)"
    );
    writeln!(out);
    writeln!(
        out,
        "        fun subscribe(listener: (T) -> Unit): NvTransport.EventSubscription = subscribeFn(listener)"
    );
    writeln!(out);
    writeln!(
        out,
        "        suspend fun collect(collector: suspend (T) -> Unit) {{"
    );
    writeln!(out, "            val lock = Any()");
    writeln!(out, "            val queue = ArrayDeque<T>()");
    writeln!(
        out,
        "            var waiter: kotlin.coroutines.Continuation<Unit>? = null"
    );
    writeln!(out, "            val sub = subscribeFn {{ item ->");
    writeln!(out, "                val cont: kotlin.coroutines.Continuation<Unit>?");
    writeln!(out, "                synchronized(lock) {{");
    writeln!(out, "                    if (maxBuffer > 0 && queue.size >= maxBuffer) {{");
    writeln!(out, "                        queue.removeFirst()");
    writeln!(out, "                    }}");
    writeln!(out, "                    queue.addLast(item)");
    writeln!(out, "                    cont = waiter");
    writeln!(out, "                    waiter = null");
    writeln!(out, "                }}");
    writeln!(out, "                cont?.resumeWith(Result.success(Unit))");
    writeln!(out, "            }}");
    writeln!(out, "            try {{");
    writeln!(out, "                while (true) {{");
    writeln!(out, "                    val next: T? = synchronized(lock) {{");
    writeln!(out, "                        if (queue.isEmpty()) null else queue.removeFirst()");
    writeln!(out, "                    }}");
    writeln!(out, "                    if (next != null) {{");
    writeln!(out, "                        collector(next)");
    writeln!(out, "                    }} else {{");
    writeln!(
        out,
        "                        kotlin.coroutines.suspendCoroutine<Unit> {{ c ->"
    );
    writeln!(out, "                            val ready = synchronized(lock) {{");
    writeln!(out, "                                if (queue.isEmpty()) {{");
    writeln!(out, "                                    waiter = c");
    writeln!(out, "                                    false");
    writeln!(out, "                                }} else {{");
    writeln!(out, "                                    true");
    writeln!(out, "                                }}");
    writeln!(out, "                            }}");
    writeln!(
        out,
        "                            if (ready) c.resumeWith(Result.success(Unit))"
    );
    writeln!(out, "                        }}");
    writeln!(out, "                    }}");
    writeln!(out, "                }}");
    writeln!(out, "            }} finally {{");
    writeln!(out, "                sub.close()");
    writeln!(out, "            }}");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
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

    write_block_doc(out, "    ", cm.spec.doc.as_deref());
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
                "            return kotlin.coroutines.suspendCoroutine {{ _nvCont ->"
            );
            let mut call_args = vec!["surfaceToken".to_owned(), "_nvReqId".to_owned()];
            call_args.extend(args);
            if cm.is_void_ok {
                writeln!(
                    out,
                    "                _nvHost.{mname}({}) {{ _nvStatus ->",
                    call_args.join(", ")
                );
                writeln!(
                    out,
                    "                    if (_nvStatus == 0) _nvCont.resumeWith(Result.success(Unit))"
                );
                writeln!(
                    out,
                    "                    else _nvCont.resumeWith(Result.failure(WireCodec.DirectException(_nvStatus, \"{pascal}.{mname} failed\")))"
                );
                writeln!(out, "                }}");
            } else {
                writeln!(
                    out,
                    "                _nvHost.{mname}({}) {{ _nvStatus, _nvVal ->",
                    call_args.join(", ")
                );
                writeln!(out, "                    if (_nvStatus == 0) {{");
                if ok_kt.ends_with('?') {
                    writeln!(
                        out,
                        "                        _nvCont.resumeWith(Result.success(_nvVal))"
                    );
                } else {
                    writeln!(
                        out,
                        "                        if (_nvVal != null) _nvCont.resumeWith(Result.success(_nvVal))"
                    );
                    writeln!(
                        out,
                        "                        else _nvCont.resumeWith(Result.failure(WireCodec.DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, \"missing async result\")))"
                    );
                }
                writeln!(out, "                    }} else {{");
                writeln!(
                    out,
                    "                        _nvCont.resumeWith(Result.failure(WireCodec.DirectException(_nvStatus, \"{pascal}.{mname} failed\")))"
                );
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
        "        val _nvTx = transport ?: throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, \"{pascal}Client has no active transport\")"
    );
    emit_kotlin_encode_req(out, "        ", cm, spec);

    if cm.is_async {
        writeln!(
            out,
            "        val _nvReply: ByteArray = kotlin.coroutines.suspendCoroutine {{ _nvCont ->"
        );
        writeln!(
            out,
            "            _nvTx.invokeAsync({pascal}DirectConstants.SERVICE_ID, {pascal}DirectConstants.METHOD_{m_upper}, _nvReqBytes) {{ _nvStatus, _nvPayload ->"
        );
        writeln!(out, "                if (_nvStatus == 0) {{");
        writeln!(
            out,
            "                    _nvCont.resumeWith(Result.success(_nvPayload ?: ByteArray(0)))"
        );
        writeln!(out, "                }} else {{");
        writeln!(
            out,
            "                    _nvCont.resumeWith(Result.failure(WireCodec.DirectException(_nvStatus, \"{pascal}.{mname} failed\")))"
        );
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

    // Idiomatic Result<T>-returning wrapper alongside the throwing method.
    let result_name = format!("{mname}Result");
    let params_decl: Vec<String> = cm
        .spec
        .params
        .iter()
        .map(|p| format!("{}: {}", kotlin_ident(&p.name), kotlin_type(&p.ty)))
        .collect();
    let args_call: Vec<String> = cm
        .spec
        .params
        .iter()
        .map(|p| kotlin_ident(&p.name))
        .collect();
    let suspend_kw = if cm.is_async { "suspend " } else { "" };
    let res_type = if cm.is_void_ok { "Unit" } else { ok_kt.as_str() };
    let result_sig = format!(
        "{suspend_kw}fun {result_name}({}): Result<{res_type}>",
        params_decl.join(", ")
    );
    writeln!(
        out,
        "    {result_sig} = runCatching {{ {mname}({}) }}",
        args_call.join(", ")
    );
    writeln!(out);
    api.push_member(
        &model.client_name,
        &result_name,
        GeneratedApiKind::Method,
        result_sig,
        cm.spec.doc.as_deref(),
    );
}

fn emit_kotlin_client_event(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    ev: &DirectClientEvent<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let ev_fn = format!("{}Events", kotlin_ident(&ev.camel_name));
    let ev_type = &ev.event_struct_name;
    let e_upper = to_snake_case(&ev.spec.name).to_ascii_uppercase();
    let sig = format!("fun {ev_fn}(): EventFlow<{ev_type}>");

    write_block_doc(out, "    ", ev.spec.doc.as_deref());
    writeln!(out, "    {sig} = EventFlow<{ev_type}> {{ _nvListener ->");
    writeln!(
        out,
        "        val _nvTx = transport ?: throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, \"events require an NvTransport\")"
    );
    writeln!(
        out,
        "        _nvTx.subscribeEvents({pascal}DirectConstants.SERVICE_ID) {{ _nvEventId, _, _nvPayload ->"
    );
    writeln!(
        out,
        "            if (_nvEventId == {pascal}DirectConstants.EVENT_{e_upper}) {{"
    );
    writeln!(out, "                try {{");
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "                    if (_nvPayload.isEmpty()) _nvListener({ev_type}())");
        }
        WirePayloadShape::RawStr => {
            let pname = kotlin_ident(&ev.spec.params[0].name);
            writeln!(
                out,
                "                    _nvListener({ev_type}({pname} = String(_nvPayload, Charsets.UTF_8)))"
            );
        }
        WirePayloadShape::RawBytes => {
            let pname = kotlin_ident(&ev.spec.params[0].name);
            writeln!(
                out,
                "                    _nvListener({ev_type}({pname} = _nvPayload))"
            );
        }
        WirePayloadShape::OptRawStr => {
            let pname = kotlin_ident(&ev.spec.params[0].name);
            writeln!(
                out,
                "                    if (_nvPayload.size == 1 && _nvPayload[0].toInt() == 0) _nvListener({ev_type}({pname} = null))"
            );
            writeln!(
                out,
                "                    else if (_nvPayload.isNotEmpty() && _nvPayload[0].toInt() == 1) _nvListener({ev_type}({pname} = String(_nvPayload, 1, _nvPayload.size - 1, Charsets.UTF_8)))"
            );
        }
        WirePayloadShape::OptRawBytes => {
            let pname = kotlin_ident(&ev.spec.params[0].name);
            writeln!(
                out,
                "                    if (_nvPayload.size == 1 && _nvPayload[0].toInt() == 0) _nvListener({ev_type}({pname} = null))"
            );
            writeln!(
                out,
                "                    else if (_nvPayload.isNotEmpty() && _nvPayload[0].toInt() == 1) _nvListener({ev_type}({pname} = _nvPayload.copyOfRange(1, _nvPayload.size)))"
            );
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(
                out,
                "                    val _nvR = WireCodec.Reader(_nvPayload)"
            );
            writeln!(
                out,
                "                    val _nvEv = {ev_type}.decodeWire(_nvR)"
            );
            writeln!(out, "                    _nvR.requireEnd()");
            writeln!(out, "                    _nvListener(_nvEv)");
        }
    }
    writeln!(out, "                }} catch (_: WireCodec.DirectException) {{");
    writeln!(out, "                }} catch (_: IllegalArgumentException) {{");
    writeln!(out, "                }}");
    writeln!(out, "            }}");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out);

    let _ = spec;
    api.push_member(
        &model.client_name,
        &ev_fn,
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
                "{indent}val _nvReqBytes = {p}.toByteArray(Charsets.UTF_8)"
            );
        }
        WirePayloadShape::RawBytes => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(out, "{indent}val _nvReqBytes = {p}");
        }
        WirePayloadShape::OptRawStr => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(out, "{indent}val _nvReqBytes = if ({p} == null) {{");
            writeln!(out, "{indent}    byteArrayOf(0)");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}    val _nvB = {p}.toByteArray(Charsets.UTF_8)");
            writeln!(out, "{indent}    ByteArray(1 + _nvB.size).also {{ it[0] = 1; System.arraycopy(_nvB, 0, it, 1, _nvB.size) }}");
            writeln!(out, "{indent}}}");
        }
        WirePayloadShape::OptRawBytes => {
            let p = kotlin_ident(&cm.spec.params[0].name);
            writeln!(out, "{indent}val _nvReqBytes = if ({p} == null) {{");
            writeln!(out, "{indent}    byteArrayOf(0)");
            writeln!(out, "{indent}}} else {{");
            writeln!(out, "{indent}    ByteArray(1 + {p}.size).also {{ it[0] = 1; System.arraycopy({p}, 0, it, 1, {p}.size) }}");
            writeln!(out, "{indent}}}");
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
                "{indent}val _nvOut: {ok_kt} = String(_nvReply, Charsets.UTF_8)"
            );
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{indent}val _nvOut: {ok_kt} = _nvReply");
        }
        WirePayloadShape::OptRawStr => {
            writeln!(
                out,
                "{indent}val _nvOut: {ok_kt} = if (_nvReply.isEmpty() || _nvReply[0].toInt() == 0) null else String(_nvReply, 1, _nvReply.size - 1, Charsets.UTF_8)"
            );
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(
                out,
                "{indent}val _nvOut: {ok_kt} = if (_nvReply.isEmpty() || _nvReply[0].toInt() == 0) null else _nvReply.copyOfRange(1, _nvReply.size)"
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
    let _ = (enum_repr, to_pascal_case);
}
