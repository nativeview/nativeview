//! Kotlin & C++20 JNI `#[batchable]` command-buffer emitters (Patch F.2):
//! - Kotlin `<Pascal>Batch` builder + top-level singleton reply decoders
//! - Kotlin `<Pascal>DirectClient.submitBatch` passing `(jbyteArray, jint)` directly (0 DirectByteBuffer churn)
//! - Kotlin `Hybrid<Pascal>Host` default `beginBatch`/`endBatch`/`executeBatch` + `_nvDispatchBatch`
//! - C++20 JNI `nativeSubmitBatch` (stack-first 512 B `GetByteArrayRegion`, 1-byte tagged frame)
//!   and `<Pascal>JniHostBridge::thunk_submit_batch` (1 JNI crossing for N ops, CheckJNI-clean).

mod jni;

use crate::naming::{kotlin_ident, to_camel_case, to_pascal_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::writer::CodeWriter;

use super::super::type_helpers::{
    kotlin_bytes_overload_masks, kotlin_param_type_for_mask, kotlin_type,
};
use super::codec::{emit_kotlin_param_write, emit_kotlin_wire_read, emit_kotlin_wire_write};
pub(crate) use jni::{emit_jni_direct_rust_submit_batch, emit_jni_host_submit_batch_thunk};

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
