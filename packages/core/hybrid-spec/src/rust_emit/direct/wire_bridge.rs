//! Rust `wire_to_direct_<snake>` bridge emitter translating canonical wire request bytes into
//! direct `NvMod<Name>HostOps` calls via `nativeview_abi::run_wire_to_direct` with zero-reencode
//! validated wire-slice pass-through for `DirectParamKind::WireEncoded` parameters.

use crate::naming::{to_pascal_case, to_snake_case, rust_ident};
use crate::schema::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridParamSpec};
use crate::model::direct_model::{
    DirectParamKind, DirectReturnSpec, WirePayloadShape, classify_direct_param,
    classify_wire_params, mod_host_ops_name, mod_method_id_const,
};
use crate::writer::CodeWriter;

use super::super::type_map::{RESULT, raw_encode_expr, rust_owned_type};
use super::super::wire::codec_gen::wire_decode_expr_with_prefix;
use super::super::GENERATED_ALLOW_ATTR;

pub(crate) fn emit_wire_to_direct_bridge(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    sync_methods: &[&HybridMethodSpec],
    async_methods: &[&HybridMethodSpec],
    spec: &HybridFileSpec,
) {
    if !m.emit_wire {
        return;
    }
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let ops = mod_host_ops_name(&m.name);
    let client = format!("Direct{pascal}Client");
    let has_async = !async_methods.is_empty();

    writeln!(
        out,
        "/// Type-erased wire-to-direct bridge translating canonical wire request bytes into `{ops}` calls."
    );
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(
        out,
        "pub unsafe extern \"C\" fn wire_to_direct_{snake}(ops: *const ::core::ffi::c_void, surface: nativeview_abi::SurfaceToken, request_id: u64, method_id: u32, req_ptr: *const u8, req_len: usize, on_done: nativeview_abi::NvAsyncBytesDone, done_ctx: *mut ::core::ffi::c_void) -> i32 {{"
    );
    writeln!(
        out,
        "    let _nv_dispatch = |_nv_ops_ptr: *const {ops}, _nv_ops: &{ops}, _nv_surface: nativeview_abi::SurfaceToken, _nv_req_id: u64, _nv_mid: u32, _nv_req: &[u8], _nv_done: nativeview_abi::NvAsyncBytesDone, _nv_done_ctx: *mut ::core::ffi::c_void| -> i32 {{"
    );
    let surf_arg = if m.surface_scoped { "_nv_surface, " } else { "" };
    let sync_fallback = format!(
        "{{ let ::core::option::Option::Some(_nv_client) = (unsafe {{ {client}::from_static_ops(_nv_ops_ptr, _nv_surface) }}) else {{ return nativeview_abi::NvModStatus::SchemaMismatch.as_i32(); }}; nativeview_abi::wire_to_direct_sync_status(wire::dispatch_{snake}_wire(&_nv_client, {surf_arg}_nv_mid, _nv_req, |_nv_reply| unsafe {{ nativeview_abi::wire_to_direct_reply_ok(_nv_done, _nv_done_ctx, _nv_req_id, _nv_reply) }})) }}"
    );
    if has_async {
        writeln!(out, "        match _nv_mid {{");
        for method in async_methods {
            emit_async_arm(out, m, method, spec);
        }
        if !sync_methods.is_empty() {
            writeln!(out, "            _ => {sync_fallback},");
        } else {
            writeln!(out, "            _ => nativeview_abi::NvModStatus::Unsupported.as_i32(),");
        }
        writeln!(out, "        }}");
    } else if !sync_methods.is_empty() {
        writeln!(out, "        {sync_fallback}");
    } else {
        writeln!(out, "        nativeview_abi::NvModStatus::Unsupported.as_i32()");
    }
    writeln!(out, "    }};");
    writeln!(
        out,
        "    unsafe {{ nativeview_abi::run_wire_to_direct::<{ops}>(ops, surface, request_id, method_id, req_ptr, req_len, on_done, done_ctx, _nv_dispatch) }}"
    );
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "/// Registers [`wire_to_direct_{snake}`] in [`nativeview_abi::DirectWireBridgeRegistry::global`]."
    );
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(
        out,
        "pub fn register_{snake}_wire_bridge() {{ nativeview_abi::register_wire_bridge_for::<{ops}>(wire_to_direct_{snake}); }}"
    );
    writeln!(out);
}

