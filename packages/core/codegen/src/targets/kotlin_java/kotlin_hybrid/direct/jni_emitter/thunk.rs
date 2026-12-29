//! C++20 JNI host-ops method thunk emitter (`thunk_<method>`) for `<Pascal>JniHostBridge`.

use crate::naming::c_field_ident;
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridType};
use crate::targets::c_cpp::hybrid::{
    c11_pod_type, cpp_owned_type, cpp_to_c11_scalar, emit_cpp_wire_read, emit_cpp_wire_write,
    push_c11_direct_params,
};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
};
use crate::writer::CodeWriter;

pub(super) fn emit_jni_host_thunk(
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
