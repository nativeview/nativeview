//! Rust `#[batchable]` zero-copy op iterator (`<Pascal>BatchOpRef` / `<Pascal>BatchIter<'a>`)
//! and default executor (`default_execute_<snake>_batch`) shared by `impl = "host"` and `impl = "rust"`.

use crate::naming::{rust_ident, to_pascal_case};
use crate::schema::hybrid::{HybridFileSpec, HybridImpl, HybridType};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::DirectErrKind;
use crate::writer::CodeWriter;

use super::direct_host_ops::rust_batch_err_type;
use super::type_map::{RESULT, rust_owned_type};
use super::wire_codec_gen::{ValAccess, emit_wire_encode_stmt, wire_decode_expr};
use super::GENERATED_ALLOW_ATTR;

fn batch_op_field_type(ty: &HybridType) -> String {
    match ty {
        HybridType::String => "&'a str".to_owned(),
        HybridType::Bytes => "&'a [u8]".to_owned(),
        other => rust_owned_type(other),
    }
}

pub(super) fn emit_batch_op_ref_and_iter(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    pascal: &str,
    hash_const: &str,
    spec: &HybridFileSpec,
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
                writeln!(
                    out,
                    "        {}: {},",
                    rust_ident(&p.name),
                    batch_op_field_type(&p.ty)
                );
            }
            writeln!(out, "    }},");
        }
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "/// Zero-copy streaming decoder over a `{pascal}` command buffer."
    );
    writeln!(out, "pub struct {pascal}BatchIter<'a> {{");
    writeln!(out, "    reader: nve_abi::codec::ByteReader<'a>,");
    writeln!(out, "    remaining: u32,");
    writeln!(out, "    index: u32,");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl<'a> {pascal}BatchIter<'a> {{");
    writeln!(out, "    #[inline]");
    writeln!(
        out,
        "    pub fn parse(cmds: &'a [u8]) -> {RESULT}<Self, nve_abi::NveModStatus> {{"
    );
    writeln!(
        out,
        "        let (remaining, reader) = nve_abi::read_batch_header(cmds, {hash_const})?;"
    );
    writeln!(out, "        {RESULT}::Ok(Self {{ reader, remaining, index: 0 }})");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    #[must_use]");
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub const fn remaining_ops(&self) -> u32 {{ self.remaining }}");
    writeln!(out);
    writeln!(out, "    #[must_use]");
    writeln!(out, "    #[inline]");
    writeln!(out, "    pub const fn next_index(&self) -> u32 {{ self.index }}");
    writeln!(out);
    writeln!(out, "    #[inline]");
    writeln!(
        out,
        "    pub fn finish(self) -> {RESULT}<(), nve_abi::NveModStatus> {{"
    );
    writeln!(
        out,
        "        if self.remaining != 0 || self.reader.finish().is_err() {{ {RESULT}::Err(nve_abi::NveModStatus::Codec) }} else {{ {RESULT}::Ok(()) }}"
    );
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    #[inline]");
    writeln!(
        out,
        "    fn decode_next(&mut self) -> {RESULT}<{op_ref_decl}, nve_abi::codec::CodecError> {{"
    );
    writeln!(out, "        let _nve_r = &mut self.reader;");
    writeln!(out, "        let _nve_opcode = _nve_r.read_u16()?;");
    writeln!(out, "        match _nve_opcode {{");
    for bm in &batch.methods {
        let vname = to_pascal_case(&bm.method.name);
        if bm.method.params.is_empty() {
            writeln!(
                out,
                "            {}u16 => {RESULT}::Ok({pascal}BatchOpRef::{vname}),",
                bm.opcode
            );
        } else {
            writeln!(out, "            {}u16 => {{", bm.opcode);
            for p in &bm.method.params {
                let pn = rust_ident(&p.name);
                let dec = wire_decode_expr("_nve_r", &p.ty, spec, true);
                writeln!(out, "                let {pn} = {dec};");
            }
            let fields: Vec<String> = bm.method.params.iter().map(|p| rust_ident(&p.name)).collect();
            writeln!(
                out,
                "                {RESULT}::Ok({pascal}BatchOpRef::{vname} {{ {} }})",
                fields.join(", ")
            );
            writeln!(out, "            }}");
        }
    }
    writeln!(
        out,
        "            _ => {RESULT}::Err(nve_abi::codec::CodecError::BadVersion(_nve_opcode as u32)),"
    );
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(
        out,
        "    /// Consumes every op, updates panic attribution (`set_current_batch_op`), and asserts zero trailing bytes."
    );
    writeln!(out, "    #[inline]");
    writeln!(
        out,
        "    pub fn try_for_each_exact<E, F>(mut self, mut f: F) -> {RESULT}<(), nve_abi::BatchError<E>>"
    );
    writeln!(out, "    where");
    writeln!(
        out,
        "        F: ::core::ops::FnMut(u32, {op_ref_decl}) -> {RESULT}<(), E>,"
    );
    writeln!(out, "    {{");
    writeln!(out, "        while self.remaining > 0 {{");
    writeln!(out, "            let _nve_idx = self.index;");
    writeln!(out, "            self.remaining -= 1;");
    writeln!(out, "            self.index += 1;");
    writeln!(out, "            nve_abi::set_current_batch_op(_nve_idx);");
    writeln!(out, "            let _nve_op = match self.decode_next() {{");
    writeln!(out, "                {RESULT}::Ok(_v) => _v,");
    writeln!(out, "                {RESULT}::Err(_) => {{");
    writeln!(
        out,
        "                    nve_abi::set_current_batch_op(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX);"
    );
    writeln!(
        out,
        "                    return {RESULT}::Err(nve_abi::BatchError::protocol_at(_nve_idx, nve_abi::NveModStatus::Codec));"
    );
    writeln!(out, "                }}");
    writeln!(out, "            }};");
    writeln!(out, "            if let {RESULT}::Err(_nve_e) = f(_nve_idx, _nve_op) {{");
    writeln!(
        out,
        "                return {RESULT}::Err(nve_abi::BatchError::op(_nve_idx, _nve_e));"
    );
    writeln!(out, "            }}");
    writeln!(out, "        }}");
    writeln!(
        out,
        "        nve_abi::set_current_batch_op(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX);"
    );
    writeln!(out, "        self.finish().map_err(nve_abi::BatchError::protocol)");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl<'a> ::core::iter::Iterator for {pascal}BatchIter<'a> {{");
    writeln!(
        out,
        "    type Item = {RESULT}<(u32, {op_ref_decl}), (u32, nve_abi::NveModStatus)>;"
    );
    writeln!(out, "    #[inline]");
    writeln!(out, "    fn next(&mut self) -> ::core::option::Option<Self::Item> {{");
    writeln!(
        out,
        "        if self.remaining == 0 {{ return ::core::option::Option::None; }}"
    );
    writeln!(out, "        let _nve_idx = self.index;");
    writeln!(out, "        self.remaining -= 1;");
    writeln!(out, "        self.index += 1;");
    writeln!(out, "        match self.decode_next() {{");
    writeln!(
        out,
        "            {RESULT}::Ok(_v) => ::core::option::Option::Some({RESULT}::Ok((_nve_idx, _v))),"
    );
    writeln!(out, "            {RESULT}::Err(_) => {{");
    writeln!(out, "                self.remaining = 0;");
    writeln!(
        out,
        "                ::core::option::Option::Some({RESULT}::Err((_nve_idx, nve_abi::NveModStatus::Codec)))"
    );
    writeln!(out, "            }}");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);
}

pub(super) fn emit_default_execute_batch(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    pascal: &str,
    snake: &str,
    hash_const: &str,
    spec: &HybridFileSpec,
) {
    let m = batch.module;
    let err_ty = rust_batch_err_type(&batch.err_kind, "");
    let is_host = m.implementation == HybridImpl::Host;
    let stateless = !is_host && m.stateless;

    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    if is_host {
        let surf_sig = if m.surface_scoped { ", surface: nve_abi::SurfaceToken" } else { "" };
        if batch.has_replies {
            writeln!(
                out,
                "pub fn default_execute_{snake}_batch<B: {pascal}Backend + ?Sized>(backend: &B{surf_sig}, cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
            );
        } else {
            writeln!(
                out,
                "pub fn default_execute_{snake}_batch<B: {pascal}Backend + ?Sized>(backend: &B{surf_sig}, cmds: &[u8]) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
            );
        }
    } else if stateless {
        if batch.has_replies {
            writeln!(
                out,
                "pub fn default_execute_{snake}_batch<B: {pascal}Hybrid + ?Sized>(cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
            );
        } else {
            writeln!(
                out,
                "pub fn default_execute_{snake}_batch<B: {pascal}Hybrid + ?Sized>(cmds: &[u8]) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
            );
        }
    } else if batch.has_replies {
        writeln!(
            out,
            "pub fn default_execute_{snake}_batch<B: {pascal}Hybrid + ?Sized>(backend: &mut B, cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
    } else {
        writeln!(
            out,
            "pub fn default_execute_{snake}_batch<B: {pascal}Hybrid + ?Sized>(backend: &mut B, cmds: &[u8]) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
    }

    writeln!(
        out,
        "    let (_nve_count, mut _nve_r_owned) = nve_abi::read_batch_header(cmds, {hash_const}).map_err(nve_abi::BatchError::protocol)?;"
    );
    writeln!(out, "    let _nve_r = &mut _nve_r_owned;");
    if batch.has_replies {
        writeln!(out, "    if _nve_count == 0 {{");
        writeln!(out, "        on_replies(&[]);");
        writeln!(out, "        return {RESULT}::Ok(());");
        writeln!(out, "    }}");
        writeln!(out, "    let mut _nve_rstack = [0u8; 512];");
        writeln!(
            out,
            "    let mut _nve_rw = nve_abi::BatchReplyWriter::new(&mut _nve_rstack);"
        );
    }

    writeln!(out, "    for _nve_idx in 0.._nve_count {{");
    writeln!(out, "        nve_abi::set_current_batch_op(_nve_idx);");
    writeln!(
        out,
        "        let _nve_opcode = match _nve_r.read_u16() {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => {{ nve_abi::set_current_batch_op(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX); return {RESULT}::Err(nve_abi::BatchError::protocol_at(_nve_idx, nve_abi::NveModStatus::Codec)); }} }};"
    );
    writeln!(out, "        match _nve_opcode {{");
    for bm in &batch.methods {
        let mn = rust_ident(&bm.method.name);
        let pnames: Vec<String> = bm.method.params.iter().map(|p| rust_ident(&p.name)).collect();
        writeln!(out, "            {}u16 => {{", bm.opcode);
        for p in &bm.method.params {
            let pn = rust_ident(&p.name);
            let dec = wire_decode_expr("_nve_r", &p.ty, spec, true);
            writeln!(
                out,
                "                let {pn} = match (|| -> {RESULT}<_, nve_abi::codec::CodecError> {{ {RESULT}::Ok({dec}) }})() {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => {{ nve_abi::set_current_batch_op(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX); return {RESULT}::Err(nve_abi::BatchError::protocol_at(_nve_idx, nve_abi::NveModStatus::Codec)); }} }};"
            );
        }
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
        if bm.ret.err == DirectErrKind::None {
            writeln!(out, "                let _nve_ok = {call};");
        } else {
            writeln!(
                out,
                "                let _nve_ok = match {call} {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => return {RESULT}::Err(nve_abi::BatchError::op(_nve_idx, _e)) }};"
            );
        }
        if bm.has_reply {
            writeln!(
                out,
                "                if _nve_rw.write_reply({}u16, |_nve_w| {{",
                bm.opcode
            );
            emit_wire_encode_stmt(
                out,
                "                    ",
                "_nve_w",
                "_nve_ok",
                bm.ok_ty,
                ValAccess::Owned,
            );
            writeln!(out, "                    {RESULT}::Ok(())");
            writeln!(out, "                }}).is_err() {{");
            writeln!(
                out,
                "                    return {RESULT}::Err(nve_abi::BatchError::protocol_at(_nve_idx, nve_abi::NveModStatus::Codec));"
            );
            writeln!(out, "                }}");
        }
        writeln!(out, "            }}");
    }
    writeln!(
        out,
        "            _ => {{ nve_abi::set_current_batch_op(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX); return {RESULT}::Err(nve_abi::BatchError::protocol_at(_nve_idx, nve_abi::NveModStatus::Codec)); }}"
    );
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(
        out,
        "    nve_abi::set_current_batch_op(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX);"
    );
    writeln!(
        out,
        "    if _nve_r_owned.finish().is_err() {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec)); }}"
    );
    if batch.has_replies {
        writeln!(
            out,
            "    let _nve_reply_bytes = _nve_rw.finish().map_err(|_| nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec))?;"
        );
        writeln!(out, "    on_replies(_nve_reply_bytes);");
    }
    writeln!(out, "    {RESULT}::Ok(())");
    writeln!(out, "}}");
    writeln!(out);
}
