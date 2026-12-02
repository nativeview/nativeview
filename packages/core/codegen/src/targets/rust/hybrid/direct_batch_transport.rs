//! Rust `#[batchable]` direct C-ABI transport glue:
//! - `Direct<Pascal>Client` inherent `submit_batch` / `batch` / `submit_batch_with` / `batch_with`
//!   plus `<Pascal>Backend::execute_batch` pass-through (enabling `wire_to_direct_<snake>` batching)
//! - `box_<snake>_host_ops` `_nve_op_submit_batch` C-ABI thunk
//! - `export_<snake>_direct!` native + `wasm32` `nve_mod_<snake>_submit_batch` exports.

use crate::naming::to_pascal_case;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{DirectErrKind, mod_c_fn_name};
use crate::writer::CodeWriter;

use super::direct_host_ops::rust_batch_err_type;
use super::type_map::RESULT;

fn rust_batch_map_op_err_closure(err: &DirectErrKind, prefix: &str) -> String {
    match err {
        DirectErrKind::ModStatus | DirectErrKind::None => {
            "|_nve_c| nve_abi::NveModStatus::try_from_i32(_nve_c).filter(|&_s| nve_abi::is_batch_op_status(_s))".to_owned()
        }
        DirectErrKind::CustomEnum(name) => format!(
            "|_nve_c| if nve_abi::NveModStatus::try_from_i32(_nve_c).is_some_and(nve_abi::is_batch_protocol_status) {{ ::core::option::Option::None }} else {{ {prefix}{name}::from_i32(_nve_c) }}"
        ),
        DirectErrKind::String => "|_| ::core::option::Option::None".to_owned(),
    }
}

fn rust_batch_err_to_status_stmt(
    out: &mut CodeWriter,
    indent: &str,
    err: &DirectErrKind,
    uses_err_sink: bool,
) {
    writeln!(out, "{indent}nve_abi::BatchError::Protocol {{ op_index, status }} => {{");
    writeln!(
        out,
        "{indent}    nve_abi::set_current_batch_op(op_index.unwrap_or(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX));"
    );
    writeln!(out, "{indent}    status.as_i32()");
    writeln!(out, "{indent}}}");
    writeln!(out, "{indent}nve_abi::BatchError::Op {{ index, error }} => {{");
    writeln!(out, "{indent}    nve_abi::set_current_batch_op(index);");
    match err {
        DirectErrKind::ModStatus | DirectErrKind::None => {
            writeln!(out, "{indent}    error.as_i32()");
        }
        DirectErrKind::CustomEnum(_) => {
            writeln!(out, "{indent}    error.to_i32()");
        }
        DirectErrKind::String => {
            if uses_err_sink {
                writeln!(
                    out,
                    "{indent}    unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_err, _nve_err_ctx, error.as_bytes()); }}"
                );
            }
            writeln!(out, "{indent}    nve_abi::NveModStatus::ErrMessage.as_i32()");
        }
    }
    writeln!(out, "{indent}}}");
    writeln!(out, "{indent}nve_abi::BatchError::WrongBatch => {{");
    writeln!(
        out,
        "{indent}    nve_abi::set_current_batch_op(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX);"
    );
    writeln!(out, "{indent}    nve_abi::NveModStatus::Codec.as_i32()");
    writeln!(out, "{indent}}}");
}

