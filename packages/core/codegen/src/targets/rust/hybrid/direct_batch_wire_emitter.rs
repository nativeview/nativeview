//! Rust `#[batchable]` `ByteTransport` wire glue (`Wire<Pascal>Client` batch methods,
//! `<Pascal>Backend::execute_batch` for `Wire<Pascal>Client`, and `dispatch_<snake>_wire`
//! `NVE_DIRECT_METHOD_SUBMIT_BATCH` handler).

use crate::naming::to_pascal_case;
use crate::schema::hybrid::HybridImpl;
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{DirectErrKind, mod_service_id_const};
use crate::writer::CodeWriter;

use super::direct_host_ops::rust_batch_err_type;
use super::type_map::RESULT;

fn map_wire_op_err_closure(err: &DirectErrKind) -> String {
    match err {
        DirectErrKind::ModStatus | DirectErrKind::None => {
            "|_nve_c, _| nve_abi::NveModStatus::try_from_i32(_nve_c).filter(|&_s| nve_abi::is_batch_op_status(_s))".to_owned()
        }
        DirectErrKind::CustomEnum(name) => format!(
            "|_nve_c, _| if nve_abi::NveModStatus::try_from_i32(_nve_c).is_some_and(nve_abi::is_batch_protocol_status) {{ ::core::option::Option::None }} else {{ super::{name}::from_i32(_nve_c) }}"
        ),
        DirectErrKind::String => "|_, _nve_msg| _nve_msg".to_owned(),
    }
}

