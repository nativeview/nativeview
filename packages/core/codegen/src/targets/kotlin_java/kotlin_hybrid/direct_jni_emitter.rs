//! Android C++20 Direct-First JNI glue (`<Stem>HybridJni.generated.cpp` additions):
//! - `impl = "rust"`: `Java_dev_nve_hybrid_<Pascal>DirectClient_native*` calling `<Pascal>DirectClient` directly
//! - `impl = "host"`: `<Pascal>JniHostBridge` caching `JavaVM*`, `GlobalRef`, and `jmethodID`s, attaching
//!   arbitrary OS threads via `nve::host::jni::JniEnvGuard`, registering `NveMod<Pascal>HostOps`, and
//!   routing async completions and typed events cleanly.

use crate::naming::{c_field_ident, cpp_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::c_cpp::hybrid::{
    c11_pod_type, cpp_owned_type, cpp_to_c11_scalar, emit_cpp_wire_read, emit_cpp_wire_write,
    push_c11_direct_params,
};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    enum_repr, enum_repr_c_type, mod_host_ops_name, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::JNI_PACKAGE_PREFIX;
use super::direct_codec::{jni_sig_direct_host_param, kt_dispatch_method_name};
use super::jni_emitter::{emit_jni_catch, emit_jni_return};
use super::type_helpers::{jni_cpp_param_type, jni_cpp_return_type, jni_cpp_zero_return};

pub(super) fn emit_jni_cpp_direct_module(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    match m.implementation {
        HybridImpl::Rust => emit_jni_direct_rust_client(out, m, spec),
        HybridImpl::Host => emit_jni_direct_host_bridge(out, m, spec),
    }
}

fn emit_jni_direct_rust_client(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let cls_jni = format!("{JNI_PACKAGE_PREFIX}_{pascal}DirectClient");
    let client = format!("{pascal}DirectClient");

    writeln!(out, "extern \"C\" {{");
    writeln!(out);
    writeln!(out, "JNIEXPORT jlong JNICALL {cls_jni}_nativeCreate(JNIEnv* env, jclass) {{");
    writeln!(out, "  try {{");
    writeln!(out, "    return reinterpret_cast<jlong>(new {client}());");
    emit_jni_catch(out, " 0");
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "JNIEXPORT void JNICALL {cls_jni}_nativeDestroy(JNIEnv*, jclass, jlong handle) {{");
    writeln!(out, "  delete reinterpret_cast<{client}*>(handle);");
    writeln!(out, "}}");
    writeln!(out);

    for method in &m.methods {
        let jni_fn = format!("{cls_jni}_native{}", to_pascal_case(&method.name));
        let cpp_mname = cpp_ident(&to_camel_case(&method.name));
        let jni_ret = jni_cpp_return_type(&method.return_type);
        let zero = jni_cpp_zero_return(&method.return_type);
        write!(out, "JNIEXPORT {jni_ret} JNICALL {jni_fn}(JNIEnv* env, jclass, jlong handle");
        for (idx, p) in method.params.iter().enumerate() {
            write!(out, ", {} arg{idx}", jni_cpp_param_type(&p.ty));
        }
        writeln!(out, ") {{");
        writeln!(out, "  auto* client = reinterpret_cast<{client}*>(handle);");
        writeln!(out, "  if (!client) {{ throw_java_exception(env, \"null direct client handle\"); return{zero}; }}");
        writeln!(out, "  try {{");
        let call_args: Vec<String> = method
            .params
            .iter()
            .enumerate()
            .map(|(idx, p)| emit_jni_direct_arg(out, idx, &format!("arg{idx}"), &p.ty, spec))
            .collect();
        let eff_ret = match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        };
        if method.is_async {
            let mut async_args = vec!["1u".to_owned()];
            async_args.extend(call_args);
            writeln!(out, "    std::mutex _amu;");
            writeln!(out, "    std::condition_variable _acv;");
            writeln!(out, "    bool _adone = false;");
            writeln!(out, "    int32_t _ast = NVE_MOD_INTERNAL_ERROR;");
            if matches!(eff_ret, HybridType::Void) {
                async_args.push("[&](int32_t _st) { { std::lock_guard<std::mutex> _lk(_amu); _ast = _st; _adone = true; } _acv.notify_one(); }".to_owned());
                writeln!(out, "    client->{cpp_mname}({});", async_args.join(", "));
                writeln!(out, "    {{ std::unique_lock<std::mutex> _lk(_amu); _acv.wait(_lk, [&] {{ return _adone; }}); }}");
                writeln!(out, "    if (_ast < 0) throw nve::host::DirectError(_ast, \"direct async call failed\");");
            } else {
                let cpp_ret = cpp_owned_type(eff_ret);
                writeln!(out, "    {cpp_ret} _aval{{}};");
                async_args.push(format!("[&](int32_t _st, {cpp_ret} _v) {{ {{ std::lock_guard<std::mutex> _lk(_amu); _ast = _st; _aval = std::move(_v); _adone = true; }} _acv.notify_one(); }}"));
                writeln!(out, "    client->{cpp_mname}({});", async_args.join(", "));
                writeln!(out, "    {{ std::unique_lock<std::mutex> _lk(_amu); _acv.wait(_lk, [&] {{ return _adone; }}); }}");
                writeln!(out, "    if (_ast < 0) throw nve::host::DirectError(_ast, \"direct async call failed\");");
                emit_jni_return(out, "_aval", eff_ret, spec, true);
            }
        } else {
            emit_jni_return(out, &format!("client->{cpp_mname}({})", call_args.join(", ")), eff_ret, spec, true);
        }
        emit_jni_catch(out, zero);
        writeln!(out, "}}");
        writeln!(out);
    }

    writeln!(out, "}} // extern \"C\"");
    writeln!(out);
}

