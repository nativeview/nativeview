//! TypeScript / WASM32 `#[batchable]` command-buffer emitter:
//! - `<Pascal>Batch` (erasable TS, 53-bit-safe `Key64`) + private static reply decoders
//! - `<Pascal>DirectWasmExports` + `<Pascal>DirectWasmClient.submitBatch` (Patch F.3 single linear-memory
//!   allocation and post-call `DataView` re-acquisition safe across `memory.grow()`)
//! - `Hybrid<Pascal>Host` optional `beginBatch?` / `endBatch?` / `executeBatch?` + strict 4-step
//!   Patch D.2 batch dispatch on `NV_DIRECT_METHOD_SUBMIT_BATCH`
//! - `<Pascal>WireClient.submitBatch` over `DirectByteTransport`.

use crate::naming::{to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{mod_c_fn_name, mod_schema_hash_const, mod_service_id_const};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::{ts_param_ident, ts_type};
use super::codec::{emit_ts_wire_read, emit_ts_wire_write};

/// Emits `<Pascal>Batch` command-buffer builder and private reply decoders.
pub(crate) fn emit_ts_batch_builder(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    imports.ty("WireWriter");
    if batch.has_replies {
        imports.ty("WireReader");
        imports.ty("BatchReplyToken");
        for bm in &batch.methods {
            if !bm.has_reply {
                continue;
            }
            let mn = to_snake_case(&bm.method.name);
            let ok_ty = ts_type(bm.ok_ty, imports);
            writeln!(out, "function _nvDec_{snake}_{mn}(_r: WireReader): {ok_ty} {{");
            writeln!(out, "  let _val!: {ok_ty};");
            emit_ts_wire_read(out, imports, "  ", "_r", "_val", bm.ok_ty, spec);
            writeln!(out, "  return _val;");
            writeln!(out, "}}");
        }
        writeln!(out);
    }

    writeln!(out, "export class {pascal}Batch {{");
    writeln!(out, "  static readonly SCHEMA_HASH = {hash_const};");
    writeln!(out, "  private readonly writer: WireWriter;");
    writeln!(out, "  private _opCount = 0;");
    writeln!(out, "  private _expectedReplies = 0;");
    writeln!(out, "  private _batchGen = 0;");
    writeln!(out, "  private _encodeErr: number = _nv.ModStatus.Ok;");
    writeln!(out);
    writeln!(out, "  constructor(capacity = 256) {{");
    writeln!(out, "    this.writer = new _nv.WireWriter(capacity);");
    writeln!(out, "    this.resetBatch();");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  resetBatch(): void {{");
    writeln!(out, "    this.writer.clear();");
    writeln!(out, "    this._opCount = 0;");
    writeln!(out, "    this._expectedReplies = 0;");
    writeln!(out, "    this._batchGen = _nv.nextBatchGen();");
    writeln!(out, "    this._encodeErr = _nv.ModStatus.Ok;");
    writeln!(out, "    _nv.writeBatchHeader(this.writer, 0, {pascal}Batch.SCHEMA_HASH);");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  get opCount(): number {{ return this._opCount; }}");
    writeln!(out, "  get expectedReplies(): number {{ return this._expectedReplies; }}");
    writeln!(out, "  get isBatchEmpty(): boolean {{ return this._opCount === 0 && this._encodeErr === _nv.ModStatus.Ok; }}");
    writeln!(out, "  get batchGen(): number {{ return this._batchGen; }}");
    writeln!(out);
    writeln!(out, "  batchBytes(): Uint8Array {{");
    writeln!(out, "    if (this._encodeErr !== _nv.ModStatus.Ok) {{");
    writeln!(out, "      throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'batch encode error');");
    writeln!(out, "    }}");
    writeln!(out, "    if (this._opCount === 0) return new Uint8Array(0);");
    writeln!(out, "    return this.writer.toBytes();");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  batchBytesView(): Uint8Array {{");
    writeln!(out, "    if (this._encodeErr !== _nv.ModStatus.Ok) {{");
    writeln!(out, "      throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'batch encode error');");
    writeln!(out, "    }}");
    writeln!(out, "    if (this._opCount === 0) return new Uint8Array(0);");
    writeln!(out, "    return this.writer.asView();");
    writeln!(out, "  }}");

    for bm in &batch.methods {
        let mname = to_camel_case(&bm.method.name);
        let mn_snake = to_snake_case(&bm.method.name);
        let params: Vec<String> = bm
            .method
            .params
            .iter()
            .map(|p| format!("{}: {}", ts_param_ident(&p.name), ts_type(&p.ty, imports)))
            .collect();
        writeln!(out);
        if bm.has_reply {
            let ok_ty = ts_type(bm.ok_ty, imports);
            writeln!(out, "  {mname}({}): BatchReplyToken<{ok_ty}> {{", params.join(", "));
            writeln!(out, "    const _ridx = this._expectedReplies;");
            writeln!(out, "    if (this._encodeErr === _nv.ModStatus.Ok) {{");
            writeln!(out, "      if (this._opCount >= _nv.NV_DIRECT_BATCH_MAX_OPS) {{");
            writeln!(out, "        this._encodeErr = _nv.ModStatus.Codec;");
            writeln!(out, "      }} else {{");
            writeln!(out, "        try {{");
            writeln!(out, "          this.writer.putU16({});", bm.opcode);
            for p in &bm.method.params {
                emit_ts_wire_write(
                    out,
                    "          ",
                    "this.writer",
                    &ts_param_ident(&p.name),
                    &p.ty,
                    spec,
                );
            }
            writeln!(out, "          if (this.writer.size > _nv.NV_DIRECT_BATCH_MAX_BYTES) {{");
            writeln!(out, "            this._encodeErr = _nv.ModStatus.Codec;");
            writeln!(out, "          }} else {{");
            writeln!(out, "            this._opCount += 1;");
            writeln!(out, "            this._expectedReplies += 1;");
            writeln!(out, "            this.writer.patchU32(4, this._opCount);");
            writeln!(out, "          }}");
            writeln!(out, "        }} catch {{");
            writeln!(out, "          this._encodeErr = _nv.ModStatus.Codec;");
            writeln!(out, "        }}");
            writeln!(out, "      }}");
            writeln!(out, "    }}");
            writeln!(
                out,
                "    return {{ replyIdx: _ridx, batchGen: this._batchGen, expectedOpcode: {}, decode: _nvDec_{snake}_{mn_snake} }};",
                bm.opcode
            );
            writeln!(out, "  }}");
        } else {
            writeln!(out, "  {mname}({}): this {{", params.join(", "));
            writeln!(out, "    if (this._encodeErr === _nv.ModStatus.Ok) {{");
            writeln!(out, "      if (this._opCount >= _nv.NV_DIRECT_BATCH_MAX_OPS) {{");
            writeln!(out, "        this._encodeErr = _nv.ModStatus.Codec;");
            writeln!(out, "      }} else {{");
            writeln!(out, "        try {{");
            writeln!(out, "          this.writer.putU16({});", bm.opcode);
            for p in &bm.method.params {
                emit_ts_wire_write(
                    out,
                    "          ",
                    "this.writer",
                    &ts_param_ident(&p.name),
                    &p.ty,
                    spec,
                );
            }
            writeln!(out, "          if (this.writer.size > _nv.NV_DIRECT_BATCH_MAX_BYTES) {{");
            writeln!(out, "            this._encodeErr = _nv.ModStatus.Codec;");
            writeln!(out, "          }} else {{");
            writeln!(out, "            this._opCount += 1;");
            writeln!(out, "            this.writer.patchU32(4, this._opCount);");
            writeln!(out, "          }}");
            writeln!(out, "        }} catch {{");
            writeln!(out, "          this._encodeErr = _nv.ModStatus.Codec;");
            writeln!(out, "        }}");
            writeln!(out, "      }}");
            writeln!(out, "    }}");
            writeln!(out, "    return this;");
            writeln!(out, "  }}");
        }
    }
    writeln!(out, "}}");
    writeln!(out);
}

/// Emits the `nv_mod_<snake>_submit_batch` signature inside `<Pascal>DirectWasmExports`.
pub(crate) fn emit_ts_wasm_submit_batch_export(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let m = batch.module;
    let c_fn = mod_c_fn_name(&m.name, "submit_batch");
    let mut params = Vec::new();
    if !m.stateless {
        params.push("handle: number".to_owned());
    }
    params.push("cmdsPtr: number".to_owned());
    params.push("cmdsLen: number".to_owned());
    params.push("outFailedOpPtr: number".to_owned());
    if batch.has_replies {
        params.push("onOkCb: number".to_owned());
    }
    if batch.uses_err_sink() {
        params.push("onErrCb: number".to_owned());
    }
    writeln!(out, "  {c_fn}({}): number;", params.join(", "));
}

/// Emits `submitBatch(batch: <Pascal>Batch)` on `<Pascal>DirectWasmClient`.
pub(crate) fn emit_ts_direct_wasm_submit_batch(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    batch: &DirectBatchSpec<'_>,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let c_fn = mod_c_fn_name(&m.name, "submit_batch");
    let ret_ty = if batch.has_replies {
        imports.ty("BatchReplyTable");
        "BatchReplyTable"
    } else {
        "void"
    };

    writeln!(out, "  submitBatch(batch: {pascal}Batch): {ret_ty} {{");
    if !m.stateless {
        writeln!(
            out,
            "    if (this.handle === 0) throw new _nv.BatchError(_nv.ModStatus.NullHandle, null, 'client disposed');"
        );
    }
    writeln!(out, "    const _cmds = batch.batchBytesView();");
    writeln!(out, "    if (_cmds.byteLength === 0) {{");
    if batch.has_replies {
        writeln!(out, "      return _nv.BatchReplyTable.empty(batch.batchGen);");
    } else {
        writeln!(out, "      return;");
    }
    writeln!(out, "    }}");
    // Patch F.3: single linear-memory allocation `[out_failed_op: u32 (0..4), cmds (4..4+len)]`.
    writeln!(out, "    const _totalLen = 4 + _cmds.byteLength;");
    writeln!(out, "    const _basePtr = this.wasm.nv_hybrid_alloc(_totalLen) >>> 0;");
    writeln!(
        out,
        "    if (_basePtr === 0) throw new _nv.BatchError(_nv.ModStatus.InternalError, null, 'WASM allocation failed');"
    );
    writeln!(out, "    try {{");
    writeln!(
        out,
        "      new DataView(this.wasm.memory.buffer, _basePtr, 4).setUint32(0, _nv.NV_DIRECT_BATCH_NO_OP_INDEX, true);"
    );
    writeln!(
        out,
        "      new Uint8Array(this.wasm.memory.buffer, _basePtr + 4, _cmds.byteLength).set(_cmds);"
    );

    let mut args = Vec::new();
    if !m.stateless {
        args.push("this.handle".to_owned());
    }
    args.push("_basePtr + 4".to_owned());
    args.push("_cmds.byteLength".to_owned());
    args.push("_basePtr".to_owned());

    if batch.has_replies {
        writeln!(out, "      let _okCalled = false; let _okViolated = false; let _okBytes = new Uint8Array(0); let _okCbId = 0;");
        args.push("_okCbId".to_owned());
    }
    if batch.uses_err_sink() {
        writeln!(out, "      let _errCalled = false; let _errViolated = false; let _errBytes = new Uint8Array(0); let _errCbId = 0;");
        args.push("_errCbId".to_owned());
    }
    if batch.has_replies || batch.uses_err_sink() {
        writeln!(out, "      let _st: number;");
        writeln!(out, "      try {{");
        if batch.has_replies {
            writeln!(out, "        _okCbId = this.sinks.registerSyncSink((ptr, len) => {{ if (_okCalled) {{ _okViolated = true; return; }} _okCalled = true; try {{ _okBytes = _nv.checkedWasmSlice(this.wasm.memory, ptr, len); }} catch {{ _okViolated = true; }} }});");
        }
        if batch.uses_err_sink() {
            writeln!(out, "        _errCbId = this.sinks.registerSyncSink((ptr, len) => {{ if (_errCalled) {{ _errViolated = true; return; }} _errCalled = true; try {{ _errBytes = _nv.checkedWasmSlice(this.wasm.memory, ptr, len); }} catch {{ _errViolated = true; }} }});");
        }
        writeln!(out, "        _st = this.wasm.{c_fn}({}) | 0;", args.join(", "));
        writeln!(out, "      }} finally {{");
        if batch.has_replies {
            writeln!(out, "        if (_okCbId !== 0) this.sinks.removeSyncSink(_okCbId);");
        }
        if batch.uses_err_sink() {
            writeln!(out, "        if (_errCbId !== 0) this.sinks.removeSyncSink(_errCbId);");
        }
        writeln!(out, "      }}");
    } else {
        writeln!(out, "      const _st = this.wasm.{c_fn}({}) | 0;", args.join(", "));
    }
    // Patch F.3: re-acquire DataView AFTER the WASM call in case `memory.grow()` detached prior views.
    writeln!(
        out,
        "      const _failedOp = new DataView(this.wasm.memory.buffer, _basePtr, 4).getUint32(0, true);"
    );
    if batch.has_replies {
        writeln!(out, "      if (_okViolated) throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'batch reply sink violation');");
    }
    if batch.uses_err_sink() {
        writeln!(out, "      if (_errViolated) throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'batch err sink violation');");
    }
    writeln!(out, "      if (_st < 0) {{");
    if batch.has_replies {
        writeln!(out, "        if (_okCalled) throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'on_ok called on batch error');");
    }
    writeln!(
        out,
        "        const _opIdx = _failedOp === _nv.NV_DIRECT_BATCH_NO_OP_INDEX ? null : _failedOp;"
    );
    writeln!(out, "        if (_opIdx !== null && _opIdx >= batch.opCount) {{");
    writeln!(out, "          throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'out-of-range failedOp from peer');");
    writeln!(out, "        }}");
    if batch.uses_err_sink() {
        writeln!(out, "        let _detail = `direct batch failed (${{_st}})`;");
        writeln!(out, "        if (_errCalled) {{");
        writeln!(out, "          try {{ _detail = _nv.decodeUtf8Strict(_errBytes); }} catch {{ throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'invalid UTF-8 in batch error'); }}");
        writeln!(out, "        }}");
        writeln!(out, "        throw new _nv.BatchError(_st, _opIdx, _detail);");
    } else {
        writeln!(out, "        throw new _nv.BatchError(_st, _opIdx, `direct batch failed (${{_st}})`);");
    }
    writeln!(out, "      }}");
    if batch.uses_err_sink() {
        writeln!(out, "      if (_errCalled) throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'on_err called on batch ok');");
    }
    writeln!(
        out,
        "      if (_st !== _nv.ModStatus.Ok) throw new _nv.BatchError(_nv.ModStatus.Codec, null, `unexpected batch status (${{_st}})`);"
    );
    if batch.has_replies {
        writeln!(out, "      if (!_okCalled) throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'Ok without batch reply sink call');");
        writeln!(out, "      return _nv.BatchReplyTable.parse(_okBytes, batch.batchGen, batch.expectedReplies);");
    }
    writeln!(out, "    }} finally {{");
    writeln!(out, "      this.wasm.nv_hybrid_free(_basePtr, _totalLen);");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);
}

/// Emits optional batch lifecycle hooks on `Hybrid<Pascal>Host`.
pub(crate) fn emit_ts_host_batch_interface_members(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    writeln!(out, "  beginBatch?(): void;");
    writeln!(out, "  endBatch?(committed: boolean): void;");
    if batch.has_replies {
        writeln!(out, "  executeBatch?(cmds: Uint8Array): Uint8Array;");
    } else {
        writeln!(out, "  executeBatch?(cmds: Uint8Array): void;");
    }
}

/// Emits `case _nv.NV_DIRECT_METHOD_SUBMIT_BATCH:` inside `create<Pascal>HostWireDispatcher`.
pub(crate) fn emit_ts_host_wire_batch_case(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let hash_const = mod_schema_hash_const(&m.name);
    let has_str_err = batch.uses_err_sink();

    let emit_map_err = |out: &mut CodeWriter, ind: &str, default_op: &str, call_end_false: bool, force_no_op: bool| {
        if call_end_false {
            writeln!(out, "{ind}if (impl.endBatch) {{ try {{ impl.endBatch(false); }} catch {{ /* swallow */ }} }}");
        }
        writeln!(out, "{ind}if (_err instanceof _nv.BatchError) {{");
        writeln!(out, "{ind}  const _st = _err.code < 0 ? _err.code : _nv.ModStatus.Codec;");
        let op_expr = if force_no_op {
            "_nv.NV_DIRECT_BATCH_NO_OP_INDEX".to_owned()
        } else {
            format!("_err.opIndex !== null ? _err.opIndex : {default_op}")
        };
        writeln!(out, "{ind}  const _op = {op_expr};");
        if has_str_err {
            writeln!(out, "{ind}  return _nv.encodeWireBatchError(_op, _st, _err.message);");
        } else {
            writeln!(out, "{ind}  return _nv.encodeWireBatchError(_op, _st);");
        }
        writeln!(out, "{ind}}}");
        writeln!(out, "{ind}if (_err instanceof _nv.DirectError) {{");
        writeln!(out, "{ind}  const _st = _err.code < 0 ? _err.code : _nv.ModStatus.Codec;");
        if has_str_err {
            writeln!(out, "{ind}  return _nv.encodeWireBatchError({default_op}, _st, _err.message);");
        } else {
            writeln!(out, "{ind}  return _nv.encodeWireBatchError({default_op}, _st);");
        }
        writeln!(out, "{ind}}}");
        writeln!(out, "{ind}if (_err instanceof _nv.WireCodecError) {{");
        writeln!(out, "{ind}  return _nv.encodeWireBatchError({default_op}, _nv.ModStatus.Codec);");
        writeln!(out, "{ind}}}");
        if has_str_err {
            writeln!(out, "{ind}return _nv.encodeWireBatchError({default_op}, _nv.ModStatus.ErrMessage, _err instanceof Error ? _err.message : String(_err));");
        } else {
            writeln!(out, "{ind}return _nv.encodeWireBatchError({default_op}, _nv.ModStatus.InternalError);");
        }
    };

    writeln!(out, "      case _nv.NV_DIRECT_METHOD_SUBMIT_BATCH: {{");
    // Step 1: validate batch header before custom override or beginBatch.
    writeln!(out, "        let _nvHdr: {{ opCount: number; reader: _nv.WireReader }};");
    writeln!(out, "        try {{");
    writeln!(out, "          _nvHdr = _nv.readBatchHeader(request, {hash_const});");
    writeln!(out, "        }} catch (_err) {{");
    emit_map_err(out, "          ", "_nv.NV_DIRECT_BATCH_NO_OP_INDEX", false, true);
    writeln!(out, "        }}");
    writeln!(out, "        if (_nvHdr.opCount === 0) return new Uint8Array([0]);");
    writeln!(out, "        if (impl.executeBatch) {{");
    writeln!(out, "          try {{");
    if batch.has_replies {
        writeln!(out, "            const _nvCust = impl.executeBatch(request);");
        writeln!(out, "            if (_nvCust.byteLength > _nv.NV_DIRECT_BATCH_MAX_BYTES) {{");
        writeln!(out, "              return _nv.encodeWireBatchError(_nv.NV_DIRECT_BATCH_NO_OP_INDEX, _nv.ModStatus.Codec);");
        writeln!(out, "            }}");
        writeln!(out, "            const _nvFramed = new Uint8Array(1 + _nvCust.byteLength);");
        writeln!(out, "            _nvFramed[0] = 0;");
        writeln!(out, "            _nvFramed.set(_nvCust, 1);");
        writeln!(out, "            return _nvFramed;");
    } else {
        writeln!(out, "            impl.executeBatch(request);");
        writeln!(out, "            return new Uint8Array([0]);");
    }
    writeln!(out, "          }} catch (_err) {{");
    emit_map_err(out, "            ", "_nv.NV_DIRECT_BATCH_NO_OP_INDEX", false, false);
    writeln!(out, "          }}");
    writeln!(out, "        }}");
    // Step 2: beginBatch (no endBatch if beginBatch fails; strip any opIndex per Patch D.2).
    writeln!(out, "        if (impl.beginBatch) {{");
    writeln!(out, "          try {{");
    writeln!(out, "            impl.beginBatch();");
    writeln!(out, "          }} catch (_err) {{");
    emit_map_err(out, "            ", "_nv.NV_DIRECT_BATCH_NO_OP_INDEX", false, true);
    writeln!(out, "          }}");
    writeln!(out, "        }}");
    // Step 3: decode + execute loop; rollback via endBatch(false) on any failure.
    if batch.has_replies {
        writeln!(out, "        const _nvRw = new _nv.BatchReplyWriter(0);");
    }
    writeln!(out, "        const _nvBr = _nvHdr.reader;");
    writeln!(out, "        for (let _nvIdx = 0; _nvIdx < _nvHdr.opCount; _nvIdx += 1) {{");
    writeln!(out, "          let _nvOp: number;");
    writeln!(out, "          try {{ _nvOp = _nvBr.readU16(); }} catch {{");
    writeln!(out, "            if (impl.endBatch) {{ try {{ impl.endBatch(false); }} catch {{ /* swallow */ }} }}");
    writeln!(out, "            return _nv.encodeWireBatchError(_nvIdx, _nv.ModStatus.Codec);");
    writeln!(out, "          }}");
    writeln!(out, "          switch (_nvOp) {{");
    for bm in &batch.methods {
        let mname = to_camel_case(&bm.method.name);
        writeln!(out, "            case {}: {{", bm.opcode);
        let mut locals = Vec::with_capacity(bm.method.params.len());
        if !bm.method.params.is_empty() {
            for (pidx, p) in bm.method.params.iter().enumerate() {
                let loc = format!("_bp{pidx}");
                writeln!(out, "              let {loc}!: {};", ts_type(&p.ty, imports));
                locals.push(loc);
            }
            writeln!(out, "              try {{");
            for (pidx, p) in bm.method.params.iter().enumerate() {
                emit_ts_wire_read(out, imports, "                ", "_nvBr", &locals[pidx], &p.ty, spec);
            }
            writeln!(out, "              }} catch {{");
            writeln!(out, "                if (impl.endBatch) {{ try {{ impl.endBatch(false); }} catch {{ /* swallow */ }} }}");
            writeln!(out, "                return _nv.encodeWireBatchError(_nvIdx, _nv.ModStatus.Codec);");
            writeln!(out, "              }}");
        }
        if bm.has_reply {
            writeln!(out, "              let _nvRes!: {};", ts_type(bm.ok_ty, imports));
        }
        writeln!(out, "              try {{");
        if bm.has_reply {
            writeln!(out, "                _nvRes = impl.{mname}({});", locals.join(", "));
        } else {
            writeln!(out, "                impl.{mname}({});", locals.join(", "));
        }
        writeln!(out, "              }} catch (_err) {{");
        emit_map_err(out, "                ", "_nvIdx", true, false);
        writeln!(out, "              }}");
        if bm.has_reply {
            writeln!(out, "              try {{");
            writeln!(out, "                _nvRw.writeReply({}, (_nvW) => {{", bm.opcode);
            emit_ts_wire_write(out, "                  ", "_nvW", "_nvRes", bm.ok_ty, spec);
            writeln!(out, "                }});");
            writeln!(out, "              }} catch {{");
            writeln!(out, "                if (impl.endBatch) {{ try {{ impl.endBatch(false); }} catch {{ /* swallow */ }} }}");
            writeln!(out, "                return _nv.encodeWireBatchError(_nvIdx, _nv.ModStatus.Codec);");
            writeln!(out, "              }}");
        }
        writeln!(out, "              break;");
        writeln!(out, "            }}");
    }
    writeln!(out, "            default:");
    writeln!(out, "              if (impl.endBatch) {{ try {{ impl.endBatch(false); }} catch {{ /* swallow */ }} }}");
    writeln!(out, "              return _nv.encodeWireBatchError(_nvIdx, _nv.ModStatus.Codec);");
    writeln!(out, "          }}");
    writeln!(out, "        }}");
    writeln!(out, "        try {{ _nvBr.requireEnd(); }} catch {{");
    writeln!(out, "          if (impl.endBatch) {{ try {{ impl.endBatch(false); }} catch {{ /* swallow */ }} }}");
    writeln!(out, "          return _nv.encodeWireBatchError(_nv.NV_DIRECT_BATCH_NO_OP_INDEX, _nv.ModStatus.Codec);");
    writeln!(out, "        }}");
    if batch.has_replies {
        writeln!(out, "        let _nvOut: Uint8Array;");
        writeln!(out, "        try {{ _nvOut = _nvRw.finish(); }} catch {{");
        writeln!(out, "          if (impl.endBatch) {{ try {{ impl.endBatch(false); }} catch {{ /* swallow */ }} }}");
        writeln!(out, "          return _nv.encodeWireBatchError(_nv.NV_DIRECT_BATCH_NO_OP_INDEX, _nv.ModStatus.Codec);");
        writeln!(out, "        }}");
    }
    // Step 4: endBatch(true) BEFORE delivering reply frame; strip opIndex per Patch D.2.
    writeln!(out, "        if (impl.endBatch) {{");
    writeln!(out, "          try {{");
    writeln!(out, "            impl.endBatch(true);");
    writeln!(out, "          }} catch (_err) {{");
    emit_map_err(out, "            ", "_nv.NV_DIRECT_BATCH_NO_OP_INDEX", false, true);
    writeln!(out, "          }}");
    writeln!(out, "        }}");
    if batch.has_replies {
        writeln!(out, "        return _nvOut;");
    } else {
        writeln!(out, "        return new Uint8Array([0]);");
    }
    writeln!(out, "      }}");
}

/// Emits `submitBatch(batch: <Pascal>Batch)` on `<Pascal>WireClient`.
pub(crate) fn emit_ts_wire_client_submit_batch(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    batch: &DirectBatchSpec<'_>,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let has_str_err = if batch.uses_err_sink() { "true" } else { "false" };
    let ret_ty = if batch.has_replies {
        imports.ty("BatchReplyTable");
        "BatchReplyTable"
    } else {
        "void"
    };

    writeln!(out, "  submitBatch(batch: {pascal}Batch): {ret_ty} {{");
    writeln!(out, "    const _cmds = batch.batchBytesView();");
    writeln!(out, "    if (_cmds.byteLength === 0) {{");
    if batch.has_replies {
        writeln!(out, "      return _nv.BatchReplyTable.empty(batch.batchGen);");
    } else {
        writeln!(out, "      return;");
    }
    writeln!(out, "    }}");
    writeln!(
        out,
        "    const _resp = this.transport.callSync({svc_const}, _nv.NV_DIRECT_METHOD_SUBMIT_BATCH, _cmds);"
    );
    writeln!(out, "    let _replies: Uint8Array;");
    writeln!(out, "    try {{");
    writeln!(out, "      _replies = _nv.decodeWireBatchReply(_resp, {has_str_err});");
    writeln!(out, "    }} catch (_err) {{");
    writeln!(out, "      if (_err instanceof _nv.BatchError && _err.opIndex !== null && _err.opIndex >= batch.opCount) {{");
    writeln!(out, "        throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'out-of-range failedOp from peer');");
    writeln!(out, "      }}");
    writeln!(out, "      throw _err;");
    writeln!(out, "    }}");
    if batch.has_replies {
        writeln!(out, "    return _nv.BatchReplyTable.parse(_replies, batch.batchGen, batch.expectedReplies);");
    } else {
        writeln!(out, "    if (_replies.byteLength !== 0) {{");
        writeln!(out, "      throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'unexpected reply bytes on void batch');");
        writeln!(out, "    }}");
    }
    writeln!(out, "  }}");
}
