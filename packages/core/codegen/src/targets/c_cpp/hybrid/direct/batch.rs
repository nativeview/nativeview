//! C11 & C++20 `#[batchable]` command-buffer emitters:
//! - C11 `nve_mod_<snake>_submit_batch` prototype (`impl = "rust"`) & `submit_batch` slot (`impl = "host"`)
//! - C++20 `<Pascal>Batch` builder, `<Pascal>DirectClient::submitBatch`, `Hybrid<Pascal>Host::{beginBatch,endBatch}`
//!   + Patch D.2 4-step `thunk_submit_batch`, and `NVE_DIRECT_METHOD_SUBMIT_BATCH` wire bridge case.

use crate::naming::{cpp_ident, to_camel_case, to_pascal_case, to_snake_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{DirectErrKind, mod_c_fn_name, mod_schema_hash_const};
use crate::writer::CodeWriter;

use super::codec::{emit_cpp_wire_read, emit_cpp_wire_write};
use super::super::type_helpers::{cpp_owned_type, cpp_param_type};

/// Emits C11 `NVE_API int32_t nve_mod_<snake>_submit_batch(...)` prototype for `impl = "rust"`.
pub(crate) fn emit_c11_rust_submit_batch_proto(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let m = batch.module;
    let c_name = mod_c_fn_name(&m.name, "submit_batch");
    let mut params = Vec::new();
    if !m.stateless {
        params.push("NveAppHandle handle".to_owned());
    }
    params.push("const uint8_t* cmds_ptr".to_owned());
    params.push("size_t cmds_len".to_owned());
    params.push("uint32_t* out_failed_op".to_owned());
    if batch.has_replies {
        params.push("NveBytesSink on_ok".to_owned());
        params.push("void* ok_ctx".to_owned());
    }
    if batch.uses_err_sink() {
        params.push("NveBytesSink on_err".to_owned());
        params.push("void* err_ctx".to_owned());
    }
    writeln!(out, "NVE_API int32_t {c_name}({});", params.join(", "));
}

/// Emits C11 `int32_t (*submit_batch)(...)` field in `NveMod<Name>HostOps` for `impl = "host"`.
pub(crate) fn emit_c11_host_submit_batch_slot(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let mut params = vec![
        "void* host_ctx".to_owned(),
        "NveSurfaceToken surface".to_owned(),
        "const uint8_t* cmds_ptr".to_owned(),
        "size_t cmds_len".to_owned(),
        "uint32_t* out_failed_op".to_owned(),
    ];
    if batch.has_replies {
        params.push("NveBytesSink on_ok".to_owned());
        params.push("void* ok_ctx".to_owned());
    }
    if batch.uses_err_sink() {
        params.push("NveBytesSink on_err".to_owned());
        params.push("void* err_ctx".to_owned());
    }
    writeln!(out, "  int32_t (*submit_batch)({});", params.join(", "));
}

/// Emits C++20 `<Pascal>Batch` command-buffer builder (usable for both `impl = "rust"` and `impl = "host"`).
pub(crate) fn emit_cpp_batch_builder(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    if batch.has_replies {
        for bm in &batch.methods {
            if !bm.has_reply {
                continue;
            }
            let mn = to_snake_case(&bm.method.name);
            let ok_ty = cpp_owned_type(bm.ok_ty);
            writeln!(out, "inline {ok_ty} _nve_dec_{snake}_{mn}(WireReader& r) {{");
            writeln!(out, "  {ok_ty} val{{}};");
            emit_cpp_wire_read(out, "  ", "r", "val", bm.ok_ty, spec);
            writeln!(out, "  return val;");
            writeln!(out, "}}");
        }
        writeln!(out);
    }

    writeln!(out, "class {pascal}Batch final {{");
    writeln!(out, " public:");
    writeln!(out, "  static constexpr uint64_t kSchemaHash = {hash_const};");
    writeln!(out, "  explicit {pascal}Batch(size_t reserve_bytes = 256u) : writer_(reserve_bytes) {{ resetBatch(); }}");
    writeln!(out, "  void resetBatch() {{");
    writeln!(out, "    writer_.clear();");
    writeln!(out, "    op_count_ = 0u;");
    writeln!(out, "    reply_count_ = 0u;");
    writeln!(out, "    batch_gen_ = nve::host::next_batch_gen();");
    writeln!(out, "    encode_err_ = NVE_MOD_OK;");
    writeln!(out, "    nve::host::write_batch_header(writer_, 0u, kSchemaHash);");
    writeln!(out, "    if (!writer_.ok()) encode_err_ = NVE_MOD_CODEC;");
    writeln!(out, "  }}");
    writeln!(out, "  [[nodiscard]] uint32_t opCount() const noexcept {{ return op_count_; }}");
    writeln!(out, "  [[nodiscard]] uint32_t expectedReplies() const noexcept {{ return reply_count_; }}");
    writeln!(out, "  [[nodiscard]] bool isBatchEmpty() const noexcept {{ return op_count_ == 0u && encode_err_ == NVE_MOD_OK; }}");
    writeln!(out, "  [[nodiscard]] uint32_t batchGen() const noexcept {{ return batch_gen_; }}");
    writeln!(out, "  [[nodiscard]] std::span<const uint8_t> batchBytes() const {{");
    writeln!(out, "    if (encode_err_ != NVE_MOD_OK) throw BatchError(encode_err_, std::nullopt, \"batch encode error\");");
    writeln!(out, "    if (op_count_ == 0u) return {{}};");
    writeln!(out, "    return writer_.bytes();");
    writeln!(out, "  }}");

    for bm in &batch.methods {
        let mname = cpp_ident(&to_camel_case(&bm.method.name));
        let mn_snake = to_snake_case(&bm.method.name);
        let mut params = Vec::new();
        for p in &bm.method.params {
            params.push(format!("{} {}", cpp_param_type(&p.ty), cpp_ident(&p.name)));
        }
        if bm.has_reply {
            let ok_ty = cpp_owned_type(bm.ok_ty);
            writeln!(
                out,
                "  [[nodiscard]] BatchReplyToken<{ok_ty}> {mname}({}) {{",
                params.join(", ")
            );
            writeln!(out, "    const uint32_t ridx = reply_count_;");
            writeln!(out, "    if (encode_err_ == NVE_MOD_OK) {{");
            writeln!(out, "      if (op_count_ >= static_cast<uint32_t>(NVE_DIRECT_BATCH_MAX_OPS)) {{");
            writeln!(out, "        encode_err_ = NVE_MOD_CODEC;");
            writeln!(out, "      }} else {{");
            writeln!(out, "        writer_.put_u16({}u);", bm.opcode);
            for p in &bm.method.params {
                emit_cpp_wire_write(out, "        ", "writer_", &cpp_ident(&p.name), &p.ty, spec);
            }
            writeln!(out, "        if (!writer_.ok() || writer_.size() > static_cast<size_t>(NVE_DIRECT_BATCH_MAX_BYTES)) {{");
            writeln!(out, "          encode_err_ = NVE_MOD_CODEC;");
            writeln!(out, "        }} else {{");
            writeln!(out, "          ++op_count_;");
            writeln!(out, "          ++reply_count_;");
            writeln!(out, "          if (!writer_.patch_u32(4u, op_count_)) encode_err_ = NVE_MOD_CODEC;");
            writeln!(out, "        }}");
            writeln!(out, "      }}");
            writeln!(out, "    }}");
            writeln!(
                out,
                "    return BatchReplyToken<{ok_ty}>{{ridx, batch_gen_, static_cast<uint16_t>({}u), &_nve_dec_{snake}_{mn_snake}}};",
                bm.opcode
            );
            writeln!(out, "  }}");
        } else {
            writeln!(out, "  {pascal}Batch& {mname}({}) {{", params.join(", "));
            writeln!(out, "    if (encode_err_ == NVE_MOD_OK) {{");
            writeln!(out, "      if (op_count_ >= static_cast<uint32_t>(NVE_DIRECT_BATCH_MAX_OPS)) {{");
            writeln!(out, "        encode_err_ = NVE_MOD_CODEC;");
            writeln!(out, "      }} else {{");
            writeln!(out, "        writer_.put_u16({}u);", bm.opcode);
            for p in &bm.method.params {
                emit_cpp_wire_write(out, "        ", "writer_", &cpp_ident(&p.name), &p.ty, spec);
            }
            writeln!(out, "        if (!writer_.ok() || writer_.size() > static_cast<size_t>(NVE_DIRECT_BATCH_MAX_BYTES)) {{");
            writeln!(out, "          encode_err_ = NVE_MOD_CODEC;");
            writeln!(out, "        }} else {{");
            writeln!(out, "          ++op_count_;");
            writeln!(out, "          if (!writer_.patch_u32(4u, op_count_)) encode_err_ = NVE_MOD_CODEC;");
            writeln!(out, "        }}");
            writeln!(out, "      }}");
            writeln!(out, "    }}");
            writeln!(out, "    return *this;");
            writeln!(out, "  }}");
        }
    }

    writeln!(out, " private:");
    writeln!(out, "  WireWriter writer_;");
    writeln!(out, "  uint32_t op_count_ = 0u;");
    writeln!(out, "  uint32_t reply_count_ = 0u;");
    writeln!(out, "  uint32_t batch_gen_ = 0u;");
    writeln!(out, "  int32_t encode_err_ = NVE_MOD_OK;");
    writeln!(out, "}};");
    writeln!(out);
}

/// Emits `<Pascal>DirectClient::submitBatch` for `impl = "rust"`.
pub(crate) fn emit_cpp_direct_client_submit_batch(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let c_fn = mod_c_fn_name(&m.name, "submit_batch");
    let ret_ty = if batch.has_replies {
        "OwnedBatchReplies"
    } else {
        "void"
    };
    writeln!(out, "  {ret_ty} submitBatch(const {pascal}Batch& batch) {{");
    writeln!(out, "    const auto _cmds = batch.batchBytes();");
    if batch.has_replies {
        writeln!(out, "    if (_cmds.empty()) return OwnedBatchReplies::empty(batch.batchGen());");
    } else {
        writeln!(out, "    if (_cmds.empty()) return;");
    }
    writeln!(out, "    uint32_t _failed_op = NVE_DIRECT_BATCH_NO_OP_INDEX;");
    let mut args = Vec::new();
    if !m.stateless {
        args.push("handle_".to_owned());
    }
    args.push("_cmds.data()".to_owned());
    args.push("_cmds.size()".to_owned());
    args.push("&_failed_op".to_owned());
    if batch.has_replies {
        writeln!(out, "    BytesSinkCollector _ok_sink;");
        args.push("&BytesSinkCollector::callback".to_owned());
        args.push("&_ok_sink".to_owned());
    }
    if batch.uses_err_sink() {
        writeln!(out, "    BytesSinkCollector _err_sink;");
        args.push("&BytesSinkCollector::callback".to_owned());
        args.push("&_err_sink".to_owned());
    }
    writeln!(out, "    const int32_t _st = {c_fn}({});", args.join(", "));
    if batch.has_replies {
        writeln!(out, "    if (_ok_sink.violated()) throw BatchError(NVE_MOD_CODEC, std::nullopt, \"batch ok sink violation\");");
    }
    if batch.uses_err_sink() {
        writeln!(out, "    if (_err_sink.violated()) throw BatchError(NVE_MOD_CODEC, std::nullopt, \"batch err sink violation\");");
    }
    writeln!(out, "    if (_st < 0) {{");
    if batch.has_replies {
        writeln!(out, "      if (_ok_sink.called()) throw BatchError(NVE_MOD_CODEC, std::nullopt, \"on_ok called on batch error\");");
    }
    writeln!(out, "      const std::optional<uint32_t> _oi = _failed_op == NVE_DIRECT_BATCH_NO_OP_INDEX ? std::nullopt : std::optional<uint32_t>(_failed_op);");
    if batch.uses_err_sink() {
        writeln!(out, "      throw BatchError(_st, _oi, _err_sink.called() ? _err_sink.take_string() : \"direct batch failed\");");
    } else {
        writeln!(out, "      throw BatchError(_st, _oi, \"direct batch failed\");");
    }
    writeln!(out, "    }}");
    if batch.uses_err_sink() {
        writeln!(out, "    if (_err_sink.called()) throw BatchError(NVE_MOD_CODEC, std::nullopt, \"on_err called on batch ok\");");
    }
    writeln!(out, "    if (_st != NVE_MOD_OK) throw BatchError(NVE_MOD_CODEC, std::nullopt, \"unexpected batch status\");");
    if batch.has_replies {
        writeln!(out, "    if (!_ok_sink.called()) throw BatchError(NVE_MOD_CODEC, std::nullopt, \"on_ok not called on batch ok\");");
        writeln!(out, "    return OwnedBatchReplies::from_bytes(_ok_sink.take_bytes(), batch.batchGen(), batch.expectedReplies());");
    }
    writeln!(out, "  }}");
}

/// Emits `thunk_submit_batch` on C++20 `<Pascal>HostRegistration` implementing the strict 4-step
/// Patch D.2 lifecycle (`validate before beginBatch` -> `beginBatch` -> separate decode/exec loop
/// -> `endBatch(true)` BEFORE `on_ok`).
pub(crate) fn emit_cpp_host_submit_batch_thunk(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    let mut params = vec![
        "void* host_ctx".to_owned(),
        "NveSurfaceToken surface".to_owned(),
        "const uint8_t* cmds_ptr".to_owned(),
        "size_t cmds_len".to_owned(),
        "uint32_t* out_failed_op".to_owned(),
    ];
    if batch.has_replies {
        params.push("NveBytesSink on_ok".to_owned());
        params.push("void* ok_ctx".to_owned());
    }
    if batch.uses_err_sink() {
        params.push("NveBytesSink on_err".to_owned());
        params.push("void* err_ctx".to_owned());
    }

    writeln!(
        out,
        "  static int32_t thunk_submit_batch({}) noexcept {{",
        params.join(", ")
    );
    // Step 1: Validate alignment, host_ctx, on_ok, slice, and header BEFORE beginBatch.
    writeln!(out, "    if (out_failed_op != nullptr && (reinterpret_cast<uintptr_t>(out_failed_op) % alignof(uint32_t)) != 0u) return NVE_MOD_INVALID_ARG;");
    writeln!(out, "    auto set_failed = [out_failed_op](uint32_t idx) noexcept {{ if (out_failed_op != nullptr) *out_failed_op = idx; }};");
    writeln!(out, "    if (!host_ctx) {{ set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX); return NVE_MOD_NULL_HANDLE; }}");
    if batch.has_replies {
        writeln!(out, "    if (!on_ok) {{ set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX); return NVE_MOD_INVALID_ARG; }}");
    }
    writeln!(out, "    if (!nve::host::valid_slice(cmds_ptr, cmds_len)) {{ set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX); return NVE_MOD_INVALID_ARG; }}");
    writeln!(out, "    const std::span<const uint8_t> cmds(cmds_len ? cmds_ptr : nullptr, cmds_len);");
    writeln!(out, "    uint32_t op_count = 0u;");
    writeln!(out, "    WireReader r({{}});");
    writeln!(out, "    const int32_t hdr_rc = nve::host::read_batch_header(cmds, {hash_const}, op_count, r);");
    writeln!(out, "    if (hdr_rc != NVE_MOD_OK) {{ set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX); return hdr_rc; }}");
    writeln!(out, "    const NveSurfaceToken canon = nve::host::canonicalize_surface_token(surface);");
    writeln!(out, "    auto* host = static_cast<Hybrid{pascal}Host*>(host_ctx);");
    writeln!(out, "    if (op_count == 0u) {{");
    if batch.has_replies {
        writeln!(out, "      (void)nve::host::invoke_bytes_sink(on_ok, ok_ctx, {{}});");
    }
    writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "      return NVE_MOD_OK;");
    writeln!(out, "    }}");

    // Step 2: beginBatch(canon); failure returns NO_OP_INDEX without calling endBatch or on_ok.
    writeln!(out, "    try {{");
    writeln!(out, "      host->beginBatch(canon);");
    writeln!(out, "    }} catch (const DirectError& e) {{");
    if batch.uses_err_sink() {
        writeln!(out, "      (void)nve::host::invoke_str_sink(on_err, err_ctx, e.what());");
    }
    writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "      return e.code() < 0 ? e.code() : NVE_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }} catch (const std::exception& e) {{");
    if batch.uses_err_sink() {
        writeln!(out, "      (void)nve::host::invoke_str_sink(on_err, err_ctx, e.what());");
        writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
        writeln!(out, "      return NVE_MOD_ERR_MESSAGE;");
    } else {
        writeln!(out, "      (void)e;");
        writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
        writeln!(out, "      return NVE_MOD_INTERNAL_ERROR;");
    }
    writeln!(out, "    }} catch (...) {{");
    writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "      return NVE_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }}");

    writeln!(out, "    auto abort_batch = [host, canon]() noexcept {{ try {{ host->endBatch(canon, false); }} catch (...) {{}} }};");
    if batch.has_replies {
        writeln!(out, "    BatchReplyWriter rw;");
    }

    // Step 3: Decode + Execute loop with separated error scopes.
    writeln!(out, "    for (uint32_t k = 0u; k < op_count; ++k) {{");
    writeln!(out, "      const uint16_t opcode = r.read_u16();");
    writeln!(out, "      if (!r.ok()) {{ abort_batch(); set_failed(k); return NVE_MOD_CODEC; }}");
    writeln!(out, "      switch (opcode) {{");
    for bm in &batch.methods {
        let mname = cpp_ident(&to_camel_case(&bm.method.name));
        writeln!(out, "        case {}u: {{", bm.opcode);
        // Decode scope: heap OOM -> NVE_MOD_INTERNAL_ERROR; codec failure -> NVE_MOD_CODEC at op k
        let mut call_args = vec!["canon".to_owned()];
        for (pidx, p) in bm.method.params.iter().enumerate() {
            writeln!(out, "          {} _a{pidx}{{}};", cpp_owned_type(&p.ty));
            call_args.push(format!("_a{pidx}"));
        }
        if !bm.method.params.is_empty() {
            writeln!(out, "          try {{");
            for (pidx, p) in bm.method.params.iter().enumerate() {
                emit_cpp_wire_read(out, "            ", "r", &format!("_a{pidx}"), &p.ty, spec);
            }
            writeln!(out, "          }} catch (...) {{");
            writeln!(out, "            abort_batch();");
            writeln!(out, "            set_failed(k);");
            writeln!(out, "            return NVE_MOD_INTERNAL_ERROR;");
            writeln!(out, "          }}");
            writeln!(out, "          if (!r.ok()) {{ abort_batch(); set_failed(k); return NVE_MOD_CODEC; }}");
        }
        // Execute scope
        let call = format!("host->{mname}({})", call_args.join(", "));
        if bm.has_reply {
            writeln!(out, "          {} _res{{}};", cpp_owned_type(bm.ok_ty));
        }
        writeln!(out, "          try {{");
        if bm.has_reply {
            writeln!(out, "            _res = {call};");
        } else {
            writeln!(out, "            {call};");
        }
        writeln!(out, "          }} catch (const DirectError& e) {{");
        writeln!(out, "            abort_batch();");
        if batch.uses_err_sink() {
            writeln!(out, "            (void)nve::host::invoke_str_sink(on_err, err_ctx, e.what());");
        }
        writeln!(out, "            set_failed(k);");
        writeln!(out, "            return e.code() < 0 ? e.code() : NVE_MOD_INTERNAL_ERROR;");
        writeln!(out, "          }} catch (const std::exception& e) {{");
        writeln!(out, "            abort_batch();");
        if batch.uses_err_sink() {
            writeln!(out, "            (void)nve::host::invoke_str_sink(on_err, err_ctx, e.what());");
            writeln!(out, "            set_failed(k);");
            writeln!(out, "            return NVE_MOD_ERR_MESSAGE;");
        } else {
            writeln!(out, "            (void)e;");
            writeln!(out, "            set_failed(k);");
            writeln!(out, "            return NVE_MOD_INTERNAL_ERROR;");
        }
        writeln!(out, "          }} catch (...) {{");
        writeln!(out, "            abort_batch();");
        writeln!(out, "            set_failed(k);");
        writeln!(out, "            return NVE_MOD_INTERNAL_ERROR;");
        writeln!(out, "          }}");
        if bm.has_reply {
            writeln!(out, "          try {{");
            writeln!(out, "            const bool _wok = rw.write_reply({}u, [&](WireWriter& _w) {{", bm.opcode);
            emit_cpp_wire_write(out, "              ", "_w", "_res", bm.ok_ty, spec);
            writeln!(out, "            }});");
            writeln!(out, "            if (!_wok) {{ abort_batch(); set_failed(k); return NVE_MOD_CODEC; }}");
            writeln!(out, "          }} catch (...) {{");
            writeln!(out, "            abort_batch();");
            writeln!(out, "            set_failed(k);");
            writeln!(out, "            return NVE_MOD_INTERNAL_ERROR;");
            writeln!(out, "          }}");
        }
        writeln!(out, "          break;");
        writeln!(out, "        }}");
    }
    writeln!(out, "        default: abort_batch(); set_failed(k); return NVE_MOD_CODEC;");
    writeln!(out, "      }}");
    writeln!(out, "    }}");
    writeln!(out, "    if (!r.require_end()) {{ abort_batch(); set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX); return NVE_MOD_CODEC; }}");
    if batch.has_replies {
        writeln!(out, "    try {{");
        writeln!(out, "      if (!rw.finish()) {{ abort_batch(); set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX); return NVE_MOD_CODEC; }}");
        writeln!(out, "    }} catch (...) {{");
        writeln!(out, "      abort_batch();");
        writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
        writeln!(out, "      return NVE_MOD_INTERNAL_ERROR;");
        writeln!(out, "    }}");
    }

    // Step 4: endBatch(canon, true) strictly BEFORE on_ok.
    writeln!(out, "    try {{");
    writeln!(out, "      host->endBatch(canon, true);");
    writeln!(out, "    }} catch (const DirectError& e) {{");
    if batch.uses_err_sink() {
        writeln!(out, "      (void)nve::host::invoke_str_sink(on_err, err_ctx, e.what());");
    }
    writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "      return e.code() < 0 ? e.code() : NVE_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }} catch (const std::exception& e) {{");
    if batch.uses_err_sink() {
        writeln!(out, "      (void)nve::host::invoke_str_sink(on_err, err_ctx, e.what());");
        writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
        writeln!(out, "      return NVE_MOD_ERR_MESSAGE;");
    } else {
        writeln!(out, "      (void)e;");
        writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
        writeln!(out, "      return NVE_MOD_INTERNAL_ERROR;");
    }
    writeln!(out, "    }} catch (...) {{");
    writeln!(out, "      set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "      return NVE_MOD_INTERNAL_ERROR;");
    writeln!(out, "    }}");
    if batch.has_replies {
        writeln!(out, "    (void)nve::host::invoke_bytes_sink(on_ok, ok_ctx, rw.bytes());");
    }
    writeln!(out, "    set_failed(NVE_DIRECT_BATCH_NO_OP_INDEX);");
    writeln!(out, "    return NVE_MOD_OK;");
    writeln!(out, "  }}");
}

