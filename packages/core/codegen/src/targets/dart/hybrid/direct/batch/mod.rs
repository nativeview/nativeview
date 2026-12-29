//! Dart (`dart:ffi`) `#[batchable]` command-buffer emitter:
//! - `<Pascal>Batch` + library-private zero-closure reply decoder tear-offs
//! - `<Pascal>DirectClient.submitBatch` (`impl = "rust"`, Patch F.4 sized `HybridArena` + hoisted `DirectBytesSink`)
//! - `Hybrid<Pascal>Host` default `beginBatch` / `endBatch` / `executeBatch` (strict 4-step Patch D.2)
//! - `<Pascal>HostRegistration` `NativeCallable.isolateLocal` `_thunkSubmitBatch` with alignment, `_closed`,
//!   and zero-copy `asTypedList` handling.

mod host;

use crate::naming::{dart_ident, to_camel_case, to_pascal_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::mod_c_fn_name;
use crate::writer::CodeWriter;

use super::super::type_helpers::{
    dart_key64_const, dart_param_type, dart_type, emit_dart_bytes_param_doc,
};
use super::codec::{emit_dart_wire_read, emit_dart_wire_write};
pub(crate) use host::{
    emit_dart_host_batch_methods, emit_dart_host_submit_batch_thunk,
    emit_dart_host_submit_batch_typedef,
};

/// Emits `<Pascal>Batch` command-buffer builder and library-private reply decoder tear-offs.
pub(crate) fn emit_dart_batch_builder(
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
            let ok_ty = dart_type(bm.ok_ty);
            writeln!(out, "{ok_ty} _nvDec{pascal}{mp}(WireReader _r) {{");
            writeln!(out, "  late final {ok_ty} _val;");
            emit_dart_wire_read(out, "  ", "_r", "_val", bm.ok_ty, spec);
            writeln!(out, "  return _val;");
            writeln!(out, "}}");
        }
        writeln!(out);
    }

    writeln!(out, "final class {pascal}Batch {{");
    writeln!(
        out,
        "  static const Key64 schemaHash = {};",
        dart_key64_const(m.schema_hash(spec))
    );
    writeln!(out, "  final WireWriter _writer;");
    writeln!(out, "  int _opCount = 0;");
    writeln!(out, "  int _expectedReplies = 0;");
    writeln!(out, "  int _batchGen = 0;");
    writeln!(out, "  int _encodeErr = 0;");
    writeln!(out);
    writeln!(out, "  {pascal}Batch({{int capacity = 256}}) : _writer = WireWriter(capacity) {{");
    writeln!(out, "    resetBatch();");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  void resetBatch() {{");
    writeln!(out, "    _writer.clear();");
    writeln!(out, "    _opCount = 0;");
    writeln!(out, "    _expectedReplies = 0;");
    writeln!(out, "    _batchGen = nextBatchGen();");
    writeln!(out, "    _encodeErr = 0;");
    writeln!(out, "    writeBatchHeader(_writer, 0, schemaHash);");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  int get opCount => _opCount;");
    writeln!(out, "  int get expectedReplies => _expectedReplies;");
    writeln!(out, "  bool get isBatchEmpty => _opCount == 0 && _encodeErr == 0;");
    writeln!(out, "  int get batchGen => _batchGen;");
    writeln!(out);
    writeln!(out, "  Uint8List batchBytes() {{");
    writeln!(out, "    if (_encodeErr != 0) throw BatchException(ModStatus.codec.code, null, 'batch encode error');");
    writeln!(out, "    if (_opCount == 0) return Uint8List(0);");
    writeln!(out, "    return _writer.toBytes();");
    writeln!(out, "  }}");
    writeln!(out);
    writeln!(out, "  /// Zero-copy view into the batch buffer; valid until the next mutation or [resetBatch].");
    writeln!(out, "  Uint8List batchBytesView() {{");
    writeln!(out, "    if (_encodeErr != 0) throw BatchException(ModStatus.codec.code, null, 'batch encode error');");
    writeln!(out, "    if (_opCount == 0) return Uint8List(0);");
    writeln!(out, "    return _writer.asView();");
    writeln!(out, "  }}");

    for bm in &batch.methods {
        let mname = dart_ident(&to_camel_case(&bm.method.name));
        let mp = to_pascal_case(&bm.method.name);
        let params: Vec<String> = bm
            .method
            .params
            .iter()
            .map(|p| format!("{} {}", dart_param_type(&p.ty), dart_ident(&p.name)))
            .collect();
        writeln!(out);
        emit_dart_bytes_param_doc(out, "  ", &bm.method.params);
        if bm.has_reply {
            let ok_ty = dart_type(bm.ok_ty);
            writeln!(
                out,
                "  BatchReplyToken<{ok_ty}> {mname}({}) {{",
                params.join(", ")
            );
            writeln!(out, "    final _ridx = _expectedReplies;");
            writeln!(out, "    if (_encodeErr == 0) {{");
            writeln!(out, "      if (_opCount >= nvDirectBatchMaxOps) {{");
            writeln!(out, "        _encodeErr = ModStatus.codec.code;");
            writeln!(out, "      }} else {{");
            writeln!(out, "        try {{");
            writeln!(out, "          _writer.putU16({});", bm.opcode);
            for p in &bm.method.params {
                emit_dart_wire_write(
                    out,
                    "          ",
                    "_writer",
                    &dart_ident(&p.name),
                    &p.ty,
                    spec,
                );
            }
            writeln!(out, "          if (_writer.length > nvDirectBatchMaxBytes) {{");
            writeln!(out, "            _encodeErr = ModStatus.codec.code;");
            writeln!(out, "          }} else {{");
            writeln!(out, "            _opCount++;");
            writeln!(out, "            _expectedReplies++;");
            writeln!(out, "            _writer.patchU32(4, _opCount);");
            writeln!(out, "          }}");
            writeln!(out, "        }} on Object {{");
            writeln!(out, "          _encodeErr = ModStatus.codec.code;");
            writeln!(out, "        }}");
            writeln!(out, "      }}");
            writeln!(out, "    }}");
            writeln!(
                out,
                "    return BatchReplyToken<{ok_ty}>(_ridx, _batchGen, {}, _nvDec{pascal}{mp});",
                bm.opcode
            );
            writeln!(out, "  }}");
        } else {
            writeln!(out, "  {pascal}Batch {mname}({}) {{", params.join(", "));
            writeln!(out, "    if (_encodeErr == 0) {{");
            writeln!(out, "      if (_opCount >= nvDirectBatchMaxOps) {{");
            writeln!(out, "        _encodeErr = ModStatus.codec.code;");
            writeln!(out, "      }} else {{");
            writeln!(out, "        try {{");
            writeln!(out, "          _writer.putU16({});", bm.opcode);
            for p in &bm.method.params {
                emit_dart_wire_write(
                    out,
                    "          ",
                    "_writer",
                    &dart_ident(&p.name),
                    &p.ty,
                    spec,
                );
            }
            writeln!(out, "          if (_writer.length > nvDirectBatchMaxBytes) {{");
            writeln!(out, "            _encodeErr = ModStatus.codec.code;");
            writeln!(out, "          }} else {{");
            writeln!(out, "            _opCount++;");
            writeln!(out, "            _writer.patchU32(4, _opCount);");
            writeln!(out, "          }}");
            writeln!(out, "        }} on Object {{");
            writeln!(out, "          _encodeErr = ModStatus.codec.code;");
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

/// Emits client-side `submit_batch` FFI typedefs for `impl = "rust"` modules.
pub(crate) fn emit_dart_client_submit_batch_typedefs(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let mut native_params = Vec::new();
    let mut dart_params = Vec::new();
    if !m.stateless {
        native_params.push("ffi.Pointer<ffi.Void>".to_owned());
        dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
    }
    native_params.push("ffi.Pointer<ffi.Uint8>".to_owned());
    native_params.push("ffi.Size".to_owned());
    native_params.push("ffi.Pointer<ffi.Uint32>".to_owned());
    dart_params.push("ffi.Pointer<ffi.Uint8>".to_owned());
    dart_params.push("int".to_owned());
    dart_params.push("ffi.Pointer<ffi.Uint32>".to_owned());
    if batch.has_replies {
        native_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
        native_params.push("ffi.Pointer<ffi.Void>".to_owned());
        dart_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
        dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
    }
    if batch.uses_err_sink() {
        native_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
        native_params.push("ffi.Pointer<ffi.Void>".to_owned());
        dart_params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
        dart_params.push("ffi.Pointer<ffi.Void>".to_owned());
    }
    writeln!(
        out,
        "typedef _{pascal}SubmitBatchNative = ffi.Int32 Function({});",
        native_params.join(", ")
    );
    writeln!(
        out,
        "typedef _{pascal}SubmitBatchDart = int Function({});",
        dart_params.join(", ")
    );
}

/// Emits `submitBatch(<Pascal>Batch batch)` on `<Pascal>DirectClient` (`impl = "rust"`).
pub(crate) fn emit_dart_client_submit_batch_method(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let ret_ty = if batch.has_replies {
        "BatchReplyTable"
    } else {
        "void"
    };

    writeln!(out, "  {ret_ty} submitBatch({pascal}Batch batch) {{");
    if !m.stateless {
        writeln!(
            out,
            "    if (_handle == ffi.nullptr) throw BatchException(ModStatus.nullHandle.code, null, 'client disposed');"
        );
    }
    writeln!(out, "    final _cmds = batch.batchBytesView();");
    writeln!(out, "    if (_cmds.isEmpty) {{");
    if batch.has_replies {
        writeln!(out, "      return BatchReplyTable.empty(batch.batchGen);");
    } else {
        writeln!(out, "      return;");
    }
    writeln!(out, "    }}");
    // Patch F.4: size arena chunk to fit `_cmds` + `out_failed_op` in a single slab.
    writeln!(out, "    final _chunk = _cmds.length + 32 > 256 ? _cmds.length + 32 : 256;");
    let arena_prefix = if batch.has_replies {
        "    return HybridArena.using<BatchReplyTable>((_arena) {"
    } else {
        "    HybridArena.using<void>((_arena) {"
    };
    writeln!(out, "{arena_prefix}");
    writeln!(out, "      final _cmdsBuf = _arena.allocBytes(_cmds.length, align: 1);");
    writeln!(out, "      _cmdsBuf.asTypedList(_cmds.length).setAll(0, _cmds);");
    writeln!(out, "      final _outFailed = _arena.allocBytes(4, align: 4).cast<ffi.Uint32>();");
    writeln!(out, "      _outFailed.value = nvDirectBatchNoOpIndex;");

    let mut args = Vec::new();
    if !m.stateless {
        args.push("_handle".to_owned());
    }
    args.push("_cmdsBuf".to_owned());
    args.push("_cmds.length".to_owned());
    args.push("_outFailed".to_owned());

    let has_sinks = batch.has_replies || batch.uses_err_sink();
    if batch.has_replies {
        writeln!(out, "      DirectBytesSink? _okSinkRef;");
        args.push("_okSink.nativeFunction".to_owned());
        args.push("_okSink.context".to_owned());
    }
    if batch.uses_err_sink() {
        writeln!(out, "      DirectBytesSink? _errSinkRef;");
        args.push("_errSink.nativeFunction".to_owned());
        args.push("_errSink.context".to_owned());
    }
    let inner = if has_sinks {
        writeln!(out, "      try {{");
        if batch.has_replies {
            writeln!(out, "        final _okSink = _okSinkRef = DirectBytesSink();");
        }
        if batch.uses_err_sink() {
            writeln!(out, "        final _errSink = _errSinkRef = DirectBytesSink();");
        }
        "        "
    } else {
        "      "
    };
    writeln!(out, "{inner}final _st = _nvSubmitBatch({});", args.join(", "));
    if batch.has_replies {
        writeln!(out, "{inner}if (_okSink.violated) throw BatchException(ModStatus.codec.code, null, 'batch reply sink violation');");
    }
    if batch.uses_err_sink() {
        writeln!(out, "{inner}if (_errSink.violated) throw BatchException(ModStatus.codec.code, null, 'batch err sink violation');");
    }
    writeln!(out, "{inner}if (_st < 0) {{");
    if batch.has_replies {
        writeln!(out, "{inner}  if (_okSink.called) throw BatchException(ModStatus.codec.code, null, 'on_ok called on batch error');");
    }
    writeln!(out, "{inner}  final _rawFailed = _outFailed.value;");
    writeln!(out, "{inner}  final int? _opIdx = _rawFailed == nvDirectBatchNoOpIndex ? null : _rawFailed;");
    writeln!(out, "{inner}  if (_opIdx != null && _opIdx >= batch.opCount) {{");
    writeln!(out, "{inner}    throw BatchException(ModStatus.codec.code, null, 'out-of-range failedOp from peer');");
    writeln!(out, "{inner}  }}");
    if batch.uses_err_sink() {
        writeln!(out, "{inner}  var _msg = 'direct batch failed ($_st)';");
        writeln!(out, "{inner}  if (_errSink.called) {{");
        writeln!(out, "{inner}    try {{ _msg = _errSink.takeString(); }} on Object {{ throw BatchException(ModStatus.codec.code, null, 'invalid UTF-8 in batch error'); }}");
        writeln!(out, "{inner}  }}");
        writeln!(out, "{inner}  throw BatchException(_st, _opIdx, _msg);");
    } else {
        writeln!(out, "{inner}  throw BatchException(_st, _opIdx, 'direct batch failed ($_st)');");
    }
    writeln!(out, "{inner}}}");
    if batch.uses_err_sink() {
        writeln!(out, "{inner}if (_errSink.called) throw BatchException(ModStatus.codec.code, null, 'on_err called on batch ok');");
    }
    writeln!(
        out,
        "{inner}if (_st != ModStatus.ok.code) throw BatchException(ModStatus.codec.code, null, 'unexpected batch status ($_st)');"
    );
    if batch.has_replies {
        writeln!(out, "{inner}if (!_okSink.called) throw BatchException(ModStatus.codec.code, null, 'Ok without batch reply sink call');");
        writeln!(out, "{inner}return BatchReplyTable.parse(_okSink.bytes, batch.batchGen, batch.expectedReplies);");
    }
    if has_sinks {
        writeln!(out, "      }} finally {{");
        if batch.has_replies {
            writeln!(out, "        _okSinkRef?.close();");
        }
        if batch.uses_err_sink() {
            writeln!(out, "        _errSinkRef?.close();");
        }
        writeln!(out, "      }}");
    }
    writeln!(out, "    }}, initialChunkBytes: _chunk);");
    writeln!(out, "  }}");
    writeln!(out);
}

/// Emits the C symbol name lookup line for `submit_batch` inside `<Pascal>DirectClient.resolve`.
pub(crate) fn emit_dart_client_submit_batch_lookup(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let sym = mod_c_fn_name(&m.name, "submit_batch");
    writeln!(
        out,
        "    final _submitBatch = library.lookupFunction<_{pascal}SubmitBatchNative, _{pascal}SubmitBatchDart>('{sym}');"
    );
}
