//! Android Kotlin Direct-First emitter (`<Stem>HybridSpec.generated.kt` additions):
//! - `<Pascal>DirectConstants` + module `#[event]` data classes (`encodeWire` / `decodeWire`)
//! - `impl = "rust"`: `interface Hybrid<Pascal>Spec` + `class <Pascal>DirectClient` (direct JNI -> `nv_mod_*`, zero vtable)
//! - `impl = "host"`: `interface <Pascal>Provider` + `class <Pascal>HostRegistration` + `object <Pascal>HostBridge`

use crate::naming::{kotlin_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectClientModel, DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec,
    WirePayloadShape, classify_direct_param, classify_wire_params,
};
use crate::writer::CodeWriter;

use super::batch::{
    emit_kotlin_batch_builder, emit_kotlin_direct_client_submit_batch,
    emit_kotlin_host_batch_interface_methods, emit_kotlin_host_dispatch_batch,
};
use super::client::emit_kotlin_unified_client;
use super::codec::{
    emit_kotlin_wire_read, emit_kotlin_param_write, emit_kotlin_wire_write, kt_direct_host_param_type,
    kt_dispatch_method_name,
};
use super::events::{emit_kotlin_direct_constants, emit_kotlin_module_event};
use super::super::type_helpers::{
    kotlin_bytes_overload_masks, kotlin_jni_param_type, kotlin_jni_return_type,
    kotlin_method_sig_with_mask, kotlin_type,
};

pub(crate) fn emit_kotlin_direct_module(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    emit_kotlin_direct_constants(out, &pascal, m, spec);
    for ev in &m.events {
        emit_kotlin_module_event(out, api, &pascal, ev, spec);
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_kotlin_batch_builder(out, b, spec);
    }
    match m.implementation {
        HybridImpl::Rust => emit_kotlin_direct_rust_client(out, &pascal, m, spec),
        HybridImpl::Host => {
            emit_kotlin_direct_host(out, &pascal, m, spec);
            api.push(
                format!("{pascal}Provider"),
                GeneratedApiKind::HostProtocol,
                format!("interface {pascal}Provider"),
                m.doc.as_deref(),
            );
        }
    }
    if let Some(model) = DirectClientModel::from_module(m, spec) {
        emit_kotlin_unified_client(out, api, &model, spec);
    }
}

