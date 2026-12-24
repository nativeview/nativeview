//! Rust `#[batchable]` command-buffer builder (`<Pascal>Batch<'a>` wrapping `DirectBatchBuf`),
//! zero-copy op iterator (`<Pascal>BatchOpRef` / `<Pascal>BatchIter<'a>`), and default executor
//! (`default_execute_<snake>_batch`) shared across both `impl = "host"` and `impl = "rust"`.

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::{HybridFileSpec, HybridType};
use crate::model::batch::DirectBatchSpec;
use crate::model::direct::{fixed_wire_size, mod_schema_hash_const};
use crate::writer::CodeWriter;

pub(crate) mod exec;
pub(crate) mod transport;
pub(crate) mod wire_emitter;

use exec::{emit_batch_op_ref_and_iter, emit_default_execute_batch};
use super::super::type_map::{RESULT, rust_concrete_param_type, rust_owned_type};
use super::super::wire::codec_gen::{emit_wire_encode_stmt, wire_decode_expr};
use super::super::{emit_doc_comments, GENERATED_ALLOW_ATTR};

/// Emits `<Pascal>Batch<'a>`, reply decoder fn pointers, `<Pascal>BatchOpRef`, `<Pascal>BatchIter<'a>`,
/// and `default_execute_<snake>_batch` when `m` has `>= 1` `#[batchable]` method.
pub(crate) fn emit_rust_batch_core(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    emit_reply_decoders(out, batch, &snake);
    emit_batch_builder(out, batch, &pascal, &snake, &hash_const, spec);
    emit_batch_op_ref_and_iter(out, batch, &pascal, &hash_const);
    emit_default_execute_batch(out, batch, &pascal, &snake);
}

fn emit_reply_decoders(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    snake: &str,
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
        let dec = wire_decode_expr("_nv_r", bm.ok_ty, false);
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        writeln!(
            out,
            "fn _nv_dec_{snake}_{mn}(_nv_r: &mut nativeview_abi::codec::ByteReader<'_>) -> {RESULT}<{ok_ty}, nativeview_abi::codec::CodecError> {{ {RESULT}::Ok({dec}) }}"
        );
    }
    writeln!(out);
}

fn fixed_batch_op_size(
    params: &[crate::schema::HybridParamSpec],
    spec: &HybridFileSpec,
) -> Option<usize> {
    let mut total = 2usize;
    for p in params {
        total = total.checked_add(fixed_wire_size(&p.ty, spec)?)?;
    }
    (total <= 64).then_some(total)
}

fn emit_batch_op_closure(
    out: &mut CodeWriter,
    bm: &crate::model::batch::DirectBatchMethodSpec<'_>,
    indent: &str,
) {
    writeln!(out, "{indent}nativeview_abi::codec::ByteSink::put_u16(_nv_w, {}u16)?;", bm.opcode);
    for p in &bm.method.params {
        let pn = rust_ident(&p.name);
        let expr = if matches!(p.ty, HybridType::Bytes) {
            format!("{pn}.as_ref()")
        } else {
            pn
        };
        emit_wire_encode_stmt(out, indent, "_nv_w", &expr, &p.ty);
    }
    writeln!(out, "{indent}{RESULT}::Ok(())");
}

fn emit_batch_builder(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    pascal: &str,
    snake: &str,
    hash_const: &str,
    spec: &HybridFileSpec,
) {
    writeln!(out, "/// Stack-first, reusable `#[batchable]` command-buffer builder for `{pascal}`.");
    writeln!(out, "pub struct {pascal}Batch<'a>(nativeview_abi::DirectBatchBuf<'a, {hash_const}>);");
    writeln!(out);
    writeln!(out, "impl ::core::default::Default for {pascal}Batch<'static> {{");
    writeln!(out, "    #[inline] fn default() -> Self {{ Self::new() }}");
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl {pascal}Batch<'static> {{");
    writeln!(out, "    #[must_use] #[inline] pub fn new() -> Self {{ Self(nativeview_abi::DirectBatchBuf::new()) }}");
    writeln!(out, "    #[must_use] #[inline] pub fn with_capacity(cap: usize) -> Self {{ Self(nativeview_abi::DirectBatchBuf::with_capacity(cap)) }}");
    writeln!(out, "}}");
    writeln!(out);
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl<'a> {pascal}Batch<'a> {{");
    writeln!(out, "    #[must_use] #[inline] pub fn new_in(stack_buf: &'a mut [u8]) -> Self {{ Self(nativeview_abi::DirectBatchBuf::new_in(stack_buf)) }}");
    writeln!(out, "    #[inline] pub fn reset_batch(&mut self) {{ self.0.reset(); }}");
    writeln!(out, "    #[must_use] #[inline] pub const fn op_count(&self) -> u32 {{ self.0.op_count() }}");
    writeln!(out, "    #[must_use] #[inline] pub const fn expected_replies(&self) -> u32 {{ self.0.expected_replies() }}");
    writeln!(out, "    #[must_use] #[inline] pub const fn is_batch_empty(&self) -> bool {{ self.0.is_empty() }}");
    writeln!(out, "    #[must_use] #[inline] pub const fn batch_gen(&self) -> u32 {{ self.0.batch_gen() }}");
    writeln!(out, "    #[inline] pub fn batch_bytes(&self) -> {RESULT}<&[u8], nativeview_abi::NvModStatus> {{ self.0.as_bytes() }}");
    writeln!(out);

    for bm in &batch.methods {
        let mn = rust_ident(&bm.method.name);
        let fixed_len = fixed_batch_op_size(&bm.method.params, spec);
        emit_doc_comments(out, "    ", bm.method.doc.as_deref());
        writeln!(out, "    #[inline]");
        write!(out, "    pub fn {mn}(&mut self");
        for p in &bm.method.params {
            write!(out, ", {}: {}", rust_ident(&p.name), rust_concrete_param_type(&p.ty));
        }
        if bm.has_reply {
            let ok_ty = rust_owned_type(bm.ok_ty);
            writeln!(out, ") -> nativeview_abi::BatchReplyToken<{ok_ty}> {{");
            if let Some(n) = fixed_len {
                writeln!(out, "        self.0.push_fixed_reply_op::<{n}, _>({}u16, _nv_dec_{snake}_{mn}, |_nv_w| {{", bm.opcode);
            } else {
                writeln!(out, "        self.0.push_reply_op({}u16, _nv_dec_{snake}_{mn}, |_nv_w| {{", bm.opcode);
            }
            emit_batch_op_closure(out, bm, "            ");
            writeln!(out, "        }})");
            writeln!(out, "    }}");
        } else {
            writeln!(out, ") -> &mut Self {{");
            if let Some(n) = fixed_len {
                writeln!(out, "        self.0.push_fixed_void_op::<{n}>(|_nv_w| {{");
            } else {
                writeln!(out, "        self.0.push_void_op(|_nv_w| {{");
            }
            emit_batch_op_closure(out, bm, "            ");
            writeln!(out, "        }});");
            writeln!(out, "        self");
            writeln!(out, "    }}");
        }
    }
    writeln!(out, "}}");
    writeln!(out);
}
