//! `#[cfg(target_arch = "wasm32")]` export emission for `export_<snake>_direct!`:
//! - Scalar/enum/bool/numeric args pass directly as WASM values (`u8`..`u64`/`i32`/`i64`/`f32`/`f64`/`usize`).
//! - `Struct` / `OptPod` / `WireEncoded` args and returns use positional `nativeview-codec` wire bytes
//!   through `(ptr, len)` / imported `"nv_direct"` byte sinks so `wasm32` never depends on C struct
//!   padding layouts across JS linear memory.
//! - Synchronous byte sinks and async completions pass integer `u32` callback IDs routed through
//!   `nativeview_abi::wasm_bytes_sink_trampoline` / `nativeview_abi::wasm_async_done_trampoline`.

use crate::naming::{rust_ident, to_pascal_case};
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::model::direct::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, classify_direct_param,
    mod_c_fn_name,
};
use crate::writer::CodeWriter;

use super::super::GENERATED_ALLOW_ATTR;
use super::common::{
    emit_async_send_result, emit_sync_err_delivery, emit_sync_ok_delivery,
};
use super::super::type_map::{
    RESULT, c_zero_value, raw_c_type_with_prefix, raw_decode_expr_with_prefix,
    raw_encode_expr_with_prefix, rust_owned_type_with_prefix,
};