fn emit_jni_direct_arg(
    out: &mut CodeWriter,
    idx: usize,
    arg: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
) -> String {
    match ty {
        HybridType::Bool => format!("{arg} != JNI_FALSE"),
        HybridType::U8 => format!("static_cast<uint8_t>({arg})"),
        HybridType::U16 => format!("static_cast<uint16_t>({arg})"),
        HybridType::Usize => format!("static_cast<size_t>({arg})"),
        HybridType::I32 => format!("static_cast<int32_t>({arg})"),
        HybridType::ModStatus => format!("static_cast<NveModStatus>({arg})"),
        HybridType::U32 => format!("static_cast<uint32_t>({arg})"),
        HybridType::I64 => format!("static_cast<int64_t>({arg})"),
        HybridType::U64 => format!("static_cast<uint64_t>({arg})"),
        HybridType::F32 => format!("static_cast<float>({arg})"),
        HybridType::F64 => format!("static_cast<double>({arg})"),
        HybridType::Enum(e) => {
            let repr_c = enum_repr_c_type(enum_repr(spec, e));
            format!("static_cast<{e}>(static_cast<{repr_c}>({arg}))")
        }
        HybridType::String => {
            writeln!(out, "    const std::string _str_{idx} = utf8_of(env, {arg});");
            format!("_str_{idx}")
        }
        HybridType::Bytes => {
            writeln!(out, "    const auto _span_{idx} = direct_buffer_span(env, {arg});");
            format!("_span_{idx}")
        }
        other => {
            writeln!(out, "    WireReader _r_{idx}(direct_buffer_span(env, {arg}));");
            writeln!(out, "    {} _arg_{idx}{{}};", cpp_owned_type(other));
            emit_cpp_wire_read(out, "    ", &format!("_r_{idx}"), &format!("_arg_{idx}"), other, spec);
            writeln!(out, "    if (!_r_{idx}.require_end()) throw std::invalid_argument(\"malformed direct wire arg\");");
            format!("_arg_{idx}")
        }
    }
}

