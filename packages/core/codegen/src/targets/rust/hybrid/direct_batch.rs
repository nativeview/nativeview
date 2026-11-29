//! Rust `#[batchable]` command-buffer builder (`<Pascal>Batch<'a>`), zero-copy op iterator
//! (`<Pascal>BatchOpRef` / `<Pascal>BatchIter<'a>`), and default executor
//! (`default_execute_<snake>_batch`) shared across both `impl = "host"` and `impl = "rust"`.

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{fixed_wire_size, mod_schema_hash_const};
use crate::writer::CodeWriter;

use super::direct_batch_exec::{emit_batch_op_ref_and_iter, emit_default_execute_batch};
use super::type_map::{RESULT, rust_owned_type, rust_param_type};
use super::wire_codec_gen::{ValAccess, emit_wire_encode_stmt, wire_decode_expr};
use super::{emit_doc_comments, GENERATED_ALLOW_ATTR};

/// Emits `<Pascal>Batch<'a>`, reply decoder fn pointers, `<Pascal>BatchOpRef`, `<Pascal>BatchIter<'a>`,
/// and `default_execute_<snake>_batch` when `m` has `>= 1` `#[batchable]` method.
pub(super) fn emit_rust_batch_core(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    emit_reply_decoders(out, batch, &snake, spec);
    emit_batch_builder(out, batch, &pascal, &snake, &hash_const, spec);
    emit_batch_op_ref_and_iter(out, batch, &pascal, &hash_const, spec);
    emit_default_execute_batch(out, batch, &pascal, &snake, &hash_const, spec);
}

fn emit_reply_decoders(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    snake: &str,
    spec: &HybridFileSpec,
) {
    if !batch.has_replies {
        return;
    }
    for bm in &batch.methods {
        if !bm.has_reply {
            continue;
        }
        let mn = rust_ident(&bm.method.name);
        let ok_ty = rust_owned_type(bm.ok_ty);
        let dec = wire_decode_expr("_nve_r", bm.ok_ty, spec, false);
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(
            out,
            "fn _nve_dec_{snake}_{mn}(_nve_r: &mut nve_abi::codec::ByteReader<'_>) -> {RESULT}<{ok_ty}, nve_abi::codec::CodecError> {{"
        );
        writeln!(out, "    {RESULT}::Ok({dec})");
        writeln!(out, "}}");
    }
    writeln!(out);
}

fn fixed_batch_op_size(
    params: &[crate::schema::hybrid::HybridParamSpec],
    spec: &HybridFileSpec,
) -> Option<usize> {
    let mut total = 2usize;
    for p in params {
        total = total.checked_add(fixed_wire_size(&p.ty, spec)?)?;
    }
    (total <= 64).then_some(total)
}

fn emit_batch_op_encode(
    out: &mut CodeWriter,
    bm: &crate::targets::batch_model::DirectBatchMethodSpec<'_>,
    spec: &HybridFileSpec,
) {
    if let Some(fixed_len) = fixed_batch_op_size(&bm.method.params, spec) {
        writeln!(
            out,
            "                let _nve_enc = nve_abi::codec::try_write_fixed::<{fixed_len}>(|_nve_w| {{"
        );
        writeln!(
            out,
            "                    nve_abi::codec::ByteSink::put_u16(_nve_w, {}u16)?;",
            bm.opcode
        );
        for p in &bm.method.params {
            emit_wire_encode_stmt(
                out,
                "                    ",
                "_nve_w",
                &rust_ident(&p.name),
                &p.ty,
                ValAccess::Param,
            );
        }
        writeln!(out, "                    {RESULT}::Ok(())");
        writeln!(
            out,
            "                }}).and_then(|_nve_fixed| nve_abi::codec::ByteSink::put_raw(&mut self.writer, &_nve_fixed));"
        );
    } else {
        writeln!(
            out,
            "                let _nve_enc = (|_nve_w: &mut nve_abi::codec::StackWriter<'_>| -> {RESULT}<(), nve_abi::codec::CodecError> {{"
        );
        writeln!(
            out,
            "                    nve_abi::codec::ByteSink::put_u16(_nve_w, {}u16)?;",
            bm.opcode
        );
        for p in &bm.method.params {
            emit_wire_encode_stmt(
                out,
                "                    ",
                "_nve_w",
                &rust_ident(&p.name),
                &p.ty,
                ValAccess::Param,
            );
        }
        writeln!(out, "                    {RESULT}::Ok(())");
        writeln!(out, "                }})(&mut self.writer);");
    }
}

