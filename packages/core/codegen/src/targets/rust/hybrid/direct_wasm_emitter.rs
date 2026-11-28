//! `#[cfg(target_arch = "wasm32")]` export emission for `export_<snake>_direct!`:
//! - Scalar/enum/bool/numeric args pass directly as WASM values (`u8`..`u64`/`i32`/`i64`/`f32`/`f64`/`usize`).
//! - `Struct` / `OptPod` / `WireEncoded` args and returns use positional `nve-codec` wire bytes
//!   through `(ptr, len)` / imported `"nve_direct"` byte sinks so `wasm32` never depends on C struct
//!   padding layouts across JS linear memory.
//! - Synchronous byte sinks and async completions pass integer `u32` callback IDs routed through
//!   `nve_abi::wasm_bytes_sink_trampoline` / `nve_abi::wasm_async_done_trampoline`.

use crate::naming::{rust_ident, to_pascal_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    mod_c_fn_name,
};
use crate::writer::CodeWriter;

use super::direct_common::{
    emit_async_send_result, emit_sync_err_delivery, emit_sync_ok_delivery,
};
use super::type_map::{
    RESULT, c_zero_value, raw_c_type_with_prefix, raw_decode_expr_with_prefix,
    raw_encode_expr_with_prefix, rust_owned_type_with_prefix,
};
use super::wire_codec_gen::{
    ValAccess, emit_wire_encode_stmt, wire_decode_exact_expr_with_prefix,
};