fn emit_kotlin_direct_rust_client(
    out: &mut CodeWriter,
    pascal: &str,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    writeln!(out, "interface Hybrid{pascal}Spec {{");
    for method in &m.methods {
        let mname = kotlin_ident(&to_camel_case(&method.name));
        for (mask_idx, mask) in kotlin_bytes_overload_masks(&method.params).iter().enumerate() {
            let sig = kotlin_method_sig_with_mask(method, mask);
            if mask_idx == 0 {
                writeln!(out, "    {sig}");
            } else {
                let fwd: Vec<String> = method
                    .params
                    .iter()
                    .enumerate()
                    .map(|(idx, p)| {
                        let pn = kotlin_ident(&p.name);
                        if mask[idx] { format!("WireCodec.rawBytes({pn})") } else { pn }
                    })
                    .collect();
                writeln!(out, "    {sig} = {mname}({})", fwd.join(", "));
            }
        }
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
    writeln!(out, "        @JvmStatic private external fun nativeDestroy(_nvHandle: Long)");
    for method in &m.methods {
        let jni_name = format!("native{}", to_pascal_case(&method.name));
        let mut params = vec!["_nvHandle: Long".to_owned()];
        for (idx, p) in method.params.iter().enumerate() {
            let jty = kotlin_jni_param_type(&p.ty);
            params.push(format!("{}: {jty}", kotlin_ident(&p.name)));
            if jty == "ByteBuffer" {
                params.push(format!("_nvLen{idx}: Int"));
            }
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
            "        @JvmStatic private external fun nativeSubmitBatch(_nvHandle: Long, _nvCmds: ByteArray, _nvCmdsLen: Int): ByteArray"
        );
    }
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    override fun close() {{");
    writeln!(out, "        val _nvH = this.handle");
    writeln!(out, "        this.handle = 0L");
    writeln!(out, "        if (_nvH != 0L) nativeDestroy(_nvH)");
    writeln!(out, "    }}");
    writeln!(out);

    for method in &m.methods {
        let jni_name = format!("native{}", to_pascal_case(&method.name));
        for mask in kotlin_bytes_overload_masks(&method.params) {
            writeln!(out, "    override {} {{", kotlin_method_sig_with_mask(method, &mask));
            let mut args = vec!["this.handle".to_owned()];
            // Buffer arguments are staged on the thread's argument stack, released when the call returns.
            let staged = method.params.iter().any(|p| kotlin_jni_param_type(&p.ty) == "ByteBuffer");
            let ind = if staged {
                writeln!(out, "        val _nvArgs = DirectArgs.current()");
                writeln!(out, "        val _nvMark = _nvArgs.mark()");
                writeln!(out, "        try {{");
                "            "
            } else {
                "        "
            };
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
                    HybridType::Handle(_) => args.push(format!("{pname}.requireRawValue()")),
                    HybridType::Bytes => {
                        writeln!(out, "{ind}val _nvB{idx} = _nvArgs.stage({pname})");
                        args.push(format!("_nvB{idx}"));
                        args.push(format!("_nvB{idx}.limit()"));
                    }
                    other => {
                        writeln!(out, "{ind}val _nvBuf{idx} = WireCodec.Writer()");
                        emit_kotlin_param_write(out, ind, &format!("_nvBuf{idx}"), &pname, other, mask[idx], spec);
                        writeln!(out, "{ind}val _nvB{idx} = _nvArgs.stage(_nvBuf{idx})");
                        args.push(format!("_nvB{idx}"));
                        args.push(format!("_nvB{idx}.limit()"));
                    }
                }
            }
            let call = format!("{jni_name}({})", args.join(", "));
            let effective_ret = match &method.return_type {
                HybridType::Result { ok, .. } => ok.as_ref(),
                other => other,
            };
            match effective_ret {
                HybridType::Void => writeln!(out, "{ind}{call}"),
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
                | HybridType::Bytes => writeln!(out, "{ind}return {call}"),
                HybridType::Enum(e) => writeln!(out, "{ind}return {e}.fromRaw({call})"),
                HybridType::Handle(h) => {
                    writeln!(out, "{ind}val _nvH = {call}");
                    writeln!(out, "{ind}if (_nvH == 0L) throw DirectException(WireCodec.ModStatus.CODEC.code, \"zero {h} returned from JNI\")");
                    writeln!(out, "{ind}return {h}(_nvH)");
                }
                other => {
                    writeln!(out, "{ind}val _nvR = WireCodec.Reader({call})");
                    writeln!(out, "{ind}val _nvOut: {}", kotlin_type(other));
                    emit_kotlin_wire_read(out, ind, "_nvR", "_nvOut", other, spec, 0);
                    writeln!(out, "{ind}_nvR.requireEnd()");
                    writeln!(out, "{ind}return _nvOut");
                }
            }
            if staged {
                writeln!(out, "        }} finally {{");
                writeln!(out, "            _nvArgs.release(_nvMark)");
                writeln!(out, "        }}");
            }
            writeln!(out, "    }}");
            writeln!(out);
        }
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

    writeln!(out, "interface {pascal}Provider {{");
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
        "class {pascal}HostRegistration internal constructor(private val impl: {pascal}Provider) : AutoCloseable {{"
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
        writeln!(out, "    @JvmName(\"_nvDispatchSurfaceTeardown\")");
        writeln!(out, "    internal fun _nvDispatchSurfaceTeardown(surfaceToken: Long) {{");
        writeln!(out, "        try {{ impl.onSurfaceTeardown(surfaceToken) }} catch (_: Throwable) {{}}");
        writeln!(out, "    }}");
    }
    if has_async {
        writeln!(out, "    @JvmName(\"_nvDispatchCancel\")");
        writeln!(out, "    internal fun _nvDispatchCancel(surfaceToken: Long, requestId: Long) {{");
        writeln!(out, "        try {{ impl.cancel(surfaceToken, requestId) }} catch (_: Throwable) {{}}");
        writeln!(out, "    }}");
    }
    if let Some(ref b) = batch {
        emit_kotlin_host_dispatch_batch(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "object {pascal}HostBridge {{");
    writeln!(out, "    fun create(impl: {pascal}Provider): {pascal}HostRegistration {{");
    writeln!(out, "        val reg = {pascal}HostRegistration(impl)");
    writeln!(out, "        reg.attachNative(nativeCreateHost(reg))");
    writeln!(out, "        return reg");
    writeln!(out, "    }}");
    writeln!(out, "    fun register(regFnPtr: Long, impl: {pascal}Provider, unregFnPtr: Long = 0L, wireRegFnPtr: Long = 0L): {pascal}HostRegistration {{");
    writeln!(out, "        val reg = create(impl)");
    writeln!(out, "        val st = reg.registerWith(regFnPtr, unregFnPtr, wireRegFnPtr)");
    writeln!(out, "        if (st < 0) {{ reg.close(); throw DirectException(st, \"failed to register {pascal} host\") }}");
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
        params.push(format!("_nvA{idx}: {}", kt_direct_host_param_type(&p.ty, spec)));
    }
    let ret_kt = if method.is_async { "Int" } else { "ByteArray" };
    writeln!(out, "    @JvmName(\"{disp}\")");
    writeln!(out, "    internal fun {disp}({}): {ret_kt} {{", params.join(", "));
    if !method.is_async {
        writeln!(out, "        val _nvW = WireCodec.Writer()");
    }
    writeln!(out, "        try {{");
    let mut call_args = vec!["surfaceToken".to_owned()];
    if method.is_async {
        call_args.push("requestId".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => match &p.ty {
                HybridType::Enum(e) => call_args.push(format!("{e}.fromRaw(_nvA{idx})")),
                HybridType::Struct(s) => {
                    writeln!(out, "            val _nvR{idx} = WireCodec.Reader(_nvA{idx})");
                    writeln!(out, "            val _nvP{idx} = {s}.decodeWire(_nvR{idx})");
                    writeln!(out, "            _nvR{idx}.requireEnd()");
                    call_args.push(format!("_nvP{idx}"));
                }
                _ => call_args.push(format!("_nvA{idx}")),
            },
            DirectParamKind::Str
            | DirectParamKind::Bytes
            | DirectParamKind::OptStr
            | DirectParamKind::OptBytes => call_args.push(format!("_nvA{idx}")),
            DirectParamKind::OptPod { inner, .. } => {
                writeln!(out, "            val _nvP{idx}: {} = if (_nvA{idx} == null) null else {{", kotlin_type(&p.ty));
                writeln!(out, "                val _nvR{idx} = WireCodec.Reader(_nvA{idx})");
                writeln!(out, "                val _nvV{idx}: {}", kotlin_type(&inner));
                emit_kotlin_wire_read(out, "                ", &format!("_nvR{idx}"), &format!("_nvV{idx}"), &inner, spec, 0);
                writeln!(out, "                _nvR{idx}.requireEnd()");
                writeln!(out, "                _nvV{idx}");
                writeln!(out, "            }}");
                call_args.push(format!("_nvP{idx}"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "            val _nvR{idx} = WireCodec.Reader(_nvA{idx})");
                writeln!(out, "            val _nvP{idx}: {}", kotlin_type(&p.ty));
                emit_kotlin_wire_read(out, "            ", &format!("_nvR{idx}"), &format!("_nvP{idx}"), &p.ty, spec, 0);
                writeln!(out, "            _nvR{idx}.requireEnd()");
                call_args.push(format!("_nvP{idx}"));
            }
        }
    }

    if method.is_async {
        let ok_kt = kotlin_type(ret.ok_hybrid_type(method));
        if ok_kt == "Unit" {
            writeln!(out, "            val _nvCb: (Int) -> Unit = {{ _st ->");
            writeln!(out, "                val _eff = if (_st < 0 || _st == WireCodec.ModStatus.OK.code) _st else WireCodec.ModStatus.CODEC.code");
            writeln!(out, "                {pascal}HostBridge._completeAsync(this.nativePtr, requestId, _eff, null)");
            writeln!(out, "            }}");
        } else {
            let nullable_ok = if ok_kt.ends_with('?') { ok_kt } else { format!("{ok_kt}?") };
            writeln!(out, "            val _nvCb: (Int, {nullable_ok}) -> Unit = {{ _st, _val ->");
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
                emit_kotlin_ok_bytes(out, "                        ", "_nonNull", &ret.ok, spec, "_nvPay");
                writeln!(out, "                        {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.OK.code, _nvPay)");
                writeln!(out, "                    }}");
            } else {
                writeln!(out, "                    }} else if (_st != WireCodec.ModStatus.OK.code || _val == null) {{");
                writeln!(out, "                        {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.CODEC.code, null)");
                writeln!(out, "                    }} else {{");
                emit_kotlin_ok_bytes(out, "                        ", "_val", &ret.ok, spec, "_nvPay");
                writeln!(out, "                        {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.OK.code, _nvPay)");
                writeln!(out, "                    }}");
            }
            writeln!(out, "                }} catch (_: Throwable) {{");
            writeln!(out, "                    {pascal}HostBridge._completeAsync(this.nativePtr, requestId, WireCodec.ModStatus.CODEC.code, null)");
            writeln!(out, "                }}");
            writeln!(out, "            }}");
        }
        call_args.push("_nvCb".to_owned());
        writeln!(out, "            impl.{mname}({})", call_args.join(", "));
        writeln!(out, "            return WireCodec.ModStatus.OK.code");
        writeln!(out, "        }} catch (e: DirectException) {{");
        writeln!(out, "            return if (e.statusCode() < 0) e.statusCode() else WireCodec.ModStatus.INTERNAL_ERROR.code");
        writeln!(out, "        }} catch (_: Throwable) {{");
        writeln!(out, "            return WireCodec.ModStatus.INTERNAL_ERROR.code");
        writeln!(out, "        }}");
    } else {
        let call = format!("impl.{mname}({})", call_args.join(", "));
        match &ret.ok {
            DirectOkKind::Void => {
                writeln!(out, "            {call}");
                writeln!(out, "            _nvW.putI32(WireCodec.ModStatus.OK.code)");
            }
            _ if ret.is_option_ok() => {
                writeln!(out, "            val _nvRes = {call}");
                writeln!(out, "            if (_nvRes == null) {{");
                writeln!(out, "                _nvW.putI32(WireCodec.ModStatus.OK_NONE.code)");
                writeln!(out, "            }} else {{");
                writeln!(out, "                _nvW.putI32(WireCodec.ModStatus.OK.code)");
                emit_kotlin_ok_append(out, "                ", "_nvW", "_nvRes", &ret.ok, spec);
                writeln!(out, "            }}");
            }
            _ => {
                writeln!(out, "            val _nvRes = {call}");
                writeln!(out, "            _nvW.putI32(WireCodec.ModStatus.OK.code)");
                emit_kotlin_ok_append(out, "            ", "_nvW", "_nvRes", &ret.ok, spec);
            }
        }
        writeln!(out, "            return _nvW.toByteArray()");
        writeln!(out, "        }} catch (e: DirectException) {{");
        writeln!(out, "            _nvW.clear()");
        writeln!(out, "            _nvW.putI32(if (e.statusCode() < 0) e.statusCode() else WireCodec.ModStatus.INTERNAL_ERROR.code)");
        if ret.err == DirectErrKind::String {
            writeln!(out, "            try {{ val _em = WireCodec.utf8BytesStrict(e.message ?: \"\"); _nvW.putRaw(_em, 0, _em.size) }} catch (_: Throwable) {{}}");
        }
        writeln!(out, "            return _nvW.toByteArray()");
        writeln!(out, "        }} catch (e: Throwable) {{");
        writeln!(out, "            _nvW.clear()");
        if ret.err == DirectErrKind::String {
            writeln!(out, "            _nvW.putI32(WireCodec.ModStatus.ERR_MESSAGE.code)");
            writeln!(out, "            try {{ val _em = WireCodec.utf8BytesStrict(e.message ?: \"host error\"); _nvW.putRaw(_em, 0, _em.size) }} catch (_: Throwable) {{}}");
        } else {
            writeln!(out, "            _nvW.putI32(WireCodec.ModStatus.INTERNAL_ERROR.code)");
        }
        writeln!(out, "            return _nvW.toByteArray()");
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
            writeln!(out, "{indent}val _nvAw = WireCodec.Writer()");
            emit_kotlin_wire_write(out, indent, "_nvAw", val, ty, spec, 0);
            writeln!(out, "{indent}val {dst} = _nvAw.toByteArray()");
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
