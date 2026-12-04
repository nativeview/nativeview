//! Rust `#[batchable]` `ByteTransport` wire glue (`Wire<Pascal>Client` batch methods,
//! `<Pascal>Backend::execute_batch` for `Wire<Pascal>Client`, and `dispatch_<snake>_wire`
//! `NV_DIRECT_METHOD_SUBMIT_BATCH` handler) backed by `WireClientCore` and `wire_dispatch_batch_*`.

use crate::naming::to_pascal_case;
use crate::schema::HybridImpl;
use crate::model::batch_model::DirectBatchSpec;
use crate::model::direct_model::DirectErrKind;
use crate::writer::CodeWriter;

use super::super::host::ops::rust_batch_err_type;
use super::super::super::type_map::RESULT;

fn map_wire_op_err_closure(err: &DirectErrKind) -> String {
    match err {
        DirectErrKind::ModStatus | DirectErrKind::None => {
            "|_nv_c, _| nativeview_abi::NvModStatus::try_from_i32(_nv_c).filter(|&_s| nativeview_abi::is_batch_op_status(_s))".to_owned()
        }
        DirectErrKind::CustomEnum(name) => format!(
            "|_nv_c, _| if nativeview_abi::NvModStatus::try_from_i32(_nv_c).is_some_and(nativeview_abi::is_batch_protocol_status) {{ ::core::option::Option::None }} else {{ super::{name}::try_from_i32(_nv_c) }}"
        ),
        DirectErrKind::String => "|_, _nv_msg| _nv_msg".to_owned(),
    }
}

fn wire_encode_op_err_closure(err: &DirectErrKind) -> &'static str {
    match err {
        DirectErrKind::String => "|_e| (nativeview_abi::NvModStatus::ErrMessage.as_i32(), ::core::option::Option::Some(_e.as_str()))",
        _ => "|_e| (_e.as_i32(), ::core::option::Option::None)",
    }
}

/// Emits inherent `submit_batch` / `batch` / `submit_batch_with` / `batch_with` on `Wire<Pascal>Client`.
pub(crate) fn emit_wire_client_batch_methods(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let pascal = to_pascal_case(&batch.module.name);
    let err_ty = rust_batch_err_type(&batch.err_kind, "super::");
    let has_str_err = batch.uses_err_sink();
    let map_wire_op_err = map_wire_op_err_closure(&batch.err_kind);

    if batch.has_replies {
        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn submit_batch_with<R>(&self, batch: &super::{pascal}Batch<'_>, read: impl ::core::ops::FnOnce(nativeview_abi::BatchReplyTable<'_>) -> {RESULT}<R, nativeview_abi::BatchError<{err_ty}>>) -> {RESULT}<R, nativeview_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "            self.0.submit_batch_with(batch.batch_bytes(), batch.batch_gen(), batch.expected_replies(), {has_str_err}, {map_wire_op_err}, read)"
        );
        writeln!(out, "        }}");
        writeln!(
            out,
            "        #[inline] pub fn submit_batch(&self, batch: &super::{pascal}Batch<'_>) -> {RESULT}<nativeview_abi::OwnedBatchReplies, nativeview_abi::BatchError<{err_ty}>> {{ self.submit_batch_with(batch, |_nv_t| {RESULT}::Ok(_nv_t.to_owned())) }}"
        );
        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn batch_with<U, R>(&self, build: impl ::core::ops::FnOnce(&mut super::{pascal}Batch<'_>) -> U, read: impl ::core::ops::FnOnce(nativeview_abi::BatchReplyTable<'_>, U) -> {RESULT}<R, nativeview_abi::BatchError<{err_ty}>>) -> {RESULT}<R, nativeview_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "            let mut _nv_stack = [0u8; 256]; let mut _nv_b = super::{pascal}Batch::new_in(&mut _nv_stack); let _nv_tokens = build(&mut _nv_b); self.submit_batch_with(&_nv_b, |_nv_t| read(_nv_t, _nv_tokens))"
        );
        writeln!(out, "        }}");
        writeln!(
            out,
            "        #[inline] pub fn batch<U>(&self, build: impl ::core::ops::FnOnce(&mut super::{pascal}Batch<'_>) -> U) -> {RESULT}<(nativeview_abi::OwnedBatchReplies, U), nativeview_abi::BatchError<{err_ty}>> {{ self.batch_with(build, |_nv_t, _nv_tok| {RESULT}::Ok((_nv_t.to_owned(), _nv_tok))) }}"
        );
    } else {
        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn submit_batch(&self, batch: &super::{pascal}Batch<'_>) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "            self.0.submit_batch_void(batch.batch_bytes(), {has_str_err}, {map_wire_op_err})"
        );
        writeln!(out, "        }}");
        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn batch(&self, build: impl ::core::ops::FnOnce(&mut super::{pascal}Batch<'_>)) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "            let mut _nv_stack = [0u8; 256]; let mut _nv_b = super::{pascal}Batch::new_in(&mut _nv_stack); build(&mut _nv_b); self.submit_batch(&_nv_b)"
        );
        writeln!(out, "        }}");
    }
}

