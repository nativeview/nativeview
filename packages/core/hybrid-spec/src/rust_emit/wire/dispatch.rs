//! Sync and async `dispatch_<snake>_wire*` emitters for `pub mod wire`.

use crate::model::batch::DirectBatchSpec;
use crate::model::direct::{
    DirectErrKind, DirectReturnSpec, WirePayloadShape, classify_wire_params, classify_wire_single,
    fixed_wire_size, mod_method_id_const,
};
use crate::naming::rust_ident;
use crate::schema::{
    HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridParamSpec, HybridType,
};
use crate::writer::CodeWriter;

use super::super::direct::batch::wire_emitter::emit_wire_dispatch_batch_arm;
use super::super::type_map::{RESULT, rust_owned_type_with_prefix};
use super::codec_gen::wire_decode_expr_with_prefix;
use super::emitter::qualify_super_type;

fn map_backend_err_to_transport(err: &DirectErrKind) -> &'static str {
    match err {
        DirectErrKind::ModStatus => "nativeview_abi::codec::TransportError::from",
        DirectErrKind::CustomEnum(_) => "|_e| nativeview_abi::codec::TransportError::Status(_e.as_i32())",
        DirectErrKind::String => "nativeview_abi::codec::TransportError::Internal",
        DirectErrKind::None => "|_| nativeview_abi::codec::TransportError::Internal(::std::string::String::new())",
    }
}

pub(super) fn emit_wire_sync_dispatcher(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    sync_methods: &[&HybridMethodSpec],
    pascal: &str,
    snake: &str,
    spec: &HybridFileSpec,
) {
    let is_host = m.implementation == HybridImpl::Host;
    if is_host {
        let surf_sig = if m.surface_scoped { ", surface: nativeview_abi::SurfaceToken" } else { "" };
        writeln!(out, "    pub fn dispatch_{snake}_wire<B: super::{pascal}Backend + ?Sized>(backend: &B{surf_sig}, method_id: u32, req: &[u8], on_reply: impl ::core::ops::FnOnce(&[u8])) -> {RESULT}<(), nativeview_abi::codec::TransportError> {{");
    } else if m.stateless {
        writeln!(out, "    pub fn dispatch_{snake}_wire<B: super::{pascal}Hybrid>(method_id: u32, req: &[u8], on_reply: impl ::core::ops::FnOnce(&[u8])) -> {RESULT}<(), nativeview_abi::codec::TransportError> {{");
    } else {
        writeln!(out, "    pub fn dispatch_{snake}_wire<B: super::{pascal}Hybrid + ?Sized>(backend: &mut B, method_id: u32, req: &[u8], on_reply: impl ::core::ops::FnOnce(&[u8])) -> {RESULT}<(), nativeview_abi::codec::TransportError> {{");
    }
    writeln!(out, "        match method_id {{");
    for method in sync_methods {
        let mid = format!("super::{}", mod_method_id_const(&m.name, &method.name));
        let mn = rust_ident(&method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let ok_ty = ret.ok_hybrid_type(method);
        let req_shape = classify_wire_params(&method.params, spec);
        let reply_shape = classify_wire_single(ok_ty, spec);
        writeln!(out, "            {mid} => {{");
        let args = emit_dispatch_req_decode_with_prefix(out, "                ", &method.params, &req_shape, "super::");
        let call = if is_host {
            let mut host_args = Vec::new();
            if m.surface_scoped {
                host_args.push("surface".to_owned());
            }
            host_args.extend(args);
            format!("backend.{mn}({})", host_args.join(", "))
        } else if m.stateless {
            format!("<B as super::{pascal}Hybrid>::{mn}({})", args.join(", "))
        } else {
            let mut a = vec!["backend".to_owned()];
            a.extend(args);
            format!("<B as super::{pascal}Hybrid>::{mn}({})", a.join(", "))
        };
        if ret.err == DirectErrKind::None {
            writeln!(out, "                let _nv_ok = {call};");
        } else {
            let map_e = map_backend_err_to_transport(&ret.err);
            writeln!(out, "                let _nv_ok = {call}.map_err({map_e})?;");
        }
        emit_dispatch_reply_encode(out, "                ", "_nv_ok", ok_ty, &reply_shape, spec);
        writeln!(out, "            }}");
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_wire_dispatch_batch_arm(out, b);
    }
    writeln!(out, "            _ => {RESULT}::Err(nativeview_abi::codec::TransportError::Unsupported),");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out);
}