/// Emits inherent `submit_batch` / `batch` / `submit_batch_with` / `batch_with` on `Wire<Pascal>Client`.
pub(super) fn emit_wire_client_batch_methods(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let svc = format!("super::{}.0", mod_service_id_const(&m.name));
    let err_ty = rust_batch_err_type(&batch.err_kind, "super::");
    let has_str_err = batch.uses_err_sink();
    let map_wire_op_err = map_wire_op_err_closure(&batch.err_kind);

    if batch.has_replies {
        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn submit_batch_with<R>(&self, batch: &super::{pascal}Batch<'_>, read: impl ::core::ops::FnOnce(nve_abi::BatchReplyTable<'_>) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>>) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "            let _nve_cmds = batch.batch_bytes().map_err(nve_abi::BatchError::protocol)?;"
        );
        writeln!(
            out,
            "            if _nve_cmds.is_empty() {{ return read(nve_abi::BatchReplyTable::empty(batch.batch_gen())); }}"
        );
        writeln!(out, "            let _nve_gen = batch.batch_gen();");
        writeln!(out, "            let _nve_exp = batch.expected_replies();");
        writeln!(
            out,
            "            match nve_abi::codec::call_sync_decode(&self.transport, {svc}, nve_abi::NVE_DIRECT_METHOD_SUBMIT_BATCH, _nve_cmds, move |_nve_reply| {{"
        );
        writeln!(
            out,
            "                {RESULT}::<_, nve_abi::codec::TransportError>::Ok(nve_abi::decode_wire_batch_reply(_nve_reply, {has_str_err}, {map_wire_op_err}, |_nve_ok| {{"
        );
        writeln!(
            out,
            "                    let _nve_tbl = nve_abi::BatchReplyTable::parse(_nve_ok, _nve_gen, _nve_exp).map_err(nve_abi::BatchError::protocol)?;"
        );
        writeln!(out, "                    read(_nve_tbl)");
        writeln!(out, "                }}))");
        writeln!(out, "            }}) {{");
        writeln!(out, "                {RESULT}::Ok(_nve_inner) => _nve_inner,");
        writeln!(
            out,
            "                {RESULT}::Err(_nve_te) => {RESULT}::Err(nve_abi::BatchError::protocol(<nve_abi::NveModStatus as ::core::convert::From<nve_abi::codec::TransportError>>::from(_nve_te))),"
        );
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out);

        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn submit_batch(&self, batch: &super::{pascal}Batch<'_>) -> {RESULT}<nve_abi::OwnedBatchReplies, nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "            self.submit_batch_with(batch, |_nve_t| {RESULT}::Ok(_nve_t.to_owned()))"
        );
        writeln!(out, "        }}");
        writeln!(out);

        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn batch_with<U, R>(&self, build: impl ::core::ops::FnOnce(&mut super::{pascal}Batch<'_>) -> U, read: impl ::core::ops::FnOnce(nve_abi::BatchReplyTable<'_>, U) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>>) -> {RESULT}<R, nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "            let mut _nve_stack = [0u8; 256];");
        writeln!(
            out,
            "            let mut _nve_b = super::{pascal}Batch::new_in(&mut _nve_stack);"
        );
        writeln!(out, "            let _nve_tokens = build(&mut _nve_b);");
        writeln!(
            out,
            "            self.submit_batch_with(&_nve_b, |_nve_t| read(_nve_t, _nve_tokens))"
        );
        writeln!(out, "        }}");
        writeln!(out);

        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn batch<U>(&self, build: impl ::core::ops::FnOnce(&mut super::{pascal}Batch<'_>) -> U) -> {RESULT}<(nve_abi::OwnedBatchReplies, U), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "            self.batch_with(build, |_nve_t, _nve_tok| {RESULT}::Ok((_nve_t.to_owned(), _nve_tok)))"
        );
        writeln!(out, "        }}");
    } else {
        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn submit_batch(&self, batch: &super::{pascal}Batch<'_>) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "            let _nve_cmds = batch.batch_bytes().map_err(nve_abi::BatchError::protocol)?;"
        );
        writeln!(out, "            if _nve_cmds.is_empty() {{ return {RESULT}::Ok(()); }}");
        writeln!(
            out,
            "            match nve_abi::codec::call_sync_decode(&self.transport, {svc}, nve_abi::NVE_DIRECT_METHOD_SUBMIT_BATCH, _nve_cmds, |_nve_reply| {{"
        );
        writeln!(
            out,
            "                {RESULT}::<_, nve_abi::codec::TransportError>::Ok(nve_abi::decode_wire_batch_reply(_nve_reply, {has_str_err}, {map_wire_op_err}, |_nve_ok| if _nve_ok.is_empty() {{ {RESULT}::Ok(()) }} else {{ {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec)) }}))"
        );
        writeln!(out, "            }}) {{");
        writeln!(out, "                {RESULT}::Ok(_nve_inner) => _nve_inner,");
        writeln!(
            out,
            "                {RESULT}::Err(_nve_te) => {RESULT}::Err(nve_abi::BatchError::protocol(<nve_abi::NveModStatus as ::core::convert::From<nve_abi::codec::TransportError>>::from(_nve_te))),"
        );
        writeln!(out, "            }}");
        writeln!(out, "        }}");
        writeln!(out);

        writeln!(out, "        #[inline]");
        writeln!(
            out,
            "        pub fn batch(&self, build: impl ::core::ops::FnOnce(&mut super::{pascal}Batch<'_>)) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "            let mut _nve_stack = [0u8; 256];");
        writeln!(
            out,
            "            let mut _nve_b = super::{pascal}Batch::new_in(&mut _nve_stack);"
        );
        writeln!(out, "            build(&mut _nve_b);");
        writeln!(out, "            self.submit_batch(&_nve_b)");
        writeln!(out, "        }}");
    }
}

