//! Android C++20 Direct-First JNI glue (`<Stem>HybridJni.generated.cpp` additions):
//! - `impl = "rust"`: `Java_io_github_nativeview_hybrid_<Pascal>DirectClient_native*` calling `<Pascal>DirectClient` directly
//! - `impl = "host"`: `<Pascal>JniHostBridge` caching `JavaVM*`, `GlobalRef`, and `jmethodID`s, attaching
//!   arbitrary OS threads via `nv::host::jni::JniEnvGuard`, registering `NvMod<Pascal>HostOps`, and
//!   routing async completions and typed events cleanly.

use crate::naming::{c_field_ident, cpp_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::c_cpp::hybrid::{
    c11_pod_type, cpp_owned_type, cpp_to_c11_scalar, emit_cpp_wire_read, emit_cpp_wire_write,
    push_c11_direct_params,
};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    enum_repr, enum_repr_c_type, mod_host_ops_name, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::JNI_PACKAGE_PREFIX;
use super::batch::{emit_jni_direct_rust_submit_batch, emit_jni_host_submit_batch_thunk};
use super::codec::{jni_sig_direct_host_param, kt_dispatch_method_name};
use super::super::jni_emitter::{emit_jni_catch, emit_jni_return};
use super::super::type_helpers::{jni_cpp_param_type, jni_cpp_return_type, jni_cpp_zero_return};

pub(crate) fn emit_jni_cpp_direct_module(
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
            let jty = jni_cpp_param_type(&p.ty);
            write!(out, ", {jty} arg{idx}");
            if jty == "jobject" {
                write!(out, ", jint arg{idx}_len");
            }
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
            let is_opt = matches!(eff_ret, HybridType::Optional(_));
            writeln!(out, "    static std::atomic<uint64_t> _nv_next_req_id{{1u}};");
            writeln!(out, "    const uint64_t _req_id = _nv_next_req_id.fetch_add(1u, std::memory_order_relaxed);");
            let mut async_args = vec!["_req_id".to_owned()];
            async_args.extend(call_args);
            writeln!(out, "    std::mutex _amu;");
            writeln!(out, "    std::condition_variable _acv;");
            writeln!(out, "    bool _adone = false;");
            writeln!(out, "    int32_t _ast = NV_MOD_INTERNAL_ERROR;");
            if matches!(eff_ret, HybridType::Void) {
                async_args.push("[&](int32_t _st) { { std::lock_guard<std::mutex> _lk(_amu); _ast = _st; _adone = true; } _acv.notify_one(); }".to_owned());
                writeln!(out, "    client->{cpp_mname}({});", async_args.join(", "));
                writeln!(out, "    {{ std::unique_lock<std::mutex> _lk(_amu); _acv.wait(_lk, [&] {{ return _adone; }}); }}");
                writeln!(out, "    if (_ast < 0) throw nv::host::DirectError(_ast, \"direct async call failed\");");
                writeln!(out, "    if (_ast != NV_MOD_OK) throw nv::host::DirectError(NV_MOD_CODEC, \"unexpected direct async status\");");
            } else {
                let cpp_ret = cpp_owned_type(eff_ret);
                writeln!(out, "    {cpp_ret} _aval{{}};");
                async_args.push(format!("[&](int32_t _st, {cpp_ret} _v) {{ {{ std::lock_guard<std::mutex> _lk(_amu); _ast = _st; _aval = std::move(_v); _adone = true; }} _acv.notify_one(); }}"));
                writeln!(out, "    client->{cpp_mname}({});", async_args.join(", "));
                writeln!(out, "    {{ std::unique_lock<std::mutex> _lk(_amu); _acv.wait(_lk, [&] {{ return _adone; }}); }}");
                writeln!(out, "    if (_ast < 0) throw nv::host::DirectError(_ast, \"direct async call failed\");");
                if is_opt {
                    writeln!(out, "    if (_ast != NV_MOD_OK && _ast != NV_MOD_OK_NONE) throw nv::host::DirectError(NV_MOD_CODEC, \"unexpected direct async status\");");
                } else {
                    writeln!(out, "    if (_ast != NV_MOD_OK) throw nv::host::DirectError(NV_MOD_CODEC, \"unexpected direct async status\");");
                }
                emit_jni_return(out, "_aval", eff_ret, spec);
            }
        } else {
            emit_jni_return(out, &format!("client->{cpp_mname}({})", call_args.join(", ")), eff_ret, spec);
        }
        emit_jni_catch(out, zero);
        writeln!(out, "}}");
        writeln!(out);
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_jni_direct_rust_submit_batch(out, &cls_jni, &client, b);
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
        HybridType::ModStatus => format!("static_cast<NvModStatus>({arg})"),
        HybridType::U32 => format!("static_cast<uint32_t>({arg})"),
        HybridType::I64 => format!("static_cast<int64_t>({arg})"),
        HybridType::U64 => format!("static_cast<uint64_t>({arg})"),
        HybridType::Handle(h) => format!("{h}(static_cast<uint64_t>({arg}))"),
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
            writeln!(out, "    const auto _span_{idx} = direct_buffer_span(env, {arg}, {arg}_len);");
            format!("_span_{idx}")
        }
        other => {
            writeln!(out, "    WireReader _r_{idx}(direct_buffer_span(env, {arg}, {arg}_len));");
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
    let batch = DirectBatchSpec::from_module(m, spec);
    let bridge = format!("{pascal}JniHostBridge");
    let cls_jni = format!("{JNI_PACKAGE_PREFIX}_{pascal}HostBridge");

    writeln!(out, "struct {bridge} {{");
    writeln!(out, "  JavaVM* vm = nullptr;");
    writeln!(out, "  jobject reg_obj = nullptr;");
    writeln!(out, "  NvDirectUnregisterOpsFn unreg_fn = nullptr;");
    writeln!(out, "  bool registered = false;");
    for method in &m.methods {
        writeln!(out, "  jmethodID mid_{} = nullptr;", c_field_ident(&method.name));
    }
    if m.surface_scoped {
        writeln!(out, "  jmethodID mid_on_surface_teardown = nullptr;");
    }
    if has_async {
        writeln!(out, "  jmethodID mid_cancel = nullptr;");
        writeln!(out, "  std::mutex async_mu;");
        writeln!(out, "  std::unordered_map<uint64_t, std::pair<NvAsyncBytesDone, void*>> pending;");
    }
    if batch.is_some() {
        writeln!(out, "  jmethodID mid_submit_batch = nullptr;");
    }
    writeln!(out, "  {ops} ops{{}};");
    writeln!(out);
    writeln!(out, "  static std::mutex& registry_mu() {{ static std::mutex mu; return mu; }}");
    writeln!(out, "  static std::unordered_map<jlong, std::shared_ptr<{bridge}>>& registry_map() {{");
    writeln!(out, "    static std::unordered_map<jlong, std::shared_ptr<{bridge}>> map;");
    writeln!(out, "    return map;");
    writeln!(out, "  }}");
    writeln!(out, "  static std::atomic<jlong>& next_handle_id() {{ static std::atomic<jlong> id{{1}}; return id; }}");
    writeln!(out, "  static std::shared_ptr<{bridge}> lookup(jlong handle_id) {{");
    writeln!(out, "    if (handle_id == 0) return nullptr;");
    writeln!(out, "    std::lock_guard<std::mutex> lk(registry_mu());");
    writeln!(out, "    auto it = registry_map().find(handle_id);");
    writeln!(out, "    return it == registry_map().end() ? nullptr : it->second;");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  static uint64_t pack_surface(NvSurfaceToken t) noexcept {{");
    writeln!(out, "    const NvSurfaceToken c = nv::host::canonicalize_surface_token(t);");
    writeln!(out, "    return static_cast<uint64_t>(c.surface_id) | (static_cast<uint64_t>(c.reload_gen) << 32u);");
    writeln!(out, "  }}");
    writeln!(out);

    for method in &m.methods {
        emit_jni_host_thunk(out, &bridge, method, spec);
    }
    if m.surface_scoped {
        writeln!(out, "  static void thunk_on_surface_teardown(void* host_ctx, NvSurfaceToken surface) noexcept {{");
        writeln!(out, "    auto* b = static_cast<{bridge}*>(host_ctx);");
        writeln!(out, "    if (!b || !b->vm || !b->reg_obj || !b->mid_on_surface_teardown) return;");
        writeln!(out, "    JniEnvGuard guard(b->vm);");
        writeln!(out, "    if (!guard) return;");
        writeln!(out, "    guard.env()->CallVoidMethod(b->reg_obj, b->mid_on_surface_teardown, static_cast<jlong>(pack_surface(surface)));");
        writeln!(out, "    if (guard.env()->ExceptionCheck()) guard.env()->ExceptionClear();");
        writeln!(out, "  }}");
    }
    if has_async {
        writeln!(out, "  static void thunk_cancel(void* host_ctx, NvSurfaceToken surface, uint64_t request_id) noexcept {{");
        writeln!(out, "    auto* b = static_cast<{bridge}*>(host_ctx);");
        writeln!(out, "    if (!b || !b->vm || !b->reg_obj || !b->mid_cancel) return;");
        writeln!(out, "    {{ std::lock_guard<std::mutex> lk(b->async_mu); b->pending.erase(request_id); }}");
        writeln!(out, "    JniEnvGuard guard(b->vm);");
        writeln!(out, "    if (!guard) return;");
        writeln!(out, "    guard.env()->CallVoidMethod(b->reg_obj, b->mid_cancel, static_cast<jlong>(pack_surface(surface)), static_cast<jlong>(request_id));");
        writeln!(out, "    if (guard.env()->ExceptionCheck()) guard.env()->ExceptionClear();");
        writeln!(out, "  }}");
    }
    if let Some(ref b) = batch {
        emit_jni_host_submit_batch_thunk(out, &bridge, b);
    }
    writeln!(out, "}};");
    writeln!(out);

    writeln!(out, "extern \"C\" {{");
    writeln!(out);
    writeln!(out, "JNIEXPORT jlong JNICALL {cls_jni}_nativeCreateHost(JNIEnv* env, jclass, jobject reg_obj) {{");
    writeln!(out, "  if (!reg_obj) {{ throw_java_exception(env, \"null host registration\"); return 0; }}");
    writeln!(out, "  JavaVM* vm = nullptr;");
    writeln!(out, "  if (env->GetJavaVM(&vm) != JNI_OK || !vm) {{ throw_java_exception(env, \"GetJavaVM failed\"); return 0; }}");
    writeln!(out, "  nv::host::jni::JniLocalRef<jclass> cls(env, env->GetObjectClass(reg_obj));");
    writeln!(out, "  if (!cls || env->ExceptionCheck()) return 0;");
    writeln!(out, "  auto b = std::make_shared<{bridge}>();");
    writeln!(out, "  b->vm = vm;");
    writeln!(out, "  b->reg_obj = env->NewGlobalRef(reg_obj);");
    writeln!(out, "  if (!b->reg_obj || env->ExceptionCheck()) {{ if (b->reg_obj) env->DeleteGlobalRef(b->reg_obj); return 0; }}");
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
        writeln!(out, "  b->mid_{f} = env->GetMethodID(cls.get(), \"{disp}\", \"{sig}\");");
        writeln!(out, "  if (!b->mid_{f} || env->ExceptionCheck()) {{ env->DeleteGlobalRef(b->reg_obj); return 0; }}");
    }
    if m.surface_scoped {
        writeln!(out, "  b->mid_on_surface_teardown = env->GetMethodID(cls.get(), \"_nvDispatchSurfaceTeardown\", \"(J)V\");");
        writeln!(out, "  if (!b->mid_on_surface_teardown || env->ExceptionCheck()) {{ env->DeleteGlobalRef(b->reg_obj); return 0; }}");
    }
    if has_async {
        writeln!(out, "  b->mid_cancel = env->GetMethodID(cls.get(), \"_nvDispatchCancel\", \"(JJ)V\");");
        writeln!(out, "  if (!b->mid_cancel || env->ExceptionCheck()) {{ env->DeleteGlobalRef(b->reg_obj); return 0; }}");
    }
    if batch.is_some() {
        writeln!(out, "  b->mid_submit_batch = env->GetMethodID(cls.get(), \"_nvDispatchBatch\", \"(J[B)[B\");");
        writeln!(out, "  if (!b->mid_submit_batch || env->ExceptionCheck()) {{ env->DeleteGlobalRef(b->reg_obj); return 0; }}");
    }
    writeln!(out, "  b->ops.abi_version = NV_DIRECT_ABI_VERSION;");
    writeln!(out, "  b->ops.struct_size = static_cast<uint32_t>(sizeof({ops}));");
    writeln!(out, "  b->ops.interface_id = {svc_const};");
    let reserved_val = if m.surface_scoped {
        "NV_DIRECT_OPS_FLAG_SURFACE_SCOPED"
    } else {
        "0u"
    };
    writeln!(out, "  b->ops.reserved = {reserved_val};");
    writeln!(out, "  b->ops.schema_hash = {hash_const};");
    writeln!(out, "  b->ops.host_ctx = b.get();");
    if m.surface_scoped {
        writeln!(out, "  b->ops.on_surface_teardown = &{bridge}::thunk_on_surface_teardown;");
    }
    for method in &m.methods {
        let f = c_field_ident(&method.name);
        writeln!(out, "  b->ops.{f} = &{bridge}::thunk_{f};");
    }
    if has_async {
        writeln!(out, "  b->ops.cancel = &{bridge}::thunk_cancel;");
    }
    if batch.is_some() {
        writeln!(out, "  b->ops.submit_batch = &{bridge}::thunk_submit_batch;");
    }
    writeln!(out, "  const jlong handle_id = {bridge}::next_handle_id().fetch_add(1, std::memory_order_relaxed);");
    writeln!(out, "  {{ std::lock_guard<std::mutex> lk({bridge}::registry_mu()); {bridge}::registry_map().emplace(handle_id, std::move(b)); }}");
    writeln!(out, "  return handle_id;");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "JNIEXPORT jlong JNICALL {cls_jni}_nativeOpsPtr(JNIEnv*, jclass, jlong bridge_ptr) {{");
    writeln!(out, "  auto b = {bridge}::lookup(bridge_ptr);");
    writeln!(out, "  return b ? reinterpret_cast<jlong>(&b->ops) : 0;");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "JNIEXPORT jint JNICALL {cls_jni}_nativeRegisterHost(JNIEnv*, jclass, jlong reg_fn_ptr, jlong unreg_fn_ptr, jlong wire_reg_fn_ptr, jlong bridge_ptr) {{");
    writeln!(out, "  auto b = {bridge}::lookup(bridge_ptr);");
    writeln!(out, "  auto reg_fn = reinterpret_cast<NvDirectRegisterOpsFn>(reg_fn_ptr);");
    writeln!(out, "  auto unreg_fn = reinterpret_cast<NvDirectUnregisterOpsFn>(unreg_fn_ptr);");
    writeln!(out, "  auto wire_reg_fn = reinterpret_cast<NvDirectRegisterWireBridgeFn>(wire_reg_fn_ptr);");
    writeln!(out, "  if (!b || !reg_fn) return NV_MOD_NULL_HANDLE;");
    writeln!(out, "  const int32_t rc = nv_mod_{snake}_register(reg_fn, &b->ops);");
    if m.emit_wire {
        writeln!(out, "  if (rc >= 0) {{ b->unreg_fn = unreg_fn; b->registered = true; if (wire_reg_fn != nullptr) {{ (void)wire_reg_fn({svc_const}, {hash_const}, &{pascal}HostRegistration::wire_to_direct_{snake}); }} }}");
    } else {
        writeln!(out, "  (void)wire_reg_fn;");
        writeln!(out, "  if (rc >= 0) {{ b->unreg_fn = unreg_fn; b->registered = true; }}");
    }
    writeln!(out, "  return static_cast<jint>(rc);");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "JNIEXPORT void JNICALL {cls_jni}_nativeDestroyHost(JNIEnv* env, jclass, jlong bridge_ptr) {{");
    writeln!(out, "  std::shared_ptr<{bridge}> b;");
    writeln!(out, "  {{ std::lock_guard<std::mutex> lk({bridge}::registry_mu()); auto it = {bridge}::registry_map().find(bridge_ptr); if (it != {bridge}::registry_map().end()) {{ b = std::move(it->second); {bridge}::registry_map().erase(it); }} }}");
    writeln!(out, "  if (!b) return;");
    writeln!(out, "  if (b->registered && b->unreg_fn) {{ (void)nv_mod_{snake}_unregister(b->unreg_fn, &b->ops); b->registered = false; }}");
    if has_async {
        writeln!(out, "  {{ std::lock_guard<std::mutex> lk(b->async_mu); b->pending.clear(); }}");
    }
    writeln!(out, "  if (b->reg_obj) {{ env->DeleteGlobalRef(b->reg_obj); b->reg_obj = nullptr; }}");
    writeln!(out, "}}");
    writeln!(out);

    if has_async {
        writeln!(out, "JNIEXPORT void JNICALL {cls_jni}_nativeCompleteAsync(JNIEnv* env, jclass, jlong bridge_ptr, jlong req_id, jint status, jbyteArray payload) {{");
        writeln!(out, "  auto b = {bridge}::lookup(bridge_ptr);");
        writeln!(out, "  if (!b) return;");
        writeln!(out, "  NvAsyncBytesDone done_fn = nullptr; void* done_ctx = nullptr;");
        writeln!(out, "  {{ std::lock_guard<std::mutex> lk(b->async_mu); auto it = b->pending.find(static_cast<uint64_t>(req_id)); if (it == b->pending.end()) return; done_fn = it->second.first; done_ctx = it->second.second; b->pending.erase(it); }}");
        writeln!(out, "  std::vector<uint8_t> bytes;");
        writeln!(out, "  int32_t eff_status = static_cast<int32_t>(status);");
        writeln!(out, "  if (payload != nullptr) {{ const jsize n = env->GetArrayLength(payload); if (n > 0) {{ bytes.resize(static_cast<size_t>(n)); env->GetByteArrayRegion(payload, 0, n, reinterpret_cast<jbyte*>(bytes.data())); if (env->ExceptionCheck()) {{ env->ExceptionClear(); bytes.clear(); eff_status = NV_MOD_INTERNAL_ERROR; }} }} }}");
        writeln!(out, "  nv::host::invoke_async_done(done_fn, done_ctx, static_cast<uint64_t>(req_id), eff_status, bytes);");
        writeln!(out, "}}");
        writeln!(out);
    }

    if !m.events.is_empty() {
        writeln!(out, "JNIEXPORT jint JNICALL {cls_jni}_nativeEmitEvent(JNIEnv* env, jclass, jlong sink_fn_ptr, jlong sink_ctx_ptr, jlong target_token, jint event_id, jboolean retained, jbyteArray payload) {{");
        writeln!(out, "  NvDirectEventSink sink{{reinterpret_cast<void*>(sink_ctx_ptr), reinterpret_cast<NvDirectEventSinkFn>(sink_fn_ptr)}};");
        writeln!(out, "  const uint64_t raw = static_cast<uint64_t>(target_token);");
        writeln!(out, "  NvSurfaceToken target{{static_cast<uint32_t>(raw & 0xFFFFFFFFu), static_cast<uint32_t>(raw >> 32u)}};");
        writeln!(out, "  std::vector<uint8_t> bytes;");
        writeln!(out, "  if (payload != nullptr) {{ const jsize n = env->GetArrayLength(payload); if (n > 0) {{ bytes.resize(static_cast<size_t>(n)); env->GetByteArrayRegion(payload, 0, n, reinterpret_cast<jbyte*>(bytes.data())); if (env->ExceptionCheck()) {{ env->ExceptionClear(); return NV_MOD_INTERNAL_ERROR; }} }} }}");
        writeln!(out, "  return static_cast<jint>(nv::host::push_direct_event(sink, target, {svc_const}, static_cast<uint32_t>(event_id), retained != JNI_FALSE, bytes));");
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
    let mut params = vec!["void* host_ctx".to_owned(), "NvSurfaceToken surface".to_owned()];
    if method.is_async {
        params.push("uint64_t request_id".to_owned());
    }
    for p in &method.params {
        push_c11_direct_params(&mut params, &p.name, &p.ty, spec);
    }
    if method.is_async {
        params.push("NvAsyncBytesDone on_done".to_owned());
        params.push("void* done_ctx".to_owned());
    } else {
        if let Some(pod) = ret.sync_out_pod() {
            params.push(format!("{}* out_ok", c11_pod_type(pod)));
        }
        if ret.uses_sync_ok_sink() {
            params.push("NvBytesSink on_ok".to_owned());
            params.push("void* ok_ctx".to_owned());
        }
        if ret.uses_sync_err_sink() {
            params.push("NvBytesSink on_err".to_owned());
            params.push("void* err_ctx".to_owned());
        }
    }

    writeln!(out, "  static int32_t thunk_{f}({}) noexcept {{", params.join(", "));
    writeln!(out, "    auto* b = static_cast<{bridge}*>(host_ctx);");
    writeln!(out, "    if (!b || !b->vm || !b->reg_obj || !b->mid_{f}) return NV_MOD_NULL_HANDLE;");
    writeln!(out, "    JniEnvGuard guard(b->vm);");
    writeln!(out, "    if (!guard) return NV_MOD_INTERNAL_ERROR;");
    writeln!(out, "    JNIEnv* env = guard.env();");
    writeln!(out, "    try {{");
    let mut jargs = vec!["static_cast<jlong>(pack_surface(surface))".to_owned()];
    if method.is_async {
        writeln!(out, "      if (!on_done) return NV_MOD_INVALID_ARG;");
        jargs.push("static_cast<jlong>(request_id)".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        let pn = c_field_ident(&p.name);
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => match &p.ty {
                HybridType::Bool => {
                    writeln!(out, "      if ({pn} > 1u) return NV_MOD_INVALID_ARG;");
                    jargs.push(format!("static_cast<jboolean>({pn} ? JNI_TRUE : JNI_FALSE)"));
                }
                HybridType::Enum(e) => {
                    writeln!(out, "      if (!is_valid_{e}({pn})) return NV_MOD_INVALID_ARG;");
                    jargs.push(format!("static_cast<jint>({pn})"));
                }
                HybridType::ModStatus => {
                    writeln!(out, "      if (!nv::host::is_valid_mod_status({pn})) return NV_MOD_INVALID_ARG;");
                    jargs.push(format!("static_cast<jint>({pn})"));
                }
                HybridType::U8 | HybridType::U16 | HybridType::I32 | HybridType::U32 => {
                    jargs.push(format!("static_cast<jint>({pn})"));
                }
                HybridType::I64 | HybridType::U64 | HybridType::Usize => jargs.push(format!("static_cast<jlong>({pn})")),
                HybridType::F32 => jargs.push(format!("static_cast<jfloat>({pn})")),
                HybridType::F64 => jargs.push(format!("static_cast<jdouble>({pn})")),
                HybridType::Struct(s) => {
                    writeln!(out, "      WireWriter _w{idx};");
                    writeln!(out, "      {s}::from_abi({pn}).encode_wire(_w{idx});");
                    writeln!(out, "      if (!_w{idx}.ok()) return NV_MOD_CODEC;");
                    writeln!(out, "      nv::host::jni::JniLocalRef<jbyteArray> _j{idx}(env, to_jbyte_array(env, _w{idx}.bytes()));");
                    writeln!(out, "      if (!_j{idx} || env->ExceptionCheck()) {{ if (env->ExceptionCheck()) env->ExceptionClear(); return NV_MOD_INTERNAL_ERROR; }}");
                    jargs.push(format!("_j{idx}.get()"));
                }
                _ => {}
            },
            DirectParamKind::Str => {
                writeln!(out, "      if (!nv::host::valid_slice({pn}_ptr, {pn}_len) || ({pn}_len > 0u && !nv_utf8_valid({pn}_ptr, {pn}_len))) return NV_MOD_INVALID_ARG;");
                writeln!(out, "      nv::host::jni::JniLocalRef<jstring> _j{idx}(env, java_string(env, std::string_view({pn}_len ? reinterpret_cast<const char*>({pn}_ptr) : \"\", {pn}_len)));");
                writeln!(out, "      if (!_j{idx} || env->ExceptionCheck()) {{ if (env->ExceptionCheck()) env->ExceptionClear(); return NV_MOD_INTERNAL_ERROR; }}");
                jargs.push(format!("_j{idx}.get()"));
            }
            DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
                writeln!(out, "      if (!nv::host::valid_slice({pn}_ptr, {pn}_len)) return NV_MOD_INVALID_ARG;");
                writeln!(out, "      nv::host::jni::JniLocalRef<jbyteArray> _j{idx}(env, to_jbyte_array(env, {pn}_len ? std::span<const uint8_t>({pn}_ptr, {pn}_len) : std::span<const uint8_t>{{}}));");
                writeln!(out, "      if (!_j{idx} || env->ExceptionCheck()) {{ if (env->ExceptionCheck()) env->ExceptionClear(); return NV_MOD_INTERNAL_ERROR; }}");
                jargs.push(format!("_j{idx}.get()"));
            }
            DirectParamKind::OptStr => {
                writeln!(out, "      if ({pn}_is_some > 1u) return NV_MOD_INVALID_ARG;");
                writeln!(out, "      nv::host::jni::JniLocalRef<jstring> _j{idx}(env, nullptr);");
                writeln!(out, "      if ({pn}_is_some) {{ if (!nv::host::valid_slice({pn}_ptr, {pn}_len) || ({pn}_len > 0u && !nv_utf8_valid({pn}_ptr, {pn}_len))) return NV_MOD_INVALID_ARG; _j{idx}.reset(java_string(env, std::string_view({pn}_len ? reinterpret_cast<const char*>({pn}_ptr) : \"\", {pn}_len))); if (!_j{idx} || env->ExceptionCheck()) {{ if (env->ExceptionCheck()) env->ExceptionClear(); return NV_MOD_INTERNAL_ERROR; }} }}");
                jargs.push(format!("_j{idx}.get()"));
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "      if ({pn}_is_some > 1u) return NV_MOD_INVALID_ARG;");
                writeln!(out, "      nv::host::jni::JniLocalRef<jbyteArray> _j{idx}(env, nullptr);");
                writeln!(out, "      if ({pn}_is_some) {{ if (!nv::host::valid_slice({pn}_ptr, {pn}_len)) return NV_MOD_INVALID_ARG; _j{idx}.reset(to_jbyte_array(env, {pn}_len ? std::span<const uint8_t>({pn}_ptr, {pn}_len) : std::span<const uint8_t>{{}})); if (!_j{idx} || env->ExceptionCheck()) {{ if (env->ExceptionCheck()) env->ExceptionClear(); return NV_MOD_INTERNAL_ERROR; }} }}");
                jargs.push(format!("_j{idx}.get()"));
            }
            DirectParamKind::OptPod { inner, .. } => {
                writeln!(out, "      if ({pn}.is_some > 1u) return NV_MOD_INVALID_ARG;");
                writeln!(out, "      nv::host::jni::JniLocalRef<jbyteArray> _j{idx}(env, nullptr);");
                writeln!(out, "      if ({pn}.is_some) {{");
                match &inner {
                    HybridType::Bool => writeln!(out, "        if ({pn}.value > 1u) return NV_MOD_INVALID_ARG;"),
                    HybridType::Enum(e) => writeln!(out, "        if (!is_valid_{e}({pn}.value)) return NV_MOD_INVALID_ARG;"),
                    HybridType::ModStatus => writeln!(out, "        if (!nv::host::is_valid_mod_status({pn}.value)) return NV_MOD_INVALID_ARG;"),
                    _ => {}
                }
                writeln!(out, "        WireWriter _w{idx}; auto _v = {};", match &inner {
                    HybridType::Bool => format!("({pn}.value != 0u)"),
                    HybridType::Enum(e) => format!("decode_{e}({pn}.value)"),
                    HybridType::ModStatus => format!("nv::host::decode_mod_status_abi({pn}.value)"),
                    HybridType::Struct(s) => format!("{s}::from_abi({pn}.value)"),
                    _ => format!("{pn}.value"),
                });
                emit_cpp_wire_write(out, "        ", &format!("_w{idx}"), "_v", &inner, spec);
                writeln!(out, "        if (!_w{idx}.ok()) return NV_MOD_CODEC;");
                writeln!(out, "        _j{idx}.reset(to_jbyte_array(env, _w{idx}.bytes()));");
                writeln!(out, "        if (!_j{idx} || env->ExceptionCheck()) {{ if (env->ExceptionCheck()) env->ExceptionClear(); return NV_MOD_INTERNAL_ERROR; }}");
                writeln!(out, "      }}");
                jargs.push(format!("_j{idx}.get()"));
            }
        }
    }

    if method.is_async {
        // Insert pending entry ONLY after all arguments converted cleanly (zero leak on invalid arg / OOM).
        writeln!(out, "      {{ std::lock_guard<std::mutex> lk(b->async_mu); b->pending[request_id] = {{on_done, done_ctx}}; }}");
        writeln!(out, "      const jint _rc = env->CallIntMethod(b->reg_obj, b->mid_{f}, {});", jargs.join(", "));
        writeln!(out, "      if (env->ExceptionCheck()) {{ env->ExceptionClear(); std::lock_guard<std::mutex> lk(b->async_mu); b->pending.erase(request_id); return NV_MOD_INTERNAL_ERROR; }}");
        writeln!(out, "      if (_rc != NV_MOD_OK) {{ std::lock_guard<std::mutex> lk(b->async_mu); b->pending.erase(request_id); return _rc < 0 ? static_cast<int32_t>(_rc) : NV_MOD_CODEC; }}");
        writeln!(out, "      return NV_MOD_OK;");
    } else {
        writeln!(out, "      nv::host::jni::JniLocalRef<jbyteArray> _resp(env, static_cast<jbyteArray>(env->CallObjectMethod(b->reg_obj, b->mid_{f}, {})));", jargs.join(", "));
        writeln!(out, "      if (env->ExceptionCheck() || !_resp) {{ if (env->ExceptionCheck()) env->ExceptionClear(); return NV_MOD_INTERNAL_ERROR; }}");
        writeln!(out, "      const jsize _len = env->GetArrayLength(_resp.get());");
        writeln!(out, "      std::vector<uint8_t> _buf(_len > 0 ? static_cast<size_t>(_len) : 0u);");
        writeln!(out, "      if (_len > 0) {{ env->GetByteArrayRegion(_resp.get(), 0, _len, reinterpret_cast<jbyte*>(_buf.data())); if (env->ExceptionCheck()) {{ env->ExceptionClear(); return NV_MOD_INTERNAL_ERROR; }} }}");
        writeln!(out, "      if (_buf.size() < 4u) return NV_MOD_CODEC;");
        writeln!(out, "      WireReader _rr(_buf);");
        writeln!(out, "      const int32_t _st = _rr.read_i32();");
        writeln!(out, "      [[maybe_unused]] const std::span<const uint8_t> _pay(_buf.data() + 4u, _buf.size() - 4u);");
        writeln!(out, "      if (_st < 0) {{");
        if ret.err == DirectErrKind::String {
            writeln!(out, "        (void)nv::host::invoke_bytes_sink(on_err, err_ctx, _pay);");
        }
        writeln!(out, "        return _st;");
        writeln!(out, "      }}");
        if ret.is_option_ok() {
            writeln!(out, "      if (_st == NV_MOD_OK_NONE) {{ return _pay.empty() ? NV_MOD_OK_NONE : NV_MOD_CODEC; }}");
        }
        writeln!(out, "      if (_st != NV_MOD_OK) return NV_MOD_CODEC;");
        match &ret.ok {
            DirectOkKind::Void => writeln!(out, "      return _pay.empty() ? NV_MOD_OK : NV_MOD_CODEC;"),
            DirectOkKind::Scalar(ty) | DirectOkKind::OptPod { inner: ty, .. } => {
                writeln!(out, "      if (!out_ok) return NV_MOD_INVALID_ARG;");
                writeln!(out, "      {} _val{{}};", cpp_owned_type(ty));
                emit_cpp_wire_read(out, "      ", "_rr", "_val", ty, spec);
                writeln!(out, "      if (!_rr.require_end()) return NV_MOD_CODEC;");
                writeln!(out, "      *out_ok = {};", cpp_to_c11_scalar("_val", ty));
                writeln!(out, "      return NV_MOD_OK;");
            }
            DirectOkKind::Str
            | DirectOkKind::OptStr
            | DirectOkKind::Bytes
            | DirectOkKind::OptBytes
            | DirectOkKind::WireEncoded(_)
            | DirectOkKind::OptWireEncoded(_) => {
                writeln!(out, "      return nv::host::invoke_bytes_sink(on_ok, ok_ctx, _pay);");
            }
        }
    }
    writeln!(out, "    }} catch (...) {{");
    writeln!(out, "      if (env->ExceptionCheck()) env->ExceptionClear();");
    writeln!(out, "      return NV_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
}