fn emit_wire_to_direct_req_decode(
    out: &mut CodeWriter,
    indent: &str,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
    spec: &HybridFileSpec,
) -> Vec<String> {
    let bail = "return nativeview_abi::wire_to_direct_sync_status(::core::result::Result::Err(_e))";
    match shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}if let {RESULT}::Err(_e) = nativeview_abi::wire_decode_empty(_nv_req) {{ {bail}; }}");
            return Vec::new();
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{indent}let _nv_a0 = match ::core::str::from_utf8(_nv_req) {{ {RESULT}::Ok(_s) => _s, {RESULT}::Err(_) => return nativeview_abi::NvModStatus::Codec.as_i32() }};");
            return vec!["_nv_a0".to_owned()];
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{indent}let _nv_a0 = _nv_req;");
            return vec!["_nv_a0".to_owned()];
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{indent}let _nv_a0 = match nativeview_abi::decode_opt_raw_str_ref(_nv_req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => return nativeview_abi::NvModStatus::Codec.as_i32() }};");
            return vec!["_nv_a0".to_owned()];
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{indent}let _nv_a0 = match nativeview_abi::decode_opt_raw_bytes_ref(_nv_req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => return nativeview_abi::NvModStatus::Codec.as_i32() }};");
            return vec!["_nv_a0".to_owned()];
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional
            if params.len() == 1 =>
        {
            let owned_ty = rust_owned_type(&params[0].ty);
            if matches!(classify_direct_param(&params[0].ty, spec), DirectParamKind::WireEncoded) {
                writeln!(out, "{indent}let _nv_a0 = match nativeview_abi::validate_wire_exact::<{owned_ty}>(_nv_req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => {bail} }};");
            } else {
                writeln!(out, "{indent}let _nv_a0 = match nativeview_abi::wire_decode_exact::<{owned_ty}>(_nv_req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => {bail} }};");
            }
            return vec!["_nv_a0".to_owned()];
        }
        _ => {}
    }
    writeln!(out, "{indent}let _nv_parsed = (|| -> {RESULT}<_, nativeview_abi::codec::TransportError> {{");
    writeln!(out, "{indent}    let mut _nv_rb = nativeview_abi::codec::ByteReader::new(_nv_req);");
    let mut names = Vec::with_capacity(params.len());
    for (idx, p) in params.iter().enumerate() {
        let v = format!("_nv_a{idx}");
        if matches!(classify_direct_param(&p.ty, spec), DirectParamKind::WireEncoded) {
            let owned_ty = rust_owned_type(&p.ty);
            writeln!(out, "{indent}    let {v} = nativeview_abi::read_validated_wire_slice::<{owned_ty}>(&mut _nv_rb)?;");
        } else {
            let dec = wire_decode_expr_with_prefix("&mut _nv_rb", &p.ty, true, "");
            writeln!(out, "{indent}    let {v} = {dec};");
        }
        names.push(v);
    }
    writeln!(out, "{indent}    _nv_rb.finish()?;");
    let ok_tuple = format!("({})", names.join(", "));
    writeln!(out, "{indent}    {RESULT}::Ok({ok_tuple})");
    writeln!(out, "{indent}}})();");
    writeln!(out, "{indent}let {ok_tuple} = match _nv_parsed {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => {bail} }};");
    names
}

fn emit_async_arm(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    spec: &HybridFileSpec,
) {
    let mid = mod_method_id_const(&m.name, &method.name);
    let mn = rust_ident(&method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let req_shape = classify_wire_params(&method.params, spec);

    writeln!(out, "            {mid} => {{");
    writeln!(
        out,
        "                let ::core::option::Option::Some(_nv_fn) = _nv_ops.{mn} else {{ return nativeview_abi::NvModStatus::Unsupported.as_i32(); }};"
    );
    let decoded_args = emit_wire_to_direct_req_decode(out, "                ", &method.params, &req_shape, spec);

    let mut call_args = vec![
        "_nv_ops.host_ctx".to_owned(),
        "_nv_surface".to_owned(),
        "_nv_req_id".to_owned(),
    ];
    for (idx, p) in method.params.iter().enumerate() {
        let pn = &decoded_args[idx];
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => call_args.push(raw_encode_expr(pn, &p.ty, spec)),
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(
                    out,
                    "                let _nv_p_{idx} = match {pn} {{ ::core::option::Option::Some(_nv_v) => NvHybridOpt{suffix} {{ is_some: 1, value: {} }}, ::core::option::Option::None => <NvHybridOpt{suffix} as ::core::default::Default>::default() }};",
                    raw_encode_expr("_nv_v", &inner, spec)
                );
                call_args.push(format!("_nv_p_{idx}"));
            }
            DirectParamKind::Str => {
                call_args.push(format!("nativeview_abi::slab_ptr({pn}.as_bytes())"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
                call_args.push(format!("nativeview_abi::slab_ptr({pn})"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::OptStr => {
                writeln!(
                    out,
                    "                let (_nv_is_{idx}, _nv_ptr_{idx}, _nv_len_{idx}) = match {pn}.as_deref() {{ ::core::option::Option::Some(_nv_s) => (1u8, nativeview_abi::slab_ptr(_nv_s.as_bytes()), _nv_s.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};"
                );
                call_args.push(format!("_nv_is_{idx}"));
                call_args.push(format!("_nv_ptr_{idx}"));
                call_args.push(format!("_nv_len_{idx}"));
            }
            DirectParamKind::OptBytes => {
                writeln!(
                    out,
                    "                let (_nv_is_{idx}, _nv_ptr_{idx}, _nv_len_{idx}) = match {pn}.as_deref() {{ ::core::option::Option::Some(_nv_b) => (1u8, nativeview_abi::slab_ptr(_nv_b), _nv_b.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};"
                );
                call_args.push(format!("_nv_is_{idx}"));
                call_args.push(format!("_nv_ptr_{idx}"));
                call_args.push(format!("_nv_len_{idx}"));
            }
        }
    }
    call_args.push("_nv_cb".to_owned());
    call_args.push("_nv_cb_ctx".to_owned());
    writeln!(
        out,
        "                nativeview_abi::wire_to_direct_call_async(_nv_req_id, {}, _nv_done, _nv_done_ctx, |_nv_cb, _nv_cb_ctx| unsafe {{ _nv_fn({}) }})",
        ret.is_option_ok(),
        call_args.join(", ")
    );
    writeln!(out, "            }}");
}