fn emit_jni_direct_host_bridge(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let ops = mod_host_ops_name(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    let has_async = m.methods.iter().any(|mt| mt.is_async);
    let bridge = format!("{pascal}JniHostBridge");
    let cls_jni = format!("{JNI_PACKAGE_PREFIX}_{pascal}HostBridge");

    writeln!(out, "struct {bridge} {{");
    writeln!(out, "  JavaVM* vm = nullptr;");
    writeln!(out, "  jobject reg_obj = nullptr;");
    for method in &m.methods {
        writeln!(out, "  jmethodID mid_{} = nullptr;", c_field_ident(&method.name));
    }
    if has_async {
        writeln!(out, "  jmethodID mid_cancel = nullptr;");
        writeln!(out, "  std::mutex async_mu;");
        writeln!(out, "  std::unordered_map<uint64_t, std::pair<NveAsyncBytesDone, void*>> pending;");
    }
    writeln!(out, "  {ops} ops{{}};");
    writeln!(out);
    writeln!(out, "  static uint64_t pack_surface(NveSurfaceToken t) noexcept {{");
    writeln!(out, "    const NveSurfaceToken c = nve::host::canonicalize_surface_token(t);");
    writeln!(out, "    return static_cast<uint64_t>(c.surface_id) | (static_cast<uint64_t>(c.reload_gen) << 32u);");
    writeln!(out, "  }}");
    writeln!(out);

    for method in &m.methods {
        emit_jni_host_thunk(out, &bridge, method, spec);
    }
    if has_async {
        writeln!(out, "  static void thunk_cancel(void* host_ctx, NveSurfaceToken surface, uint64_t request_id) noexcept {{");
        writeln!(out, "    auto* b = static_cast<{bridge}*>(host_ctx);");
        writeln!(out, "    if (!b || !b->vm || !b->reg_obj || !b->mid_cancel) return;");
        writeln!(out, "    {{ std::lock_guard<std::mutex> lk(b->async_mu); b->pending.erase(request_id); }}");
        writeln!(out, "    JniEnvGuard guard(b->vm);");
        writeln!(out, "    if (!guard) return;");
        writeln!(out, "    guard.env()->CallVoidMethod(b->reg_obj, b->mid_cancel, static_cast<jlong>(pack_surface(surface)), static_cast<jlong>(request_id));");
        writeln!(out, "    if (guard.env()->ExceptionCheck()) guard.env()->ExceptionClear();");
        writeln!(out, "  }}");
    }
    writeln!(out, "}};");
    writeln!(out);

    writeln!(out, "extern \"C\" {{");
    writeln!(out);
    writeln!(out, "JNIEXPORT jlong JNICALL {cls_jni}_nativeCreateHost(JNIEnv* env, jclass, jobject reg_obj) {{");
    writeln!(out, "  if (!reg_obj) {{ throw_java_exception(env, \"null host registration\"); return 0; }}");
    writeln!(out, "  JavaVM* vm = nullptr;");
    writeln!(out, "  if (env->GetJavaVM(&vm) != JNI_OK || !vm) {{ throw_java_exception(env, \"GetJavaVM failed\"); return 0; }}");
    writeln!(out, "  jclass cls = env->GetObjectClass(reg_obj);");
    writeln!(out, "  if (!cls) return 0;");
    writeln!(out, "  auto* b = new {bridge}();");
    writeln!(out, "  b->vm = vm;");
    writeln!(out, "  b->reg_obj = env->NewGlobalRef(reg_obj);");
    for method in &m.methods {
        let f = c_field_ident(&method.name);
        let disp = kt_dispatch_method_name(&method.name);
        let mut sig = String::from("(J");
        if method.is_async {
            sig.push('J');
        }
        for p in &method.params {
            sig.push_str(jni_sig_direct_host_param(&p.ty, spec));
        }
        sig.push(')');
        sig.push_str(if method.is_async { "I" } else { "[B" });
        writeln!(out, "  b->mid_{f} = env->GetMethodID(cls, \"{disp}\", \"{sig}\");");
    }
    if has_async {
        writeln!(out, "  b->mid_cancel = env->GetMethodID(cls, \"_nveDispatchCancel\", \"(JJ)V\");");
    }
    writeln!(out, "  env->DeleteLocalRef(cls);");
    writeln!(out, "  if (env->ExceptionCheck() || !b->reg_obj) {{ if (b->reg_obj) env->DeleteGlobalRef(b->reg_obj); delete b; return 0; }}");
    writeln!(out, "  b->ops.abi_version = NVE_DIRECT_ABI_VERSION;");
    writeln!(out, "  b->ops.struct_size = static_cast<uint32_t>(sizeof({ops}));");
    writeln!(out, "  b->ops.interface_id = {svc_const};");
    writeln!(out, "  b->ops.reserved = 0u;");
    writeln!(out, "  b->ops.schema_hash = {hash_const};");
    writeln!(out, "  b->ops.host_ctx = b;");
    for method in &m.methods {
        let f = c_field_ident(&method.name);
        writeln!(out, "  b->ops.{f} = &{bridge}::thunk_{f};");
    }
    if has_async {
        writeln!(out, "  b->ops.cancel = &{bridge}::thunk_cancel;");
    }
    writeln!(out, "  return reinterpret_cast<jlong>(b);");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "JNIEXPORT jlong JNICALL {cls_jni}_nativeOpsPtr(JNIEnv*, jclass, jlong bridge_ptr) {{");
    writeln!(out, "  auto* b = reinterpret_cast<{bridge}*>(bridge_ptr);");
    writeln!(out, "  return b ? reinterpret_cast<jlong>(&b->ops) : 0;");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "JNIEXPORT jint JNICALL {cls_jni}_nativeRegisterHost(JNIEnv*, jclass, jlong reg_fn_ptr, jlong bridge_ptr) {{");
    writeln!(out, "  auto* b = reinterpret_cast<{bridge}*>(bridge_ptr);");
    writeln!(out, "  auto reg_fn = reinterpret_cast<NveDirectRegisterOpsFn>(reg_fn_ptr);");
    writeln!(out, "  if (!b || !reg_fn) return NVE_MOD_NULL_HANDLE;");
    writeln!(out, "  return static_cast<jint>(nve_mod_{snake}_register(reg_fn, &b->ops));");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "JNIEXPORT void JNICALL {cls_jni}_nativeDestroyHost(JNIEnv* env, jclass, jlong bridge_ptr) {{");
    writeln!(out, "  auto* b = reinterpret_cast<{bridge}*>(bridge_ptr);");
    writeln!(out, "  if (!b) return;");
    writeln!(out, "  if (b->reg_obj) env->DeleteGlobalRef(b->reg_obj);");
    writeln!(out, "  delete b;");
    writeln!(out, "}}");
    writeln!(out);

    if has_async {
        writeln!(out, "JNIEXPORT void JNICALL {cls_jni}_nativeCompleteAsync(JNIEnv* env, jclass, jlong bridge_ptr, jlong req_id, jint status, jbyteArray payload) {{");
        writeln!(out, "  auto* b = reinterpret_cast<{bridge}*>(bridge_ptr);");
        writeln!(out, "  if (!b) return;");
        writeln!(out, "  NveAsyncBytesDone done_fn = nullptr; void* done_ctx = nullptr;");
        writeln!(out, "  {{ std::lock_guard<std::mutex> lk(b->async_mu); auto it = b->pending.find(static_cast<uint64_t>(req_id)); if (it == b->pending.end()) return; done_fn = it->second.first; done_ctx = it->second.second; b->pending.erase(it); }}");
        writeln!(out, "  std::vector<uint8_t> bytes;");
        writeln!(out, "  if (payload != nullptr) {{ const jsize n = env->GetArrayLength(payload); if (n > 0) {{ bytes.resize(static_cast<size_t>(n)); env->GetByteArrayRegion(payload, 0, n, reinterpret_cast<jbyte*>(bytes.data())); }} }}");
        writeln!(out, "  nve::host::invoke_async_done(done_fn, done_ctx, static_cast<uint64_t>(req_id), static_cast<int32_t>(status), bytes);");
        writeln!(out, "}}");
        writeln!(out);
    }

    if !m.events.is_empty() {
        writeln!(out, "JNIEXPORT jint JNICALL {cls_jni}_nativeEmitEvent(JNIEnv* env, jclass, jlong sink_fn_ptr, jlong sink_ctx_ptr, jlong target_token, jint event_id, jboolean retained, jbyteArray payload) {{");
        writeln!(out, "  NveDirectEventSink sink{{reinterpret_cast<void*>(sink_ctx_ptr), reinterpret_cast<NveDirectEventSinkFn>(sink_fn_ptr)}};");
        writeln!(out, "  const uint64_t raw = static_cast<uint64_t>(target_token);");
        writeln!(out, "  NveSurfaceToken target{{static_cast<uint32_t>(raw & 0xFFFFFFFFu), static_cast<uint32_t>(raw >> 32u)}};");
        writeln!(out, "  std::vector<uint8_t> bytes;");
        writeln!(out, "  if (payload != nullptr) {{ const jsize n = env->GetArrayLength(payload); if (n > 0) {{ bytes.resize(static_cast<size_t>(n)); env->GetByteArrayRegion(payload, 0, n, reinterpret_cast<jbyte*>(bytes.data())); }} }}");
        writeln!(out, "  return static_cast<jint>(nve::host::push_direct_event(sink, target, {svc_const}, static_cast<uint32_t>(event_id), retained != JNI_FALSE, bytes));");
        writeln!(out, "}}");
        writeln!(out);
    }

    writeln!(out, "}} // extern \"C\"");
    writeln!(out);
}

