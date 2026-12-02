//! Android Kotlin Direct-First emitter (`<Stem>HybridSpec.generated.kt` additions):
//! - `<Pascal>DirectConstants` + module `#[event]` data classes (`encodeWire` / `decodeWire`)
//! - `impl = "rust"`: `interface Hybrid<Pascal>Spec` + `class <Pascal>DirectClient` (direct JNI -> `nve_mod_*`, zero vtable)
//! - `impl = "host"`: `interface Hybrid<Pascal>Host` + `class <Pascal>HostRegistration` + `object <Pascal>HostBridge`

use crate::naming::{kotlin_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, WirePayloadShape,
    classify_direct_param, classify_wire_params,
};
use crate::writer::CodeWriter;

use super::direct_batch::{
    emit_kotlin_batch_builder, emit_kotlin_direct_client_submit_batch,
    emit_kotlin_host_batch_interface_methods, emit_kotlin_host_dispatch_batch,
};
use super::direct_codec::{
    emit_kotlin_wire_read, emit_kotlin_wire_write, kt_direct_host_param_type,
    kt_dispatch_method_name,
};
use super::type_helpers::{
    kotlin_int_literal, kotlin_jni_param_type, kotlin_jni_return_type, kotlin_long_literal,
    kotlin_method_sig, kotlin_type,
};

pub(super) fn emit_kotlin_direct_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    emit_kotlin_direct_constants(out, &pascal, m, spec);
    for ev in &m.events {
        emit_kotlin_module_event(out, &pascal, ev, spec);
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_kotlin_batch_builder(out, b, spec);
    }
    match m.implementation {
        HybridImpl::Rust => emit_kotlin_direct_rust_client(out, &pascal, m, spec),
        HybridImpl::Host => emit_kotlin_direct_host(out, &pascal, m, spec),
    }
}

