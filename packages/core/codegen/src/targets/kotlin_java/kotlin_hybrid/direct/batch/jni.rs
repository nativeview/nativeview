//! C++20 JNI `#[batchable]` emitters:
//! - `nativeSubmitBatch` (stack-first 512 B `GetByteArrayRegion`, 1-byte tagged frame)
//! - `<Pascal>JniHostBridge::thunk_submit_batch` (1 JNI crossing for N ops, CheckJNI-clean).

use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{mod_c_fn_name, mod_schema_hash_const};
use crate::writer::CodeWriter;

/// Emits C++20 JNI `Java_io_github_nativeview_hybrid_<Pascal>DirectClient_nativeSubmitBatch` (Patch F.2).
pub(crate) fn emit_jni_direct_rust_submit_batch(
    out: &mut CodeWriter,
    cls_jni: &str,
    client: &str,
    batch: &DirectBatchSpec<'_>,
) {
    let m = batch.module;
    let c_fn = mod_c_fn_name(&m.name, "submit_batch");
    writeln!(
        out,
        "JNIEXPORT jbyteArray JNICALL {cls_jni}_nativeSubmitBatch(JNIEnv* env, jclass, jlong handle, jbyteArray cmds_arr, jint cmds_len) {{"
    );
    writeln!(out, "  auto make_err = [env](uint32_t fop, int32_t st, std::optional<std::string_view> msg = std::nullopt) -> jbyteArray {{");
    writeln!(out, "    nv::host::WireWriter ew;");
    writeln!(out, "    ew.put_u8(1u);");
    writeln!(out, "    ew.put_u32(fop);");
    writeln!(out, "    ew.put_i32(st);");
    if batch.uses_err_sink() {
        writeln!(out, "    if (msg.has_value()) {{");
        writeln!(out, "      ew.put_str(*msg);");
        writeln!(out, "      if (!ew.ok()) {{ nv::host::WireWriter fb; fb.put_u8(1u); fb.put_u32(NV_DIRECT_BATCH_NO_OP_INDEX); fb.put_i32(NV_MOD_CODEC); return to_jbyte_array(env, fb.bytes()); }}");
        writeln!(out, "    }}");
    } else {
        writeln!(out, "    (void)msg;");
    }
    writeln!(out, "    return to_jbyte_array(env, ew.bytes());");
    writeln!(out, "  }};");
    writeln!(out, "  try {{");
    writeln!(out, "    auto* client = reinterpret_cast<{client}*>(handle);");
    writeln!(out, "    if (!client) return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_NULL_HANDLE);");
    writeln!(out, "    if (cmds_len < 0 || (cmds_len > 0 && !cmds_arr)) return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_INVALID_ARG);");
    writeln!(out, "    if (static_cast<size_t>(cmds_len) > static_cast<size_t>(NV_DIRECT_BATCH_MAX_BYTES)) return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_CODEC);");
    writeln!(out, "    uint8_t _stack_cmds[512];");
    writeln!(out, "    std::vector<uint8_t> _heap_cmds;");
    writeln!(out, "    const uint8_t* _cptr = nullptr;");
    writeln!(out, "    const size_t _clen = static_cast<size_t>(cmds_len);");
    writeln!(out, "    if (_clen > 0u) {{");
    writeln!(out, "      uint8_t* _dst = _stack_cmds;");
    writeln!(out, "      if (_clen > sizeof(_stack_cmds)) {{ _heap_cmds.resize(_clen); _dst = _heap_cmds.data(); }}");
    writeln!(out, "      env->GetByteArrayRegion(cmds_arr, 0, cmds_len, reinterpret_cast<jbyte*>(_dst));");
    writeln!(out, "      if (env->ExceptionCheck()) {{ env->ExceptionClear(); return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_INTERNAL_ERROR); }}");
    writeln!(out, "      _cptr = _dst;");
    writeln!(out, "    }}");
    writeln!(out, "    uint32_t _failed_op = NV_DIRECT_BATCH_NO_OP_INDEX;");
    let mut args = Vec::new();
    if !m.stateless {
        args.push("client->rawHandle()".to_owned());
    }
    args.push("_cptr".to_owned());
    args.push("_clen".to_owned());
    args.push("&_failed_op".to_owned());
    if batch.has_replies {
        writeln!(out, "    nv::host::BytesSinkCollector _ok_sink;");
        args.push("&nv::host::BytesSinkCollector::callback".to_owned());
        args.push("&_ok_sink".to_owned());
    }
    if batch.uses_err_sink() {
        writeln!(out, "    nv::host::BytesSinkCollector _err_sink;");
        args.push("&nv::host::BytesSinkCollector::callback".to_owned());
        args.push("&_err_sink".to_owned());
    }
    writeln!(out, "    const int32_t _st = {c_fn}({});", args.join(", "));
    if batch.has_replies {
        writeln!(out, "    if (_ok_sink.violated()) return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_CODEC);");
    }
    if batch.uses_err_sink() {
        writeln!(out, "    if (_err_sink.violated()) return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_CODEC);");
    }
    writeln!(out, "    if (_st < 0) {{");
    if batch.has_replies {
        writeln!(out, "      if (_ok_sink.called()) return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_CODEC);");
    }
    if batch.uses_err_sink() {
        writeln!(out, "      std::optional<std::string> _emsg;");
        writeln!(out, "      if (_err_sink.called()) {{ _emsg = _err_sink.take_string(); }}");
        writeln!(out, "      return make_err(_failed_op, _st, _emsg ? std::optional<std::string_view>(*_emsg) : std::nullopt);");
    } else {
        writeln!(out, "      return make_err(_failed_op, _st);");
    }
    writeln!(out, "    }}");
    if batch.uses_err_sink() {
        writeln!(out, "    if (_err_sink.called()) return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_CODEC);");
    }
    writeln!(out, "    if (_st != NV_MOD_OK) return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_CODEC);");
    if batch.has_replies {
        writeln!(out, "    if (!_ok_sink.called()) return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_CODEC);");
        writeln!(out, "    const auto _ob = _ok_sink.bytes();");
        writeln!(out, "    std::vector<uint8_t> _framed(1u + _ob.size());");
        writeln!(out, "    _framed[0] = 0u;");
        writeln!(out, "    if (!_ob.empty()) std::memcpy(_framed.data() + 1u, _ob.data(), _ob.size());");
        writeln!(out, "    return to_jbyte_array(env, _framed);");
    } else {
        writeln!(out, "    static constexpr uint8_t kOk = 0u;");
        writeln!(out, "    return to_jbyte_array(env, {{&kOk, 1u}});");
    }
    writeln!(out, "  }} catch (const nv::host::DirectError& e) {{");
    writeln!(out, "    if (env->ExceptionCheck()) env->ExceptionClear();");
    writeln!(out, "    try {{ return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, e.code() < 0 ? e.code() : NV_MOD_CODEC); }} catch (...) {{ return nullptr; }}");
    writeln!(out, "  }} catch (...) {{");
    writeln!(out, "    if (env->ExceptionCheck()) env->ExceptionClear();");
    writeln!(out, "    try {{ return make_err(NV_DIRECT_BATCH_NO_OP_INDEX, NV_MOD_INTERNAL_ERROR); }} catch (...) {{ return nullptr; }}");
    writeln!(out, "  }}");
    writeln!(out, "}}");
    writeln!(out);
}