fn emit_batch_builder(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    pascal: &str,
    snake: &str,
    hash_const: &str,
    spec: &HybridFileSpec,
) {
    writeln!(
        out,
        "/// Stack-first, reusable `#[batchable]` command-buffer builder for `{pascal}`."
    );
    writeln!(out, "pub struct {pascal}Batch<'a> {{");
    writeln!(out, "    writer: nve_abi::codec::StackWriter<'a>,");
    writeln!(out, "    op_count: u32,");
    writeln!(out, "    reply_count: u32,");
    writeln!(out, "    batch_gen: u32,");
    writeln!(out, "    encode_err: ::core::option::Option<nve_abi::NveModStatus>,");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "impl ::core::default::Default for {pascal}Batch<'static> {{");
    writeln!(out, "    #[inline]");
    writeln!(out, "    fn default() -> Self {{ Self::new() }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl {pascal}Batch<'static> {{");
    writeln!(out, "    #[must_use]");
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub fn new() -> Self {{ Self::with_capacity(256) }}");
    writeln!(out);
    writeln!(out, "    #[must_use]");
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub fn with_capacity(cap: usize) -> Self {{");
    writeln!(
        out,
        "        let mut writer = nve_abi::codec::StackWriter::with_capacity(cap.max(nve_abi::NVE_DIRECT_BATCH_HEADER_SIZE));"
    );
    writeln!(
        out,
        "        let encode_err = nve_abi::write_batch_header(&mut writer, 0, {hash_const}).err().map(|_| nve_abi::NveModStatus::Codec);"
    );
    writeln!(
        out,
        "        Self {{ writer, op_count: 0, reply_count: 0, batch_gen: nve_abi::next_batch_gen(), encode_err }}"
    );
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl<'a> {pascal}Batch<'a> {{");
    writeln!(
        out,
        "    /// Constructs a zero-allocation stack-backed batch inside `stack_buf` (spills automatically if exceeded)."
    );
    writeln!(out, "    #[must_use]");
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub fn new_in(stack_buf: &'a mut [u8]) -> Self {{");
    writeln!(out, "        let mut writer = nve_abi::codec::StackWriter::new(stack_buf);");
    writeln!(
        out,
        "        let encode_err = nve_abi::write_batch_header(&mut writer, 0, {hash_const}).err().map(|_| nve_abi::NveModStatus::Codec);"
    );
    writeln!(
        out,
        "        Self {{ writer, op_count: 0, reply_count: 0, batch_gen: nve_abi::next_batch_gen(), encode_err }}"
    );
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    /// Resets recorded operations while retaining heap capacity and advancing `batch_gen`."
    );
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub fn reset_batch(&mut self) {{");
    writeln!(out, "        self.writer.reset();");
    writeln!(out, "        self.op_count = 0;");
    writeln!(out, "        self.reply_count = 0;");
    writeln!(out, "        self.batch_gen = nve_abi::next_batch_gen();");
    writeln!(
        out,
        "        self.encode_err = nve_abi::write_batch_header(&mut self.writer, 0, {hash_const}).err().map(|_| nve_abi::NveModStatus::Codec);"
    );
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    #[must_use]");
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub const fn op_count(&self) -> u32 {{ self.op_count }}");
    writeln!(out);
    writeln!(out, "    #[must_use]");
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub const fn expected_replies(&self) -> u32 {{ self.reply_count }}");
    writeln!(out);
    writeln!(out, "    #[must_use]");
    writeln!(out, "    #[inline]");
    writeln!(
        out,
        "    pub const fn is_batch_empty(&self) -> bool {{ self.op_count == 0 && self.encode_err.is_none() }}"
    );
    writeln!(out);
    writeln!(out, "    #[must_use]");
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub const fn batch_gen(&self) -> u32 {{ self.batch_gen }}");
    writeln!(out);
    writeln!(
        out,
        "    /// Returns the framed command-buffer bytes (or `&[]` when empty), failing if any append overflowed."
    );
    writeln!(out, "    #[inline]");
    writeln!(
        out,
        "    pub fn batch_bytes(&self) -> {RESULT}<&[u8], nve_abi::NveModStatus> {{"
    );
    writeln!(
        out,
        "        if let ::core::option::Option::Some(_nve_e) = self.encode_err {{ return {RESULT}::Err(_nve_e); }}"
    );
    writeln!(out, "        if self.op_count == 0 {{ return {RESULT}::Ok(&[]); }}");
    writeln!(out, "        {RESULT}::Ok(self.writer.as_slice())");
    writeln!(out, "    }}");
    writeln!(out);

    for bm in &batch.methods {
        let mn = rust_ident(&bm.method.name);
        emit_doc_comments(out, "    ", bm.method.doc.as_deref());
        if bm.has_reply {
            let ok_ty = rust_owned_type(bm.ok_ty);
            writeln!(out, "    #[inline]");
            write!(out, "    pub fn {mn}(&mut self");
            for p in &bm.method.params {
                write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
            }
            writeln!(out, ") -> nve_abi::BatchReplyToken<{ok_ty}> {{");
            writeln!(out, "        let _nve_ridx = self.reply_count;");
            writeln!(out, "        if self.encode_err.is_none() {{");
            writeln!(
                out,
                "            if self.op_count >= nve_abi::NVE_DIRECT_BATCH_MAX_OPS {{"
            );
            writeln!(
                out,
                "                self.encode_err = ::core::option::Option::Some(nve_abi::NveModStatus::Codec);"
            );
            writeln!(out, "            }} else {{");
            emit_batch_op_encode(out, bm, spec);
            writeln!(
                out,
                "                if _nve_enc.is_err() || self.writer.len() > nve_abi::NVE_DIRECT_BATCH_MAX_BYTES {{"
            );
            writeln!(
                out,
                "                    self.encode_err = ::core::option::Option::Some(nve_abi::NveModStatus::Codec);"
            );
            writeln!(out, "                }} else {{");
            writeln!(out, "                    self.op_count += 1;");
            writeln!(out, "                    self.reply_count += 1;");
            writeln!(
                out,
                "                    if self.writer.patch_u32(4, self.op_count).is_err() {{ self.encode_err = ::core::option::Option::Some(nve_abi::NveModStatus::Codec); }}"
            );
            writeln!(out, "                }}");
            writeln!(out, "            }}");
            writeln!(out, "        }}");
            writeln!(
                out,
                "        nve_abi::BatchReplyToken::new(_nve_ridx, self.batch_gen, {}u16, _nve_dec_{snake}_{mn})",
                bm.opcode
            );
            writeln!(out, "    }}");
        } else {
            writeln!(out, "    #[inline]");
            write!(out, "    pub fn {mn}(&mut self");
            for p in &bm.method.params {
                write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
            }
            writeln!(out, ") -> &mut Self {{");
            writeln!(out, "        if self.encode_err.is_none() {{");
            writeln!(
                out,
                "            if self.op_count >= nve_abi::NVE_DIRECT_BATCH_MAX_OPS {{"
            );
            writeln!(
                out,
                "                self.encode_err = ::core::option::Option::Some(nve_abi::NveModStatus::Codec);"
            );
            writeln!(out, "            }} else {{");
            emit_batch_op_encode(out, bm, spec);
            writeln!(
                out,
                "                if _nve_enc.is_err() || self.writer.len() > nve_abi::NVE_DIRECT_BATCH_MAX_BYTES {{"
            );
            writeln!(
                out,
                "                    self.encode_err = ::core::option::Option::Some(nve_abi::NveModStatus::Codec);"
            );
            writeln!(out, "                }} else {{");
            writeln!(out, "                    self.op_count += 1;");
            writeln!(
                out,
                "                    if self.writer.patch_u32(4, self.op_count).is_err() {{ self.encode_err = ::core::option::Option::Some(nve_abi::NveModStatus::Codec); }}"
            );
            writeln!(out, "                }}");
            writeln!(out, "            }}");
            writeln!(out, "        }}");
            writeln!(out, "        self");
            writeln!(out, "    }}");
        }
        writeln!(out);
    }
    writeln!(out, "}}");
    writeln!(out);
}
