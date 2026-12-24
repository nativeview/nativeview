//! Kotlin & C++20 JNI `#[batchable]` command-buffer emitters (Patch F.2):
//! - Kotlin `<Pascal>Batch` builder + top-level singleton reply decoders
//! - Kotlin `<Pascal>DirectClient.submitBatch` passing `(jbyteArray, jint)` directly (0 DirectByteBuffer churn)
//! - Kotlin `Hybrid<Pascal>Host` default `beginBatch`/`endBatch`/`executeBatch` + `_nvDispatchBatch`
//! - C++20 JNI `nativeSubmitBatch` (stack-first 512 B `GetByteArrayRegion`, 1-byte tagged frame)
//!   and `<Pascal>JniHostBridge::thunk_submit_batch` (1 JNI crossing for N ops, CheckJNI-clean).

use crate::naming::{kotlin_ident, to_camel_case, to_pascal_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{mod_c_fn_name, mod_schema_hash_const};
use crate::writer::CodeWriter;

use super::codec::{emit_kotlin_param_write, emit_kotlin_wire_read, emit_kotlin_wire_write};
use super::super::type_helpers::{
    kotlin_bytes_overload_masks, kotlin_param_type_for_mask, kotlin_type,
};

/// Emits Kotlin `<Pascal>Batch` command-buffer builder (usable for both `impl = "rust"` and `impl = "host"`).
pub(crate) fn emit_kotlin_batch_builder(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);

    if batch.has_replies {
        for bm in &batch.methods {
            if !bm.has_reply {
                continue;
            }
            let mp = to_pascal_case(&bm.method.name);
            let ok_kt = kotlin_type(bm.ok_ty);
            writeln!(out, "private fun _nvDec{pascal}{mp}(r: WireCodec.Reader): {ok_kt} {{");
            writeln!(out, "    val _nvVal: {ok_kt}");
            emit_kotlin_wire_read(out, "    ", "r", "_nvVal", bm.ok_ty, spec, 0);
            writeln!(out, "    return _nvVal");
            writeln!(out, "}}");
        }
        writeln!(out);
    }

    writeln!(out, "class {pascal}Batch(initialCapacity: Int = 256) {{");
    writeln!(out, "    private val writer = WireCodec.Writer(initialCapacity)");
    writeln!(out, "    var opCount: Int = 0");
    writeln!(out, "        private set");
    writeln!(out, "    var expectedReplies: Int = 0");
    writeln!(out, "        private set");
    writeln!(out, "    var batchGen: Int = 0");
    writeln!(out, "        private set");
    writeln!(out, "    private var encodeErr: Int = WireCodec.ModStatus.OK.code");
    writeln!(out);
    writeln!(out, "    init {{ resetBatch() }}");
    writeln!(out);
    writeln!(out, "    fun resetBatch() {{");
    writeln!(out, "        writer.clear()");
    writeln!(out, "        opCount = 0");
    writeln!(out, "        expectedReplies = 0");
    writeln!(out, "        batchGen = BatchRuntime.nextBatchGen()");
    writeln!(out, "        encodeErr = WireCodec.ModStatus.OK.code");
    writeln!(out, "        BatchRuntime.writeBatchHeader(writer, 0, {pascal}DirectConstants.SCHEMA_HASH)");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    val isBatchEmpty: Boolean get() = opCount == 0 && encodeErr == WireCodec.ModStatus.OK.code");
    writeln!(out);
    writeln!(out, "    fun batchBytes(): ByteArray {{");
    writeln!(out, "        if (encodeErr != WireCodec.ModStatus.OK.code) throw BatchRuntime.BatchException(encodeErr, null, \"batch encode error\", false)");
    writeln!(out, "        if (opCount == 0) return ByteArray(0)");
    writeln!(out, "        return writer.toByteArray()");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    internal fun _rawLength(): Int {{");
    writeln!(out, "        if (encodeErr != WireCodec.ModStatus.OK.code) throw BatchRuntime.BatchException(encodeErr, null, \"batch encode error\", false)");
    writeln!(out, "        return if (opCount == 0) 0 else writer.size()");
    writeln!(out, "    }}");
    writeln!(out, "    internal fun _rawArray(): ByteArray = writer.backingArray()");

    for bm in &batch.methods {
        let mname = kotlin_ident(&to_camel_case(&bm.method.name));
        let mp = to_pascal_case(&bm.method.name);
        for mask in kotlin_bytes_overload_masks(&bm.method.params) {
            let params: Vec<String> = bm
                .method
                .params
                .iter()
                .enumerate()
                .map(|(idx, p)| {
                    format!(
                        "{}: {}",
                        kotlin_ident(&p.name),
                        kotlin_param_type_for_mask(&p.ty, mask[idx])
                    )
                })
                .collect();
            writeln!(out);
            if bm.has_reply {
                let ok_kt = kotlin_type(bm.ok_ty);
                writeln!(
                    out,
                    "    fun {mname}({}): BatchRuntime.BatchReplyToken<{ok_kt}> {{",
                    params.join(", ")
                );
                writeln!(out, "        val _ridx = expectedReplies");
                writeln!(out, "        if (encodeErr == WireCodec.ModStatus.OK.code) {{");
                writeln!(out, "            if (opCount >= NvAbi.DIRECT_BATCH_MAX_OPS) {{");
                writeln!(out, "                encodeErr = WireCodec.ModStatus.CODEC.code");
                writeln!(out, "            }} else {{");
                writeln!(out, "                try {{");
                writeln!(out, "                    writer.putU16({})", bm.opcode);
                for (p, as_string) in bm.method.params.iter().zip(&mask) {
                    emit_kotlin_param_write(
                        out,
                        "                    ",
                        "writer",
                        &kotlin_ident(&p.name),
                        &p.ty,
                        *as_string,
                        spec,
                    );
                }
                writeln!(out, "                    if (writer.size() > NvAbi.DIRECT_BATCH_MAX_BYTES) {{");
                writeln!(out, "                        encodeErr = WireCodec.ModStatus.CODEC.code");
                writeln!(out, "                    }} else {{");
                writeln!(out, "                        opCount += 1");
                writeln!(out, "                        expectedReplies += 1");
                writeln!(out, "                        writer.patchU32(4, opCount)");
                writeln!(out, "                    }}");
                writeln!(out, "                }} catch (_: Throwable) {{");
                writeln!(out, "                    encodeErr = WireCodec.ModStatus.CODEC.code");
                writeln!(out, "                }}");
                writeln!(out, "            }}");
                writeln!(out, "        }}");
                writeln!(
                    out,
                    "        return BatchRuntime.BatchReplyToken(_ridx, batchGen, {}, BatchRuntime.BatchReplyDecoder(::_nvDec{pascal}{mp}))",
                    bm.opcode
                );
                writeln!(out, "    }}");
            } else {
                writeln!(out, "    fun {mname}({}): {pascal}Batch {{", params.join(", "));
                writeln!(out, "        if (encodeErr == WireCodec.ModStatus.OK.code) {{");
                writeln!(out, "            if (opCount >= NvAbi.DIRECT_BATCH_MAX_OPS) {{");
                writeln!(out, "                encodeErr = WireCodec.ModStatus.CODEC.code");
                writeln!(out, "            }} else {{");
                writeln!(out, "                try {{");
                writeln!(out, "                    writer.putU16({})", bm.opcode);
                for (p, as_string) in bm.method.params.iter().zip(&mask) {
                    emit_kotlin_param_write(
                        out,
                        "                    ",
                        "writer",
                        &kotlin_ident(&p.name),
                        &p.ty,
                        *as_string,
                        spec,
                    );
                }
                writeln!(out, "                    if (writer.size() > NvAbi.DIRECT_BATCH_MAX_BYTES) {{");
                writeln!(out, "                        encodeErr = WireCodec.ModStatus.CODEC.code");
                writeln!(out, "                    }} else {{");
                writeln!(out, "                        opCount += 1");
                writeln!(out, "                        writer.patchU32(4, opCount)");
                writeln!(out, "                    }}");
                writeln!(out, "                }} catch (_: Throwable) {{");
                writeln!(out, "                    encodeErr = WireCodec.ModStatus.CODEC.code");
                writeln!(out, "                }}");
                writeln!(out, "            }}");
                writeln!(out, "        }}");
                writeln!(out, "        return this");
                writeln!(out, "    }}");
            }
        }
    }

    writeln!(out, "}}");
    writeln!(out);
}

/// Emits `submitBatch` method on Kotlin `<Pascal>DirectClient` (`impl = "rust"`).
pub(crate) fn emit_kotlin_direct_client_submit_batch(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let pascal = to_pascal_case(&batch.module.name);
    let has_str_err = if batch.uses_err_sink() { "true" } else { "false" };
    if batch.has_replies {
        writeln!(out, "    fun submitBatch(batch: {pascal}Batch): BatchRuntime.BatchReplyTable {{");
        writeln!(out, "        if (this.handle == 0L) throw BatchRuntime.BatchException(WireCodec.ModStatus.NULL_HANDLE.code, null, \"client disposed\", false)");
        writeln!(out, "        val _len = batch._rawLength()");
        writeln!(out, "        if (_len == 0) return BatchRuntime.BatchReplyTable.empty(batch.batchGen)");
        writeln!(out, "        val _resp = nativeSubmitBatch(this.handle, batch._rawArray(), _len)");
        writeln!(out, "        val _ok = try {{ BatchRuntime.decodeBatchFrame(_resp, {has_str_err}) }} catch (e: BatchRuntime.BatchException) {{ val _oi = e.opIndex(); if (_oi != null && (_oi < 0 || _oi >= batch.opCount)) throw BatchRuntime.BatchException(WireCodec.ModStatus.CODEC.code, null, \"out-of-range failedOp from peer\", false); throw e }}");
        writeln!(out, "        return BatchRuntime.BatchReplyTable.parse(_ok, batch.batchGen, batch.expectedReplies)");
        writeln!(out, "    }}");
    } else {
        writeln!(out, "    fun submitBatch(batch: {pascal}Batch) {{");
        writeln!(out, "        if (this.handle == 0L) throw BatchRuntime.BatchException(WireCodec.ModStatus.NULL_HANDLE.code, null, \"client disposed\", false)");
        writeln!(out, "        val _len = batch._rawLength()");
        writeln!(out, "        if (_len == 0) return");
        writeln!(out, "        val _resp = nativeSubmitBatch(this.handle, batch._rawArray(), _len)");
        writeln!(out, "        val _ok = try {{ BatchRuntime.decodeBatchFrame(_resp, {has_str_err}) }} catch (e: BatchRuntime.BatchException) {{ val _oi = e.opIndex(); if (_oi != null && (_oi < 0 || _oi >= batch.opCount)) throw BatchRuntime.BatchException(WireCodec.ModStatus.CODEC.code, null, \"out-of-range failedOp from peer\", false); throw e }}");
        writeln!(out, "        if (_ok.isNotEmpty()) throw BatchRuntime.BatchException(WireCodec.ModStatus.CODEC.code, null, \"unexpected void batch reply\", false)");
        writeln!(out, "    }}");
    }
    writeln!(out);
}

/// Emits default `beginBatch` / `endBatch` / `executeBatch` on Kotlin `interface Hybrid<Pascal>Host`.
pub(crate) fn emit_kotlin_host_batch_interface_methods(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&batch.module.name);
    let ret_suffix = if batch.has_replies { ": ByteArray" } else { "" };

    writeln!(out, "    fun beginBatch(surfaceToken: Long) {{}}");
    writeln!(out, "    fun endBatch(surfaceToken: Long, committed: Boolean) {{}}");
    writeln!(out, "    fun executeBatch(surfaceToken: Long, cmds: ByteArray){ret_suffix} {{");
    writeln!(out, "        val _hdr = BatchRuntime.readBatchHeader(cmds, {pascal}DirectConstants.SCHEMA_HASH)");
    if batch.has_replies {
        writeln!(out, "        if (_hdr.opCount == 0) return ByteArray(0)");
    } else {
        writeln!(out, "        if (_hdr.opCount == 0) return");
    }
    writeln!(out, "        val _r = _hdr.reader");
    // Step 2: beginBatch — failure does NOT call endBatch; strip any opIndex per Patch D.2.
    writeln!(out, "        try {{");
    writeln!(out, "            beginBatch(surfaceToken)");
    writeln!(out, "        }} catch (e: BatchRuntime.BatchException) {{");
    writeln!(out, "            throw e.withoutOpIndex()");
    writeln!(out, "        }} catch (e: DirectException) {{");
    writeln!(out, "            val _c = if (e.statusCode() < 0) e.statusCode() else WireCodec.ModStatus.INTERNAL_ERROR.code");
    writeln!(out, "            throw BatchRuntime.BatchException(_c, null, e.message ?: \"beginBatch failed\", false)");
    writeln!(out, "        }} catch (e: Throwable) {{");
    if batch.uses_err_sink() {
        writeln!(out, "            throw BatchRuntime.BatchException(WireCodec.ModStatus.ERR_MESSAGE.code, null, e.message ?: \"beginBatch failed\", false)");
    } else {
        writeln!(out, "            throw BatchRuntime.BatchException(WireCodec.ModStatus.INTERNAL_ERROR.code, null, e.message ?: \"beginBatch failed\", false)");
    }
    writeln!(out, "        }}");
    if batch.has_replies {
        writeln!(out, "        val _rw = BatchRuntime.BatchReplyWriter(false)");
    }
    // Step 3: separate decode vs execute scopes.
    writeln!(out, "        for (_k in 0 until _hdr.opCount) {{");
    writeln!(out, "            val _opcode: Int = try {{ _r.readU16() }} catch (_: Throwable) {{");
    writeln!(out, "                try {{ endBatch(surfaceToken, false) }} catch (_: Throwable) {{}}");
    writeln!(out, "                throw BatchRuntime.BatchException(WireCodec.ModStatus.CODEC.code, _k, \"truncated batch opcode\", false)");
    writeln!(out, "            }}");
    writeln!(out, "            when (_opcode) {{");
    for bm in &batch.methods {
        let mname = kotlin_ident(&to_camel_case(&bm.method.name));
        writeln!(out, "                {} -> {{", bm.opcode);
        let mut call_args = vec!["surfaceToken".to_owned()];
        if !bm.method.params.is_empty() {
            for (pidx, p) in bm.method.params.iter().enumerate() {
                writeln!(out, "                    val _a{pidx}: {}", kotlin_type(&p.ty));
                call_args.push(format!("_a{pidx}"));
            }
            writeln!(out, "                    try {{");
            for (pidx, p) in bm.method.params.iter().enumerate() {
                emit_kotlin_wire_read(out, "                        ", "_r", &format!("_a{pidx}"), &p.ty, spec, 0);
            }
            writeln!(out, "                    }} catch (_: Throwable) {{");
            writeln!(out, "                        try {{ endBatch(surfaceToken, false) }} catch (_: Throwable) {{}}");
            writeln!(out, "                        throw BatchRuntime.BatchException(WireCodec.ModStatus.CODEC.code, _k, \"batch arg decode failed\", false)");
            writeln!(out, "                    }}");
        }
        writeln!(out, "                    try {{");
        let call = format!("this.{mname}({})", call_args.join(", "));
        if bm.has_reply {
            writeln!(out, "                        val _res = {call}");
            writeln!(out, "                        try {{");
            writeln!(out, "                            _rw.writeReply({}, BatchRuntime.BatchReplyEncoder {{ _w ->", bm.opcode);
            emit_kotlin_wire_write(out, "                                ", "_w", "_res", bm.ok_ty, spec, 0);
            writeln!(out, "                            }})");
            writeln!(out, "                        }} catch (_: Throwable) {{");
            writeln!(out, "                            try {{ endBatch(surfaceToken, false) }} catch (_: Throwable) {{}}");
            writeln!(out, "                            throw BatchRuntime.BatchException(WireCodec.ModStatus.CODEC.code, _k, \"batch reply encode failed\", false)");
            writeln!(out, "                        }}");
        } else {
            writeln!(out, "                        {call}");
        }
        writeln!(out, "                    }} catch (e: BatchRuntime.BatchException) {{");
        writeln!(out, "                        try {{ endBatch(surfaceToken, false) }} catch (_: Throwable) {{}}");
        writeln!(out, "                        throw e");
        writeln!(out, "                    }} catch (e: DirectException) {{");
        writeln!(out, "                        try {{ endBatch(surfaceToken, false) }} catch (_: Throwable) {{}}");
        writeln!(out, "                        val _c = if (e.statusCode() < 0) e.statusCode() else WireCodec.ModStatus.INTERNAL_ERROR.code");
        writeln!(out, "                        throw BatchRuntime.BatchException(_c, _k, e.message ?: \"batch op failed\", false)");
        writeln!(out, "                    }} catch (e: Throwable) {{");
        writeln!(out, "                        try {{ endBatch(surfaceToken, false) }} catch (_: Throwable) {{}}");
        if batch.uses_err_sink() {
            writeln!(out, "                        throw BatchRuntime.BatchException(WireCodec.ModStatus.ERR_MESSAGE.code, _k, e.message ?: \"batch op failed\", false)");
        } else {
            writeln!(out, "                        throw BatchRuntime.BatchException(WireCodec.ModStatus.INTERNAL_ERROR.code, _k, e.message ?: \"batch op failed\", false)");
        }
        writeln!(out, "                    }}");
        writeln!(out, "                }}");
    }
    writeln!(out, "                else -> {{");
    writeln!(out, "                    try {{ endBatch(surfaceToken, false) }} catch (_: Throwable) {{}}");
    writeln!(out, "                    throw BatchRuntime.BatchException(WireCodec.ModStatus.CODEC.code, _k, \"unknown batch opcode: $_opcode\", false)");
    writeln!(out, "                }}");
    writeln!(out, "            }}");
    writeln!(out, "        }}");
    writeln!(out, "        try {{");
    writeln!(out, "            _r.requireEnd()");
    writeln!(out, "        }} catch (_: Throwable) {{");
    writeln!(out, "            try {{ endBatch(surfaceToken, false) }} catch (_: Throwable) {{}}");
    writeln!(out, "            throw BatchRuntime.BatchException(WireCodec.ModStatus.CODEC.code, null, \"trailing bytes in batch\", false)");
    writeln!(out, "        }}");
    if batch.has_replies {
        writeln!(out, "        val _outBytes: ByteArray = try {{ _rw.finish() }} catch (_: Throwable) {{");
        writeln!(out, "            try {{ endBatch(surfaceToken, false) }} catch (_: Throwable) {{}}");
        writeln!(out, "            throw BatchRuntime.BatchException(WireCodec.ModStatus.CODEC.code, null, \"batch reply finish failed\", false)");
        writeln!(out, "        }}");
    }
    // Step 4: commit strictly BEFORE returning reply bytes; strip opIndex per Patch D.2.
    writeln!(out, "        try {{");
    writeln!(out, "            endBatch(surfaceToken, true)");
    writeln!(out, "        }} catch (e: BatchRuntime.BatchException) {{");
    writeln!(out, "            throw e.withoutOpIndex()");
    writeln!(out, "        }} catch (e: DirectException) {{");
    writeln!(out, "            val _c = if (e.statusCode() < 0) e.statusCode() else WireCodec.ModStatus.INTERNAL_ERROR.code");
    writeln!(out, "            throw BatchRuntime.BatchException(_c, null, e.message ?: \"endBatch failed\", false)");
    writeln!(out, "        }} catch (e: Throwable) {{");
    if batch.uses_err_sink() {
        writeln!(out, "            throw BatchRuntime.BatchException(WireCodec.ModStatus.ERR_MESSAGE.code, null, e.message ?: \"endBatch failed\", false)");
    } else {
        writeln!(out, "            throw BatchRuntime.BatchException(WireCodec.ModStatus.INTERNAL_ERROR.code, null, e.message ?: \"endBatch failed\", false)");
    }
    writeln!(out, "        }}");
    if batch.has_replies {
        writeln!(out, "        return _outBytes");
    }
    writeln!(out, "    }}");
}

/// Emits `@JvmName("_nvDispatchBatch")` inside Kotlin `<Pascal>HostRegistration`.
pub(crate) fn emit_kotlin_host_dispatch_batch(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    writeln!(out, "    @JvmName(\"_nvDispatchBatch\")");
    writeln!(out, "    internal fun _nvDispatchBatch(surfaceToken: Long, cmds: ByteArray): ByteArray {{");
    writeln!(out, "        try {{");
    if batch.has_replies {
        writeln!(out, "            val _replies = impl.executeBatch(surfaceToken, cmds)");
        writeln!(out, "            if (_replies.isEmpty()) return byteArrayOf(0)");
        writeln!(out, "            val _framed = ByteArray(1 + _replies.size)");
        writeln!(out, "            _framed[0] = 0");
        writeln!(out, "            System.arraycopy(_replies, 0, _framed, 1, _replies.size)");
        writeln!(out, "            return _framed");
    } else {
        writeln!(out, "            impl.executeBatch(surfaceToken, cmds)");
        writeln!(out, "            return byteArrayOf(0)");
    }
    writeln!(out, "        }} catch (e: BatchRuntime.BatchException) {{");
    writeln!(out, "            val _st = if (e.statusCode() < 0) e.statusCode() else WireCodec.ModStatus.INTERNAL_ERROR.code");
    writeln!(out, "            val _fop = e.opIndex() ?: NvAbi.DIRECT_BATCH_NO_OP_INDEX");
    if batch.uses_err_sink() {
        writeln!(out, "            return BatchRuntime.encodeBatchErrFrame(_fop, _st, e.message)");
    } else {
        writeln!(out, "            return BatchRuntime.encodeBatchErrFrame(_fop, _st, null)");
    }
    writeln!(out, "        }} catch (e: DirectException) {{");
    writeln!(out, "            val _st = if (e.statusCode() < 0) e.statusCode() else WireCodec.ModStatus.INTERNAL_ERROR.code");
    if batch.uses_err_sink() {
        writeln!(out, "            return BatchRuntime.encodeBatchErrFrame(NvAbi.DIRECT_BATCH_NO_OP_INDEX, _st, e.message)");
    } else {
        writeln!(out, "            return BatchRuntime.encodeBatchErrFrame(NvAbi.DIRECT_BATCH_NO_OP_INDEX, _st, null)");
    }
    writeln!(out, "        }} catch (e: Throwable) {{");
    if batch.uses_err_sink() {
        writeln!(out, "            return BatchRuntime.encodeBatchErrFrame(NvAbi.DIRECT_BATCH_NO_OP_INDEX, WireCodec.ModStatus.ERR_MESSAGE.code, e.message ?: \"host batch error\")");
    } else {
        writeln!(out, "            return BatchRuntime.encodeBatchErrFrame(NvAbi.DIRECT_BATCH_NO_OP_INDEX, WireCodec.ModStatus.INTERNAL_ERROR.code, null)");
    }
    writeln!(out, "        }}");
    writeln!(out, "    }}");
}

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