/// Emits inherent `submit_batch` / `batch` / `submit_batch_with` / `batch_with` on `Direct<Pascal>Client`.
pub(super) fn emit_direct_client_batch_methods(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let pascal = to_pascal_case(&batch.module.name);
    let err_ty = rust_batch_err_type(&batch.err_kind, "");

    if batch.has_replies {
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn submit_batch_with<R>(&self, batch: &{pascal}Batch<'_>, read: impl ::core::ops::FnOnce(nve_abi::BatchReplyTable<'_>) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>>) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "        let _nve_cmds = batch.batch_bytes().map_err(nve_abi::BatchError::protocol)?;"
        );
        writeln!(
            out,
            "        if _nve_cmds.is_empty() {{ return read(nve_abi::BatchReplyTable::empty(batch.batch_gen())); }}"
        );
        writeln!(out, "        let _nve_ops = unsafe {{ &*self.ops }};");
        writeln!(
            out,
            "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.submit_batch else {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Unsupported)); }};"
        );
        if batch.uses_err_sink() {
            writeln!(out, "        nve_abi::direct_call_batch_replies_string_err(");
            writeln!(out, "            batch.batch_gen(),");
            writeln!(out, "            batch.expected_replies(),");
            writeln!(
                out,
                "            |_nve_fop, _nve_ok_cb, _nve_ok_ctx, _nve_err_cb, _nve_err_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, self.surface, nve_abi::slab_ptr(_nve_cmds), _nve_cmds.len(), _nve_fop, ::core::option::Option::Some(_nve_ok_cb), _nve_ok_ctx, ::core::option::Option::Some(_nve_err_cb), _nve_err_ctx) }},"
            );
            writeln!(out, "            read,");
            writeln!(out, "        )");
        } else {
            let map_op = rust_batch_map_op_err_closure(&batch.err_kind, "");
            writeln!(out, "        nve_abi::direct_call_batch_replies(");
            writeln!(out, "            batch.batch_gen(),");
            writeln!(out, "            batch.expected_replies(),");
            writeln!(
                out,
                "            |_nve_fop, _nve_ok_cb, _nve_ok_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, self.surface, nve_abi::slab_ptr(_nve_cmds), _nve_cmds.len(), _nve_fop, ::core::option::Option::Some(_nve_ok_cb), _nve_ok_ctx) }},"
            );
            writeln!(out, "            {map_op},");
            writeln!(out, "            read,");
            writeln!(out, "        )");
        }
        writeln!(out, "    }}");
        writeln!(out);

        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn submit_batch(&self, batch: &{pascal}Batch<'_>) -> {RESULT}<nve_abi::OwnedBatchReplies, nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "        self.submit_batch_with(batch, |_nve_t| {RESULT}::Ok(_nve_t.to_owned()))"
        );
        writeln!(out, "    }}");
        writeln!(out);

        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn batch_with<T, R>(&self, build: impl ::core::ops::FnOnce(&mut {pascal}Batch<'_>) -> T, read: impl ::core::ops::FnOnce(nve_abi::BatchReplyTable<'_>, T) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>>) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "        let mut _nve_stack = [0u8; 256];");
        writeln!(out, "        let mut _nve_b = {pascal}Batch::new_in(&mut _nve_stack);");
        writeln!(out, "        let _nve_tokens = build(&mut _nve_b);");
        writeln!(
            out,
            "        self.submit_batch_with(&_nve_b, |_nve_t| read(_nve_t, _nve_tokens))"
        );
        writeln!(out, "    }}");
        writeln!(out);

        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn batch<T>(&self, build: impl ::core::ops::FnOnce(&mut {pascal}Batch<'_>) -> T) -> {RESULT}<(nve_abi::OwnedBatchReplies, T), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "        self.batch_with(build, |_nve_t, _nve_tok| {RESULT}::Ok((_nve_t.to_owned(), _nve_tok)))"
        );
        writeln!(out, "    }}");
    } else {
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn submit_batch(&self, batch: &{pascal}Batch<'_>) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "        let _nve_cmds = batch.batch_bytes().map_err(nve_abi::BatchError::protocol)?;"
        );
        writeln!(out, "        if _nve_cmds.is_empty() {{ return {RESULT}::Ok(()); }}");
        writeln!(out, "        let _nve_ops = unsafe {{ &*self.ops }};");
        writeln!(
            out,
            "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.submit_batch else {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Unsupported)); }};"
        );
        if batch.uses_err_sink() {
            writeln!(
                out,
                "        nve_abi::direct_call_batch_void_string_err(|_nve_fop, _nve_err_cb, _nve_err_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, self.surface, nve_abi::slab_ptr(_nve_cmds), _nve_cmds.len(), _nve_fop, ::core::option::Option::Some(_nve_err_cb), _nve_err_ctx) }})"
            );
        } else {
            let map_op = rust_batch_map_op_err_closure(&batch.err_kind, "");
            writeln!(
                out,
                "        nve_abi::direct_call_batch_void(|_nve_fop| unsafe {{ _nve_fn(_nve_ops.host_ctx, self.surface, nve_abi::slab_ptr(_nve_cmds), _nve_cmds.len(), _nve_fop) }}, {map_op})"
            );
        }
        writeln!(out, "    }}");
        writeln!(out);

        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn batch(&self, build: impl ::core::ops::FnOnce(&mut {pascal}Batch<'_>)) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "        let mut _nve_stack = [0u8; 256];");
        writeln!(out, "        let mut _nve_b = {pascal}Batch::new_in(&mut _nve_stack);");
        writeln!(out, "        build(&mut _nve_b);");
        writeln!(out, "        self.submit_batch(&_nve_b)");
        writeln!(out, "    }}");
    }
}

/// Emits `<Pascal>Backend::execute_batch` on `Direct<Pascal>Client` so `wire_to_direct_<snake>`
/// forwards command-buffer bytes straight through `ops.submit_batch` with zero re-parsing.
pub(super) fn emit_direct_client_execute_batch_impl(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let err_ty = rust_batch_err_type(&batch.err_kind, "");
    let surf_sig = if batch.module.surface_scoped { ", surface: nve_abi::SurfaceToken" } else { "" };
    let surf_expr = if batch.module.surface_scoped { "surface.canonicalize()" } else { "self.surface" };
    if batch.has_replies {
        writeln!(
            out,
            "    fn execute_batch(&self{surf_sig}, cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "        if cmds.is_empty() {{ on_replies(&[]); return {RESULT}::Ok(()); }}"
        );
        writeln!(out, "        let _nve_ops = unsafe {{ &*self.ops }};");
        writeln!(
            out,
            "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.submit_batch else {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Unsupported)); }};"
        );
        writeln!(out, "        let mut _nve_fop = nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX;");
        writeln!(out, "        let mut _nve_ok_called = false;");
        writeln!(out, "        let mut _nve_ok_overflow = false;");
        writeln!(out, "        let mut _nve_ok_stack = [0u8; 512];");
        writeln!(out, "        let mut _nve_ok_buf = nve_abi::codec::StackWriter::new(&mut _nve_ok_stack);");
        if batch.uses_err_sink() {
            writeln!(
                out,
                "        let mut _nve_err_msg: ::core::option::Option<::std::string::String> = ::core::option::Option::None;"
            );
            writeln!(out, "        let _nve_outer = nve_abi::with_bytes_sink_once(|_nve_b| {{ _nve_ok_called = true; if _nve_b.len() > nve_abi::NVE_DIRECT_BATCH_MAX_BYTES || nve_abi::codec::ByteSink::put_raw(&mut _nve_ok_buf, _nve_b).is_err() {{ _nve_ok_overflow = true; }} }}, |_nve_ok_cb, _nve_ok_ctx| {{");
            writeln!(out, "            nve_abi::with_bytes_sink_once(|_nve_eb| {{ _nve_err_msg = ::core::option::Option::Some(::std::string::String::from_utf8_lossy(_nve_eb).into_owned()); }}, |_nve_err_cb, _nve_err_ctx| unsafe {{");
            writeln!(out, "                _nve_fn(_nve_ops.host_ctx, {surf_expr}, nve_abi::slab_ptr(cmds), cmds.len(), &mut _nve_fop, ::core::option::Option::Some(_nve_ok_cb), _nve_ok_ctx, ::core::option::Option::Some(_nve_err_cb), _nve_err_ctx)");
            writeln!(out, "            }})");
            writeln!(out, "        }});");
            writeln!(out, "        let _nve_st = match _nve_outer {{ {RESULT}::Ok({RESULT}::Ok(_s)) => _s, _ => return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec)) }};");
            writeln!(out, "        if _nve_st < 0 {{");
            writeln!(out, "            if _nve_ok_called {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec)); }}");
            writeln!(out, "            let _nve_oi = (_nve_fop != nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX).then_some(_nve_fop);");
            writeln!(out, "            if let (::core::option::Option::Some(_i), ::core::option::Option::Some(_e)) = (_nve_oi, _nve_err_msg) {{ return {RESULT}::Err(nve_abi::BatchError::Op {{ index: _i, error: _e }}); }}");
            writeln!(out, "            return {RESULT}::Err(nve_abi::BatchError::Protocol {{ op_index: _nve_oi, status: nve_abi::NveModStatus::from_i32(_nve_st).or_codec_err() }});");
            writeln!(out, "        }}");
            writeln!(out, "        if _nve_st != nve_abi::NveModStatus::Ok.as_i32() || !_nve_ok_called || _nve_ok_overflow || _nve_err_msg.is_some() {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec)); }}");
            writeln!(out, "        on_replies(_nve_ok_buf.as_slice());");
            writeln!(out, "        {RESULT}::Ok(())");
        } else {
            let map_op = rust_batch_map_op_err_closure(&batch.err_kind, "");
            writeln!(out, "        let _nve_st = match nve_abi::with_bytes_sink_once(|_nve_b| {{ _nve_ok_called = true; if _nve_b.len() > nve_abi::NVE_DIRECT_BATCH_MAX_BYTES || nve_abi::codec::ByteSink::put_raw(&mut _nve_ok_buf, _nve_b).is_err() {{ _nve_ok_overflow = true; }} }}, |_nve_ok_cb, _nve_ok_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, {surf_expr}, nve_abi::slab_ptr(cmds), cmds.len(), &mut _nve_fop, ::core::option::Option::Some(_nve_ok_cb), _nve_ok_ctx) }}) {{ {RESULT}::Ok(_s) => _s, {RESULT}::Err(_) => return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec)) }};");
            writeln!(out, "        if _nve_st < 0 {{");
            writeln!(out, "            if _nve_ok_called {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec)); }}");
            writeln!(out, "            let _nve_oi = (_nve_fop != nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX).then_some(_nve_fop);");
            writeln!(out, "            if let ::core::option::Option::Some(_i) = _nve_oi && let ::core::option::Option::Some(_e) = ({map_op})(_nve_st) {{ return {RESULT}::Err(nve_abi::BatchError::Op {{ index: _i, error: _e }}); }}");
            writeln!(out, "            return {RESULT}::Err(nve_abi::BatchError::Protocol {{ op_index: _nve_oi, status: nve_abi::NveModStatus::from_i32(_nve_st).or_codec_err() }});");
            writeln!(out, "        }}");
            writeln!(out, "        if _nve_st != nve_abi::NveModStatus::Ok.as_i32() || !_nve_ok_called || _nve_ok_overflow {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec)); }}");
            writeln!(out, "        on_replies(_nve_ok_buf.as_slice());");
            writeln!(out, "        {RESULT}::Ok(())");
        }
        writeln!(out, "    }}");
    } else {
        writeln!(
            out,
            "    fn execute_batch(&self{surf_sig}, cmds: &[u8]) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "        if cmds.is_empty() {{ return {RESULT}::Ok(()); }}");
        writeln!(out, "        let _nve_ops = unsafe {{ &*self.ops }};");
        writeln!(
            out,
            "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.submit_batch else {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Unsupported)); }};"
        );
        if batch.uses_err_sink() {
            writeln!(
                out,
                "        nve_abi::direct_call_batch_void_string_err(|_nve_fop, _nve_err_cb, _nve_err_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, {surf_expr}, nve_abi::slab_ptr(cmds), cmds.len(), _nve_fop, ::core::option::Option::Some(_nve_err_cb), _nve_err_ctx) }})"
            );
        } else {
            let map_op = rust_batch_map_op_err_closure(&batch.err_kind, "");
            writeln!(
                out,
                "        nve_abi::direct_call_batch_void(|_nve_fop| unsafe {{ _nve_fn(_nve_ops.host_ctx, {surf_expr}, nve_abi::slab_ptr(cmds), cmds.len(), _nve_fop) }}, {map_op})"
            );
        }
        writeln!(out, "    }}");
    }
}

/// Emits `_nve_op_submit_batch` inside `box_<snake>_host_ops`.
pub(super) fn emit_box_host_ops_batch_fn(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    trait_bound: &str,
    has_async: bool,
) {
    let pascal = to_pascal_case(&batch.module.name);
    let mut params = vec![
        "_nve_host_ctx: *mut ::core::ffi::c_void".to_owned(),
        "_nve_surface: nve_abi::SurfaceToken".to_owned(),
        "_nve_cmds_ptr: *const u8".to_owned(),
        "_nve_cmds_len: usize".to_owned(),
        "_nve_out_failed_op: *mut u32".to_owned(),
    ];
    if batch.has_replies {
        params.push("_nve_on_ok: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
        params.push("_nve_ok_ctx: *mut ::core::ffi::c_void".to_owned());
    }
    if batch.uses_err_sink() {
        params.push("_nve_on_err: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
        params.push("_nve_err_ctx: *mut ::core::ffi::c_void".to_owned());
    }
    writeln!(
        out,
        "    unsafe extern \"C\" fn _nve_op_submit_batch<B: {trait_bound}>({}) -> i32 {{",
        params.join(", ")
    );
    let on_ok_arg = if batch.has_replies {
        "_nve_on_ok"
    } else {
        "::core::option::Option::None"
    };
    writeln!(out, "        let _nve_body = |_nve_cmds: &[u8]| -> i32 {{");
    if has_async {
        writeln!(
            out,
            "            let _nve_backend = unsafe {{ &(&*_nve_host_ctx.cast::<::std::sync::Arc<_NveBoxedHost<B>>>()).backend }};"
        );
    } else {
        writeln!(
            out,
            "            let _nve_backend = unsafe {{ &*_nve_host_ctx.cast::<::std::sync::Arc<B>>() }};"
        );
    }
    let surf_arg = if batch.module.surface_scoped {
        ", _nve_surface.canonicalize()"
    } else {
        ""
    };
    if batch.has_replies {
        writeln!(out, "            let mut _nve_sent = false;");
        writeln!(
            out,
            "            let _nve_res = <B as {pascal}Backend>::execute_batch(_nve_backend.as_ref(){surf_arg}, _nve_cmds, &mut |_nve_replies| {{"
        );
        writeln!(
            out,
            "                if !_nve_sent {{ _nve_sent = true; unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, _nve_replies); }} }}"
        );
        writeln!(out, "            }});");
        writeln!(out, "            match _nve_res {{");
        writeln!(
            out,
            "                {RESULT}::Ok(()) => {{ if !_nve_sent {{ unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, &[]); }} }} nve_abi::NveModStatus::Ok.as_i32() }}"
        );
        writeln!(out, "                {RESULT}::Err(_nve_be) => match _nve_be {{");
        rust_batch_err_to_status_stmt(out, "                    ", &batch.err_kind, batch.uses_err_sink());
        writeln!(out, "                }}");
        writeln!(out, "            }}");
    } else {
        writeln!(
            out,
            "            match <B as {pascal}Backend>::execute_batch(_nve_backend.as_ref(){surf_arg}, _nve_cmds) {{"
        );
        writeln!(out, "                {RESULT}::Ok(()) => nve_abi::NveModStatus::Ok.as_i32(),");
        writeln!(out, "                {RESULT}::Err(_nve_be) => match _nve_be {{");
        rust_batch_err_to_status_stmt(out, "                    ", &batch.err_kind, batch.uses_err_sink());
        writeln!(out, "                }}");
        writeln!(out, "            }}");
    }
    writeln!(out, "        }};");
    writeln!(
        out,
        "        unsafe {{ nve_abi::run_direct_batch_ffi(!_nve_host_ctx.is_null(), _nve_cmds_ptr, _nve_cmds_len, _nve_out_failed_op, {}, {on_ok_arg}, _nve_body) }}",
        batch.has_replies
    );
    writeln!(out, "    }}");
}

/// Emits native and `wasm32` `nve_mod_<snake>_submit_batch` inside `export_<snake>_direct!`.
pub(super) fn emit_direct_rust_batch_export_fns(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let c_name = mod_c_fn_name(&m.name, "submit_batch");

    // 1. Native export
    let mut c_params = Vec::new();
    if !m.stateless {
        c_params.push("_nve_handle: nve_abi::NveAppHandle".to_owned());
    }
    c_params.push("_nve_cmds_ptr: *const u8".to_owned());
    c_params.push("_nve_cmds_len: usize".to_owned());
    c_params.push("_nve_out_failed_op: *mut u32".to_owned());
    if batch.has_replies {
        c_params.push("_nve_on_ok: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
        c_params.push("_nve_ok_ctx: *mut ::core::ffi::c_void".to_owned());
    }
    if batch.uses_err_sink() {
        c_params.push("_nve_on_err: ::core::option::Option<nve_abi::NveBytesSink>".to_owned());
        c_params.push("_nve_err_ctx: *mut ::core::ffi::c_void".to_owned());
    }
    writeln!(out, "        #[cfg(not(target_arch = \"wasm32\"))]");
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub unsafe extern \"C\" fn {c_name}({}) -> i32 {{",
        c_params.join(", ")
    );
    emit_export_batch_body(out, batch, &pascal, false);
    writeln!(out, "        }}");

    // 2. WASM32 export (u32 callback handles routed through `wasm_bytes_sink_trampoline`)
    let mut w_params = Vec::new();
    if !m.stateless {
        w_params.push("_nve_handle: nve_abi::NveAppHandle".to_owned());
    }
    w_params.push("_nve_cmds_ptr: *const u8".to_owned());
    w_params.push("_nve_cmds_len: usize".to_owned());
    w_params.push("_nve_out_failed_op: *mut u32".to_owned());
    if batch.has_replies {
        w_params.push("_nve_on_ok_cb: u32".to_owned());
    }
    if batch.uses_err_sink() {
        w_params.push("_nve_on_err_cb: u32".to_owned());
    }
    writeln!(out, "        #[cfg(target_arch = \"wasm32\")]");
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub unsafe extern \"C\" fn {c_name}({}) -> i32 {{",
        w_params.join(", ")
    );
    if batch.has_replies {
        writeln!(
            out,
            "            let _nve_on_ok: ::core::option::Option<nve_abi::NveBytesSink> = ::core::option::Option::Some(nve_abi::wasm_bytes_sink_trampoline);"
        );
        writeln!(
            out,
            "            let _nve_ok_ctx: *mut ::core::ffi::c_void = _nve_on_ok_cb as usize as *mut ::core::ffi::c_void;"
        );
    }
    if batch.uses_err_sink() {
        writeln!(
            out,
            "            let _nve_on_err: ::core::option::Option<nve_abi::NveBytesSink> = ::core::option::Option::Some(nve_abi::wasm_bytes_sink_trampoline);"
        );
        writeln!(
            out,
            "            let _nve_err_ctx: *mut ::core::ffi::c_void = _nve_on_err_cb as usize as *mut ::core::ffi::c_void;"
        );
    }
    emit_export_batch_body(out, batch, &pascal, true);
    writeln!(out, "        }}");
}

fn emit_export_batch_body(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
    pascal: &str,
    _is_wasm: bool,
) {
    let m = batch.module;
    let handle_ok = if m.stateless {
        "true"
    } else {
        "!_nve_handle.is_null()"
    };
    let on_ok_arg = if batch.has_replies {
        "_nve_on_ok"
    } else {
        "::core::option::Option::None"
    };
    writeln!(out, "            let _nve_body = |_nve_cmds: &[u8]| -> i32 {{");
    let call_prefix = if m.stateless {
        format!("<$impl_ty as $crate::{pascal}Hybrid>::execute_batch(_nve_cmds")
    } else {
        writeln!(
            out,
            "                let _nve_inst = unsafe {{ &mut *_nve_handle.cast::<$impl_ty>() }};"
        );
        format!("<$impl_ty as $crate::{pascal}Hybrid>::execute_batch(_nve_inst, _nve_cmds")
    };
    if batch.has_replies {
        writeln!(out, "                let mut _nve_sent = false;");
        writeln!(
            out,
            "                let _nve_res = {call_prefix}, &mut |_nve_replies| {{ if !_nve_sent {{ _nve_sent = true; unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, _nve_replies); }} }} }});"
        );
        writeln!(out, "                match _nve_res {{");
        writeln!(
            out,
            "                    {RESULT}::Ok(()) => {{ if !_nve_sent {{ unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, &[]); }} }} nve_abi::NveModStatus::Ok.as_i32() }}"
        );
        writeln!(out, "                    {RESULT}::Err(_nve_be) => match _nve_be {{");
        rust_batch_err_to_status_stmt(
            out,
            "                        ",
            &batch.err_kind,
            batch.uses_err_sink(),
        );
        writeln!(out, "                    }}");
        writeln!(out, "                }}");
    } else {
        writeln!(out, "                match {call_prefix}) {{");
        writeln!(
            out,
            "                    {RESULT}::Ok(()) => nve_abi::NveModStatus::Ok.as_i32(),"
        );
        writeln!(out, "                    {RESULT}::Err(_nve_be) => match _nve_be {{");
        rust_batch_err_to_status_stmt(
            out,
            "                        ",
            &batch.err_kind,
            batch.uses_err_sink(),
        );
        writeln!(out, "                    }}");
        writeln!(out, "                }}");
    }
    writeln!(out, "            }};");
    writeln!(
        out,
        "            unsafe {{ nve_abi::run_direct_batch_ffi({handle_ok}, _nve_cmds_ptr, _nve_cmds_len, _nve_out_failed_op, {}, {on_ok_arg}, _nve_body) }}",
        batch.has_replies
    );
}
