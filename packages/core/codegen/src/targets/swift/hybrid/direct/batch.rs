//! Swift 6 `#[batchable]` command-buffer emitter:
//! - `<Pascal>Batch` (`Sendable`) + private zero-alloc static reply decoders
//! - `<Pascal>DirectClient.submitBatch` (`impl = "rust"`)
//! - `Hybrid<Pascal>Host` default `beginBatch` / `endBatch` / `executeBatch` (strict 4-step Patch D.2)
//! - `<Pascal>HostRegistration` `@convention(c)` `submit_batch` thunk + `wireToDirect` batch dispatch.

use crate::naming::{swift_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::mod_c_fn_name;
use crate::writer::CodeWriter;

use super::super::codec_emitter::{emit_swift_borrowing_method_open, swift_param_type, swift_type};
use super::codec::{emit_swift_wire_read, emit_swift_wire_write};
use super::super::swift_label;

/// Emits `<Pascal>Batch` command-buffer builder (usable for both `impl = "rust"` and `impl = "host"`).
pub(crate) fn emit_swift_batch_builder(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);

    if batch.has_replies {
        for bm in &batch.methods {
            if !bm.has_reply {
                continue;
            }
            let mn = to_snake_case(&bm.method.name);
            let ok_ty = swift_type(bm.ok_ty);
            writeln!(
                out,
                "private func _nvDec_{snake}_{mn}(_ r: inout WireReader) throws(WireCodecError) -> {ok_ty} {{"
            );
            writeln!(out, "    let _val: {ok_ty}");
            emit_swift_wire_read(out, "    ", "r", "_val", bm.ok_ty, spec, 0);
            writeln!(out, "    return _val");
            writeln!(out, "}}");
        }
        writeln!(out);
    }

    writeln!(out, "public struct {pascal}Batch: Sendable {{");
    writeln!(out, "    public static let schemaHash: UInt64 = {pascal}DirectConstants.schemaHash");
    writeln!(out, "    private var writer: WireWriter");
    writeln!(out, "    public private(set) var opCount: UInt32 = 0");
    writeln!(out, "    public private(set) var expectedReplies: UInt32 = 0");
    writeln!(out, "    public private(set) var batchGen: UInt32 = 0");
    writeln!(out, "    private var encodeErr: Int32 = ModStatus.ok.rawValue");
    writeln!(out);
    writeln!(out, "    public init(capacity: Int = 256) {{");
    writeln!(out, "        self.writer = WireWriter(capacity: capacity)");
    writeln!(out, "        self.resetBatch()");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    public mutating func resetBatch() {{");
    writeln!(out, "        writer.clear()");
    writeln!(out, "        opCount = 0");
    writeln!(out, "        expectedReplies = 0");
    writeln!(out, "        batchGen = nextBatchGen()");
    writeln!(out, "        encodeErr = ModStatus.ok.rawValue");
    writeln!(out, "        writeBatchHeader(into: &writer, opCount: 0, schemaHash: Self.schemaHash)");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    public var isBatchEmpty: Bool {{ opCount == 0 && encodeErr == ModStatus.ok.rawValue }}");
    writeln!(out);
    writeln!(out, "    public func batchBytes() throws(BatchError) -> [UInt8] {{");
    writeln!(out, "        if encodeErr != ModStatus.ok.rawValue {{ throw .overflow(\"batch encode error\") }}");
    writeln!(out, "        if opCount == 0 {{ return [] }}");
    writeln!(out, "        return writer.bytes");
    writeln!(out, "    }}");

    for bm in &batch.methods {
        let mname = swift_ident(&to_camel_case(&bm.method.name));
        let mn_snake = to_snake_case(&bm.method.name);
        let mut params = Vec::new();
        for p in &bm.method.params {
            params.push(format!("{}: {}", swift_ident(&p.name), swift_param_type(&p.ty)));
        }
        writeln!(out);
        if bm.has_reply {
            let ok_ty = swift_type(bm.ok_ty);
            let sig = format!("mutating func {mname}({}) -> BatchReplyToken<{ok_ty}>", params.join(", "));
            emit_swift_borrowing_method_open(out, &sig, &bm.method.params, false, true);
            writeln!(out, "        let _ridx = expectedReplies");
            writeln!(out, "        if encodeErr == ModStatus.ok.rawValue {{");
            writeln!(out, "            if opCount >= nvDirectBatchMaxOps {{");
            writeln!(out, "                encodeErr = ModStatus.codec.rawValue");
            writeln!(out, "            }} else {{");
            writeln!(out, "                do {{");
            writeln!(out, "                    writer.putU16({})", bm.opcode);
            for p in &bm.method.params {
                emit_swift_wire_write(
                    out,
                    "                    ",
                    "writer",
                    &swift_ident(&p.name),
                    &p.ty,
                    spec,
                    0,
                );
            }
            writeln!(out, "                    guard writer.bytes.count <= Int(nvDirectBatchMaxBytes) else {{ throw WireCodecError.lenOverflow }}");
            writeln!(out, "                    opCount += 1");
            writeln!(out, "                    expectedReplies += 1");
            writeln!(out, "                    try writer.patchU32(at: 4, opCount)");
            writeln!(out, "                }} catch {{");
            writeln!(out, "                    encodeErr = ModStatus.codec.rawValue");
            writeln!(out, "                }}");
            writeln!(out, "            }}");
            writeln!(out, "        }}");
            writeln!(
                out,
                "        return BatchReplyToken<{ok_ty}>(replyIdx: _ridx, batchGen: batchGen, expectedOpcode: {}, decode: _nvDec_{snake}_{mn_snake})",
                bm.opcode
            );
            writeln!(out, "    }}");
        } else {
            let sig = format!("mutating func {mname}({})", params.join(", "));
            emit_swift_borrowing_method_open(out, &sig, &bm.method.params, false, true);
            writeln!(out, "        if encodeErr == ModStatus.ok.rawValue {{");
            writeln!(out, "            if opCount >= nvDirectBatchMaxOps {{");
            writeln!(out, "                encodeErr = ModStatus.codec.rawValue");
            writeln!(out, "            }} else {{");
            writeln!(out, "                do {{");
            writeln!(out, "                    writer.putU16({})", bm.opcode);
            for p in &bm.method.params {
                emit_swift_wire_write(
                    out,
                    "                    ",
                    "writer",
                    &swift_ident(&p.name),
                    &p.ty,
                    spec,
                    0,
                );
            }
            writeln!(out, "                    guard writer.bytes.count <= Int(nvDirectBatchMaxBytes) else {{ throw WireCodecError.lenOverflow }}");
            writeln!(out, "                    opCount += 1");
            writeln!(out, "                    try writer.patchU32(at: 4, opCount)");
            writeln!(out, "                }} catch {{");
            writeln!(out, "                    encodeErr = ModStatus.codec.rawValue");
            writeln!(out, "                }}");
            writeln!(out, "            }}");
            writeln!(out, "        }}");
            writeln!(out, "    }}");
        }
    }

    writeln!(out, "}}");
    writeln!(out);
}

/// Emits `submitBatch(_ batch: <Pascal>Batch)` on `<Pascal>DirectClient` (`impl = "rust"`).
pub(crate) fn emit_swift_direct_client_submit_batch(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let c_fn = mod_c_fn_name(&m.name, "submit_batch");
    let ret_part = if batch.has_replies {
        " -> BatchReplyTable"
    } else {
        ""
    };

    writeln!(out, "    public func submitBatch(_ batch: {pascal}Batch) throws(BatchError){ret_part} {{");
    if !m.stateless {
        writeln!(out, "        guard let _h = self.handle else {{ throw .protocolError(opIndex: nil, status: ModStatus.nullHandle.rawValue) }}");
    }
    writeln!(out, "        let _cmds = try batch.batchBytes()");
    if batch.has_replies {
        writeln!(out, "        if _cmds.isEmpty {{ return .empty(batchGen: batch.batchGen) }}");
    } else {
        writeln!(out, "        if _cmds.isEmpty {{ return }}");
    }
    writeln!(out, "        var _failedOp: UInt32 = nvDirectBatchNoOpIndex");
    let uses_ok = batch.has_replies;
    let uses_err = batch.uses_err_sink();
    let mut args = Vec::new();
    if !m.stateless {
        args.push("_h".to_owned());
    }
    args.push("_b.isEmpty ? nil : _b.baseAddress".to_owned());
    args.push("_b.count".to_owned());
    args.push("&_failedOp".to_owned());
    if uses_ok {
        args.push("_okCb".to_owned());
        args.push("_okCtx".to_owned());
    }
    if uses_err {
        args.push("_errCb".to_owned());
        args.push("_errCtx".to_owned());
    }
    if uses_ok && uses_err {
        writeln!(out, "        let (_rawRes, _okSink, _okBytes) = withDirectOwnedBytes {{ _okCb, _okCtx in");
        writeln!(out, "            withDirectStringBytes {{ _errCb, _errCtx in");
        writeln!(out, "                _cmds.withUnsafeBufferPointer {{ _b in {c_fn}({}) }}", args.join(", "));
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out, "        let (_st, _errSink, _errMsg, _errBadUtf8) = _rawRes");
    } else if uses_ok {
        writeln!(out, "        let (_st, _okSink, _okBytes) = withDirectOwnedBytes {{ _okCb, _okCtx in");
        writeln!(out, "            _cmds.withUnsafeBufferPointer {{ _b in {c_fn}({}) }}", args.join(", "));
        writeln!(out, "        }}");
    } else if uses_err {
        writeln!(out, "        let (_st, _errSink, _errMsg, _errBadUtf8) = withDirectStringBytes {{ _errCb, _errCtx in");
        writeln!(out, "            _cmds.withUnsafeBufferPointer {{ _b in {c_fn}({}) }}", args.join(", "));
        writeln!(out, "        }}");
    } else {
        writeln!(out, "        let _st: Int32 = _cmds.withUnsafeBufferPointer {{ _b in");
        writeln!(out, "            {c_fn}({})", args.join(", "));
        writeln!(out, "        }}");
    }
    if uses_ok {
        writeln!(out, "        if _okSink.violated {{ throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: \"batch ok sink violation\") }}");
    }
    if uses_err {
        writeln!(out, "        if _errSink.violated {{ throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: \"batch err sink violation\") }}");
    }
    writeln!(out, "        if _st < 0 {{");
    if uses_ok {
        writeln!(out, "            if _okSink.called {{ throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: \"on_ok called on batch error\") }}");
    }
    writeln!(out, "            let _oi: UInt32? = _failedOp == nvDirectBatchNoOpIndex ? nil : _failedOp");
    writeln!(out, "            if let _idx = _oi, _idx >= batch.opCount {{ throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: \"out-of-range failedOp from peer\") }}");
    if uses_err {
        writeln!(out, "            var _detail: String? = nil");
        writeln!(out, "            if _errSink.called {{");
        writeln!(out, "                if _errBadUtf8 {{ throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: \"invalid UTF-8 in batch error\") }}");
        writeln!(out, "                _detail = _errMsg");
        writeln!(out, "            }}");
        writeln!(out, "            if let _idx = _oi, let _msg = _detail, !isBatchProtocolStatus(_st) {{ throw .opFailed(opIndex: _idx, status: _st, detail: _msg) }}");
        writeln!(out, "            throw .protocolError(opIndex: _oi, status: _st, detail: _detail)");
    } else {
        writeln!(out, "            if let _idx = _oi, !isBatchProtocolStatus(_st) {{ throw .opFailed(opIndex: _idx, status: _st) }}");
        writeln!(out, "            throw .protocolError(opIndex: _oi, status: _st)");
    }
    writeln!(out, "        }}");
    if uses_err {
        writeln!(out, "        if _errSink.called {{ throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: \"on_err called on batch ok\") }}");
    }
    writeln!(out, "        guard _st == ModStatus.ok.rawValue else {{ throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: \"unexpected batch status\") }}");
    if uses_ok {
        writeln!(out, "        guard _okSink.called else {{ throw .protocolError(opIndex: nil, status: ModStatus.codec.rawValue, detail: \"on_ok not called on batch ok\") }}");
        writeln!(out, "        return try BatchReplyTable.parse(_okBytes, batchGen: batch.batchGen, expectedReplies: batch.expectedReplies)");
    }
    writeln!(out, "    }}");
}

/// Emits `beginBatch` / `endBatch` / `executeBatch` protocol requirements on `<Pascal>Provider`.
pub(crate) fn emit_swift_host_batch_protocol_members(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    writeln!(out, "    func beginBatch(surface: NvSurfaceToken) throws");
    writeln!(out, "    func endBatch(surface: NvSurfaceToken, committed: Bool) throws");
    if batch.has_replies {
        writeln!(out, "    func executeBatch(surface: NvSurfaceToken, cmds: [UInt8]) throws -> [UInt8]");
    } else {
        writeln!(out, "    func executeBatch(surface: NvSurfaceToken, cmds: [UInt8]) throws");
    }
}

/// Emits default `beginBatch` / `endBatch` / `executeBatch` (strict 4-step Patch D.2) extension on `<Pascal>Provider`.
pub(crate) fn emit_swift_host_batch_extension(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let ret_part = if batch.has_replies { " -> [UInt8]" } else { "" };

    writeln!(out, "extension {pascal}Provider {{");
    writeln!(out, "    public func beginBatch(surface: NvSurfaceToken) throws {{}}");
    writeln!(out, "    public func endBatch(surface: NvSurfaceToken, committed: Bool) throws {{}}");
    writeln!(out, "    public func executeBatch(surface: NvSurfaceToken, cmds: [UInt8]) throws{ret_part} {{");
    writeln!(out, "        let (_opCount, _r0) = try readBatchHeader(cmds, expectedSchemaHash: {pascal}DirectConstants.schemaHash)");
    if batch.has_replies {
        writeln!(out, "        if _opCount == 0 {{ return [] }}");
    } else {
        writeln!(out, "        if _opCount == 0 {{ return }}");
    }
    writeln!(out, "        var _r = _r0");
    // Step 2: beginBatch — failure does NOT call endBatch; strip any opIndex per Patch D.2.
    writeln!(out, "        do {{");
    writeln!(out, "            try beginBatch(surface: surface)");
    writeln!(out, "        }} catch let _be as BatchError {{");
    writeln!(out, "            throw _be.withoutOpIndex()");
    writeln!(out, "        }} catch let _de as DirectError {{");
    emit_swift_map_direct_err(out, "            ", "_de", "nil", batch.uses_err_sink());
    writeln!(out, "        }} catch let _e {{");
    emit_swift_map_unknown_err(out, "            ", "_e", "nil", batch.uses_err_sink());
    writeln!(out, "        }}");
    if batch.has_replies {
        writeln!(out, "        var _rw = BatchReplyWriter()");
    }
    // Step 3: separate decode & execute error scopes.
    writeln!(out, "        for _k in 0..<_opCount {{");
    writeln!(out, "            let _opcode: UInt16");
    writeln!(out, "            do {{");
    writeln!(out, "                _opcode = try _r.readU16()");
    writeln!(out, "            }} catch {{");
    writeln!(out, "                try? endBatch(surface: surface, committed: false)");
    writeln!(out, "                throw BatchError.protocolError(opIndex: _k, status: ModStatus.codec.rawValue)");
    writeln!(out, "            }}");
    writeln!(out, "            switch _opcode {{");
    for bm in &batch.methods {
        let mname = swift_ident(&to_camel_case(&bm.method.name));
        writeln!(out, "            case {}:", bm.opcode);
        let mut call_args = vec!["surface: surface".to_owned()];
        if !bm.method.params.is_empty() {
            for (pidx, p) in bm.method.params.iter().enumerate() {
                writeln!(out, "                let _a{pidx}: {}", swift_type(&p.ty));
                call_args.push(format!("{}: _a{pidx}", swift_label(&p.name)));
            }
            writeln!(out, "                do {{");
            for (pidx, p) in bm.method.params.iter().enumerate() {
                emit_swift_wire_read(out, "                    ", "_r", &format!("_a{pidx}"), &p.ty, spec, 0);
            }
            writeln!(out, "                }} catch {{");
            writeln!(out, "                    try? endBatch(surface: surface, committed: false)");
            writeln!(out, "                    throw BatchError.protocolError(opIndex: _k, status: ModStatus.codec.rawValue)");
            writeln!(out, "                }}");
        }
        writeln!(out, "                do {{");
        let call = format!("try self.{mname}({})", call_args.join(", "));
        if bm.has_reply {
            writeln!(out, "                    let _res = {call}");
            writeln!(out, "                    do {{");
            writeln!(out, "                        try _rw.writeReply(opcode: {}) {{ _w in", bm.opcode);
            emit_swift_wire_write(out, "                            ", "_w", "_res", bm.ok_ty, spec, 0);
            writeln!(out, "                        }}");
            writeln!(out, "                    }} catch {{");
            writeln!(out, "                        try? endBatch(surface: surface, committed: false)");
            writeln!(out, "                        throw BatchError.protocolError(opIndex: _k, status: ModStatus.codec.rawValue)");
            writeln!(out, "                    }}");
        } else {
            writeln!(out, "                    {call}");
        }
        writeln!(out, "                }} catch let _be as BatchError {{");
        writeln!(out, "                    try? endBatch(surface: surface, committed: false)");
        writeln!(out, "                    throw _be");
        writeln!(out, "                }} catch let _de as DirectError {{");
        writeln!(out, "                    try? endBatch(surface: surface, committed: false)");
        emit_swift_map_direct_err(out, "                    ", "_de", "_k", batch.uses_err_sink());
        writeln!(out, "                }} catch let _e {{");
        writeln!(out, "                    try? endBatch(surface: surface, committed: false)");
        emit_swift_map_unknown_err(out, "                    ", "_e", "_k", batch.uses_err_sink());
        writeln!(out, "                }}");
    }
    writeln!(out, "            default:");
    writeln!(out, "                try? endBatch(surface: surface, committed: false)");
    writeln!(out, "                throw BatchError.protocolError(opIndex: _k, status: ModStatus.codec.rawValue)");
    writeln!(out, "            }}");
    writeln!(out, "        }}");
    writeln!(out, "        do {{");
    writeln!(out, "            try _r.requireEnd()");
    writeln!(out, "        }} catch {{");
    writeln!(out, "            try? endBatch(surface: surface, committed: false)");
    writeln!(out, "            throw BatchError.protocolError(opIndex: nil, status: ModStatus.codec.rawValue)");
    writeln!(out, "        }}");
    if batch.has_replies {
        writeln!(out, "        let _outBytes: [UInt8]");
        writeln!(out, "        do {{");
        writeln!(out, "            _outBytes = try _rw.finish()");
        writeln!(out, "        }} catch {{");
        writeln!(out, "            try? endBatch(surface: surface, committed: false)");
        writeln!(out, "            throw BatchError.protocolError(opIndex: nil, status: ModStatus.codec.rawValue)");
        writeln!(out, "        }}");
    }
    // Step 4: commit BEFORE returning reply bytes (thunk calls on_ok strictly after commit); strip opIndex.
    writeln!(out, "        do {{");
    writeln!(out, "            try endBatch(surface: surface, committed: true)");
    writeln!(out, "        }} catch let _be as BatchError {{");
    writeln!(out, "            throw _be.withoutOpIndex()");
    writeln!(out, "        }} catch let _de as DirectError {{");
    emit_swift_map_direct_err(out, "            ", "_de", "nil", batch.uses_err_sink());
    writeln!(out, "        }} catch let _e {{");
    emit_swift_map_unknown_err(out, "            ", "_e", "nil", batch.uses_err_sink());
    writeln!(out, "        }}");
    if batch.has_replies {
        writeln!(out, "        return _outBytes");
    }
    writeln!(out, "    }}");
    writeln!(out, "}}");
}

fn emit_swift_map_direct_err(
    out: &mut CodeWriter,
    ind: &str,
    var: &str,
    op_idx: &str,
    uses_err_sink: bool,
) {
    if op_idx == "nil" {
        if uses_err_sink {
            writeln!(out, "{ind}if case .remote(let _msg) = {var} {{ throw BatchError.protocolError(opIndex: nil, status: ModStatus.errMessage.rawValue, detail: _msg) }}");
        }
        writeln!(out, "{ind}if case .status(let _c) = {var} {{ throw BatchError.protocolError(opIndex: nil, status: _c < 0 ? _c : ModStatus.internalError.rawValue) }}");
        writeln!(out, "{ind}throw BatchError.protocolError(opIndex: nil, status: ModStatus.internalError.rawValue)");
    } else {
        if uses_err_sink {
            writeln!(out, "{ind}if case .remote(let _msg) = {var} {{ throw BatchError.opFailed(opIndex: {op_idx}, status: ModStatus.errMessage.rawValue, detail: _msg) }}");
        }
        writeln!(out, "{ind}if case .status(let _c) = {var} {{");
        writeln!(out, "{ind}    let _eff = _c < 0 ? _c : ModStatus.internalError.rawValue");
        writeln!(out, "{ind}    if isBatchProtocolStatus(_eff) {{ throw BatchError.protocolError(opIndex: {op_idx}, status: _eff) }}");
        writeln!(out, "{ind}    throw BatchError.opFailed(opIndex: {op_idx}, status: _eff)");
        writeln!(out, "{ind}}}");
        writeln!(out, "{ind}throw BatchError.protocolError(opIndex: {op_idx}, status: ModStatus.internalError.rawValue)");
    }
}

fn emit_swift_map_unknown_err(
    out: &mut CodeWriter,
    ind: &str,
    var: &str,
    op_idx: &str,
    uses_err_sink: bool,
) {
    if uses_err_sink {
        if op_idx == "nil" {
            writeln!(out, "{ind}throw BatchError.protocolError(opIndex: nil, status: ModStatus.errMessage.rawValue, detail: String(describing: {var}))");
        } else {
            writeln!(out, "{ind}throw BatchError.opFailed(opIndex: {op_idx}, status: ModStatus.errMessage.rawValue, detail: String(describing: {var}))");
        }
    } else {
        writeln!(out, "{ind}_ = {var}");
        writeln!(out, "{ind}throw BatchError.protocolError(opIndex: {op_idx}, status: ModStatus.internalError.rawValue)");
    }
}

/// Emits `_v.submit_batch = { ... }` assignment inside `<Pascal>HostRegistration.init`.
pub(crate) fn emit_swift_host_submit_batch_thunk(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let pascal = to_pascal_case(&batch.module.name);
    let mut c_args = vec![
        "_ctx".to_owned(),
        "_surface".to_owned(),
        "_cmdsPtr".to_owned(),
        "_cmdsLen".to_owned(),
        "_outFailedOp".to_owned(),
    ];
    if batch.has_replies {
        c_args.push("_onOk".to_owned());
        c_args.push("_okCtx".to_owned());
    }
    if batch.uses_err_sink() {
        c_args.push("_onErr".to_owned());
        c_args.push("_errCtx".to_owned());
    }
    writeln!(out, "        _v.submit_batch = {{ {} in", c_args.join(", "));
    writeln!(out, "            if let _fop = _outFailedOp, (UInt(bitPattern: _fop) & 3) != 0 {{ return ModStatus.invalidArg.rawValue }}");
    writeln!(out, "            let _setFailed: (UInt32) -> Void = {{ _idx in _outFailedOp?.pointee = _idx }}");
    writeln!(out, "            guard let _ctx else {{ _setFailed(nvDirectBatchNoOpIndex); return ModStatus.nullHandle.rawValue }}");
    if batch.has_replies {
        writeln!(out, "            guard let _onOk else {{ _setFailed(nvDirectBatchNoOpIndex); return ModStatus.invalidArg.rawValue }}");
    }
    writeln!(out, "            if _cmdsLen < 0 || (_cmdsLen > 0 && _cmdsPtr == nil) {{ _setFailed(nvDirectBatchNoOpIndex); return ModStatus.invalidArg.rawValue }}");
    writeln!(out, "            if _cmdsLen > Int(nvDirectBatchMaxBytes) {{ _setFailed(nvDirectBatchNoOpIndex); return ModStatus.codec.rawValue }}");
    writeln!(out, "            let _cmds: [UInt8] = _cmdsLen > 0 ? Array(UnsafeBufferPointer(start: _cmdsPtr!, count: _cmdsLen)) : []");
    writeln!(out, "            let _canon = _surface.surface_id == 0 ? NvSurfaceToken(surface_id: 0, reload_gen: 0) : _surface");
    writeln!(out, "            let _impl = Unmanaged<_Box>.fromOpaque(_ctx).takeUnretainedValue().impl");
    writeln!(out, "            do {{");
    writeln!(out, "                let (_hdrOps, _) = try readBatchHeader(_cmds, expectedSchemaHash: {pascal}DirectConstants.schemaHash)");
    writeln!(out, "                if _hdrOps == 0 {{");
    if batch.has_replies {
        writeln!(out, "                    _onOk(_okCtx, nil, 0)");
    }
    writeln!(out, "                    _setFailed(nvDirectBatchNoOpIndex)");
    writeln!(out, "                    return ModStatus.ok.rawValue");
    writeln!(out, "                }}");
    if batch.has_replies {
        writeln!(out, "                let _replyBytes = try _impl.executeBatch(surface: _canon, cmds: _cmds)");
        writeln!(out, "                _replyBytes.withUnsafeBufferPointer {{ _b in _onOk(_okCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }}");
    } else {
        writeln!(out, "                try _impl.executeBatch(surface: _canon, cmds: _cmds)");
    }
    writeln!(out, "                _setFailed(nvDirectBatchNoOpIndex)");
    writeln!(out, "                return ModStatus.ok.rawValue");
    writeln!(out, "            }} catch let _be as BatchError {{");
    writeln!(out, "                _setFailed(_be.opIndex ?? nvDirectBatchNoOpIndex)");
    if batch.uses_err_sink() {
        writeln!(out, "                if let _ef = _onErr, var _msg = _be.detail {{ _msg.withUTF8 {{ _b in _ef(_errCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }} }}");
    }
    writeln!(out, "                let _c = _be.statusCode");
    writeln!(out, "                return _c < 0 ? _c : ModStatus.internalError.rawValue");
    writeln!(out, "            }} catch let _de as DirectError {{");
    writeln!(out, "                _setFailed(nvDirectBatchNoOpIndex)");
    if batch.uses_err_sink() {
        writeln!(out, "                if case .remote(var _msg) = _de {{ if let _ef = _onErr {{ _msg.withUTF8 {{ _b in _ef(_errCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }} }}; return ModStatus.errMessage.rawValue }}");
    }
    writeln!(out, "                if case .status(let _c) = _de {{ return _c < 0 ? _c : ModStatus.internalError.rawValue }}");
    writeln!(out, "                return ModStatus.internalError.rawValue");
    writeln!(out, "            }} catch let _e {{");
    writeln!(out, "                _setFailed(nvDirectBatchNoOpIndex)");
    if batch.uses_err_sink() {
        writeln!(out, "                if let _ef = _onErr {{ var _msg = String(describing: _e); _msg.withUTF8 {{ _b in _ef(_errCtx, _b.isEmpty ? nil : _b.baseAddress, _b.count) }} }}");
        writeln!(out, "                return ModStatus.errMessage.rawValue");
    } else {
        writeln!(out, "                _ = _e");
        writeln!(out, "                return ModStatus.internalError.rawValue");
    }
    writeln!(out, "            }}");
    writeln!(out, "        }}");
}

/// Emits `case nvDirectMethodSubmitBatch:` inside Swift `wireToDirect`.
pub(crate) fn emit_swift_wire_batch_case(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    writeln!(out, "        case nvDirectMethodSubmitBatch:");
    writeln!(out, "            guard let _fn = ops.submit_batch else {{ return ModStatus.unsupported.rawValue }}");
    writeln!(out, "            var _failedOp: UInt32 = nvDirectBatchNoOpIndex");
    let uses_ok = batch.has_replies;
    let uses_err = batch.uses_err_sink();
    let mut args = vec![
        "ops.host_ctx".to_owned(),
        "_canon".to_owned(),
        "_reqBuf.isEmpty ? nil : _reqBuf.baseAddress".to_owned(),
        "_reqBuf.count".to_owned(),
        "&_failedOp".to_owned(),
    ];
    if uses_ok {
        args.push("_okCb".to_owned());
        args.push("_okCtx".to_owned());
    }
    if uses_err {
        args.push("_errCb".to_owned());
        args.push("_errCtx".to_owned());
    }
    if uses_ok {
        writeln!(out, "            return withDirectBufferedBytes(prefix: 0, {{ _okCb, _okCtx in");
        if uses_err {
            writeln!(out, "                withDirectStringBytes {{ _errCb, _errCtx in _fn({}) }}", args.join(", "));
        } else {
            writeln!(out, "                _fn({})", args.join(", "));
        }
        writeln!(out, "            }}, finish: {{ _rawRes, _okSink, _okBuf in");
        if uses_err {
            writeln!(out, "                let (_st, _errSink, _errMsg, _errBadUtf8) = _rawRes");
        } else {
            writeln!(out, "                let _st = _rawRes");
        }
        writeln!(out, "                if _okSink.violated {{ return ModStatus.codec.rawValue }}");
        if uses_err {
            writeln!(out, "                if _errSink.violated {{ return ModStatus.codec.rawValue }}");
        }
        writeln!(out, "                if _st < 0 {{");
        writeln!(out, "                    if _okSink.called {{ return ModStatus.codec.rawValue }}");
        writeln!(out, "                    var _ew = WireWriter()");
        writeln!(out, "                    _ew.putU8(1)");
        writeln!(out, "                    _ew.putU32(_failedOp)");
        writeln!(out, "                    _ew.putI32(_st)");
        if uses_err {
            writeln!(out, "                    if _errSink.called {{");
            writeln!(out, "                        if _errBadUtf8 {{ return ModStatus.codec.rawValue }}");
            writeln!(out, "                        do {{ try _ew.putStr(_errMsg) }} catch {{ return ModStatus.codec.rawValue }}");
            writeln!(out, "                    }}");
        }
        writeln!(out, "                    _ew.bytes.withUnsafeBufferPointer {{ _b in _onDone(doneCtx, requestId, ModStatus.ok.rawValue, _b.baseAddress, _b.count) }}");
        writeln!(out, "                    return ModStatus.ok.rawValue");
        writeln!(out, "                }}");
        if uses_err {
            writeln!(out, "                if _errSink.called {{ return ModStatus.codec.rawValue }}");
        }
        writeln!(out, "                if _st != ModStatus.ok.rawValue {{ return ModStatus.codec.rawValue }}");
        writeln!(out, "                if !_okSink.called {{ return ModStatus.codec.rawValue }}");
        writeln!(out, "                _onDone(doneCtx, requestId, ModStatus.ok.rawValue, _okBuf.baseAddress, _okBuf.count)");
        writeln!(out, "                return ModStatus.ok.rawValue");
        writeln!(out, "            }})");
    } else {
        if uses_err {
            writeln!(out, "            let (_st, _errSink, _errMsg, _errBadUtf8) = withDirectStringBytes {{ _errCb, _errCtx in _fn({}) }}", args.join(", "));
            writeln!(out, "            if _errSink.violated {{ return ModStatus.codec.rawValue }}");
        } else {
            writeln!(out, "            let _st: Int32 = _fn({})", args.join(", "));
        }
        writeln!(out, "            if _st < 0 {{");
        writeln!(out, "                var _ew = WireWriter()");
        writeln!(out, "                _ew.putU8(1)");
        writeln!(out, "                _ew.putU32(_failedOp)");
        writeln!(out, "                _ew.putI32(_st)");
        if uses_err {
            writeln!(out, "                if _errSink.called {{");
            writeln!(out, "                    if _errBadUtf8 {{ return ModStatus.codec.rawValue }}");
            writeln!(out, "                    do {{ try _ew.putStr(_errMsg) }} catch {{ return ModStatus.codec.rawValue }}");
            writeln!(out, "                }}");
        }
        writeln!(out, "                _ew.bytes.withUnsafeBufferPointer {{ _b in _onDone(doneCtx, requestId, ModStatus.ok.rawValue, _b.baseAddress, _b.count) }}");
        writeln!(out, "                return ModStatus.ok.rawValue");
        writeln!(out, "            }}");
        if uses_err {
            writeln!(out, "            if _errSink.called {{ return ModStatus.codec.rawValue }}");
        }
        writeln!(out, "            if _st != ModStatus.ok.rawValue {{ return ModStatus.codec.rawValue }}");
        writeln!(out, "            withStackByte(0) {{ _p in _onDone(doneCtx, requestId, ModStatus.ok.rawValue, _p, 1) }}");
        writeln!(out, "            return ModStatus.ok.rawValue");
    }
}
