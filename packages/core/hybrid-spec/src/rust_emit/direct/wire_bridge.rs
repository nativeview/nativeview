//! Rust `wire_to_direct_<snake>` bridge emitter translating canonical wire request bytes into
//! direct `NveMod<Name>HostOps` calls via `nve_abi::run_wire_to_direct` with zero-reencode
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
        "pub unsafe extern \"C\" fn wire_to_direct_{snake}(ops: *const ::core::ffi::c_void, surface: nve_abi::SurfaceToken, request_id: u64, method_id: u32, req_ptr: *const u8, req_len: usize, on_done: nve_abi::NveAsyncBytesDone, done_ctx: *mut ::core::ffi::c_void) -> i32 {{"
    );
    writeln!(
        out,
        "    let _nve_dispatch = |_nve_ops_ptr: *const {ops}, _nve_ops: &{ops}, _nve_surface: nve_abi::SurfaceToken, _nve_req_id: u64, _nve_mid: u32, _nve_req: &[u8], _nve_done: nve_abi::NveAsyncBytesDone, _nve_done_ctx: *mut ::core::ffi::c_void| -> i32 {{"
    );
    let surf_arg = if m.surface_scoped { "_nve_surface, " } else { "" };
    let sync_fallback = format!(
        "{{ let ::core::option::Option::Some(_nve_client) = (unsafe {{ {client}::from_static_ops(_nve_ops_ptr, _nve_surface) }}) else {{ return nve_abi::NveModStatus::SchemaMismatch.as_i32(); }}; nve_abi::wire_to_direct_sync_status(wire::dispatch_{snake}_wire(&_nve_client, {surf_arg}_nve_mid, _nve_req, |_nve_reply| unsafe {{ nve_abi::wire_to_direct_reply_ok(_nve_done, _nve_done_ctx, _nve_req_id, _nve_reply) }})) }}"
    );
    if has_async {
        writeln!(out, "        match _nve_mid {{");
        for method in async_methods {
            emit_async_arm(out, m, method, spec);
        }
        if !sync_methods.is_empty() {
            writeln!(out, "            _ => {sync_fallback},");
        } else {
            writeln!(out, "            _ => nve_abi::NveModStatus::Unsupported.as_i32(),");
        }
        writeln!(out, "        }}");
    } else if !sync_methods.is_empty() {
        writeln!(out, "        {sync_fallback}");
    } else {
        writeln!(out, "        nve_abi::NveModStatus::Unsupported.as_i32()");
    }
    writeln!(out, "    }};");
    writeln!(
        out,
        "    unsafe {{ nve_abi::run_wire_to_direct::<{ops}>(ops, surface, request_id, method_id, req_ptr, req_len, on_done, done_ctx, _nve_dispatch) }}"
    );
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "/// Registers [`wire_to_direct_{snake}`] in [`nve_abi::DirectWireBridgeRegistry::global`]."
    );
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(
        out,
        "pub fn register_{snake}_wire_bridge() {{ nve_abi::register_wire_bridge_for::<{ops}>(wire_to_direct_{snake}); }}"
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
    let bail = "return nve_abi::wire_to_direct_sync_status(::core::result::Result::Err(_e))";
    match shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}if let {RESULT}::Err(_e) = nve_abi::wire_decode_empty(_nve_req) {{ {bail}; }}");
            return Vec::new();
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{indent}let _nve_a0 = match ::core::str::from_utf8(_nve_req) {{ {RESULT}::Ok(_s) => _s, {RESULT}::Err(_) => return nve_abi::NveModStatus::Codec.as_i32() }};");
            return vec!["_nve_a0".to_owned()];
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{indent}let _nve_a0 = _nve_req;");
            return vec!["_nve_a0".to_owned()];
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{indent}let _nve_a0 = match nve_abi::decode_opt_raw_str_ref(_nve_req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => return nve_abi::NveModStatus::Codec.as_i32() }};");
            return vec!["_nve_a0".to_owned()];
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{indent}let _nve_a0 = match nve_abi::decode_opt_raw_bytes_ref(_nve_req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_) => return nve_abi::NveModStatus::Codec.as_i32() }};");
            return vec!["_nve_a0".to_owned()];
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional
            if params.len() == 1 =>
        {
            let owned_ty = rust_owned_type(&params[0].ty);
            if matches!(classify_direct_param(&params[0].ty, spec), DirectParamKind::WireEncoded) {
                writeln!(out, "{indent}let _nve_a0 = match nve_abi::validate_wire_exact::<{owned_ty}>(_nve_req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => {bail} }};");
            } else {
                writeln!(out, "{indent}let _nve_a0 = match nve_abi::wire_decode_exact::<{owned_ty}>(_nve_req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => {bail} }};");
            }
            return vec!["_nve_a0".to_owned()];
        }
        _ => {}
    }
    writeln!(out, "{indent}let _nve_parsed = (|| -> {RESULT}<_, nve_abi::codec::TransportError> {{");
    writeln!(out, "{indent}    let mut _nve_rb = nve_abi::codec::ByteReader::new(_nve_req);");
    let mut names = Vec::with_capacity(params.len());
    for (idx, p) in params.iter().enumerate() {
        let v = format!("_nve_a{idx}");
        if matches!(classify_direct_param(&p.ty, spec), DirectParamKind::WireEncoded) {
            let owned_ty = rust_owned_type(&p.ty);
            writeln!(out, "{indent}    let {v} = nve_abi::read_validated_wire_slice::<{owned_ty}>(&mut _nve_rb)?;");
        } else {
            let dec = wire_decode_expr_with_prefix("&mut _nve_rb", &p.ty, true, "");
            writeln!(out, "{indent}    let {v} = {dec};");
        }
        names.push(v);
    }
    writeln!(out, "{indent}    _nve_rb.finish()?;");
    let ok_tuple = format!("({})", names.join(", "));
    writeln!(out, "{indent}    {RESULT}::Ok({ok_tuple})");
    writeln!(out, "{indent}}})();");
    writeln!(out, "{indent}let {ok_tuple} = match _nve_parsed {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => {bail} }};");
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
        "                let ::core::option::Option::Some(_nve_fn) = _nve_ops.{mn} else {{ return nve_abi::NveModStatus::Unsupported.as_i32(); }};"
    );
    let decoded_args = emit_wire_to_direct_req_decode(out, "                ", &method.params, &req_shape, spec);

    let mut call_args = vec![
        "_nve_ops.host_ctx".to_owned(),
        "_nve_surface".to_owned(),
        "_nve_req_id".to_owned(),
    ];
    for (idx, p) in method.params.iter().enumerate() {
        let pn = &decoded_args[idx];
        match classify_direct_param(&p.ty, spec) {
            DirectParamKind::Scalar => call_args.push(raw_encode_expr(pn, &p.ty, spec)),
            DirectParamKind::OptPod { suffix, inner } => {
                writeln!(
                    out,
                    "                let _nve_p_{idx} = match {pn} {{ ::core::option::Option::Some(_nve_v) => NveHybridOpt{suffix} {{ is_some: 1, value: {} }}, ::core::option::Option::None => <NveHybridOpt{suffix} as ::core::default::Default>::default() }};",
                    raw_encode_expr("_nve_v", &inner, spec)
                );
                call_args.push(format!("_nve_p_{idx}"));
            }
            DirectParamKind::Str => {
                call_args.push(format!("nve_abi::slab_ptr({pn}.as_bytes())"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
                call_args.push(format!("nve_abi::slab_ptr({pn})"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::OptStr => {
                writeln!(
                    out,
                    "                let (_nve_is_{idx}, _nve_ptr_{idx}, _nve_len_{idx}) = match {pn}.as_deref() {{ ::core::option::Option::Some(_nve_s) => (1u8, nve_abi::slab_ptr(_nve_s.as_bytes()), _nve_s.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};"
                );
                call_args.push(format!("_nve_is_{idx}"));
                call_args.push(format!("_nve_ptr_{idx}"));
                call_args.push(format!("_nve_len_{idx}"));
            }
            DirectParamKind::OptBytes => {
                writeln!(
                    out,
                    "                let (_nve_is_{idx}, _nve_ptr_{idx}, _nve_len_{idx}) = match {pn}.as_deref() {{ ::core::option::Option::Some(_nve_b) => (1u8, nve_abi::slab_ptr(_nve_b), _nve_b.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};"
                );
                call_args.push(format!("_nve_is_{idx}"));
                call_args.push(format!("_nve_ptr_{idx}"));
                call_args.push(format!("_nve_len_{idx}"));
            }
        }
    }
    call_args.push("_nve_cb".to_owned());
    call_args.push("_nve_cb_ctx".to_owned());
    writeln!(
        out,
        "                nve_abi::wire_to_direct_call_async(_nve_req_id, {}, _nve_done, _nve_done_ctx, |_nve_cb, _nve_cb_ctx| unsafe {{ _nve_fn({}) }})",
        ret.is_option_ok(),
        call_args.join(", ")
    );
    writeln!(out, "            }}");
}
