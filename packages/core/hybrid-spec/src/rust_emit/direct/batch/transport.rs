//! Rust `#[batchable]` direct C-ABI transport glue:
//! - `Direct<Pascal>Client` inherent `submit_batch` / `batch` / `submit_batch_with` / `batch_with`
//!   plus `<Pascal>Backend::execute_batch` pass-through (enabling `wire_to_direct_<snake>` batching)
//! - `box_<snake>_host_ops` `_nve_op_submit_batch` C-ABI thunk
//! - `export_<snake>_direct!` native + `wasm32` `nve_mod_<snake>_submit_batch` exports.

use crate::naming::to_pascal_case;
use crate::model::batch_model::DirectBatchSpec;
use crate::model::direct_model::{DirectErrKind, mod_c_fn_name};
use crate::writer::CodeWriter;

use super::super::super::GENERATED_ALLOW_ATTR;
use super::super::host::ops::rust_batch_err_type;
use super::super::super::type_map::RESULT;

fn rust_batch_map_op_err_closure(err: &DirectErrKind, prefix: &str) -> String {
    match err {
        DirectErrKind::ModStatus | DirectErrKind::None => {
            "|_nve_c| nve_abi::NveModStatus::try_from_i32(_nve_c).filter(|&_s| nve_abi::is_batch_op_status(_s))".to_owned()
        }
        DirectErrKind::CustomEnum(name) => format!(
            "|_nve_c| if nve_abi::NveModStatus::try_from_i32(_nve_c).is_some_and(nve_abi::is_batch_protocol_status) {{ ::core::option::Option::None }} else {{ {prefix}{name}::try_from_i32(_nve_c) }}"
        ),
        DirectErrKind::String => "|_| ::core::option::Option::None".to_owned(),
    }
}

fn rust_batch_err_mapper(err: &DirectErrKind) -> &'static str {
    match err {
        DirectErrKind::String => "|_e| (nve_abi::NveModStatus::ErrMessage.as_i32(), ::core::option::Option::Some(_e))",
        _ => "|_e| (_e.as_i32(), ::core::option::Option::None)",
    }
}

