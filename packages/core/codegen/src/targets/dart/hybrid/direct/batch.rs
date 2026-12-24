//! Dart (`dart:ffi`) `#[batchable]` command-buffer emitter:
//! - `<Pascal>Batch` + library-private zero-closure reply decoder tear-offs
//! - `<Pascal>DirectClient.submitBatch` (`impl = "rust"`, Patch F.4 sized `HybridArena` + hoisted `DirectBytesSink`)
//! - `Hybrid<Pascal>Host` default `beginBatch` / `endBatch` / `executeBatch` (strict 4-step Patch D.2)
//! - `<Pascal>HostRegistration` `NativeCallable.isolateLocal` `_thunkSubmitBatch` with alignment, `_closed`,
//!   and zero-copy `asTypedList` handling.

use crate::naming::{dart_ident, to_camel_case, to_pascal_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::mod_c_fn_name;
use crate::writer::CodeWriter;

use super::codec::{emit_dart_wire_read, emit_dart_wire_write};
use super::super::type_helpers::{
    dart_key64_const, dart_param_type, dart_type, emit_dart_bytes_param_doc,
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

/// Emits `typedef _<Pascal>HostSubmitBatchNative` for `impl = "host"` modules.
pub(crate) fn emit_dart_host_submit_batch_typedef(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let pascal = to_pascal_case(&batch.module.name);
    let mut bparams = vec![
        "ffi.Pointer<ffi.Void>".to_owned(),
        "NvSurfaceToken".to_owned(),
        "ffi.Pointer<ffi.Uint8>".to_owned(),
        "ffi.Size".to_owned(),
        "ffi.Pointer<ffi.Uint32>".to_owned(),
    ];
    if batch.has_replies {
        bparams.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
        bparams.push("ffi.Pointer<ffi.Void>".to_owned());
    }
    if batch.uses_err_sink() {
        bparams.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>>".to_owned());
        bparams.push("ffi.Pointer<ffi.Void>".to_owned());
    }
    writeln!(
        out,
        "typedef _{pascal}HostSubmitBatchNative = ffi.Int32 Function({});",
        bparams.join(", ")
    );
}

/// Emits default `beginBatch` / `endBatch` / `executeBatch` methods on `Hybrid<Pascal>Host`.
pub(crate) fn emit_dart_host_batch_methods(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&batch.module.name);
    let ret_ty = if batch.has_replies { "Uint8List" } else { "void" };

    writeln!(out, "  void beginBatch() {{}}");
    writeln!(out, "  void endBatch(bool committed) {{}}");
    writeln!(out, "  {ret_ty} executeBatch(NvSurfaceToken surface, Uint8List cmds) {{");
    // Step 1: validate header before beginBatch.
    writeln!(out, "    final _hdr = readBatchHeader(cmds, {pascal}HostRegistration.schemaHash);");
    if batch.has_replies {
        writeln!(out, "    if (_hdr.opCount == 0) return Uint8List(0);");
    } else {
        writeln!(out, "    if (_hdr.opCount == 0) return;");
    }
    // Step 2: beginBatch (failure does NOT invoke endBatch; strip any opIndex per Patch D.2).
    let plain_status = if batch.uses_err_sink() { "ModStatus.errMessage.code" } else { "ModStatus.internalError.code" };
    writeln!(out, "    try {{");
    writeln!(out, "      beginBatch();");
    writeln!(out, "    }} on BatchException catch (e) {{");
    writeln!(out, "      throw BatchException(e.statusCode < 0 ? e.statusCode : ModStatus.codec.code, null, e.message);");
    writeln!(out, "    }} on DirectException catch (e) {{");
    writeln!(out, "      throw BatchException(e.statusCode < 0 ? e.statusCode : ModStatus.codec.code, null, e.message);");
    writeln!(out, "    }} on Object catch (e) {{");
    writeln!(out, "      throw BatchException({plain_status}, null, '$e');");
    writeln!(out, "    }}");
    // Step 3: decode + execute loop; rollback on any failure.
    writeln!(out, "    final _r = _hdr.reader;");
    if batch.has_replies {
        writeln!(out, "    final _rw = BatchReplyWriter();");
    }
    writeln!(out, "    var _committed = false;");
    writeln!(out, "    try {{");
    writeln!(out, "      for (var _i = 0; _i < _hdr.opCount; _i++) {{");
    writeln!(out, "        final int _opcode;");
    writeln!(out, "        try {{");
    writeln!(out, "          _opcode = _r.readU16();");
    writeln!(out, "        }} on Object {{");
    writeln!(out, "          throw BatchException(ModStatus.codec.code, _i, 'truncated batch opcode');");
    writeln!(out, "        }}");
    writeln!(out, "        switch (_opcode) {{");
    for bm in &batch.methods {
        let mname = dart_ident(&to_camel_case(&bm.method.name));
        writeln!(out, "          case {}:", bm.opcode);
        let mut locals = Vec::with_capacity(bm.method.params.len());
        if !bm.method.params.is_empty() {
            for (pidx, p) in bm.method.params.iter().enumerate() {
                let loc = format!("_bp{pidx}");
                writeln!(out, "            late final {} {loc};", dart_type(&p.ty));
                locals.push(loc);
            }
            writeln!(out, "            try {{");
            for (pidx, p) in bm.method.params.iter().enumerate() {
                emit_dart_wire_read(out, "              ", "_r", &locals[pidx], &p.ty, spec);
            }
            writeln!(out, "            }} on Object {{");
            writeln!(out, "              throw BatchException(ModStatus.codec.code, _i, 'malformed batch params');");
            writeln!(out, "            }}");
        }
        if bm.has_reply {
            writeln!(out, "            late final {} _res;", dart_type(bm.ok_ty));
        }
        writeln!(out, "            try {{");
        let args = std::iter::once("surface").chain(locals.iter().map(String::as_str)).collect::<Vec<_>>().join(", ");
        if bm.has_reply {
            writeln!(out, "              _res = {mname}({args});");
        } else {
            writeln!(out, "              {mname}({args});");
        }
        writeln!(out, "            }} on BatchException catch (e) {{");
        writeln!(out, "              throw BatchException(e.statusCode < 0 ? e.statusCode : ModStatus.codec.code, e.opIndex ?? _i, e.message);");
        writeln!(out, "            }} on DirectException catch (e) {{");
        writeln!(out, "              throw BatchException(e.statusCode < 0 ? e.statusCode : ModStatus.codec.code, _i, e.message);");
        writeln!(out, "            }} on WireCodecException catch (e) {{");
        writeln!(out, "              throw BatchException(ModStatus.codec.code, _i, e.message);");
        writeln!(out, "            }} on ArgumentError catch (e) {{");
        writeln!(out, "              throw BatchException(ModStatus.invalidArg.code, _i, '$e');");
        writeln!(out, "            }} on Object catch (e) {{");
        writeln!(out, "              throw BatchException({plain_status}, _i, '$e');");
        writeln!(out, "            }}");
        if bm.has_reply {
            writeln!(out, "            try {{");
            writeln!(out, "              _rw.writeReply({}, (_w) {{", bm.opcode);
            emit_dart_wire_write(out, "                ", "_w", "_res", bm.ok_ty, spec);
            writeln!(out, "              }});");
            writeln!(out, "            }} on Object {{");
            writeln!(out, "              throw BatchException(ModStatus.codec.code, _i, 'batch reply encode overflow');");
            writeln!(out, "            }}");
        }
    }
    writeln!(out, "          default:");
    writeln!(out, "            throw BatchException(ModStatus.codec.code, _i, 'unknown batch opcode: $_opcode');");
    writeln!(out, "        }}");
    writeln!(out, "      }}");
    writeln!(out, "      try {{");
    writeln!(out, "        _r.requireEnd();");
    writeln!(out, "      }} on Object {{");
    writeln!(out, "        throw BatchException(ModStatus.codec.code, null, 'trailing bytes in batch');");
    writeln!(out, "      }}");
    if batch.has_replies {
        writeln!(out, "      final _out = _rw.finish();");
    }
    // Step 4: endBatch(true) BEFORE returning replies; failure skips endBatch(false) and strips opIndex.
    writeln!(out, "      _committed = true;");
    writeln!(out, "      try {{");
    writeln!(out, "        endBatch(true);");
    writeln!(out, "      }} on BatchException catch (e) {{");
    writeln!(out, "        throw BatchException(e.statusCode < 0 ? e.statusCode : ModStatus.codec.code, null, e.message);");
    writeln!(out, "      }} on DirectException catch (e) {{");
    writeln!(out, "        throw BatchException(e.statusCode < 0 ? e.statusCode : ModStatus.codec.code, null, e.message);");
    writeln!(out, "      }} on Object catch (e) {{");
    writeln!(out, "        throw BatchException({plain_status}, null, '$e');");
    writeln!(out, "      }}");
    if batch.has_replies {
        writeln!(out, "      return _out;");
    }
    writeln!(out, "    }} on Object {{");
    writeln!(out, "      if (!_committed) {{");
    writeln!(out, "        try {{ endBatch(false); }} on Object catch (_) {{}}");
    writeln!(out, "      }}");
    writeln!(out, "      rethrow;");
    writeln!(out, "    }}");
    writeln!(out, "  }}");
}

/// Emits `_thunkSubmitBatch` inside `<Pascal>HostRegistration`.
pub(crate) fn emit_dart_host_submit_batch_thunk(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let mut params = vec![
        "ffi.Pointer<ffi.Void> _ctx".to_owned(),
        "NvSurfaceToken _surf".to_owned(),
        "ffi.Pointer<ffi.Uint8> _cmdsPtr".to_owned(),
        "int _cmdsLen".to_owned(),
        "ffi.Pointer<ffi.Uint32> _outFailedOp".to_owned(),
    ];
    if batch.has_replies {
        params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>> _onOk".to_owned());
        params.push("ffi.Pointer<ffi.Void> _okCtx".to_owned());
    }
    if batch.uses_err_sink() {
        params.push("ffi.Pointer<ffi.NativeFunction<NvBytesSinkNative>> _onErr".to_owned());
        params.push("ffi.Pointer<ffi.Void> _errCtx".to_owned());
    }

    writeln!(out, "  int _thunkSubmitBatch({}) {{", params.join(", "));
    writeln!(out, "    if (_outFailedOp != ffi.nullptr && (_outFailedOp.address & 3) != 0) return ModStatus.invalidArg.code;");
    writeln!(out, "    void _setFailed(int idx) {{ if (_outFailedOp != ffi.nullptr) _outFailedOp.value = idx; }}");
    if batch.uses_err_sink() {
        writeln!(out, "    void _emitErr(String m) {{");
        writeln!(out, "      if (_onErr == ffi.nullptr) return;");
        writeln!(out, "      if (m.isEmpty) {{ _onErr.asFunction<NvBytesSinkDart>()(_errCtx, ffi.nullptr, 0); return; }}");
        writeln!(out, "      try {{ HybridArena.using<void>((_a) {{ final _s = _a.strSlice(m); _onErr.asFunction<NvBytesSinkDart>()(_errCtx, _s.ptr, _s.len); }}); }} on Object catch (_) {{}}");
        writeln!(out, "    }}");
    }
    // Patch D.1: never write _outFailedOp before reading _cmdsPtr (may alias input buffer).
    writeln!(out, "    if (_closed || _ctx == ffi.nullptr) {{ _setFailed(nvDirectBatchNoOpIndex); return ModStatus.nullHandle.code; }}");
    if batch.has_replies {
        writeln!(out, "    if (_onOk == ffi.nullptr) {{ _setFailed(nvDirectBatchNoOpIndex); return ModStatus.invalidArg.code; }}");
    }
    writeln!(out, "    if (_cmdsLen != 0 && _cmdsPtr == ffi.nullptr) {{ _setFailed(nvDirectBatchNoOpIndex); return ModStatus.invalidArg.code; }}");
    writeln!(out, "    if (_cmdsLen < 0 || _cmdsLen > nvDirectBatchMaxBytes) {{ _setFailed(nvDirectBatchNoOpIndex); return ModStatus.codec.code; }}");
    writeln!(out, "    try {{");
    // Zero-copy view into native command buffer for the synchronous duration of this thunk.
    writeln!(out, "      final _cmds = _cmdsLen == 0 ? Uint8List(0) : _cmdsPtr.asTypedList(_cmdsLen);");
    writeln!(out, "      final _hdr = readBatchHeader(_cmds, schemaHash);");
    writeln!(out, "      if (_hdr.opCount == 0) {{");
    if batch.has_replies {
        writeln!(out, "        _onOk.asFunction<NvBytesSinkDart>()(_okCtx, ffi.nullptr, 0);");
    }
    writeln!(out, "        _setFailed(nvDirectBatchNoOpIndex);");
    writeln!(out, "        return ModStatus.ok.code;");
    writeln!(out, "      }}");
    if batch.has_replies {
        writeln!(out, "      final _replies = _impl.executeBatch(_surf, _cmds);");
        writeln!(out, "      if (_replies.length > nvDirectBatchMaxBytes) {{ _setFailed(nvDirectBatchNoOpIndex); return ModStatus.codec.code; }}");
        writeln!(out, "      if (_replies.isEmpty) {{");
        writeln!(out, "        _onOk.asFunction<NvBytesSinkDart>()(_okCtx, ffi.nullptr, 0);");
        writeln!(out, "      }} else {{");
        writeln!(out, "        final _chunk = _replies.length + 32 > 256 ? _replies.length + 32 : 256;");
        writeln!(out, "        HybridArena.using<void>((_a) {{");
        writeln!(out, "          final _buf = _a.allocBytes(_replies.length, align: 1);");
        writeln!(out, "          _buf.asTypedList(_replies.length).setAll(0, _replies);");
        writeln!(out, "          _onOk.asFunction<NvBytesSinkDart>()(_okCtx, _buf, _replies.length);");
        writeln!(out, "        }}, initialChunkBytes: _chunk);");
        writeln!(out, "      }}");
    } else {
        writeln!(out, "      _impl.executeBatch(_surf, _cmds);");
    }
    writeln!(out, "      _setFailed(nvDirectBatchNoOpIndex);");
    writeln!(out, "      return ModStatus.ok.code;");
    writeln!(out, "    }} on BatchException catch (e) {{");
    writeln!(out, "      _setFailed(e.opIndex ?? nvDirectBatchNoOpIndex);");
    if batch.uses_err_sink() {
        writeln!(out, "      _emitErr(e.message);");
    }
    writeln!(out, "      return e.statusCode < 0 ? e.statusCode : ModStatus.codec.code;");
    writeln!(out, "    }} on DirectException catch (e) {{");
    writeln!(out, "      _setFailed(nvDirectBatchNoOpIndex);");
    if batch.uses_err_sink() {
        writeln!(out, "      _emitErr(e.message);");
    }
    writeln!(out, "      return e.statusCode < 0 ? e.statusCode : ModStatus.codec.code;");
    writeln!(out, "    }} on WireCodecException catch (_) {{");
    writeln!(out, "      _setFailed(nvDirectBatchNoOpIndex);");
    writeln!(out, "      return ModStatus.codec.code;");
    writeln!(out, "    }} on ArgumentError catch (_) {{");
    writeln!(out, "      _setFailed(nvDirectBatchNoOpIndex);");
    writeln!(out, "      return ModStatus.invalidArg.code;");
    if batch.uses_err_sink() {
        writeln!(out, "    }} on Object catch (e) {{");
        writeln!(out, "      _setFailed(nvDirectBatchNoOpIndex);");
        writeln!(out, "      _emitErr('$e');");
        writeln!(out, "      return ModStatus.errMessage.code;");
        writeln!(out, "    }}");
    } else {
        writeln!(out, "    }} on Object {{");
        writeln!(out, "      _setFailed(nvDirectBatchNoOpIndex);");
        writeln!(out, "      return ModStatus.internalError.code;");
        writeln!(out, "    }}");
    }
    writeln!(out, "  }}");
}