/// Emits `thunk_submit_batch` on C++20 `<Pascal>JniHostBridge` (single JNI crossing per batch).
pub(crate) fn emit_jni_host_submit_batch_thunk(
    out: &mut CodeWriter,
    bridge: &str,
    batch: &DirectBatchSpec<'_>,
) {
    let hash_const = mod_schema_hash_const(&batch.module.name);
    let mut params = vec![
        "void* host_ctx".to_owned(),
        "NvSurfaceToken surface".to_owned(),
        "const uint8_t* cmds_ptr".to_owned(),
        "size_t cmds_len".to_owned(),
        "uint32_t* out_failed_op".to_owned(),
    ];
    if batch.has_replies {
        params.push("NvBytesSink on_ok".to_owned());
        params.push("void* ok_ctx".to_owned());
    }
    if batch.uses_err_sink() {
        params.push("NvBytesSink on_err".to_owned());
        params.push("void* err_ctx".to_owned());
    }
    writeln!(
        out,
        "  static int32_t thunk_submit_batch({}) noexcept {{",
        params.join(", ")
    );
    writeln!(out, "    if (out_failed_op != nullptr && (reinterpret_cast<uintptr_t>(out_failed_op) % alignof(uint32_t)) != 0u) return NV_MOD_INVALID_ARG;");
    writeln!(out, "    auto set_failed = [out_failed_op](uint32_t idx) noexcept {{ if (out_failed_op != nullptr) *out_failed_op = idx; }};");
    writeln!(out, "    auto* b = static_cast<{bridge}*>(host_ctx);");
    writeln!(out, "    if (!b || !b->vm || !b->reg_obj || !b->mid_submit_batch) {{ set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_NULL_HANDLE; }}");
    if batch.has_replies {
        writeln!(out, "    if (!on_ok) {{ set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_INVALID_ARG; }}");
    }
    writeln!(out, "    if (!nv::host::valid_slice(cmds_ptr, cmds_len)) {{ set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_INVALID_ARG; }}");
    writeln!(out, "    const std::span<const uint8_t> cmds(cmds_len ? cmds_ptr : nullptr, cmds_len);");
    writeln!(out, "    uint32_t op_count = 0u;");
    writeln!(out, "    nv::host::WireReader hdr_r({{}});");
    writeln!(out, "    const int32_t hdr_rc = nv::host::read_batch_header(cmds, {hash_const}, op_count, hdr_r);");
    writeln!(out, "    if (hdr_rc != NV_MOD_OK) {{ set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return hdr_rc; }}");
    writeln!(out, "    if (op_count == 0u) {{");
    if batch.has_replies {
        writeln!(out, "      (void)nv::host::invoke_bytes_sink(on_ok, ok_ctx, {{}});");
    }
    writeln!(out, "      set_failed(NV_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "      return NV_MOD_OK;");
    writeln!(out, "    }}");
    writeln!(out, "    JniEnvGuard guard(b->vm);");
    writeln!(out, "    if (!guard) {{ set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_INTERNAL_ERROR; }}");
    writeln!(out, "    JNIEnv* env = guard.env();");
    writeln!(out, "    try {{");
    writeln!(out, "      nv::host::jni::JniLocalRef<jbyteArray> _jcmds(env, to_jbyte_array(env, cmds));");
    writeln!(out, "      if (!_jcmds || env->ExceptionCheck()) {{ if (env->ExceptionCheck()) env->ExceptionClear(); set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_INTERNAL_ERROR; }}");
    writeln!(out, "      nv::host::jni::JniLocalRef<jbyteArray> _resp(env, static_cast<jbyteArray>(env->CallObjectMethod(b->reg_obj, b->mid_submit_batch, static_cast<jlong>(pack_surface(surface)), _jcmds.get())));");
    writeln!(out, "      if (env->ExceptionCheck() || !_resp) {{ if (env->ExceptionCheck()) env->ExceptionClear(); set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_INTERNAL_ERROR; }}");
    writeln!(out, "      const jsize _rlen = env->GetArrayLength(_resp.get());");
    writeln!(out, "      if (_rlen <= 0) {{ set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_CODEC; }}");
    writeln!(out, "      uint8_t _stack_r[512];");
    writeln!(out, "      std::vector<uint8_t> _heap_r;");
    writeln!(out, "      uint8_t* _rdst = _stack_r;");
    writeln!(out, "      const size_t _rn = static_cast<size_t>(_rlen);");
    writeln!(out, "      if (_rn > static_cast<size_t>(NV_DIRECT_BATCH_MAX_BYTES) + 1u) {{ set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_CODEC; }}");
    writeln!(out, "      if (_rn > sizeof(_stack_r)) {{ _heap_r.resize(_rn); _rdst = _heap_r.data(); }}");
    writeln!(out, "      env->GetByteArrayRegion(_resp.get(), 0, _rlen, reinterpret_cast<jbyte*>(_rdst));");
    writeln!(out, "      if (env->ExceptionCheck()) {{ env->ExceptionClear(); set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_INTERNAL_ERROR; }}");
    writeln!(out, "      const uint8_t _tag = _rdst[0];");
    writeln!(out, "      const std::span<const uint8_t> _tail(_rdst + 1u, _rn - 1u);");
    writeln!(out, "      if (_tag == 0u) {{");
    if batch.has_replies {
        writeln!(out, "        (void)nv::host::invoke_bytes_sink(on_ok, ok_ctx, _tail);");
    } else {
        writeln!(out, "        if (!_tail.empty()) {{ set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_CODEC; }}");
    }
    writeln!(out, "        set_failed(NV_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "        return NV_MOD_OK;");
    writeln!(out, "      }}");
    writeln!(out, "      if (_tag == 1u) {{");
    writeln!(out, "        nv::host::WireReader _er(_tail);");
    writeln!(out, "        const uint32_t _fop = _er.read_u32();");
    writeln!(out, "        const int32_t _st = _er.read_i32();");
    if batch.uses_err_sink() {
        writeln!(out, "        std::optional<std::string_view> _emsg;");
        writeln!(out, "        if (_er.ok() && _er.remaining() > 0u) {{ _emsg = _er.read_str(); }}");
    }
    writeln!(out, "        if (!_er.require_end() || _st >= 0) {{ set_failed(NV_DIRECT_BATCH_NO_OP_INDEX); return NV_MOD_CODEC; }}");
    if batch.uses_err_sink() {
        writeln!(out, "        if (_emsg.has_value()) {{ (void)nv::host::invoke_str_sink(on_err, err_ctx, *_emsg); }}");
    }
    writeln!(out, "        set_failed(_fop);");
    writeln!(out, "        return _st;");
    writeln!(out, "      }}");
    writeln!(out, "      set_failed(NV_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "      return NV_MOD_CODEC;");
    writeln!(out, "    }} catch (...) {{");
    writeln!(out, "      if (env->ExceptionCheck()) env->ExceptionClear();");
    writeln!(out, "      set_failed(NV_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "      return NV_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
}