pub(crate) fn emit_direct_rust_wasm_export_fn(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
    prefix: &str,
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
        c_params.push("_nv_handle: nativeview_abi::NvAppHandle".to_owned());
    }
    if method.is_async {
        c_params.push("_nv_request_id: u64".to_owned());
    }
    for (idx, p) in method.params.iter().enumerate() {
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar if !matches!(p.ty, HybridType::Struct(_)) => {
                c_params.push(format!(
                    "_nv_p{idx}: {}",
                    raw_c_type_with_prefix(&p.ty, spec, prefix)
                ));
            }
            DirectParamKind::OptStr | DirectParamKind::OptBytes => {
                c_params.push(format!("_nv_p{idx}_is_some: u8"));
                c_params.push(format!("_nv_p{idx}_ptr: *const u8"));
                c_params.push(format!("_nv_p{idx}_len: usize"));
            }
            _ => {
                c_params.push(format!("_nv_p{idx}_ptr: *const u8"));
                c_params.push(format!("_nv_p{idx}_len: usize"));
            }
        }
    }
    if method.is_async {
        c_params.push("_nv_on_done_cb: u32".to_owned());
    } else {
        if let Some(pod) = out_scalar {
            c_params.push(format!(
                "_nv_out_ok: *mut {}",
                raw_c_type_with_prefix(pod, spec, prefix)
            ));
        }
        if uses_ok_sink {
            c_params.push("_nv_on_ok_cb: u32".to_owned());
        }
        if uses_err_sink {
            c_params.push("_nv_on_err_cb: u32".to_owned());
        }
    }

    let c_ret = if direct_scalar_ok {
        match &ret.ok {
            DirectOkKind::Void => String::new(),
            DirectOkKind::Scalar(ty) => {
                format!(" -> {}", raw_c_type_with_prefix(ty, spec, prefix))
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

    writeln!(out, "        {GENERATED_ALLOW_ATTR}");
    writeln!(out, "        #[cfg(target_arch = \"wasm32\")]");
    writeln!(out, "        #[unsafe(no_mangle)]");
    writeln!(
        out,
        "        pub unsafe extern \"C\" fn {c_name}({}){c_ret} {{",
        c_params.join(", ")
    );
    writeln!(
        out,
        "            let _nv_caught = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{"
    );
    if !m.stateless {
        writeln!(
            out,
            "                if _nv_handle.is_null() {{ {} }}",
            err_ret("nativeview_abi::NvModStatus::NullHandle.as_i32()")
        );
        writeln!(
            out,
            "                let ::core::result::Result::Ok(mut _nv_guard) = (unsafe {{ nativeview_abi::DirectHandle::<$impl_ty>::enter(_nv_handle) }}) else {{ {} }};",
            err_ret("nativeview_abi::NvModStatus::InvalidArg.as_i32()")
        );
    }

    let mut call_args = Vec::new();
    if !m.stateless {
        call_args.push("&mut *_nv_guard".to_owned());
    }
    if method.is_async {
        call_args.push("_nv_request_id".to_owned());
    }
    let invalid_arg = err_ret("nativeview_abi::NvModStatus::InvalidArg.as_i32()");
    for (idx, p) in method.params.iter().enumerate() {
        let local = format!("_nv_arg{idx}");
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar if !matches!(p.ty, HybridType::Struct(_)) => {
                if let Some(dec) =
                    raw_decode_expr_with_prefix(&format!("_nv_p{idx}"), &p.ty, spec, prefix)
                {
                    writeln!(
                        out,
                        "                let {local} = match {dec} {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                    );
                } else {
                    writeln!(out, "                let {local} = _nv_p{idx};");
                }
            }
            DirectParamKind::Str => {
                writeln!(
                    out,
                    "                let {local} = match unsafe {{ nativeview_abi::direct_str_arg(_nv_p{idx}_ptr, _nv_p{idx}_len) }} {{ {RESULT}::Ok(_s) => _s, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                );
            }
            DirectParamKind::Bytes => {
                writeln!(
                    out,
                    "                let {local} = match unsafe {{ nativeview_abi::direct_bytes_arg(_nv_p{idx}_ptr, _nv_p{idx}_len) }} {{ {RESULT}::Ok(_b) => _b, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                );
            }
            DirectParamKind::OptStr => {
                writeln!(
                    out,
                    "                let {local} = match unsafe {{ nativeview_abi::direct_opt_str_arg(_nv_p{idx}_is_some, _nv_p{idx}_ptr, _nv_p{idx}_len) }} {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                );
            }
            DirectParamKind::OptBytes => {
                writeln!(
                    out,
                    "                let {local} = match unsafe {{ nativeview_abi::direct_opt_bytes_arg(_nv_p{idx}_is_some, _nv_p{idx}_ptr, _nv_p{idx}_len) }} {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                );
            }
            _ => {
                let owned_ty = rust_owned_type_with_prefix(&p.ty, prefix);
                writeln!(
                    out,
                    "                let {local} = match unsafe {{ nativeview_abi::direct_wire_arg::<{owned_ty}>(_nv_p{idx}_ptr, _nv_p{idx}_len) }} {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => {{ {invalid_arg} }} }};"
                );
            }
        }
        call_args.push(local);
    }

    let trait_fn = format!("<$impl_ty as {prefix}{pascal}Hybrid>::{}", rust_ident(&method.name));
    if method.is_async {
        let cb_ty = rust_owned_type_with_prefix(&method.return_type, prefix);
        writeln!(
            out,
            "                let (mut _nv_sender, _nv_scope) = nativeview_abi::DirectAsyncSender::new(nativeview_abi::wasm_async_done_trampoline, _nv_on_done_cb as usize as *mut ::core::ffi::c_void, _nv_request_id);"
        );
        call_args.push("_nv_cb".to_owned());
        writeln!(out, "                let _nv_cb = move |_nv_res: {cb_ty}| {{");
        emit_async_send_result(out, "                    ", "&mut _nv_sender", "_nv_res", &ret);
        writeln!(out, "                }};");
        writeln!(
            out,
            "                let _nv_call = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{"
        );
        writeln!(out, "                    {trait_fn}({});", call_args.join(", "));
        writeln!(out, "                    nativeview_abi::NvModStatus::Ok.as_i32()");
        writeln!(out, "                }}));");
        writeln!(out, "                _nv_scope.finish(_nv_call)");
    } else {
        if uses_ok_sink {
            writeln!(
                out,
                "                let _nv_on_ok: ::core::option::Option<nativeview_abi::NvBytesSink> = ::core::option::Option::Some(nativeview_abi::wasm_bytes_sink_trampoline);"
            );
            writeln!(
                out,
                "                let _nv_ok_ctx: *mut ::core::ffi::c_void = _nv_on_ok_cb as usize as *mut ::core::ffi::c_void;"
            );
        }
        if uses_err_sink {
            writeln!(
                out,
                "                let _nv_on_err: ::core::option::Option<nativeview_abi::NvBytesSink> = ::core::option::Option::Some(nativeview_abi::wasm_bytes_sink_trampoline);"
            );
            writeln!(
                out,
                "                let _nv_err_ctx: *mut ::core::ffi::c_void = _nv_on_err_cb as usize as *mut ::core::ffi::c_void;"
            );
        }
        emit_wasm_sync_call(out, &trait_fn, &call_args, &ret, spec, prefix);
    }

    writeln!(out, "            }}));");
    writeln!(out, "            match _nv_caught {{");
    writeln!(out, "                {RESULT}::Ok(_nv_v) => _nv_v,");
    writeln!(
        out,
        "                {RESULT}::Err(_) => {},",
        if !direct_scalar_ok {
            "nativeview_abi::NvModStatus::InternalError.as_i32()".to_owned()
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
    prefix: &str,
) {
    let call = format!("{trait_fn}({})", call_args.join(", "));
    if ret.err == DirectErrKind::None {
        if ret.wasm_direct_scalar_ok() {
            match &ret.ok {
                DirectOkKind::Void => writeln!(out, "                {call};"),
                DirectOkKind::Scalar(ty) => {
                    let enc = raw_encode_expr_with_prefix("_nv_ok", ty, spec, prefix);
                    writeln!(out, "                let _nv_ok = {call};");
                    writeln!(out, "                {enc}");
                }
                _ => {}
            }
            return;
        }
        writeln!(out, "                let _nv_ok = {call};");
        emit_wasm_ok_delivery(out, "                ", "_nv_ok", ret, spec, prefix);
        return;
    }
    writeln!(out, "                match {call} {{");
    writeln!(out, "                    {RESULT}::Ok(_nv_ok) => {{");
    emit_wasm_ok_delivery(out, "                        ", "_nv_ok", ret, spec, prefix);
    writeln!(out, "                    }}");
    writeln!(out, "                    {RESULT}::Err(_nv_err) => {{");
    emit_sync_err_delivery(out, "                        ", "_nv_err", &ret.err);
    writeln!(out, "                    }}");
    writeln!(out, "                }}");
}

fn emit_wasm_ok_delivery(
    out: &mut CodeWriter,
    indent: &str,
    val: &str,
    ret: &DirectReturnSpec,
    spec: &HybridFileSpec,
    prefix: &str,
) {
    if ret.wasm_uses_sync_ok_sink() {
        match &ret.ok {
            DirectOkKind::Scalar(_) => {
                writeln!(
                    out,
                    "{indent}unsafe {{ nativeview_abi::deliver_sync_wire(_nv_on_ok, _nv_ok_ctx, |_nv_w| nativeview_abi::codec::NvEncode::encode(&{val}, _nv_w)) }}"
                );
                return;
            }
            DirectOkKind::OptPod { .. } => {
                writeln!(
                    out,
                    "{indent}unsafe {{ nativeview_abi::deliver_sync_opt_wire(_nv_on_ok, _nv_ok_ctx, {val}, |_nv_v, _nv_w| nativeview_abi::codec::NvEncode::encode(&_nv_v, _nv_w)) }}"
                );
                return;
            }
            _ => {}
        }
    }
    emit_sync_ok_delivery(out, indent, val, &ret.ok, spec, prefix);
}