pub(super) fn emit_wire_async_dispatcher(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    async_methods: &[&HybridMethodSpec],
    pascal: &str,
    snake: &str,
    spec: &HybridFileSpec,
) {
    let is_host = m.implementation == HybridImpl::Host;
    if is_host {
        let surf_sig = if m.surface_scoped { ", surface: nativeview_abi::SurfaceToken" } else { "" };
        writeln!(
            out,
            "    pub fn dispatch_{snake}_wire_async<B: super::{pascal}AsyncBackend + ?Sized>(backend: &B{surf_sig}, method_id: u32, req: &[u8], on_done: nativeview_abi::codec::TransportDoneFn) {{"
        );
    } else if m.stateless {
        writeln!(
            out,
            "    pub fn dispatch_{snake}_wire_async<B: super::{pascal}Hybrid>(request_id: u64, method_id: u32, req: &[u8], on_done: nativeview_abi::codec::TransportDoneFn) {{"
        );
    } else {
        writeln!(
            out,
            "    pub fn dispatch_{snake}_wire_async<B: super::{pascal}Hybrid + ?Sized>(backend: &mut B, request_id: u64, method_id: u32, req: &[u8], on_done: nativeview_abi::codec::TransportDoneFn) {{"
        );
    }
    writeln!(out, "        match method_id {{");
    if !is_host {
        writeln!(out, "            0 => {{");
        writeln!(out, "                let {RESULT}::Ok(_nv_cancel_bytes): {RESULT}<[u8; 8], _> = req.try_into() else {{");
        writeln!(out, "                    on_done({RESULT}::Err(nativeview_abi::codec::TransportError::Invalid(::std::string::String::from(\"wire cancel payload must be an 8-byte little-endian request_id\"))));");
        writeln!(out, "                    return;");
        writeln!(out, "                }};");
        writeln!(out, "                let _nv_cancel_id = u64::from_le_bytes(_nv_cancel_bytes);");
        for method in async_methods {
            let mn = rust_ident(&method.name);
            if m.stateless {
                writeln!(out, "                <B as super::{pascal}Hybrid>::{mn}_cancel(_nv_cancel_id);");
            } else {
                writeln!(out, "                <B as super::{pascal}Hybrid>::{mn}_cancel(backend, _nv_cancel_id);");
            }
        }
        writeln!(out, "                on_done({RESULT}::Ok(&[]));");
        writeln!(out, "            }}");
    }
    for method in async_methods {
        let mid = format!("super::{}", mod_method_id_const(&m.name, &method.name));
        let mn = rust_ident(&method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let ok_ty = ret.ok_hybrid_type(method);
        let req_shape = classify_wire_params(&method.params, spec);
        let reply_shape = classify_wire_single(ok_ty, spec);
        writeln!(out, "            {mid} => {{");
        let args = emit_async_dispatch_req_decode(out, "                ", &method.params, &req_shape, "super::");
        let (res_expr, map_e) = if ret.err == DirectErrKind::None {
            (
                format!("{RESULT}::<_, nativeview_abi::codec::TransportError>::Ok(_nv_res)"),
                "|_e| _e",
            )
        } else {
            ("_nv_res".to_owned(), map_backend_err_to_transport(&ret.err))
        };
        let ret_ty = qualify_super_type(&method.return_type);
        let cb_body = match &reply_shape {
            WirePayloadShape::Empty => format!("nativeview_abi::wire_dispatch_async_void({res_expr}, on_done, {map_e})"),
            WirePayloadShape::RawStr | WirePayloadShape::RawBytes => {
                format!("nativeview_abi::wire_dispatch_async_raw({res_expr}, on_done, {map_e})")
            }
            WirePayloadShape::OptRawStr | WirePayloadShape::OptRawBytes => {
                format!("nativeview_abi::wire_dispatch_async_opt_raw({res_expr}, on_done, {map_e})")
            }
            _ => format!(
                "nativeview_abi::wire_dispatch_async_reply({res_expr}, on_done, {map_e}, |_nv_ok, _nv_w| nativeview_abi::codec::NvEncode::encode(&_nv_ok, _nv_w))"
            ),
        };
        if is_host {
            let mut call_a = Vec::new();
            if m.surface_scoped {
                call_a.push("surface".to_owned());
            }
            call_a.extend(args);
            call_a.push(format!("::std::boxed::Box::new(move |_nv_res: {ret_ty}| {cb_body})"));
            writeln!(out, "                let _ = backend.{mn}({});", call_a.join(", "));
        } else {
            let mut call_a = Vec::new();
            if !m.stateless {
                call_a.push("backend".to_owned());
            }
            call_a.push("request_id".to_owned());
            call_a.extend(args);
            call_a.push(format!("move |_nv_res: {ret_ty}| {cb_body}"));
            writeln!(out, "                <B as super::{pascal}Hybrid>::{mn}({});", call_a.join(", "));
        }
        writeln!(out, "            }}");
    }
    writeln!(out, "            _ => on_done({RESULT}::Err(nativeview_abi::codec::TransportError::Unsupported)),");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out);
}

