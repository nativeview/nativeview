//! Rust `wire_to_direct_<snake>` bridge emitter translating canonical wire request bytes into
//! direct `NveMod<Name>HostOps` calls for `nve pair` thin clients (zero module crate deps in
//! `nve-runtime`).

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{HybridFileSpec, HybridMethodSpec, HybridModuleSpec};
use crate::targets::direct_model::{
    DirectParamKind, DirectReturnSpec, classify_direct_param, classify_wire_params,
    mod_host_ops_name, mod_method_id_const, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::type_map::{RESULT, raw_encode_expr};
use super::wire_codec_gen::{ValAccess, emit_wire_encode_stmt};
use super::wire_emitter::emit_dispatch_req_decode_with_prefix;
use super::GENERATED_ALLOW_ATTR;

pub(super) fn emit_wire_to_direct_bridge(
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
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);
    let has_async = !async_methods.is_empty();

    writeln!(
        out,
        "/// Type-erased wire-to-direct bridge translating canonical wire request bytes into"
    );
    writeln!(
        out,
        "/// `{ops}` invocations (`method_id == 0` cancels the LE `u64` request id in `req`)."
    );
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "pub unsafe extern \"C\" fn wire_to_direct_{snake}(");
    writeln!(out, "    ops: *const ::core::ffi::c_void,");
    writeln!(out, "    surface: nve_abi::SurfaceToken,");
    writeln!(out, "    request_id: u64,");
    writeln!(out, "    method_id: u32,");
    writeln!(out, "    req_ptr: *const u8,");
    writeln!(out, "    req_len: usize,");
    writeln!(out, "    on_done: nve_abi::NveAsyncBytesDone,");
    writeln!(out, "    done_ctx: *mut ::core::ffi::c_void,");
    writeln!(out, ") -> i32 {{");
    writeln!(
        out,
        "    if ops.is_null() {{ return nve_abi::NveModStatus::NullHandle.as_i32(); }}"
    );
    writeln!(
        out,
        "    let _nve_caught = ::std::panic::catch_unwind(::std::panic::AssertUnwindSafe(|| {{"
    );
    writeln!(
        out,
        "        let ::core::option::Option::Some(_nve_req) = (unsafe {{ nve_abi::sink_bytes(req_ptr, req_len) }}) else {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }};"
    );
    writeln!(out, "        let _nve_ops_ptr = ops.cast::<{ops}>();");
    writeln!(
        out,
        "        if !_nve_ops_ptr.is_aligned() || !unsafe {{ nve_abi::DirectOpsHeader::validate_prefix(ops, nve_abi::InterfaceId({svc_const}.0), {hash_const}, ::core::mem::size_of::<{ops}>()) }} {{ return nve_abi::NveModStatus::SchemaMismatch.as_i32(); }}"
    );
    writeln!(out, "        let _nve_ops = unsafe {{ &*_nve_ops_ptr }};");
    writeln!(out, "        let _nve_surface = surface.canonicalize();");
    writeln!(out, "        if method_id == 0 {{");
    writeln!(out, "            if _nve_req.len() != 8 {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }}");
    writeln!(out, "            let _nve_cancel_id = u64::from_le_bytes([_nve_req[0], _nve_req[1], _nve_req[2], _nve_req[3], _nve_req[4], _nve_req[5], _nve_req[6], _nve_req[7]]);");
    writeln!(out, "            let _ = nve_abi::DirectWireBridgeRegistry::global().cancel_async_adapter(_nve_cancel_id);");
    if has_async {
        writeln!(out, "            if let ::core::option::Option::Some(_nve_cancel) = _nve_ops.cancel {{ unsafe {{ _nve_cancel(_nve_ops.host_ctx, _nve_surface, _nve_cancel_id) }}; }}");
    }
    writeln!(out, "            return nve_abi::NveModStatus::Ok.as_i32();");
    writeln!(out, "        }}");
    writeln!(out, "        let _nve_req_id = request_id;");
    if has_async {
        writeln!(out, "        match method_id {{");
        for method in async_methods {
            emit_async_arm(out, m, method, spec);
        }
        if !sync_methods.is_empty() {
            writeln!(out, "            _ => {{");
            writeln!(
                out,
                "                let ::core::option::Option::Some(_nve_client) = (unsafe {{ {client}::from_static_ops(_nve_ops_ptr, _nve_surface) }}) else {{ return nve_abi::NveModStatus::SchemaMismatch.as_i32(); }};"
            );
            let surf_arg = if m.surface_scoped { "_nve_surface, " } else { "" };
            writeln!(
                out,
                "                match wire::dispatch_{snake}_wire(&_nve_client, {surf_arg}method_id, _nve_req, |_nve_reply| {{ unsafe {{ on_done(done_ctx, _nve_req_id, nve_abi::NveModStatus::Ok.as_i32(), nve_abi::slab_ptr(_nve_reply), _nve_reply.len()) }}; }}) {{"
            );
            writeln!(out, "                    {RESULT}::Ok(()) => nve_abi::NveModStatus::Ok.as_i32(),");
            writeln!(out, "                    {RESULT}::Err(_nve_te) => <nve_abi::NveModStatus as ::core::convert::From<nve_abi::codec::TransportError>>::from(_nve_te).as_i32(),");
            writeln!(out, "                }}");
            writeln!(out, "            }}");
        } else {
            writeln!(out, "            _ => nve_abi::NveModStatus::Unsupported.as_i32(),");
        }
        writeln!(out, "        }}");
    } else if !sync_methods.is_empty() {
        writeln!(
            out,
            "        let ::core::option::Option::Some(_nve_client) = (unsafe {{ {client}::from_static_ops(_nve_ops_ptr, _nve_surface) }}) else {{ return nve_abi::NveModStatus::SchemaMismatch.as_i32(); }};"
        );
        let surf_arg = if m.surface_scoped { "_nve_surface, " } else { "" };
        writeln!(
            out,
            "        match wire::dispatch_{snake}_wire(&_nve_client, {surf_arg}method_id, _nve_req, |_nve_reply| {{ unsafe {{ on_done(done_ctx, _nve_req_id, nve_abi::NveModStatus::Ok.as_i32(), nve_abi::slab_ptr(_nve_reply), _nve_reply.len()) }}; }}) {{"
        );
        writeln!(out, "            {RESULT}::Ok(()) => nve_abi::NveModStatus::Ok.as_i32(),");
        writeln!(out, "            {RESULT}::Err(_nve_te) => <nve_abi::NveModStatus as ::core::convert::From<nve_abi::codec::TransportError>>::from(_nve_te).as_i32(),");
        writeln!(out, "        }}");
    } else {
        writeln!(out, "        nve_abi::NveModStatus::Unsupported.as_i32()");
    }
    writeln!(out, "    }}));");
    writeln!(
        out,
        "    _nve_caught.unwrap_or(nve_abi::NveModStatus::InternalError.as_i32())"
    );
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "/// Registers [`wire_to_direct_{snake}`] in [`nve_abi::DirectWireBridgeRegistry::global`]."
    );
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "pub fn register_{snake}_wire_bridge() {{");
    writeln!(
        out,
        "    let _ = nve_abi::DirectWireBridgeRegistry::global().register_wire_bridge(nve_abi::InterfaceId({svc_const}.0), {hash_const}, wire_to_direct_{snake});"
    );
    writeln!(out, "}}");
    writeln!(out);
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
    writeln!(out, "                let req = _nve_req;");
    writeln!(
        out,
        "                let _nve_parsed = (|| -> {RESULT}<_, nve_abi::codec::TransportError> {{"
    );
    let decoded_args =
        emit_dispatch_req_decode_with_prefix(out, "                    ", &method.params, &req_shape, spec, "");
    let ok_tuple = if decoded_args.len() == 1 {
        decoded_args[0].clone()
    } else {
        format!("({})", decoded_args.join(", "))
    };
    writeln!(out, "                    {RESULT}::Ok({ok_tuple})");
    writeln!(out, "                }})();");
    writeln!(
        out,
        "                let _nve_t = match _nve_parsed {{ {RESULT}::Ok(_nve_v) => _nve_v, {RESULT}::Err(_nve_e) => return <nve_abi::NveModStatus as ::core::convert::From<nve_abi::codec::TransportError>>::from(_nve_e).as_i32() }};"
    );
    if !decoded_args.is_empty() {
        let bind = if decoded_args.len() == 1 {
            format!("let {} = _nve_t;", decoded_args[0])
        } else {
            format!("let ({}) = _nve_t;", decoded_args.join(", "))
        };
        writeln!(out, "                {bind}");
    }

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
            DirectParamKind::Bytes => {
                call_args.push(format!("nve_abi::slab_ptr({pn})"));
                call_args.push(format!("{pn}.len()"));
            }
            DirectParamKind::OptStr => {
                writeln!(
                    out,
                    "                let (_nve_is_{idx}, _nve_ptr_{idx}, _nve_len_{idx}) = match &{pn} {{ ::core::option::Option::Some(_nve_s) => (1u8, nve_abi::slab_ptr(_nve_s.as_bytes()), _nve_s.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};"
                );
                call_args.push(format!("_nve_is_{idx}"));
                call_args.push(format!("_nve_ptr_{idx}"));
                call_args.push(format!("_nve_len_{idx}"));
            }
            DirectParamKind::OptBytes => {
                writeln!(
                    out,
                    "                let (_nve_is_{idx}, _nve_ptr_{idx}, _nve_len_{idx}) = match &{pn} {{ ::core::option::Option::Some(_nve_b) => (1u8, nve_abi::slab_ptr(_nve_b.as_slice()), _nve_b.len()), ::core::option::Option::None => (0u8, ::core::ptr::null(), 0usize) }};"
                );
                call_args.push(format!("_nve_is_{idx}"));
                call_args.push(format!("_nve_ptr_{idx}"));
                call_args.push(format!("_nve_len_{idx}"));
            }
            DirectParamKind::WireEncoded => {
                writeln!(out, "                let mut _nve_sb_{idx} = [0u8; 512];");
                writeln!(out, "                let mut _nve_wb_{idx} = nve_abi::codec::StackWriter::new(&mut _nve_sb_{idx});");
                writeln!(out, "                let _nve_enc_{idx} = (|| -> {RESULT}<(), nve_abi::codec::CodecError> {{");
                writeln!(out, "                    let _nve_wr_{idx} = &mut _nve_wb_{idx};");
                emit_wire_encode_stmt(out, "                    ", &format!("_nve_wr_{idx}"), pn, &p.ty, ValAccess::Owned);
                writeln!(out, "                    {RESULT}::Ok(())");
                writeln!(out, "                }})();");
                writeln!(out, "                if _nve_enc_{idx}.is_err() {{ return nve_abi::NveModStatus::Codec.as_i32(); }}");
                writeln!(out, "                let _nve_wp_{idx} = _nve_wb_{idx}.as_slice();");
                call_args.push(format!("nve_abi::slab_ptr(_nve_wp_{idx})"));
                call_args.push(format!("_nve_wp_{idx}.len()"));
            }
        }
    }

    if ret.is_option_ok() {
        writeln!(
            out,
            "                nve_abi::DirectWireBridgeRegistry::global().register_async_option_adapter(_nve_req_id, on_done, done_ctx);"
        );
        call_args.push("::core::option::Option::Some(nve_abi::wire_option_async_done_trampoline)".to_owned());
        call_args.push("::core::ptr::null_mut()".to_owned());
        writeln!(out, "                let _nve_rc = unsafe {{ _nve_fn({}) }};", call_args.join(", "));
        writeln!(out, "                if _nve_rc != 0 {{");
        writeln!(out, "                    let _ = nve_abi::DirectWireBridgeRegistry::global().cancel_async_adapter(_nve_req_id);");
        writeln!(out, "                    return if _nve_rc < 0 {{ _nve_rc }} else {{ nve_abi::NveModStatus::Codec.as_i32() }};");
        writeln!(out, "                }}");
        writeln!(out, "                nve_abi::NveModStatus::Ok.as_i32()");
    } else {
        call_args.push("::core::option::Option::Some(on_done)".to_owned());
        call_args.push("done_ctx".to_owned());
        writeln!(out, "                let _nve_rc = unsafe {{ _nve_fn({}) }};", call_args.join(", "));
        writeln!(out, "                if _nve_rc == 0 {{ nve_abi::NveModStatus::Ok.as_i32() }} else if _nve_rc < 0 {{ _nve_rc }} else {{ nve_abi::NveModStatus::Codec.as_i32() }}");
    }
    writeln!(out, "            }}");
}