/// Emits `<Pascal>Backend::execute_batch` on `Wire<Pascal>Client` (`impl = "host"`).
pub(crate) fn emit_wire_client_execute_batch_impl(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let err_ty = rust_batch_err_type(&batch.err_kind, "super::");
    let has_str_err = batch.uses_err_sink();
    let map_wire_op_err = map_wire_op_err_closure(&batch.err_kind);
    let surf_sig = if batch.module.surface_scoped { ", _surface: nativeview_abi::SurfaceToken" } else { "" };

    if batch.has_replies {
        writeln!(
            out,
            "        fn execute_batch(&self{surf_sig}, cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "            if cmds.is_empty() {{ on_replies(&[]); return {RESULT}::Ok(()); }}");
        writeln!(
            out,
            "            self.0.call_sync_batch(cmds, {has_str_err}, {map_wire_op_err}, |_nv_ok| {{ on_replies(_nv_ok); {RESULT}::Ok(()) }})"
        );
        writeln!(out, "        }}");
    } else {
        writeln!(
            out,
            "        fn execute_batch(&self{surf_sig}, cmds: &[u8]) -> {RESULT}<(), nativeview_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "            self.0.submit_batch_void({RESULT}::Ok(cmds), {has_str_err}, {map_wire_op_err})");
        writeln!(out, "        }}");
    }
}

/// Emits the `nativeview_abi::NV_DIRECT_METHOD_SUBMIT_BATCH => { ... }` match arm inside `dispatch_<snake>_wire`.
pub(crate) fn emit_wire_dispatch_batch_arm(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let is_host = m.implementation == HybridImpl::Host;
    let enc_err = wire_encode_op_err_closure(&batch.err_kind);
    let surf_arg = if m.surface_scoped { "surface, " } else { "" };

    if batch.has_replies {
        let exec = if is_host {
            format!("backend.execute_batch({surf_arg}req, _nv_cb)")
        } else if m.stateless {
            format!("<B as super::{pascal}Hybrid>::execute_batch(req, _nv_cb)")
        } else {
            format!("<B as super::{pascal}Hybrid>::execute_batch(backend, req, _nv_cb)")
        };
        writeln!(
            out,
            "            nativeview_abi::NV_DIRECT_METHOD_SUBMIT_BATCH => nativeview_abi::wire_dispatch_batch_replies(on_reply, |_nv_cb| {exec}, {enc_err}),"
        );
    } else {
        let exec = if is_host {
            format!("backend.execute_batch({surf_arg}req)")
        } else if m.stateless {
            format!("<B as super::{pascal}Hybrid>::execute_batch(req)")
        } else {
            format!("<B as super::{pascal}Hybrid>::execute_batch(backend, req)")
        };
        writeln!(
            out,
            "            nativeview_abi::NV_DIRECT_METHOD_SUBMIT_BATCH => nativeview_abi::wire_dispatch_batch_void(on_reply, {exec}, {enc_err}),"
        );
    }
}