pub(crate) fn emit_dispatch_req_decode_with_prefix(
    out: &mut CodeWriter,
    indent: &str,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
    type_prefix: &str,
) -> Vec<String> {
    match shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}nativeview_abi::wire_decode_empty(req)?;");
            Vec::new()
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{indent}let _nv_a0 = ::core::str::from_utf8(req).map_err(|_| nativeview_abi::codec::TransportError::Codec(nativeview_abi::codec::CodecError::InvalidUtf8))?;");
            vec!["_nv_a0".to_owned()]
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{indent}let _nv_a0 = req;");
            vec!["_nv_a0".to_owned()]
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{indent}let _nv_a0 = nativeview_abi::codec::decode_opt_raw_str(req)?;");
            vec!["_nv_a0".to_owned()]
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{indent}let _nv_a0 = nativeview_abi::wire_decode_opt_raw_bytes(req)?;");
            vec!["_nv_a0".to_owned()]
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            let all_owned = params
                .iter()
                .all(|p| !matches!(p.ty, HybridType::String | HybridType::Bytes));
            if params.len() == 1 && all_owned {
                let ty = rust_owned_type_with_prefix(&params[0].ty, type_prefix);
                writeln!(out, "{indent}let _nv_a0 = nativeview_abi::wire_decode_exact::<{ty}>(req)?;");
                return vec!["_nv_a0".to_owned()];
            }
            if params.len() == 2 && all_owned {
                let t0 = rust_owned_type_with_prefix(&params[0].ty, type_prefix);
                let t1 = rust_owned_type_with_prefix(&params[1].ty, type_prefix);
                writeln!(out, "{indent}let (_nv_a0, _nv_a1) = nativeview_abi::wire_decode_exact::<({t0}, {t1})>(req)?;");
                return vec!["_nv_a0".to_owned(), "_nv_a1".to_owned()];
            }
            writeln!(out, "{indent}let mut _nv_rb = nativeview_abi::codec::ByteReader::new(req);");
            let mut names = Vec::with_capacity(params.len());
            for (idx, p) in params.iter().enumerate() {
                let v = format!("_nv_a{idx}");
                let dec = wire_decode_expr_with_prefix("&mut _nv_rb", &p.ty, true, type_prefix);
                writeln!(out, "{indent}let {v} = {dec};");
                names.push(v);
            }
            writeln!(out, "{indent}_nv_rb.finish()?;");
            names
        }
    }
}

