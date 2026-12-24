//! TypeScript / WASM32 `#[batchable]` command-buffer emitter:
//! - `<Pascal>Batch` (erasable TS, 53-bit-safe `Key64`) + private static reply decoders
//! - `<Pascal>DirectWasmExports` + `<Pascal>Client.submitBatch` (Patch F.3 single linear-memory
//!   over `DirectWasmHost` scratch, safe across `memory.grow()`)

use crate::naming::{to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{mod_c_fn_name, mod_schema_hash_const};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::{ts_param_ident, ts_param_type, ts_type};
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
            .map(|p| format!("{}: {}", ts_param_ident(&p.name), ts_param_type(&p.ty, imports)))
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

/// Emits `submitBatch(batch: <Pascal>Batch)` on `_Nv<Pascal>WasmBackend` (delegated by
/// `<Pascal>Client.submitBatch`): the commands and the
/// `out_failed_op` slot live in `DirectWasmHost` scratch, replies arrive through a result frame.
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
    let uses_frame = batch.has_replies || batch.uses_err_sink();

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
    writeln!(out, "    const _h = this.host;");
    writeln!(out, "    const _m = _h.mark();");
    if uses_frame {
        writeln!(out, "    const _f = _h.enter(_nv.WasmOut.Bytes, null);");
    }
    writeln!(out, "    try {{");
    writeln!(out, "      const _failedPtr = _h.claim(4);");
    writeln!(out, "      _h.dataView().setUint32(_failedPtr, _nv.NV_DIRECT_BATCH_NO_OP_INDEX, true);");
    writeln!(out, "      const _cmdsPtr = _h.bytes(_cmds);");

    let mut args = Vec::new();
    if !m.stateless {
        args.push("this.handle".to_owned());
    }
    args.push("_cmdsPtr".to_owned());
    args.push("_cmds.byteLength".to_owned());
    args.push("_failedPtr".to_owned());
    if batch.has_replies {
        args.push("_nv.okSink(_f)".to_owned());
    }
    if batch.uses_err_sink() {
        args.push("_nv.errSink(_f)".to_owned());
    }
    writeln!(out, "      const _st = this.wasm.{c_fn}({}) | 0;", args.join(", "));
    writeln!(out, "      const _failedOp = _h.dataView().getUint32(_failedPtr, true);");
    if uses_frame {
        writeln!(out, "      if (_h.faulted(_f)) throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'batch sink violation');");
    }
    writeln!(out, "      if (_st < 0) {{");
    if batch.has_replies {
        writeln!(out, "        if (_h.okCalled(_f)) throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'on_ok called on batch error');");
    }
    writeln!(
        out,
        "        const _opIdx = _failedOp === _nv.NV_DIRECT_BATCH_NO_OP_INDEX ? null : _failedOp;"
    );
    writeln!(out, "        if (_opIdx !== null && _opIdx >= batch.opCount) {{");
    writeln!(out, "          throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'out-of-range failedOp from peer');");
    writeln!(out, "        }}");
    if batch.uses_err_sink() {
        writeln!(out, "        throw new _nv.BatchError(_st, _opIdx, _h.errText(_f) ?? `direct batch failed (${{_st}})`);");
    } else {
        writeln!(out, "        throw new _nv.BatchError(_st, _opIdx, `direct batch failed (${{_st}})`);");
    }
    writeln!(out, "      }}");
    if batch.uses_err_sink() {
        writeln!(out, "      if (_h.errCalled(_f)) throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'on_err called on batch ok');");
    }
    writeln!(
        out,
        "      if (_st !== _nv.ModStatus.Ok) throw new _nv.BatchError(_nv.ModStatus.Codec, null, `unexpected batch status (${{_st}})`);"
    );
    if batch.has_replies {
        writeln!(out, "      if (!_h.okCalled(_f)) throw new _nv.BatchError(_nv.ModStatus.Codec, null, 'Ok without batch reply sink call');");
        writeln!(out, "      return _nv.BatchReplyTable.parse(_h.ok(_f) as Uint8Array, batch.batchGen, batch.expectedReplies);");
    }
    writeln!(out, "    }} finally {{");
    if uses_frame {
        writeln!(out, "      _h.leave(_f);");
    }
    writeln!(out, "      _h.release(_m);");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);
}