/// Emits inherent `submit_batch` / `batch` / `submit_batch_with` / `batch_with` on `Direct<Pascal>Client`.
pub(crate) fn emit_direct_client_batch_methods(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let pascal = to_pascal_case(&batch.module.name);
    let err_ty = rust_batch_err_type(&batch.err_kind, "");

    if batch.has_replies {
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn submit_batch_with<R>(&self, batch: &{pascal}Batch<'_>, read: impl ::core::ops::FnOnce(nve_abi::BatchReplyTable<'_>) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>>) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "        let _nve_cmds = batch.batch_bytes().map_err(nve_abi::BatchError::protocol)?;");
        writeln!(out, "        if _nve_cmds.is_empty() {{ return read(nve_abi::BatchReplyTable::empty(batch.batch_gen())); }}");
        writeln!(out, "        let _nve_ops = self.0.ops();");
        writeln!(out, "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.submit_batch else {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Unsupported)); }};");
        if batch.uses_err_sink() {
            writeln!(
                out,
                "        nve_abi::direct_call_batch_replies_string_err(batch.batch_gen(), batch.expected_replies(), |_nve_fop, _nve_ok_cb, _nve_ok_ctx, _nve_err_cb, _nve_err_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, self.0.surface(), nve_abi::slab_ptr(_nve_cmds), _nve_cmds.len(), _nve_fop, ::core::option::Option::Some(_nve_ok_cb), _nve_ok_ctx, ::core::option::Option::Some(_nve_err_cb), _nve_err_ctx) }}, read)"
            );
        } else {
            let map_op = rust_batch_map_op_err_closure(&batch.err_kind, "");
            writeln!(
                out,
                "        nve_abi::direct_call_batch_replies(batch.batch_gen(), batch.expected_replies(), |_nve_fop, _nve_ok_cb, _nve_ok_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, self.0.surface(), nve_abi::slab_ptr(_nve_cmds), _nve_cmds.len(), _nve_fop, ::core::option::Option::Some(_nve_ok_cb), _nve_ok_ctx) }}, {map_op}, read)"
            );
        }
        writeln!(out, "    }}");
        writeln!(
            out,
            "    #[inline] pub fn submit_batch(&self, batch: &{pascal}Batch<'_>) -> {RESULT}<nve_abi::OwnedBatchReplies, nve_abi::BatchError<{err_ty}>> {{ self.submit_batch_with(batch, |_nve_t| {RESULT}::Ok(_nve_t.to_owned())) }}"
        );
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn batch_with<T, R>(&self, build: impl ::core::ops::FnOnce(&mut {pascal}Batch<'_>) -> T, read: impl ::core::ops::FnOnce(nve_abi::BatchReplyTable<'_>, T) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>>) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "        let mut _nve_stack = [0u8; 256]; let mut _nve_b = {pascal}Batch::new_in(&mut _nve_stack); let _nve_tokens = build(&mut _nve_b); self.submit_batch_with(&_nve_b, |_nve_t| read(_nve_t, _nve_tokens))");
        writeln!(out, "    }}");
        writeln!(
            out,
            "    #[inline] pub fn batch<T>(&self, build: impl ::core::ops::FnOnce(&mut {pascal}Batch<'_>) -> T) -> {RESULT}<(nve_abi::OwnedBatchReplies, T), nve_abi::BatchError<{err_ty}>> {{ self.batch_with(build, |_nve_t, _nve_tok| {RESULT}::Ok((_nve_t.to_owned(), _nve_tok))) }}"
        );
    } else {
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn submit_batch(&self, batch: &{pascal}Batch<'_>) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "        let _nve_cmds = batch.batch_bytes().map_err(nve_abi::BatchError::protocol)?;");
        writeln!(out, "        if _nve_cmds.is_empty() {{ return {RESULT}::Ok(()); }}");
        writeln!(out, "        let _nve_ops = self.0.ops();");
        writeln!(out, "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.submit_batch else {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Unsupported)); }};");
        if batch.uses_err_sink() {
            writeln!(
                out,
                "        nve_abi::direct_call_batch_void_string_err(|_nve_fop, _nve_err_cb, _nve_err_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, self.0.surface(), nve_abi::slab_ptr(_nve_cmds), _nve_cmds.len(), _nve_fop, ::core::option::Option::Some(_nve_err_cb), _nve_err_ctx) }})"
            );
        } else {
            let map_op = rust_batch_map_op_err_closure(&batch.err_kind, "");
            writeln!(
                out,
                "        nve_abi::direct_call_batch_void(|_nve_fop| unsafe {{ _nve_fn(_nve_ops.host_ctx, self.0.surface(), nve_abi::slab_ptr(_nve_cmds), _nve_cmds.len(), _nve_fop) }}, {map_op})"
            );
        }
        writeln!(out, "    }}");
        writeln!(out, "    #[inline]");
        writeln!(
            out,
            "    pub fn batch(&self, build: impl ::core::ops::FnOnce(&mut {pascal}Batch<'_>)) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "        let mut _nve_stack = [0u8; 256]; let mut _nve_b = {pascal}Batch::new_in(&mut _nve_stack); build(&mut _nve_b); self.submit_batch(&_nve_b)");
        writeln!(out, "    }}");
    }
}

/// Emits `<Pascal>Backend::execute_batch` on `Direct<Pascal>Client` so `wire_to_direct_<snake>`
/// forwards command-buffer bytes straight through `ops.submit_batch` with zero re-parsing.
pub(crate) fn emit_direct_client_execute_batch_impl(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let err_ty = rust_batch_err_type(&batch.err_kind, "");
    let surf_sig = if batch.module.surface_scoped { ", surface: nve_abi::SurfaceToken" } else { "" };
    let surf_expr = if batch.module.surface_scoped { "surface.canonicalize()" } else { "self.0.surface()" };
    if batch.has_replies {
        writeln!(
            out,
            "    fn execute_batch(&self{surf_sig}, cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "        if cmds.is_empty() {{ on_replies(&[]); return {RESULT}::Ok(()); }}");
        writeln!(out, "        let _nve_ops = self.0.ops();");
        writeln!(out, "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.submit_batch else {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Unsupported)); }};");
        if batch.uses_err_sink() {
            writeln!(
                out,
                "        nve_abi::direct_call_batch_raw_replies_string_err(|_nve_fop, _nve_ok_cb, _nve_ok_ctx, _nve_err_cb, _nve_err_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, {surf_expr}, nve_abi::slab_ptr(cmds), cmds.len(), _nve_fop, ::core::option::Option::Some(_nve_ok_cb), _nve_ok_ctx, ::core::option::Option::Some(_nve_err_cb), _nve_err_ctx) }}, on_replies)"
            );
        } else {
            let map_op = rust_batch_map_op_err_closure(&batch.err_kind, "");
            writeln!(
                out,
                "        nve_abi::direct_call_batch_raw_replies(|_nve_fop, _nve_ok_cb, _nve_ok_ctx| unsafe {{ _nve_fn(_nve_ops.host_ctx, {surf_expr}, nve_abi::slab_ptr(cmds), cmds.len(), _nve_fop, ::core::option::Option::Some(_nve_ok_cb), _nve_ok_ctx) }}, {map_op}, on_replies)"
            );
        }
        writeln!(out, "    }}");
    } else {
        writeln!(
            out,
            "    fn execute_batch(&self{surf_sig}, cmds: &[u8]) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "        if cmds.is_empty() {{ return {RESULT}::Ok(()); }}");
        writeln!(out, "        let _nve_ops = self.0.ops();");
        writeln!(out, "        let ::core::option::Option::Some(_nve_fn) = _nve_ops.submit_batch else {{ return {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Unsupported)); }};");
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
pub(crate) fn emit_box_host_ops_batch_fn(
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
    let on_ok_arg = if batch.has_replies { "_nve_on_ok" } else { "::core::option::Option::None" };
    let (on_err_arg, err_ctx_arg) = if batch.uses_err_sink() {
        ("_nve_on_err", "_nve_err_ctx")
    } else {
        ("::core::option::Option::None", "::core::ptr::null_mut()")
    };
    let run_fn = if has_async {
        "nve_abi::run_boxed_async_batch_op"
    } else {
        "nve_abi::run_boxed_sync_batch_op"
    };
    let mapper = rust_batch_err_mapper(&batch.err_kind);
    let surf_arg = if batch.module.surface_scoped { ", _nve_surface.canonicalize()" } else { "" };
    writeln!(out, "        let _nve_body = |_nve_backend: &B, _nve_cmds: &[u8]| -> i32 {{");
    if batch.has_replies {
        writeln!(
            out,
            "            unsafe {{ nve_abi::finish_direct_batch_replies(_nve_on_ok, _nve_ok_ctx, {on_err_arg}, {err_ctx_arg}, |_nve_cb| <B as {pascal}Backend>::execute_batch(_nve_backend{surf_arg}, _nve_cmds, _nve_cb), {mapper}) }}"
        );
    } else {
        writeln!(
            out,
            "            match <B as {pascal}Backend>::execute_batch(_nve_backend{surf_arg}, _nve_cmds) {{ {RESULT}::Ok(()) => nve_abi::NveModStatus::Ok.as_i32(), {RESULT}::Err(_nve_be) => unsafe {{ nve_abi::batch_err_to_ffi_status(_nve_be, {on_err_arg}, {err_ctx_arg}, {mapper}) }} }}"
        );
    }
    writeln!(out, "        }};");
    writeln!(
        out,
        "        unsafe {{ {run_fn}::<B>(_nve_host_ctx, _nve_cmds_ptr, _nve_cmds_len, _nve_out_failed_op, {}, {on_ok_arg}, _nve_body) }}",
        batch.has_replies
    );
    writeln!(out, "    }}");
}

/// Emits native and `wasm32` `nve_mod_<snake>_submit_batch` inside `export_<snake>_direct!`.
pub(crate) fn emit_direct_rust_batch_export_fns(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let c_name = mod_c_fn_name(&m.name, "submit_batch");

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
    writeln!(out, "        {GENERATED_ALLOW_ATTR}");
    writeln!(out, "        #[cfg(not(target_arch = \"wasm32\"))]");
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(out, "        pub unsafe extern \"C\" fn {c_name}({}) -> i32 {{", c_params.join(", "));
    emit_export_batch_body(out, batch, &pascal);
    writeln!(out, "        }}");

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
    writeln!(out, "        {GENERATED_ALLOW_ATTR}");
    writeln!(out, "        #[cfg(target_arch = \"wasm32\")]");
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(out, "        pub unsafe extern \"C\" fn {c_name}({}) -> i32 {{", w_params.join(", "));
    if batch.has_replies {
        writeln!(out, "            let _nve_on_ok: ::core::option::Option<nve_abi::NveBytesSink> = ::core::option::Option::Some(nve_abi::wasm_bytes_sink_trampoline);");
        writeln!(out, "            let _nve_ok_ctx: *mut ::core::ffi::c_void = _nve_on_ok_cb as usize as *mut ::core::ffi::c_void;");
    }
    if batch.uses_err_sink() {
        writeln!(out, "            let _nve_on_err: ::core::option::Option<nve_abi::NveBytesSink> = ::core::option::Option::Some(nve_abi::wasm_bytes_sink_trampoline);");
        writeln!(out, "            let _nve_err_ctx: *mut ::core::ffi::c_void = _nve_on_err_cb as usize as *mut ::core::ffi::c_void;");
    }
    emit_export_batch_body(out, batch, &pascal);
    writeln!(out, "        }}");
}

fn emit_export_batch_body(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>, pascal: &str) {
    let m = batch.module;
    let handle_ok = if m.stateless { "true" } else { "!_nve_handle.is_null()" };
    let on_ok_arg = if batch.has_replies { "_nve_on_ok" } else { "::core::option::Option::None" };
    let (on_err_arg, err_ctx_arg) = if batch.uses_err_sink() {
        ("_nve_on_err", "_nve_err_ctx")
    } else {
        ("::core::option::Option::None", "::core::ptr::null_mut()")
    };
    let mapper = rust_batch_err_mapper(&batch.err_kind);
    writeln!(out, "            let _nve_body = |_nve_cmds: &[u8]| -> i32 {{");
    let call_prefix = if m.stateless {
        format!("<$impl_ty as $crate::{pascal}Hybrid>::execute_batch(_nve_cmds")
    } else {
        writeln!(out, "                let _nve_inst = unsafe {{ &mut *_nve_handle.cast::<$impl_ty>() }};");
        format!("<$impl_ty as $crate::{pascal}Hybrid>::execute_batch(_nve_inst, _nve_cmds")
    };
    if batch.has_replies {
        writeln!(
            out,
            "                unsafe {{ nve_abi::finish_direct_batch_replies(_nve_on_ok, _nve_ok_ctx, {on_err_arg}, {err_ctx_arg}, |_nve_cb| {call_prefix}, _nve_cb), {mapper}) }}"
        );
    } else {
        writeln!(
            out,
            "                match {call_prefix}) {{ {RESULT}::Ok(()) => nve_abi::NveModStatus::Ok.as_i32(), {RESULT}::Err(_nve_be) => unsafe {{ nve_abi::batch_err_to_ffi_status(_nve_be, {on_err_arg}, {err_ctx_arg}, {mapper}) }} }}"
        );
    }
    writeln!(out, "            }};");
    writeln!(
        out,
        "            unsafe {{ nve_abi::run_direct_batch_ffi({handle_ok}, _nve_cmds_ptr, _nve_cmds_len, _nve_out_failed_op, {}, {on_ok_arg}, _nve_body) }}",
        batch.has_replies
    );
}