fn emit_async_dispatch_req_decode(
    out: &mut CodeWriter,
    indent: &str,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
    type_prefix: &str,
) -> Vec<String> {
    let all_owned = params
        .iter()
        .all(|p| !matches!(p.ty, HybridType::String | HybridType::Bytes));
    let bail = "{ on_done(::core::result::Result::Err(_e)); return; }";
    match shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}if let {RESULT}::Err(_e) = nativeview_abi::wire_decode_empty(req) {bail}");
            return Vec::new();
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{indent}let _nv_a0 = match ::core::str::from_utf8(req) {{ {RESULT}::Ok(_s) => _s, {RESULT}::Err(_) => {{ on_done({RESULT}::Err(nativeview_abi::codec::TransportError::Codec(nativeview_abi::codec::CodecError::InvalidUtf8))); return; }} }};");
            return vec!["_nv_a0".to_owned()];
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{indent}let _nv_a0 = req;");
            return vec!["_nv_a0".to_owned()];
        }
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional
            if params.len() == 1 && all_owned =>
        {
            let ty = rust_owned_type_with_prefix(&params[0].ty, type_prefix);
            writeln!(out, "{indent}let _nv_a0 = match nativeview_abi::wire_decode_exact::<{ty}>(req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => {bail} }};");
            return vec!["_nv_a0".to_owned()];
        }
        WirePayloadShape::Positional if params.len() == 2 && all_owned => {
            let t0 = rust_owned_type_with_prefix(&params[0].ty, type_prefix);
            let t1 = rust_owned_type_with_prefix(&params[1].ty, type_prefix);
            writeln!(out, "{indent}let (_nv_a0, _nv_a1) = match nativeview_abi::wire_decode_exact::<({t0}, {t1})>(req) {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => {bail} }};");
            return vec!["_nv_a0".to_owned(), "_nv_a1".to_owned()];
        }
        _ => {}
    }
    writeln!(out, "{indent}let _nv_parsed = (|| -> {RESULT}<_, nativeview_abi::codec::TransportError> {{");
    let args = emit_dispatch_req_decode_with_prefix(out, &format!("{indent}    "), params, shape, type_prefix);
    let ok_tuple = if args.len() == 1 {
        args[0].clone()
    } else {
        format!("({})", args.join(", "))
    };
    writeln!(out, "{indent}    {RESULT}::Ok({ok_tuple})");
    writeln!(out, "{indent}}})();");
    writeln!(out, "{indent}let {ok_tuple} = match _nv_parsed {{ {RESULT}::Ok(_v) => _v, {RESULT}::Err(_e) => {bail} }};");
    args
}

fn emit_dispatch_reply_encode(
    out: &mut CodeWriter,
    indent: &str,
    var: &str,
    ty: &HybridType,
    shape: &WirePayloadShape,
    spec: &HybridFileSpec,
) {
    match shape {
        WirePayloadShape::Empty => writeln!(out, "{indent}on_reply(&[]); {RESULT}::Ok(())"),
        WirePayloadShape::RawStr => writeln!(out, "{indent}on_reply({var}.as_bytes()); {RESULT}::Ok(())"),
        WirePayloadShape::RawBytes => writeln!(out, "{indent}on_reply({var}.as_slice()); {RESULT}::Ok(())"),
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{indent}nativeview_abi::wire_reply_opt_bytes({var}.as_deref().map(str::as_bytes), on_reply)");
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{indent}nativeview_abi::wire_reply_opt_bytes({var}.as_deref(), on_reply)");
        }
        WirePayloadShape::FixedScalar(_) => {
            let sz = fixed_wire_size(ty, spec).unwrap_or(8);
            writeln!(out, "{indent}nativeview_abi::wire_reply_fixed::<{sz}>(|_nv_w| nativeview_abi::codec::NvEncode::encode(&{var}, _nv_w), on_reply)");
        }
        WirePayloadShape::FixedStruct { size, .. } => {
            writeln!(out, "{indent}nativeview_abi::wire_reply_fixed::<{size}>(|_nv_w| nativeview_abi::codec::NvEncode::encode(&{var}, _nv_w), on_reply)");
        }
        WirePayloadShape::Positional => {
            writeln!(out, "{indent}nativeview_abi::wire_reply_encoded(|_nv_w| nativeview_abi::codec::NvEncode::encode(&{var}, _nv_w), on_reply)");
        }
    }
}