/// Emits `<Pascal>Backend::execute_batch` on `Wire<Pascal>Client` (`impl = "host"`).
pub(super) fn emit_wire_client_execute_batch_impl(
    out: &mut CodeWriter,
    batch: &DirectBatchSpec<'_>,
) {
    let m = batch.module;
    let svc = format!("super::{}.0", mod_service_id_const(&m.name));
    let err_ty = rust_batch_err_type(&batch.err_kind, "super::");
    let has_str_err = batch.uses_err_sink();
    let map_wire_op_err = map_wire_op_err_closure(&batch.err_kind);

    let surf_sig = if m.surface_scoped { ", _surface: nve_abi::SurfaceToken" } else { "" };
    if batch.has_replies {
        writeln!(
            out,
            "        fn execute_batch(&self{surf_sig}, cmds: &[u8], on_replies: &mut dyn ::core::ops::FnMut(&[u8])) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(
            out,
            "            if cmds.is_empty() {{ on_replies(&[]); return {RESULT}::Ok(()); }}"
        );
        writeln!(
            out,
            "            match nve_abi::codec::call_sync_decode(&self.transport, {svc}, nve_abi::NVE_DIRECT_METHOD_SUBMIT_BATCH, cmds, |_nve_reply| {{"
        );
        writeln!(
            out,
            "                {RESULT}::<_, nve_abi::codec::TransportError>::Ok(nve_abi::decode_wire_batch_reply(_nve_reply, {has_str_err}, {map_wire_op_err}, |_nve_ok| {{ on_replies(_nve_ok); {RESULT}::Ok(()) }}))"
        );
        writeln!(out, "            }}) {{");
        writeln!(out, "                {RESULT}::Ok(_nve_inner) => _nve_inner,");
        writeln!(
            out,
            "                {RESULT}::Err(_nve_te) => {RESULT}::Err(nve_abi::BatchError::protocol(<nve_abi::NveModStatus as ::core::convert::From<nve_abi::codec::TransportError>>::from(_nve_te))),"
        );
        writeln!(out, "            }}");
        writeln!(out, "        }}");
    } else {
        writeln!(
            out,
            "        fn execute_batch(&self{surf_sig}, cmds: &[u8]) -> {RESULT}<(), nve_abi::BatchError<{err_ty}>> {{"
        );
        writeln!(out, "            if cmds.is_empty() {{ return {RESULT}::Ok(()); }}");
        writeln!(
            out,
            "            match nve_abi::codec::call_sync_decode(&self.transport, {svc}, nve_abi::NVE_DIRECT_METHOD_SUBMIT_BATCH, cmds, |_nve_reply| {{"
        );
        writeln!(
            out,
            "                {RESULT}::<_, nve_abi::codec::TransportError>::Ok(nve_abi::decode_wire_batch_reply(_nve_reply, {has_str_err}, {map_wire_op_err}, |_nve_ok| if _nve_ok.is_empty() {{ {RESULT}::Ok(()) }} else {{ {RESULT}::Err(nve_abi::BatchError::protocol(nve_abi::NveModStatus::Codec)) }}))"
        );
        writeln!(out, "            }}) {{");
        writeln!(out, "                {RESULT}::Ok(_nve_inner) => _nve_inner,");
        writeln!(
            out,
            "                {RESULT}::Err(_nve_te) => {RESULT}::Err(nve_abi::BatchError::protocol(<nve_abi::NveModStatus as ::core::convert::From<nve_abi::codec::TransportError>>::from(_nve_te))),"
        );
        writeln!(out, "            }}");
        writeln!(out, "        }}");
    }
}