pub(super) fn emit_direct_rust_wasm_export_fn(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let c_name = mod_c_fn_name(&m.name, &method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let direct_scalar_ok = ret.wasm_direct_scalar_ok();
    let out_scalar = ret.wasm_sync_out_scalar();
    let uses_ok_sink = ret.wasm_uses_sync_ok_sink();
    let uses_err_sink = ret.uses_sync_err_sink();

    let mut c_params = Vec::new();
    if !m.stateless {
        c_params.push("_nve_handle: nve_abi::NveAppHandle".to_owned());
    }
    if method.is_async {
        c_params.push("_nve_request_id: u64".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar if !matches!(p.ty, HybridType::Struct(_)) => {
                c_params.push(format!(
                    "_nve_p{idx}: {}",
                    raw_c_type_with_prefix(&p.ty, spec, "$crate::")
                ));
            }
            DirectParamKind::OptStr | DirectParamKind::OptBytes => {
                c_params.push(format!("_nve_p{idx}_is_some: u8"));
                c_params.push(format!("_nve_p{idx}_ptr: *const u8"));
                c_params.push(format!("_nve_p{idx}_len: usize"));
            }
            _ => {
                c_params.push(format!("_nve_p{idx}_ptr: *const u8"));
                c_params.push(format!("_nve_p{idx}_len: usize"));
            }
        }
    }
    if method.is_async {
        c_params.push("_nve_on_done_cb: u32".to_owned());
    } else {
        if let Some(pod) = out_scalar {
            c_params.push(format!(
                "_nve_out_ok: *mut {}",
                raw_c_type_with_prefix(pod, spec, "$crate::")
            ));
        }
        if uses_ok_sink {
            c_params.push("_nve_on_ok_cb: u32".to_owned());
        }
        if uses_err_sink {
            c_params.push("_nve_on_err_cb: u32".to_owned());
        }
    }

    let c_ret = if direct_scalar_ok {
        match &ret.ok {
            DirectOkKind::Void => String::new(),
            DirectOkKind::Scalar(ty) => {
                format!(" -> {}", raw_c_type_with_prefix(ty, spec, "$crate::"))
            }
            _ => " -> i32".to_owned(),
        }
    } else {
        " -> i32".to_owned()
    };

    let err_ret = |code: &str| -> String {
        if !direct_scalar_ok {
            format!("return {code};")
        } else if matches!(ret.ok, DirectOkKind::Void) {
            "return;".to_owned()
        } else {
            format!("return {};", c_zero_value(&method.return_type, spec))
        }
    };

    writeln!(out, "        #[cfg(target_arch = \"wasm32\")]");
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub unsafe extern \"C\" fn {c_name}({}){c_ret} {{",
        c_params.join(", ")
    );
    writeln!(
        out,
        "            let _nve_caught = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{"
    );
    if !m.stateless {
        writeln!(
            out,
            "                if _nve_handle.is_null() {{ {} }}",
            err_ret("nve_abi::NveModStatus::NullHandle.as_i32()")
        );
    }

    let mut call_args = Vec::new();
    if !m.stateless {
        call_args.push("unsafe { &mut *_nve_handle.cast::<$impl_ty>() }".to_owned());
    }
    if method.is_async {
        call_args.push("_nve_request_id".to_owned());
    }
    let invalid_arg = err_ret("nve_abi::NveModStatus::InvalidArg.as_i32()");
    for (idx, p) in method.params.iter().enumerate() {
        let local = format!("_nve_arg{idx}");
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar if !matches!(p.ty, HybridType::Struct(_)) => {
                if let Some(dec) =
                    raw_decode_expr_with_prefix(&format!("_nve_p{idx}"), &p.ty, spec, "$crate::")
                {
                    writeln!(
                        out,
                        "                let {local} = match {dec} {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                    );
                } else {
                    writeln!(out, "                let {local} = _nve_p{idx};");
                }
            }
            DirectParamKind::Str => {
                writeln!(
                    out,
                    "                let {local} = match unsafe {{ nve_abi::direct_str_arg(_nve_p{idx}_ptr, _nve_p{idx}_len) }} {{ {RESULT}::Ok(_s) => _s, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                );
            }
            DirectParamKind::Bytes => {
                writeln!(
                    out,
                    "                let {local} = match unsafe {{ nve_abi::direct_bytes_arg(_nve_p{idx}_ptr, _nve_p{idx}_len) }} {{ {RESULT}::Ok(_b) => _b, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                );
            }
            DirectParamKind::OptStr => {
                writeln!(out, "                let {local} = match _nve_p{idx}_is_some {{");
                writeln!(out, "                    0 => ::core::option::Option::None,");
                writeln!(
                    out,
                    "                    1 => match unsafe {{ nve_abi::direct_str_arg(_nve_p{idx}_ptr, _nve_p{idx}_len) }} {{ {RESULT}::Ok(_s) => ::core::option::Option::Some(::std::borrow::ToOwned::to_owned(_s)), {RESULT}::Err(_) => {{ {invalid_arg} }} }},"
                );
                writeln!(out, "                    _ => {{ {invalid_arg} }},");
                writeln!(out, "                }};");
            }
            DirectParamKind::OptBytes => {
                writeln!(out, "                let {local} = match _nve_p{idx}_is_some {{");
                writeln!(out, "                    0 => ::core::option::Option::None,");
                writeln!(
                    out,
                    "                    1 => match unsafe {{ nve_abi::direct_bytes_arg(_nve_p{idx}_ptr, _nve_p{idx}_len) }} {{ {RESULT}::Ok(_b) => ::core::option::Option::Some(_b.to_vec()), {RESULT}::Err(_) => {{ {invalid_arg} }} }},"
                );
                writeln!(out, "                    _ => {{ {invalid_arg} }},");
                writeln!(out, "                }};");
            }
            _ => {
                let dec = wire_decode_exact_expr_with_prefix(
                    &format!("_nve_raw{idx}"),
                    &p.ty,
                    spec,
                    "$crate::",
                );
                writeln!(
                    out,
                    "                let _nve_raw{idx} = match unsafe {{ nve_abi::direct_bytes_arg(_nve_p{idx}_ptr, _nve_p{idx}_len) }} {{ {RESULT}::Ok(_b) => _b, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                );
                writeln!(
                    out,
                    "                let {local} = match {dec} {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                );
            }
        }
        call_args.push(local);
    }

    let trait_fn = format!("<$impl_ty as $crate::{pascal}Hybrid>::{}", rust_ident(&method.name));
    if method.is_async {
        let cb_ty = rust_owned_type_with_prefix(&method.return_type, "$crate::");
        writeln!(
            out,
            "                let (mut _nve_sender, _nve_scope) = nve_abi::DirectAsyncSender::new(nve_abi::wasm_async_done_trampoline, _nve_on_done_cb as usize as *mut ::core::ffi::c_void, _nve_request_id);"
        );
        call_args.push("_nve_cb".to_owned());
        writeln!(out, "                let _nve_cb = move |_nve_res: {cb_ty}| {{");
        emit_async_send_result(out, "                    ", "_nve_sender", "_nve_res", &ret);
        writeln!(out, "                }};");
        writeln!(
            out,
            "                let _nve_call = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{"
        );
        writeln!(out, "                    {trait_fn}({});", call_args.join(", "));
        writeln!(out, "                    nve_abi::NveModStatus::Ok.as_i32()");
        writeln!(out, "                }}));");
        writeln!(out, "                _nve_scope.finish(_nve_call)");
    } else {
        if uses_ok_sink {
            writeln!(
                out,
                "                let _nve_on_ok: ::core::option::Option<nve_abi::NveBytesSink> = ::core::option::Option::Some(nve_abi::wasm_bytes_sink_trampoline);"
            );
            writeln!(
                out,
                "                let _nve_ok_ctx: *mut ::core::ffi::c_void = _nve_on_ok_cb as usize as *mut ::core::ffi::c_void;"
            );
        }
        if uses_err_sink {
            writeln!(
                out,
                "                let _nve_on_err: ::core::option::Option<nve_abi::NveBytesSink> = ::core::option::Option::Some(nve_abi::wasm_bytes_sink_trampoline);"
            );
            writeln!(
                out,
                "                let _nve_err_ctx: *mut ::core::ffi::c_void = _nve_on_err_cb as usize as *mut ::core::ffi::c_void;"
            );
        }
        emit_wasm_sync_call(out, &trait_fn, &call_args, &ret, spec);
    }

    writeln!(out, "            }}));");
    writeln!(out, "            match _nve_caught {{");
    writeln!(out, "                {RESULT}::Ok(_nve_v) => _nve_v,");
    writeln!(
        out,
        "                {RESULT}::Err(_) => {},",
        if !direct_scalar_ok {
            "nve_abi::NveModStatus::InternalError.as_i32()".to_owned()
        } else if matches!(ret.ok, DirectOkKind::Void) {
            "()".to_owned()
        } else {
            c_zero_value(&method.return_type, spec)
        }
    );
    writeln!(out, "            }}");
    writeln!(out, "        }}");
}

fn emit_wasm_sync_call(
    out: &mut CodeWriter,
    trait_fn: &str,
    call_args: &[String],
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) {
    let call = format!("{trait_fn}({})", call_args.join(", "));
    if ret.err == DirectErrKind::None {
        if ret.wasm_direct_scalar_ok() {
            match &ret.ok {
                DirectOkKind::Void => writeln!(out, "                {call};"),
                DirectOkKind::Scalar(ty) => {
                    let enc = raw_encode_expr_with_prefix("_nve_ok", ty, spec, "$crate::");
                    writeln!(out, "                let _nve_ok = {call};");
                    writeln!(out, "                {enc}");
                }
                _ => {}
            }
            return;
        }
        writeln!(out, "                let _nve_ok = {call};");
        emit_wasm_ok_delivery(out, "                ", "_nve_ok", ret, spec);
        return;
    }
    writeln!(out, "                match {call} {{");
    writeln!(out, "                    {RESULT}::Ok(_nve_ok) => {{");
    emit_wasm_ok_delivery(out, "                        ", "_nve_ok", ret, spec);
    writeln!(out, "                    }}");
    writeln!(out, "                    {RESULT}::Err(_nve_err) => {{");
    emit_sync_err_delivery(out, "                        ", "_nve_err", &ret.err);
    writeln!(out, "                    }}");
    writeln!(out, "                }}");
}

fn emit_wasm_ok_delivery(
    out: &mut CodeWriter,
    indent: &str,
    val: &str,
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
) {
    if ret.wasm_uses_sync_ok_sink() {
        match &ret.ok {
            DirectOkKind::Scalar(ty) => {
                writeln!(
                    out,
                    "{indent}match nve_abi::codec::try_with_stack_writer::<512, _, _>(|_nve_w| {{"
                );
                emit_wire_encode_stmt(out, &format!("{indent}    "), "_nve_w", val, ty, ValAccess::Owned);
                writeln!(out, "{indent}    {RESULT}::Ok(())");
                writeln!(
                    out,
                    "{indent}}}, |_nve_bytes| {{ unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, _nve_bytes); }} {RESULT}::Ok::<(), nve_abi::codec::CodecError>(()) }}) {{"
                );
                writeln!(out, "{indent}    {RESULT}::Ok(()) => nve_abi::NveModStatus::Ok.as_i32(),");
                writeln!(out, "{indent}    {RESULT}::Err(_) => nve_abi::NveModStatus::Codec.as_i32(),");
                writeln!(out, "{indent}}}");
                return;
            }
            DirectOkKind::OptPod { inner, .. } => {
                writeln!(out, "{indent}match {val} {{");
                writeln!(out, "{indent}    ::core::option::Option::None => nve_abi::NveModStatus::OkNone.as_i32(),");
                writeln!(out, "{indent}    ::core::option::Option::Some(_nve_v) => {{");
                writeln!(
                    out,
                    "{indent}        match nve_abi::codec::try_with_stack_writer::<512, _, _>(|_nve_w| {{"
                );
                emit_wire_encode_stmt(
                    out,
                    &format!("{indent}            "),
                    "_nve_w",
                    "_nve_v",
                    inner,
                    ValAccess::Owned,
                );
                writeln!(out, "{indent}            {RESULT}::Ok(())");
                writeln!(
                    out,
                    "{indent}        }}, |_nve_bytes| {{ unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, _nve_bytes); }} {RESULT}::Ok::<(), nve_abi::codec::CodecError>(()) }}) {{"
                );
                writeln!(out, "{indent}            {RESULT}::Ok(()) => nve_abi::NveModStatus::Ok.as_i32(),");
                writeln!(out, "{indent}            {RESULT}::Err(_) => nve_abi::NveModStatus::Codec.as_i32(),");
                writeln!(out, "{indent}        }}");
                writeln!(out, "{indent}    }}");
                writeln!(out, "{indent}}}");
                return;
            }
            _ => {}
        }
    }
    emit_sync_ok_delivery(out, indent, val, &ret.ok, spec, "$crate::");
}