fn emit_kotlin_direct_constants(
    out: &mut CodeWriter,
    pascal: &str,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    writeln!(out, "object {pascal}DirectConstants {{");
    writeln!(out, "    const val ABI_VERSION: Int = NveAbi.DIRECT_ABI_VERSION");
    writeln!(
        out,
        "    const val SERVICE_ID: Int = {} // 0x{:08X}",
        kotlin_int_literal(m.interface_id().raw()),
        m.interface_id()
    );
    writeln!(
        out,
        "    const val SCHEMA_HASH: Long = {} // 0x{:016X}",
        kotlin_long_literal(m.schema_hash(spec)),
        m.schema_hash(spec)
    );
    for (idx, method) in m.methods.iter().enumerate() {
        let m_upper = to_snake_case(&method.name).to_ascii_uppercase();
        writeln!(
            out,
            "    const val METHOD_{m_upper}: Int = {}",
            idx + 1
        );
    }
    for (idx, ev) in m.events.iter().enumerate() {
        let e_upper = to_snake_case(&ev.name).to_ascii_uppercase();
        writeln!(
            out,
            "    const val EVENT_{e_upper}: Int = {}",
            idx + 1
        );
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_kotlin_module_event(
    out: &mut CodeWriter,
    pascal: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    let ev_name = format!("{pascal}{}Event", to_pascal_case(&ev.name));
    if ev.params.is_empty() {
        writeln!(out, "class {ev_name} {{");
    } else {
        writeln!(out, "data class {ev_name}(");
        for (idx, p) in ev.params.iter().enumerate() {
            let comma = if idx + 1 == ev.params.len() { "" } else { "," };
            writeln!(out, "    val {}: {}{comma}", kotlin_ident(&p.name), kotlin_type(&p.ty));
        }
        writeln!(out, ") {{");
    }
    writeln!(out, "    fun encodeWire(w: WireCodec.Writer) {{");
    for p in &ev.params {
        let pname = kotlin_ident(&p.name);
        emit_kotlin_wire_write(out, "        ", "w", &format!("this.{pname}"), &p.ty, spec, 0);
    }
    writeln!(out, "    }}");
    writeln!(out, "    companion object {{");
    writeln!(out, "        fun decodeWire(r: WireCodec.Reader): {ev_name} {{");
    for (idx, p) in ev.params.iter().enumerate() {
        writeln!(out, "            val _nveF{idx}: {}", kotlin_type(&p.ty));
        emit_kotlin_wire_read(out, "            ", "r", &format!("_nveF{idx}"), &p.ty, spec, 0);
    }
    write!(out, "            return {ev_name}(");
    for (idx, p) in ev.params.iter().enumerate() {
        if idx > 0 {
            write!(out, ", ");
        }
        write!(out, "{} = _nveF{idx}", kotlin_ident(&p.name));
    }
    writeln!(out, ")");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_kotlin_direct_rust_client(
    out: &mut CodeWriter,
    pascal: &str,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    writeln!(out, "interface Hybrid{pascal}Spec {{");
    for method in &m.methods {
        writeln!(out, "    {}", kotlin_method_sig(method));
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "class {pascal}DirectClient private constructor(private var handle: Long) : Hybrid{pascal}Spec, AutoCloseable {{"
    );
    writeln!(out, "    companion object {{");
    writeln!(out, "        const val SERVICE_ID: Int = {pascal}DirectConstants.SERVICE_ID");
    writeln!(out, "        const val SCHEMA_HASH: Long = {pascal}DirectConstants.SCHEMA_HASH");
    writeln!(out);
    writeln!(out, "        fun create(): {pascal}DirectClient = {pascal}DirectClient(nativeCreate())");
    writeln!(out, "        @JvmStatic private external fun nativeCreate(): Long");
    writeln!(out, "        @JvmStatic private external fun nativeDestroy(_nveHandle: Long)");
    for method in &m.methods {
        let jni_name = format!("native{}", to_pascal_case(&method.name));
        let mut params = vec!["_nveHandle: Long".to_owned()];
        for p in &method.params {
            params.push(format!("{}: {}", kotlin_ident(&p.name), kotlin_jni_param_type(&p.ty)));
        }
        let ret = kotlin_jni_return_type(&method.return_type);
        let ret_suffix = if ret == "Unit" { String::new() } else { format!(": {ret}") };
        writeln!(
            out,
            "        @JvmStatic private external fun {jni_name}({}){ret_suffix}",
            params.join(", ")
        );
    }
    let batch = DirectBatchSpec::from_module(m, spec);
    if batch.is_some() {
        writeln!(
            out,
            "        @JvmStatic private external fun nativeSubmitBatch(_nveHandle: Long, _nveCmds: ByteArray, _nveCmdsLen: Int): ByteArray"
        );
    }
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    override fun close() {{");
    writeln!(out, "        val _nveH = this.handle");
    writeln!(out, "        this.handle = 0L");
    writeln!(out, "        if (_nveH != 0L) nativeDestroy(_nveH)");
    writeln!(out, "    }}");
    writeln!(out);

    for method in &m.methods {
        let jni_name = format!("native{}", to_pascal_case(&method.name));
        writeln!(out, "    override {} {{", kotlin_method_sig(method));
        let mut args = vec!["this.handle".to_owned()];
        for (idx, p) in method.params.iter().enumerate() {
            let pname = kotlin_ident(&p.name);
            match &p.ty {
                HybridType::Bool
                | HybridType::U8
                | HybridType::U16
                | HybridType::Usize
                | HybridType::I32
                | HybridType::U32
                | HybridType::I64
                | HybridType::U64
                | HybridType::F32
                | HybridType::F64
                | HybridType::ModStatus
                | HybridType::String => args.push(pname),
                HybridType::Enum(_) => args.push(format!("{pname}.rawValue")),
                HybridType::Bytes => args.push(format!("HybridRuntime.directBuffer({pname})")),
                other => {
                    writeln!(out, "        val _nveW{idx} = WireCodec.Writer()");
                    emit_kotlin_wire_write(out, "        ", &format!("_nveW{idx}"), &pname, other, spec, 0);
                    args.push(format!("_nveW{idx}.toDirectBuffer()"));
                }
            }
        }
        let call = format!("{jni_name}({})", args.join(", "));
        let effective_ret = match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        };
        match effective_ret {
            HybridType::Void => writeln!(out, "        {call}"),
            HybridType::Bool
            | HybridType::U8
            | HybridType::U16
            | HybridType::Usize
            | HybridType::I32
            | HybridType::U32
            | HybridType::I64
            | HybridType::U64
            | HybridType::F32
            | HybridType::F64
            | HybridType::ModStatus
            | HybridType::String
            | HybridType::Bytes => writeln!(out, "        return {call}"),
            HybridType::Enum(e) => writeln!(out, "        return {e}.fromRaw({call})"),
            other => {
                writeln!(out, "        val _nveR = WireCodec.Reader({call})");
                writeln!(out, "        val _nveOut: {}", kotlin_type(other));
                emit_kotlin_wire_read(out, "        ", "_nveR", "_nveOut", other, spec, 0);
                writeln!(out, "        _nveR.requireEnd()");
                writeln!(out, "        return _nveOut");
            }
        }
        writeln!(out, "    }}");
        writeln!(out);
    }
    if let Some(ref b) = batch {
        emit_kotlin_direct_client_submit_batch(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_kotlin_direct_host(
    out: &mut CodeWriter,
    pascal: &str,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let has_async = m.methods.iter().any(|mt| mt.is_async);
    let batch = DirectBatchSpec::from_module(m, spec);

    writeln!(out, "interface Hybrid{pascal}Host {{");
    for method in &m.methods {
        let mname = kotlin_ident(&to_camel_case(&method.name));
        let ok_ty = match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        };
        let ok_kt = kotlin_type(ok_ty);
        let mut params = vec!["surfaceToken: Long".to_owned()];
        if method.is_async {
            params.push("requestId: Long".to_owned());
        }
        for p in &method.params {
            params.push(format!("{}: {}", kotlin_ident(&p.name), kotlin_type(&p.ty)));
        }
        if method.is_async {
            if ok_kt == "Unit" {
                params.push("onDone: (Int) -> Unit".to_owned());
            } else {
                let nullable_ok = if ok_kt.ends_with('?') { ok_kt } else { format!("{ok_kt}?") };
                params.push(format!("onDone: (Int, {nullable_ok}) -> Unit"));
            }
            writeln!(out, "    fun {mname}({})", params.join(", "));
        } else if ok_kt == "Unit" {
            writeln!(out, "    fun {mname}({})", params.join(", "));
        } else {
            writeln!(out, "    fun {mname}({}): {ok_kt}", params.join(", "));
        }
    }
    if m.surface_scoped {
        writeln!(out, "    fun onSurfaceTeardown(surfaceToken: Long) {{}}");
    }
    if has_async {
        writeln!(out, "    fun cancel(surfaceToken: Long, requestId: Long) {{}}");
    }
    if let Some(ref b) = batch {
        emit_kotlin_host_batch_interface_methods(out, b, spec);
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "class {pascal}HostRegistration internal constructor(private val impl: Hybrid{pascal}Host) : AutoCloseable {{"
    );
    writeln!(out, "    @Volatile private var nativePtr: Long = 0L");
    writeln!(out);
    writeln!(out, "    internal fun attachNative(ptr: Long) {{ this.nativePtr = ptr }}");
    writeln!(out, "    val opsPointer: Long get() {{ val _p = this.nativePtr; return if (_p == 0L) 0L else {pascal}HostBridge._opsPtr(_p) }}");
    writeln!(out, "    fun registerWith(regFnPtr: Long, unregFnPtr: Long = 0L, wireRegFnPtr: Long = 0L): Int = {pascal}HostBridge._registerHost(regFnPtr, unregFnPtr, wireRegFnPtr, this.nativePtr)");
    writeln!(out);
    writeln!(out, "    override fun close() {{");
    writeln!(out, "        val _p = synchronized(this) {{ val cur = this.nativePtr; this.nativePtr = 0L; cur }}");
    writeln!(out, "        if (_p != 0L) {pascal}HostBridge._destroyHost(_p)");
    writeln!(out, "    }}");
    writeln!(out);

    for method in &m.methods {
        emit_kotlin_host_dispatch_method(out, pascal, method, spec);
    }
    if m.surface_scoped {
        writeln!(out, "    @JvmName(\"_nveDispatchSurfaceTeardown\")");
        writeln!(out, "    internal fun _nveDispatchSurfaceTeardown(surfaceToken: Long) {{");
        writeln!(out, "        try {{ impl.onSurfaceTeardown(surfaceToken) }} catch (_: Throwable) {{}}");
        writeln!(out, "    }}");
    }
    if has_async {
        writeln!(out, "    @JvmName(\"_nveDispatchCancel\")");
        writeln!(out, "    internal fun _nveDispatchCancel(surfaceToken: Long, requestId: Long) {{");
        writeln!(out, "        try {{ impl.cancel(surfaceToken, requestId) }} catch (_: Throwable) {{}}");
        writeln!(out, "    }}");
    }
    if let Some(ref b) = batch {
        emit_kotlin_host_dispatch_batch(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "object {pascal}HostBridge {{");
    writeln!(out, "    fun create(impl: Hybrid{pascal}Host): {pascal}HostRegistration {{");
    writeln!(out, "        val reg = {pascal}HostRegistration(impl)");
    writeln!(out, "        reg.attachNative(nativeCreateHost(reg))");
    writeln!(out, "        return reg");
    writeln!(out, "    }}");
    writeln!(out, "    fun register(regFnPtr: Long, impl: Hybrid{pascal}Host, unregFnPtr: Long = 0L, wireRegFnPtr: Long = 0L): {pascal}HostRegistration {{");
    writeln!(out, "        val reg = create(impl)");
    writeln!(out, "        val st = reg.registerWith(regFnPtr, unregFnPtr, wireRegFnPtr)");
    writeln!(out, "        if (st < 0) {{ reg.close(); throw WireCodec.DirectException(st, \"failed to register {pascal} host\") }}");
    writeln!(out, "        return reg");
    writeln!(out, "    }}");
    for ev in &m.events {
        emit_kotlin_host_event_fn(out, pascal, ev, spec);
    }
    writeln!(out, "    internal fun _opsPtr(bridgePtr: Long): Long = nativeOpsPtr(bridgePtr)");
    writeln!(out, "    internal fun _registerHost(regFnPtr: Long, unregFnPtr: Long, wireRegFnPtr: Long, bridgePtr: Long): Int = nativeRegisterHost(regFnPtr, unregFnPtr, wireRegFnPtr, bridgePtr)");
    writeln!(out, "    internal fun _destroyHost(bridgePtr: Long) = nativeDestroyHost(bridgePtr)");
    if has_async {
        writeln!(out, "    internal fun _completeAsync(bridgePtr: Long, requestId: Long, status: Int, payload: ByteArray?) = nativeCompleteAsync(bridgePtr, requestId, status, payload)");
    }
    writeln!(out, "    @JvmStatic private external fun nativeCreateHost(reg: {pascal}HostRegistration): Long");
    writeln!(out, "    @JvmStatic private external fun nativeOpsPtr(bridgePtr: Long): Long");
    writeln!(out, "    @JvmStatic private external fun nativeRegisterHost(regFnPtr: Long, unregFnPtr: Long, wireRegFnPtr: Long, bridgePtr: Long): Int");
    writeln!(out, "    @JvmStatic private external fun nativeDestroyHost(bridgePtr: Long)");
    if has_async {
        writeln!(out, "    @JvmStatic private external fun nativeCompleteAsync(bridgePtr: Long, requestId: Long, status: Int, payload: ByteArray?)");
    }
    if !m.events.is_empty() {
        writeln!(out, "    @JvmStatic private external fun nativeEmitEvent(sinkFnPtr: Long, sinkCtxPtr: Long, targetToken: Long, eventId: Int, retained: Boolean, payload: ByteArray): Int");
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_kotlin_host_dispatch_method(
    out: &mut CodeWriter,
    pascal: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let disp = kt_dispatch_method_name(&method.name);
    let mname = kotlin_ident(&to_camel_case(&method.name));
    let ret = DirectReturnSpec::classify(method, spec);
    let mut params = vec!["surfaceToken: Long".to_owned()];
    if method.is_async {
        params.push("requestId: Long".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        params.push(format!("_nveA{idx}: {}", kt_direct_host_param_type(&p.ty, spec)));
    }
    let ret_kt = if method.is_async { "Int" } else { "ByteArray" };
    writeln!(out, "    @JvmName(\"{disp}\")");
    writeln!(out, "    internal fun {disp}({}): {ret_kt} {{", params.join(", "));
    if !method.is_async {
        writeln!(out, "        val _nveW = WireCodec.Writer()");
    }
    writeln!(out, "        try {{");
    let mut call_args = vec!["surfaceToken".to_owned()];
    if method.is_async {
        call_args.push("requestId".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => match &p.ty {
                HybridType::Enum(e) => call_args.push(format!("{e}.fromRaw(_nveA{idx})")),
                HybridType::Struct(s) => {
                    writeln!(out, "            val _nveR{idx} = WireCodec.Reader(_nveA{idx})");
                    writeln!(out, "            val _nveP{idx} = {s}.decodeWire(_nveR{idx})");
                    writeln!(out, "            _nveR{idx}.requireEnd()");
                    call_args.push(format!("_nveP{idx}"));
                }
                _ => call_args.push(format!("_nveA{idx}")),
            },
            DirectParamKind::Str
            | DirectParamKind::Bytes
            | DirectParamKind::OptStr
            | DirectParamKind::OptBytes => call_args.push(format!("_nveA{idx}")),
            DirectParamKind::OptPod { inner, .. } => {
                writeln!(out, "            val _nveP{idx}: {} = if (_nveA{idx} == null) null else {{", kotlin_type(&p.ty));
                writeln!(out, "                val _nveR{idx} = WireCodec.Reader(_nveA{idx})");
                writeln!(out, "                val _nveV{idx}: {}", kotlin_type(&inner));
                emit_kotlin_wire_read(out, "                ", &format!("_nveR{idx}"), &format!("_nveV{idx}"), &inner, spec, 0);
                writeln!(out, "                _nveR{idx}.requireEnd()");
                writeln!(out, "                _nveV{idx}");
                writeln!(out, "            }}");
                call_args.push(format!("_nveP{idx}"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "            val _nveR{idx} = WireCodec.Reader(_nveA{idx})");
                writeln!(out, "            val _nveP{idx}: {}", kotlin_type(&p.ty));
                emit_kotlin_wire_read(out, "            ", &format!("_nveR{idx}"), &format!("_nveP{idx}"), &p.ty, spec, 0);
                writeln!(out, "            _nveR{idx}.requireEnd()");
                call_args.push(format!("_nveP{idx}"));
            }
        }
    }

    if method.is_async {
        let ok_kt = kotlin_type(ret.ok_hybrid_type(method));
        if ok_kt == "Unit" {
            writeln!(out, "            val _nveCb: (Int) -> Unit = {{ _st ->");
            writeln!(out, "                val _eff = if (_st < 0 || _st == WireCodec.ModStatus.OK.code) _st else WireCodec.ModStatus.CODEC.code");
            writeln!(out, "                {pascal}HostBridge._completeAsync(this.nativePtr, requestId, _eff, null)");
            writeln!(out, "            }}");
        } else {
            let nullable_ok = if ok_kt.ends_with('?') { ok_kt } else { format!("{ok_kt}?") };
            writeln!(out, "            val _nveCb: (Int, {nullable_ok}) -> Unit = {{ _st, _val ->");
            writeln!(out, "                try {{");
            writeln!(out, "                    if (_st < 0) {{");
            writeln!(out, "                        {pascal}HostBridge._completeAsync(this.nativePtr, requestId, _st, null)");
            if ret.is_option_ok() {
                writeln!(out, "                    }} else if (_st == WireCodec.ModStatus.OK_NONE.code || (_st == WireCodec.ModStatus.OK.code && _val == null)) {{");
                writeln!(out, "                        {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.OK_NONE.code, null)");
                writeln!(out, "                    }} else if (_st != WireCodec.ModStatus.OK.code) {{");
                writeln!(out, "                        {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.CODEC.code, null)");
                writeln!(out, "                    }} else {{");
                writeln!(out, "                        val _nonNull = _val!!");
                emit_kotlin_ok_bytes(out, "                        ", "_nonNull", &ret.ok, spec, "_nvePay");
                writeln!(out, "                        {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.OK.code, _nvePay)");
                writeln!(out, "                    }}");
            } else {
                writeln!(out, "                    }} else if (_st != WireCodec.ModStatus.OK.code || _val == null) {{");
                writeln!(out, "                        {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.CODEC.code, null)");
                writeln!(out, "                    }} else {{");
                emit_kotlin_ok_bytes(out, "                        ", "_val", &ret.ok, spec, "_nvePay");
                writeln!(out, "                        {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.OK.code, _nvePay)");
                writeln!(out, "                    }}");
            }
            writeln!(out, "                }} catch (_: Throwable) {{");
            writeln!(out, "                    {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.CODEC.code, null)");
            writeln!(out, "                }}");
            writeln!(out, "            }}");
        }
        call_args.push("_nveCb".to_owned());
        writeln!(out, "            impl.{mname}({})", call_args.join(", "));
        writeln!(out, "            return WireCodec.ModStatus.OK.code");
        writeln!(out, "        }} catch (e: WireCodec.DirectException) {{");
        writeln!(out, "            return if (e.statusCode() < 0) e.statusCode() else WireCodec.ModStatus.INTERNAL_ERROR.code");
        writeln!(out, "        }} catch (_: Throwable) {{");
        writeln!(out, "            return WireCodec.ModStatus.INTERNAL_ERROR.code");
        writeln!(out, "        }}");
    } else {
        let call = format!("impl.{mname}({})", call_args.join(", "));
        match &ret.ok {
            DirectOkKind::Void => {
                writeln!(out, "            {call}");
                writeln!(out, "            _nveW.putI32(WireCodec.ModStatus.OK.code)");
            }
            _ if ret.is_option_ok() => {
                writeln!(out, "            val _nveRes = {call}");
                writeln!(out, "            if (_nveRes == null) {{");
                writeln!(out, "                _nveW.putI32(WireCodec.ModStatus.OK_NONE.code)");
                writeln!(out, "            }} else {{");
                writeln!(out, "                _nveW.putI32(WireCodec.ModStatus.OK.code)");
                emit_kotlin_ok_append(out, "                ", "_nveW", "_nveRes", &ret.ok, spec);
                writeln!(out, "            }}");
            }
            _ => {
                writeln!(out, "            val _nveRes = {call}");
                writeln!(out, "            _nveW.putI32(WireCodec.ModStatus.OK.code)");
                emit_kotlin_ok_append(out, "            ", "_nveW", "_nveRes", &ret.ok, spec);
            }
        }
        writeln!(out, "            return _nveW.toByteArray()");
        writeln!(out, "        }} catch (e: WireCodec.DirectException) {{");
        writeln!(out, "            _nveW.clear()");
        writeln!(out, "            _nveW.putI32(if (e.statusCode() < 0) e.statusCode() else WireCodec.ModStatus.INTERNAL_ERROR.code)");
        if ret.err == DirectErrKind::String {
            writeln!(out, "            try {{ val _em = WireCodec.utf8BytesStrict(e.message ?: \"\"); _nveW.putRaw(_em, 0, _em.size) }} catch (_: Throwable) {{}}");
        }
        writeln!(out, "            return _nveW.toByteArray()");
        writeln!(out, "        }} catch (e: Throwable) {{");
        writeln!(out, "            _nveW.clear()");
        if ret.err == DirectErrKind::String {
            writeln!(out, "            _nveW.putI32(WireCodec.ModStatus.ERR_MESSAGE.code)");
            writeln!(out, "            try {{ val _em = WireCodec.utf8BytesStrict(e.message ?: \"host error\"); _nveW.putRaw(_em, 0, _em.size) }} catch (_: Throwable) {{}}");
        } else {
            writeln!(out, "            _nveW.putI32(WireCodec.ModStatus.INTERNAL_ERROR.code)");
        }
        writeln!(out, "            return _nveW.toByteArray()");
        writeln!(out, "        }}");
    }
    writeln!(out, "    }}");
}

fn emit_kotlin_ok_append(
    out: &mut CodeWriter,
    indent: &str,
    w: &str,
    val: &str,
    ok: &DirectOkKind,
    spec: &HybridFileSpec,
) {
    match ok {
        DirectOkKind::Void => {}
        DirectOkKind::Str | DirectOkKind::OptStr => {
            writeln!(out, "{indent}val _utf8 = WireCodec.utf8BytesStrict({val})");
            writeln!(out, "{indent}{w}.putRaw(_utf8, 0, _utf8.size)");
        }
        DirectOkKind::Bytes | DirectOkKind::OptBytes => {
            writeln!(out, "{indent}{w}.putRaw({val}, 0, {val}.size)");
        }
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => {
            emit_kotlin_wire_write(out, indent, w, val, ty, spec, 0);
        }
    }
}

fn emit_kotlin_ok_bytes(
    out: &mut CodeWriter,
    indent: &str,
    val: &str,
    ok: &DirectOkKind,
    spec: &HybridFileSpec,
    dst: &str,
) {
    match ok {
        DirectOkKind::Void => writeln!(out, "{indent}val {dst} = ByteArray(0)"),
        DirectOkKind::Str | DirectOkKind::OptStr => {
            writeln!(out, "{indent}val {dst} = WireCodec.utf8BytesStrict({val})");
        }
        DirectOkKind::Bytes | DirectOkKind::OptBytes => writeln!(out, "{indent}val {dst} = {val}"),
        DirectOkKind::Scalar(ty)
        | DirectOkKind::OptPod { inner: ty, .. }
        | DirectOkKind::WireEncoded(ty)
        | DirectOkKind::OptWireEncoded(ty) => {
            writeln!(out, "{indent}val _nveAw = WireCodec.Writer()");
            emit_kotlin_wire_write(out, indent, "_nveAw", val, ty, spec, 0);
            writeln!(out, "{indent}val {dst} = _nveAw.toByteArray()");
        }
    }
}

fn emit_kotlin_host_event_fn(
    out: &mut CodeWriter,
    pascal: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    let ev_pascal = to_pascal_case(&ev.name);
    let e_upper = to_snake_case(&ev.name).to_ascii_uppercase();
    let retained = if ev.retained { "true" } else { "false" };
    let mut params = vec![
        "sinkFnPtr: Long".to_owned(),
        "sinkCtxPtr: Long".to_owned(),
        "targetToken: Long".to_owned(),
    ];
    for p in &ev.params {
        params.push(format!("{}: {}", kotlin_ident(&p.name), kotlin_type(&p.ty)));
    }
    writeln!(out, "    fun emit{ev_pascal}({}): Int {{", params.join(", "));
    match classify_wire_params(&ev.params, spec) {
        WirePayloadShape::Empty => writeln!(out, "        val _pay = ByteArray(0)"),
        WirePayloadShape::RawStr => {
            writeln!(out, "        val _pay = WireCodec.utf8BytesStrict({})", kotlin_ident(&ev.params[0].name));
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "        val _pay = {}", kotlin_ident(&ev.params[0].name));
        }
        WirePayloadShape::OptRawStr => {
            let pn = kotlin_ident(&ev.params[0].name);
            writeln!(out, "        val _pay = if ({pn} == null) byteArrayOf(0) else {{ val _s = WireCodec.utf8BytesStrict({pn}); val _b = ByteArray(1 + _s.size); _b[0] = 1; System.arraycopy(_s, 0, _b, 1, _s.size); _b }}");
        }
        WirePayloadShape::OptRawBytes => {
            let pn = kotlin_ident(&ev.params[0].name);
            writeln!(out, "        val _pay = if ({pn} == null) byteArrayOf(0) else {{ val _b = ByteArray(1 + {pn}.size); _b[0] = 1; System.arraycopy({pn}, 0, _b, 1, {pn}.size); _b }}");
        }
        _ => {
            writeln!(out, "        val _w = WireCodec.Writer()");
            for p in &ev.params {
                emit_kotlin_wire_write(out, "        ", "_w", &kotlin_ident(&p.name), &p.ty, spec, 0);
            }
            writeln!(out, "        val _pay = _w.toByteArray()");
        }
    }
    writeln!(
        out,
        "        return nativeEmitEvent(sinkFnPtr, sinkCtxPtr, targetToken, {pascal}DirectConstants.EVENT_{e_upper}, {retained}, _pay)"
    );
    writeln!(out, "    }}");
}