/// Emits the `nve_abi::NVE_DIRECT_METHOD_SUBMIT_BATCH => { ... }` match arm inside `dispatch_<snake>_wire`.
pub(super) fn emit_wire_dispatch_batch_arm(out: &mut CodeWriter, batch: &DirectBatchSpec<'_>) {
    let m = batch.module;
    let pascal = to_pascal_case(&m.name);
    let is_host = m.implementation == HybridImpl::Host;

    writeln!(out, "            nve_abi::NVE_DIRECT_METHOD_SUBMIT_BATCH => {{");
    let reply_cb = "&mut |_nve_replies| { if !_nve_replied && let ::core::option::Option::Some(_nve_f) = _nve_on_reply.take() { _nve_replied = true; if _nve_replies.is_empty() { _nve_f(&[0u8]); } else if let ::core::result::Result::Err(_nve_ce) = nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| { nve_abi::codec::ByteSink::put_u8(_nve_w, 0u8)?; nve_abi::codec::ByteSink::put_raw(_nve_w, _nve_replies) }, _nve_f) { _nve_wire_err = ::core::option::Option::Some(_nve_ce); } } }";
    let call_exec: String = if is_host {
        let surf_arg = if m.surface_scoped { "surface, " } else { "" };
        if batch.has_replies {
            format!("backend.execute_batch({surf_arg}req, {reply_cb})")
        } else {
            format!("backend.execute_batch({surf_arg}req)")
        }
    } else if m.stateless {
        if batch.has_replies {
            format!("<B as super::{pascal}Hybrid>::execute_batch(req, {reply_cb})")
        } else {
            format!("<B as super::{pascal}Hybrid>::execute_batch(req)")
        }
    } else if batch.has_replies {
        format!("<B as super::{pascal}Hybrid>::execute_batch(backend, req, {reply_cb})")
    } else {
        format!("<B as super::{pascal}Hybrid>::execute_batch(backend, req)")
    };

    if batch.has_replies {
        writeln!(out, "                let mut _nve_on_reply = ::core::option::Option::Some(on_reply);");
        writeln!(out, "                let mut _nve_replied = false;");
        writeln!(out, "                let mut _nve_wire_err: ::core::option::Option<nve_abi::codec::CodecError> = ::core::option::Option::None;");
        writeln!(out, "                match {call_exec} {{");
        writeln!(out, "                    {RESULT}::Ok(()) => {{");
        writeln!(out, "                        if let ::core::option::Option::Some(_nve_ce) = _nve_wire_err {{ return {RESULT}::Err(nve_abi::codec::TransportError::Codec(_nve_ce)); }}");
        writeln!(out, "                        if !_nve_replied && let ::core::option::Option::Some(_nve_f) = _nve_on_reply.take() {{ _nve_f(&[0u8]); }}");
        writeln!(out, "                        {RESULT}::Ok(())");
        writeln!(out, "                    }}");
        writeln!(out, "                    {RESULT}::Err(_nve_be) => {{");
        writeln!(out, "                        if let ::core::option::Option::Some(_nve_ce) = _nve_wire_err {{ return {RESULT}::Err(nve_abi::codec::TransportError::Codec(_nve_ce)); }}");
        writeln!(out, "                        let ::core::option::Option::Some(_nve_f) = _nve_on_reply.take() else {{ return {RESULT}::Err(nve_abi::codec::TransportError::Codec(nve_abi::codec::CodecError::BadVersion(0))); }};");
        emit_wire_batch_err_match(out, "                        ", &batch.err_kind, "_nve_be", "_nve_f");
        writeln!(out, "                    }}");
        writeln!(out, "                }}");
    } else {
        writeln!(out, "                match {call_exec} {{");
        writeln!(out, "                    {RESULT}::Ok(()) => {{ on_reply(&[0u8]); {RESULT}::Ok(()) }}");
        writeln!(out, "                    {RESULT}::Err(_nve_be) => {{");
        emit_wire_batch_err_match(out, "                        ", &batch.err_kind, "_nve_be", "on_reply");
        writeln!(out, "                    }}");
        writeln!(out, "                }}");
    }
    writeln!(out, "            }}");
}

fn emit_wire_batch_err_match(
    out: &mut CodeWriter,
    indent: &str,
    err: &DirectErrKind,
    var: &str,
    on_reply: &str,
) {
    writeln!(out, "{indent}match {var} {{");
    writeln!(
        out,
        "{indent}    nve_abi::BatchError::Protocol {{ op_index, status }} => nve_abi::write_wire_batch_err(op_index.unwrap_or(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX), status.as_i32(), ::core::option::Option::None, {on_reply}),"
    );
    match err {
        DirectErrKind::ModStatus | DirectErrKind::None => {
            writeln!(
                out,
                "{indent}    nve_abi::BatchError::Op {{ index, error }} => nve_abi::write_wire_batch_err(index, error.as_i32(), ::core::option::Option::None, {on_reply}),"
            );
        }
        DirectErrKind::CustomEnum(_) => {
            writeln!(
                out,
                "{indent}    nve_abi::BatchError::Op {{ index, error }} => nve_abi::write_wire_batch_err(index, error.to_i32(), ::core::option::Option::None, {on_reply}),"
            );
        }
        DirectErrKind::String => {
            writeln!(
                out,
                "{indent}    nve_abi::BatchError::Op {{ index, error }} => nve_abi::write_wire_batch_err(index, nve_abi::NveModStatus::ErrMessage.as_i32(), ::core::option::Option::Some(error.as_str()), {on_reply}),"
            );
        }
    }
    writeln!(
        out,
        "{indent}    nve_abi::BatchError::WrongBatch => nve_abi::write_wire_batch_err(nve_abi::NVE_DIRECT_BATCH_NO_OP_INDEX, nve_abi::NveModStatus::Codec.as_i32(), ::core::option::Option::None, {on_reply}),"
    );
    writeln!(out, "{indent}}}");
}