/// Emits `case NVE_DIRECT_METHOD_SUBMIT_BATCH:` inside C++20 `wire_to_direct_<snake>`.
pub(crate) fn emit_cpp_wire_batch_case(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    writeln!(out, "        case NVE_DIRECT_METHOD_SUBMIT_BATCH: {{");
    writeln!(out, "          if (!ops->submit_batch) return NVE_MOD_UNSUPPORTED;");
    writeln!(out, "          uint32_t _failed_op = NVE_DIRECT_BATCH_NO_OP_INDEX;");
    let mut args = vec![
        "ops->host_ctx".to_owned(),
        "canon".to_owned(),
        "req.empty() ? nullptr : req.data()".to_owned(),
        "req.size()".to_owned(),
        "&_failed_op".to_owned(),
    ];
    if batch.has_replies {
        writeln!(out, "          BytesSinkCollector _ok_sink;");
        args.push("&BytesSinkCollector::callback".to_owned());
        args.push("&_ok_sink".to_owned());
    }
    if batch.uses_err_sink() {
        writeln!(out, "          BytesSinkCollector _err_sink;");
        args.push("&BytesSinkCollector::callback".to_owned());
        args.push("&_err_sink".to_owned());
    }
    writeln!(out, "          const int32_t _st = ops->submit_batch({});", args.join(", "));
    if batch.has_replies {
        writeln!(out, "          if (_ok_sink.violated()) return NVE_MOD_CODEC;");
    }
    if batch.uses_err_sink() {
        writeln!(out, "          if (_err_sink.violated()) return NVE_MOD_CODEC;");
    }
    writeln!(out, "          if (_st < 0) {{");
    if batch.has_replies {
        writeln!(out, "            if (_ok_sink.called()) return NVE_MOD_CODEC;");
    }
    writeln!(out, "            WireWriter _ew;");
    writeln!(out, "            _ew.put_u8(1u);");
    writeln!(out, "            _ew.put_u32(_failed_op);");
    writeln!(out, "            _ew.put_i32(_st);");
    if batch.uses_err_sink() {
        writeln!(out, "            if (_err_sink.called()) {{ _ew.put_str(_err_sink.take_string()); }}");
    }
    writeln!(out, "            if (!_ew.ok()) return NVE_MOD_CODEC;");
    writeln!(out, "            nve::host::invoke_async_done(on_done, done_ctx, req_id, NVE_MOD_OK, _ew.bytes());");
    writeln!(out, "            return NVE_MOD_OK;");
    writeln!(out, "          }}");
    if batch.uses_err_sink() {
        writeln!(out, "          if (_err_sink.called()) return NVE_MOD_CODEC;");
    }
    writeln!(out, "          if (_st != NVE_MOD_OK) return NVE_MOD_CODEC;");
    if batch.has_replies {
        writeln!(out, "          if (!_ok_sink.called()) return NVE_MOD_CODEC;");
        writeln!(out, "          const auto _ob = _ok_sink.bytes();");
        writeln!(out, "          std::vector<uint8_t> _framed(1u + _ob.size());");
        writeln!(out, "          _framed[0] = 0u;");
        writeln!(out, "          if (!_ob.empty()) std::memcpy(_framed.data() + 1u, _ob.data(), _ob.size());");
        writeln!(out, "          nve::host::invoke_async_done(on_done, done_ctx, req_id, NVE_MOD_OK, _framed);");
    } else {
        writeln!(out, "          static constexpr uint8_t kOk = 0u;");
        writeln!(out, "          nve::host::invoke_async_done(on_done, done_ctx, req_id, NVE_MOD_OK, {{&kOk, 1u}});");
    }
    writeln!(out, "          return NVE_MOD_OK;");
    writeln!(out, "        }}");
    let _ = DirectErrKind::None;
}