fn emit_jni_host_thunk(
    out: &mut CodeWriter,
    bridge: &str,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let f = c_field_ident(&method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let mut params = vec!["void* host_ctx".to_owned(), "NveSurfaceToken surface".to_owned()];
    if method.is_async {
        params.push("uint64_t request_id".to_owned());
    }
    for p in &method.params {
        push_c11_direct_params(&mut params, &p.name, &p.ty, spec);
    }
    if method.is_async {
        params.push("NveAsyncBytesDone on_done".to_owned());
        params.push("void* done_ctx".to_owned());
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            params.push(format!("{}* out_ok", c11_pod_type(pod)));
        }
        if ret.uses_sync_ok_sink() {
            params.push("NveBytesSink on_ok".to_owned());
            params.push("void* ok_ctx".to_owned());
        }
        if ret.uses_sync_err_sink() {
            params.push("NveBytesSink on_err".to_owned());
            params.push("void* err_ctx".to_owned());
        }
    }

    writeln!(out, "  static int32_t thunk_{f}({}) noexcept {{", params.join(", "));
    writeln!(out, "    auto* b = static_cast<{bridge}*>(host_ctx);");
    writeln!(out, "    if (!b || !b->vm || !b->reg_obj || !b->mid_{f}) return NVE_MOD_NULL_HANDLE;");
    writeln!(out, "    JniEnvGuard guard(b->vm);");
    writeln!(out, "    if (!guard) return NVE_MOD_INTERNAL_ERROR;");
    writeln!(out, "    JNIEnv* env = guard.env();");
    writeln!(out, "    try {{");
    let mut jargs = vec!["static_cast<jlong>(pack_surface(surface))".to_owned()];
    if method.is_async {
        writeln!(out, "      if (!on_done) return NVE_MOD_INVALID_ARG;");
        writeln!(out, "      {{ std::lock_guard<std::mutex> lk(b->async_mu); b->pending[request_id] = {{on_done, done_ctx}}; }}");
        jargs.push("static_cast<jlong>(request_id)".to_owned());
    }
    let mut local_refs = Vec::new();
    for (idx, p) in method.params.iter().enumerate() {
        let pn = c_field_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => match &p.ty {
                HybridType::Bool => {
                    writeln!(out, "      if ({pn} > 1u) return NVE_MOD_INVALID_ARG;");
                    jargs.push(format!("static_cast<jboolean>({pn} ? JNI_TRUE : JNI_FALSE)"));
                }
                HybridType::U8 | HybridType::U16 | HybridType::I32 | HybridType::U32 | HybridType::ModStatus | HybridType::Enum(_) => {
                    jargs.push(format!("static_cast<jint>({pn})"));
                }
                HybridType::I64 | HybridType::U64 | HybridType::Usize => jargs.push(format!("static_cast<jlong>({pn})")),
                HybridType::F32 => jargs.push(format!("static_cast<jfloat>({pn})")),
                HybridType::F64 => jargs.push(format!("static_cast<jdouble>({pn})")),
                HybridType::Struct(s) => {
                    writeln!(out, "      WireWriter _w{idx};");
                    writeln!(out, "      {s}::from_abi({pn}).encode_wire(_w{idx});");
                    writeln!(out, "      jbyteArray _j{idx} = to_jbyte_array(env, _w{idx}.bytes());");
                    local_refs.push(format!("_j{idx}"));
                    jargs.push(format!("_j{idx}"));
                }
                _ => {}
            },
            DirectParamKind::Str => {
                writeln!(out, "      if ({pn}_len > 0u && (!{pn}_ptr || !nve_utf8_valid({pn}_ptr, {pn}_len))) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      jstring _j{idx} = java_string(env, std::string_view({pn}_len ? reinterpret_cast<const char*>({pn}_ptr) : \"\", {pn}_len));");
                local_refs.push(format!("_j{idx}"));
                jargs.push(format!("_j{idx}"));
            }
            DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
                writeln!(out, "      if ({pn}_len > 0u && !{pn}_ptr) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      jbyteArray _j{idx} = to_jbyte_array(env, {pn}_len ? std::span<const uint8_t>({pn}_ptr, {pn}_len) : std::span<const uint8_t>{{}});");
                local_refs.push(format!("_j{idx}"));
                jargs.push(format!("_j{idx}"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "      if ({pn}_is_some > 1u) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      jstring _j{idx} = nullptr;");
                writeln!(out, "      if ({pn}_is_some) {{ if ({pn}_len > 0u && (!{pn}_ptr || !nve_utf8_valid({pn}_ptr, {pn}_len))) return NVE_MOD_INVALID_ARG; _j{idx} = java_string(env, std::string_view({pn}_len ? reinterpret_cast<const char*>({pn}_ptr) : \"\", {pn}_len)); }}");
                local_refs.push(format!("_j{idx}"));
                jargs.push(format!("_j{idx}"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "      if ({pn}_is_some > 1u) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      jbyteArray _j{idx} = nullptr;");
                writeln!(out, "      if ({pn}_is_some) {{ if ({pn}_len > 0u && !{pn}_ptr) return NVE_MOD_INVALID_ARG; _j{idx} = to_jbyte_array(env, {pn}_len ? std::span<const uint8_t>({pn}_ptr, {pn}_len) : std::span<const uint8_t>{{}}); }}");
                local_refs.push(format!("_j{idx}"));
                jargs.push(format!("_j{idx}"));
            }
            DirectParamKind::OptPod { inner, .. } => {
                writeln!(out, "      jbyteArray _j{idx} = nullptr;");
                writeln!(out, "      if ({pn}.is_some) {{ WireWriter _w{idx}; auto _v = {};", match &inner {
                    HybridType::Bool => format!("({pn}.value != 0u)"),
                    HybridType::Enum(e) => format!("static_cast<{e}>({pn}.value)"),
                    HybridType::Struct(s) => format!("{s}::from_abi({pn}.value)"),
                    _ => format!("{pn}.value"),
                });
                emit_cpp_wire_write(out, "        ", &format!("_w{idx}"), "_v", &inner, spec);
                writeln!(out, "        _j{idx} = to_jbyte_array(env, _w{idx}.bytes()); }}");
                local_refs.push(format!("_j{idx}"));
                jargs.push(format!("_j{idx}"));
            }
        }
    }

    if method.is_async {
        writeln!(out, "      const jint _rc = env->CallIntMethod(b->reg_obj, b->mid_{f}, {});", jargs.join(", "));
        for lr in &local_refs {
            writeln!(out, "      if ({lr}) env->DeleteLocalRef({lr});");
        }
        writeln!(out, "      if (env->ExceptionCheck()) {{ env->ExceptionClear(); std::lock_guard<std::mutex> lk(b->async_mu); b->pending.erase(request_id); return NVE_MOD_INTERNAL_ERROR; }}");
        writeln!(out, "      if (_rc < 0) {{ std::lock_guard<std::mutex> lk(b->async_mu); b->pending.erase(request_id); }}");
        writeln!(out, "      return static_cast<int32_t>(_rc);");
    } else {
        writeln!(out, "      auto _resp = static_cast<jbyteArray>(env->CallObjectMethod(b->reg_obj, b->mid_{f}, {}));", jargs.join(", "));
        for lr in &local_refs {
            writeln!(out, "      if ({lr}) env->DeleteLocalRef({lr});");
        }
        writeln!(out, "      if (env->ExceptionCheck() || !_resp) {{ if (env->ExceptionCheck()) env->ExceptionClear(); return NVE_MOD_INTERNAL_ERROR; }}");
        writeln!(out, "      const jsize _len = env->GetArrayLength(_resp);");
        writeln!(out, "      std::vector<uint8_t> _buf(_len > 0 ? static_cast<size_t>(_len) : 0u);");
        writeln!(out, "      if (_len > 0) env->GetByteArrayRegion(_resp, 0, _len, reinterpret_cast<jbyte*>(_buf.data()));");
        writeln!(out, "      env->DeleteLocalRef(_resp);");
        writeln!(out, "      if (_buf.size() < 4u) return NVE_MOD_CODEC;");
        writeln!(out, "      WireReader _rr(_buf);");
        writeln!(out, "      const int32_t _st = _rr.read_i32();");
        writeln!(out, "      const std::span<const uint8_t> _pay(_buf.data() + 4u, _buf.size() - 4u);");
        writeln!(out, "      if (_st < 0) {{");
        if ret.err == DirectErrKind::String {
            writeln!(out, "        (void)nve::host::invoke_bytes_sink(on_err, err_ctx, _pay);");
        }
        writeln!(out, "        return _st;");
        writeln!(out, "      }}");
        if ret.is_option_ok() {
            writeln!(out, "      if (_st == NVE_MOD_OK_NONE) return NVE_MOD_OK_NONE;");
        }
        writeln!(out, "      if (_st != NVE_MOD_OK) return NVE_MOD_CODEC;");
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "      return NVE_MOD_OK;"),
            DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => {
                writeln!(out, "      if (!out_ok) return NVE_MOD_INVALID_ARG;");
                writeln!(out, "      {} _val{{}};", cpp_owned_type(ty));
                emit_cpp_wire_read(out, "      ", "_rr", "_val", ty, spec);
                writeln!(out, "      if (!_rr.require_end()) return NVE_MOD_CODEC;");
                writeln!(out, "      *out_ok = {};", cpp_to_c11_scalar("_val", ty));
                writeln!(out, "      return NVE_MOD_OK;");
            }
            DirectOkKind::Str
            | DirectOkKind::OptStr
            | DirectOkKind::Bytes
            | DirectOkKind::OptBytes
            | DirectOkKind::WireEncoded(_)
            | DirectOkKind::OptWireEncoded(_) => {
                writeln!(out, "      return nve::host::invoke_bytes_sink(on_ok, ok_ctx, _pay);");
            }
        }
    }
    writeln!(out, "    }} catch (...) {{");
    writeln!(out, "      if (env->ExceptionCheck()) env->ExceptionClear();");
    writeln!(out, "      return NVE_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
}
