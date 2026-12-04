//! Rust `#[batchable]` zero-copy op iterator (`<Pascal>BatchOpRef` implementing `BatchOpDecode`,
//! `<Pascal>BatchIter<'a>` alias over `DirectBatchIter`) and `default_execute_<snake>_batch`
//! delegating directly to `DirectBatchIter`.

use crate::naming::{rust_ident, to_pascal_case};
use crate::schema::{HybridImpl, HybridType};
use crate::model::batch_model::DirectBatchSpec;
use crate::model::direct_model::DirectErrKind;
use crate::writer::CodeWriter;

use super::super::host::ops::rust_batch_err_type;
use super::super::super::type_map::{RESULT, rust_owned_type};
use super::super::super::wire::codec_gen::wire_decode_expr;
use super::super::super::GENERATED_ALLOW_ATTR;

fn batch_op_field_type(ty: &HybridType) -> String {
    match ty {
        HybridType::String => "&'a str".to_owned(),
        HybridType::Bytes => "&'a [u8]".to_owned(),
        other => rust_owned_type(other),
    }
}

pub(crate) fn emit_batch_op_ref_and_iter(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    pascal: &str,
    hash_const: &str,
) {
    let has_lt = batch.any_borrowed_param();
    let op_ref_decl = if has_lt {
        format!("{pascal}BatchOpRef<'a>")
    } else {
        format!("{pascal}BatchOpRef")
    };

    writeln!(out, "/// Borrowed decoded operation yielded by [`{pascal}BatchIter`].");
    writeln!(out, "#[derive(Debug)]");
    writeln!(out, "pub enum {op_ref_decl} {{");
    for bm in &batch.methods {
        let vname = to_pascal_case(&bm.method.name);
        if bm.method.params.is_empty() {
            writeln!(out, "    {vname},");
        } else {
            writeln!(out, "    {vname} {{");
            for p in &bm.method.params {
                writeln!(out, "        {}: {},", rust_ident(&p.name), batch_op_field_type(&p.ty));
            }
            writeln!(out, "    }},");
        }
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl<'a> nativeview_abi::BatchOpDecode<'a> for {op_ref_decl} {{");
    writeln!(out, "    #[inline]");
    writeln!(out, "    fn decode_op(_nv_r: &mut nativeview_abi::codec::ByteReader<'a>) -> {RESULT}<Self, nativeview_abi::codec::CodecError> {{");
    writeln!(out, "        let _nv_opcode = _nv_r.read_u16()?;");
    writeln!(out, "        match _nv_opcode {{");
    for bm in &batch.methods {
        let vname = to_pascal_case(&bm.method.name);
        if bm.method.params.is_empty() {
            writeln!(out, "            {}u16 => {RESULT}::Ok(Self::{vname}),", bm.opcode);
        } else {
            writeln!(out, "            {}u16 => {{", bm.opcode);
            for p in &bm.method.params {
                let pn = rust_ident(&p.name);
                let dec = wire_decode_expr("_nv_r", &p.ty, true);
                writeln!(out, "                let {pn} = {dec};");
            }
            let fields: Vec<String> = bm.method.params.iter().map(|p| rust_ident(&p.name)).collect();
            writeln!(out, "                {RESULT}::Ok(Self::{vname} {{ {} }})", fields.join(", "));
            writeln!(out, "            }}");
        }
    }
    writeln!(out, "            _ => {RESULT}::Err(nativeview_abi::codec::CodecError::BadVersion(_nv_opcode as u32)),");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "/// Zero-copy streaming decoder over a `{pascal}` command buffer.");
    writeln!(out, "pub type {pascal}BatchIter<'a> = nativeview_abi::DirectBatchIter<'a, {op_ref_decl}, {hash_const}>;");
    writeln!(out);
}

pub(crate) fn emit_default_execute_batch(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    pascal: &str,
    snake: &str,
) {
    let m = batch.module;
    let err_ty = rust_batch_err_type(&batch.err_kind, "");
    let is_host = m.implementation == HybridImpl::Host;
    let stateless = !is_host && m.stateless;

    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    let reply_sig = if batch.has_replies {
        ", on_replies: &mut dyn ::core::ops::FnMut(&[u8])"
    } else {
        ""
    };
    if is_host {
        let surf_sig = if m.surface_scoped { ", surface: nativeview_abi::SurfaceToken" } else { "" };
        writeln!(
            out,
            "pub fn default_execute_{snake}_batch<B: {pascal}Backend + ?Sized>(backend: &B{surf_sig}, cmds: &[u8]{reply_sig}) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
        );
    } else if stateless {
        writeln!(
            out,
            "pub fn default_execute_{snake}_batch<B: {pascal}Hybrid + ?Sized>(cmds: &[u8]{reply_sig}) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
        );
    } else {
        writeln!(
            out,
            "pub fn default_execute_{snake}_batch<B: {pascal}Hybrid + ?Sized>(backend: &mut B, cmds: &[u8]{reply_sig}) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
        );
    }

    writeln!(out, "    let _nv_iter = {pascal}BatchIter::parse(cmds).map_err(nativeview_abi::BatchError::protocol)?;");
    if batch.has_replies {
        writeln!(out, "    _nv_iter.execute_with_replies(on_replies, |_nv_idx, _nv_op, _nv_rw| match _nv_op {{");
    } else {
        writeln!(out, "    _nv_iter.try_for_each_exact(|_nv_idx, _nv_op| match _nv_op {{");
    }

    for bm in &batch.methods {
        let vname = to_pascal_case(&bm.method.name);
        let mn = rust_ident(&bm.method.name);
        let pnames: Vec<String> = bm.method.params.iter().map(|p| rust_ident(&p.name)).collect();
        let pat = if pnames.is_empty() {
            format!("{pascal}BatchOpRef::{vname}")
        } else {
            format!("{pascal}BatchOpRef::{vname} {{ {} }}", pnames.join(", "))
        };
        let call = if is_host {
            let mut host_args = Vec::new();
            if m.surface_scoped {
                host_args.push("surface".to_owned());
            }
            host_args.extend(pnames.iter().cloned());
            format!("backend.{mn}({})", host_args.join(", "))
        } else if stateless {
            format!("<B as {pascal}Hybrid>::{mn}({})", pnames.join(", "))
        } else if pnames.is_empty() {
            format!("<B as {pascal}Hybrid>::{mn}(backend)")
        } else {
            format!("<B as {pascal}Hybrid>::{mn}(backend, {})", pnames.join(", "))
        };

        if batch.has_replies {
            if bm.has_reply {
                let ok_stmt = if bm.ret.err == DirectErrKind::None {
                    format!("let _nv_ok = {call};")
                } else {
                    format!("let _nv_ok = {call}.map_err(|_e| nativeview_abi::BatchError::op(_nv_idx, _e))?;")
                };
                writeln!(
                    out,
                    "        {pat} => {{ {ok_stmt} _nv_rw.write_reply({}u16, |_nv_w| nativeview_abi::codec::NvEncode::encode(&_nv_ok, _nv_w)).map_err(|_| nativeview_abi::BatchError::protocol_at(_nv_idx, nativeview_abi::NvModStatus::Codec)) }}",
                    bm.opcode
                );
            } else if bm.ret.err == DirectErrKind::None {
                writeln!(out, "        {pat} => {{ {call}; {RESULT}::Ok(()) }}");
            } else {
                writeln!(out, "        {pat} => {call}.map_err(|_e| nativeview_abi::BatchError::op(_nv_idx, _e)),");
            }
        } else if bm.ret.err == DirectErrKind::None {
            writeln!(out, "        {pat} => {{ {call}; {RESULT}::Ok(()) }}");
        } else {
            writeln!(out, "        {pat} => {call},");
        }
    }

    writeln!(out, "    }})");
    writeln!(out, "}}");
    writeln!(out);
}
