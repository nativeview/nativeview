//! Host-side Dart (`dart:ffi`) `#[batchable]` emitters (`impl = "host"`):
//! typedef, default `beginBatch` / `endBatch` / `executeBatch` methods, and
//! `_thunkSubmitBatch`.

use crate::naming::{dart_ident, to_camel_case, to_pascal_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::writer::CodeWriter;

use super::super::super::type_helpers::dart_type;
use super::super::codec::{emit_dart_wire_read, emit_dart_wire_write};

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
