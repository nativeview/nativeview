//! Zero-waste `pub mod wire` Rust emitter backed by `nativeview_abi::WireClientCore` and
//! `nativeview_abi::wire_*` encode/decode/dispatch helpers.

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::{
    HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridParamSpec, HybridType,
};
use crate::model::batch::DirectBatchSpec;
use crate::model::direct::{
    DirectErrKind, DirectReturnSpec, WirePayloadShape, classify_wire_params, classify_wire_single,
    fixed_wire_size, mod_method_id_const, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::direct::batch::wire_emitter::{
    emit_wire_client_batch_methods, emit_wire_client_execute_batch_impl,
    emit_wire_dispatch_batch_arm,
};
use super::super::type_map::{RESULT, rust_owned_type_with_prefix};
use super::codec_gen::{emit_wire_encode_stmt, wire_decode_expr_with_prefix};
use super::super::GENERATED_ALLOW_ATTR;

/// Emits `pub mod wire { ... }` for every `binding = "direct"` module with `emit_wire == true`.
pub(crate) fn emit_wire_module(out: &mut CodeWriter, spec: &HybridFileSpec) {
    let wire_mods: Vec<&HybridModuleSpec> = spec
        .modules
        .iter()
        .filter(|m| m.emit_wire)
        .collect();
    if wire_mods.is_empty() {
        return;
    }

    writeln!(out, "// ===========================================================================");
    writeln!(out, "// Zero-Waste ByteTransport Wire Bindings");
    writeln!(out, "// ===========================================================================");
    writeln!(out);
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "pub mod wire {{");
    for m in wire_mods {
        emit_module_wire_bindings(out, m, spec);
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_module_wire_bindings(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let snake = to_snake_case(&m.name);
    let client = format!("Wire{pascal}Client");
    let svc_const = format!("super::{}.0", mod_service_id_const(&m.name));
    let hash_const = format!("super::{}", mod_schema_hash_const(&m.name));
    let sync_methods: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| !mt.is_async).collect();
    let async_methods: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| mt.is_async).collect();

    writeln!(
        out,
        "    pub struct {client}<T: nativeview_abi::codec::ByteTransport>(nativeview_abi::WireClientCore<T, {{ {svc_const} }}, {{ {hash_const} }}>);"
    );
    writeln!(out);
    writeln!(out, "    impl<T: nativeview_abi::codec::ByteTransport> {client}<T> {{");
    writeln!(out, "        #[inline] pub const fn new(transport: T) -> Self {{ Self(nativeview_abi::WireClientCore::new(transport)) }}");
    writeln!(out, "        #[inline] pub fn transport(&self) -> &T {{ self.0.transport() }}");
    writeln!(out, "        #[inline] pub fn into_inner(self) -> T {{ self.0.into_inner() }}");
    let batch = DirectBatchSpec::from_module(m, spec);
    if m.implementation == HybridImpl::Rust {
        for method in &sync_methods {
            emit_wire_client_sync_method(out, "        pub ", m, method, true, spec);
        }
        for method in &async_methods {
            emit_wire_client_async_method(out, "        pub ", m, method, true, spec);
        }
    }
    if let Some(ref b) = batch {
        emit_wire_client_batch_methods(out, b);
    }
    writeln!(out, "    }}");
    writeln!(out);

    if m.implementation == HybridImpl::Host {
        if !sync_methods.is_empty() {
            writeln!(
                out,
                "    impl<T: nativeview_abi::codec::ByteTransport> super::{pascal}Backend for {client}<T> {{"
            );
            for method in &sync_methods {
                emit_wire_client_sync_method(out, "        ", m, method, false, spec);
            }
            if let Some(ref b) = batch {
                emit_wire_client_execute_batch_impl(out, b);
            }
            writeln!(out, "    }}");
            writeln!(out);
        }
        if !async_methods.is_empty() {
            writeln!(
                out,
                "    impl<T: nativeview_abi::codec::ByteTransport> super::{pascal}AsyncBackend for {client}<T> {{"
            );
            for method in &async_methods {
                emit_wire_client_async_method(out, "        ", m, method, false, spec);
            }
            writeln!(out, "        fn cancel(&self, request_id: u64) {{ self.0.cancel_async(request_id); }}");
            writeln!(out, "    }}");
            writeln!(out);
        }
    }

    if !sync_methods.is_empty() {
        emit_wire_sync_dispatcher(out, m, &sync_methods, &pascal, &snake, spec);
    }
    if !async_methods.is_empty() {
        emit_wire_async_dispatcher(out, m, &async_methods, &pascal, &snake, spec);
    }
}

fn qualify_super_type(ty: &HybridType) -> String {
    rust_owned_type_with_prefix(ty, "super::")
}

fn qualify_super_param_type(ty: &HybridType) -> String {
    match ty {
        HybridType::String => "&str".to_owned(),
        HybridType::Bytes => "&[u8]".to_owned(),
        other => qualify_super_type(other),
    }
}

fn qualify_super_concrete_param_type(ty: &HybridType) -> String {
    match ty {
        HybridType::String => "&str".to_owned(),
        HybridType::Bytes => "impl ::core::convert::AsRef<[u8]>".to_owned(),
        other => qualify_super_type(other),
    }
}

fn map_transport_err_fn(err: &DirectErrKind) -> String {
    match err {
        DirectErrKind::None => "|_e| _e".to_owned(),
        DirectErrKind::ModStatus => "nativeview_abi::NvModStatus::from".to_owned(),
        DirectErrKind::CustomEnum(name) => format!(
            "|_e| match _e {{ nativeview_abi::codec::TransportError::Status(_c) => super::{name}::from_status_code(_c), _o => super::{name}::from_status_code(nativeview_abi::NvModStatus::from(_o).as_i32()) }}"
        ),
        DirectErrKind::String => "nativeview_abi::wire_map_transport_err_string".to_owned(),
    }
}

fn reply_decode_fn(ty: &HybridType, shape: &WirePayloadShape) -> String {
    match shape {
        WirePayloadShape::Empty => "nativeview_abi::wire_decode_empty".to_owned(),
        WirePayloadShape::RawStr => "nativeview_abi::wire_decode_raw_str".to_owned(),
        WirePayloadShape::RawBytes => format!("|_b| {RESULT}::Ok(_b.to_vec())"),
        WirePayloadShape::OptRawStr => {
            "|_b| nativeview_abi::codec::decode_opt_raw_str(_b).map_err(nativeview_abi::codec::TransportError::Codec)".to_owned()
        }
        WirePayloadShape::OptRawBytes => "nativeview_abi::wire_decode_opt_raw_bytes".to_owned(),
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            format!("nativeview_abi::wire_decode_exact::<{}>", qualify_super_type(ty))
        }
    }
}

fn emit_wire_client_sync_method(
    out: &mut CodeWriter,
    vis: &str,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    for_rust_impl: bool,
    spec: &HybridFileSpec,
) {
    let mname = rust_ident(&method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let ok_ty = ret.ok_hybrid_type(method);
    let ret_sig = if for_rust_impl && ret.err == DirectErrKind::None {
        format!("{RESULT}<{}, nativeview_abi::codec::TransportError>", qualify_super_type(ok_ty))
    } else {
        qualify_super_type(&method.return_type)
    };
    write!(out, "{vis}fn {mname}(&self");
    if !for_rust_impl && m.surface_scoped {
        write!(out, ", _surface: nativeview_abi::SurfaceToken");
    }
    for p in &method.params {
        let pty = if for_rust_impl {
            qualify_super_concrete_param_type(&p.ty)
        } else {
            qualify_super_param_type(&p.ty)
        };
        write!(out, ", {}: {pty}", rust_ident(&p.name));
    }
    writeln!(out, ") -> {ret_sig} {{");
    if for_rust_impl {
        for p in &method.params {
            if matches!(p.ty, HybridType::Bytes) {
                let pn = rust_ident(&p.name);
                writeln!(out, "            let {pn}: &[u8] = {pn}.as_ref();");
            }
        }
    }

    let mid = format!("super::{}", mod_method_id_const(&m.name, &method.name));
    let req_shape = classify_wire_params(&method.params, spec);
    let reply_shape = classify_wire_single(ok_ty, spec);
    let dec = reply_decode_fn(ok_ty, &reply_shape);
    let map_e = map_transport_err_fn(&ret.err);
    emit_wire_core_call(out, "            ", "call_sync", &mid, &method.params, &req_shape, spec, None, &dec, &map_e);
    writeln!(out, "        }}");
}

fn emit_wire_client_async_method(
    out: &mut CodeWriter,
    vis: &str,
    m: &HybridModuleSpec,
    method: &HybridMethodSpec,
    for_rust_impl: bool,
    spec: &HybridFileSpec,
) {
    let mname = rust_ident(&method.name);
    let ret = DirectReturnSpec::classify(method, spec);
    let ok_ty = ret.ok_hybrid_type(method);
    let cb_ret = if for_rust_impl && ret.err == DirectErrKind::None {
        format!("{RESULT}<{}, nativeview_abi::codec::TransportError>", qualify_super_type(ok_ty))
    } else {
        qualify_super_type(&method.return_type)
    };
    write!(out, "{vis}fn {mname}(&self");
    if !for_rust_impl && m.surface_scoped {
        write!(out, ", _surface: nativeview_abi::SurfaceToken");
    }
    for p in &method.params {
        let pty = if for_rust_impl {
            qualify_super_concrete_param_type(&p.ty)
        } else {
            qualify_super_param_type(&p.ty)
        };
        write!(out, ", {}: {pty}", rust_ident(&p.name));
    }
    writeln!(
        out,
        ", on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({cb_ret}) + ::core::marker::Send>) -> ::core::option::Option<u64> {{"
    );
    if for_rust_impl {
        for p in &method.params {
            if matches!(p.ty, HybridType::Bytes) {
                let pn = rust_ident(&p.name);
                writeln!(out, "            let {pn}: &[u8] = {pn}.as_ref();");
            }
        }
    }

    let mid = format!("super::{}", mod_method_id_const(&m.name, &method.name));
    let req_shape = classify_wire_params(&method.params, spec);
    let reply_shape = classify_wire_single(ok_ty, spec);
    let dec = reply_decode_fn(ok_ty, &reply_shape);
    let map_e = map_transport_err_fn(&ret.err);
    emit_wire_core_call(out, "            ", "call_async", &mid, &method.params, &req_shape, spec, Some("on_done"), &dec, &map_e);
    writeln!(out, "        }}");
}

#[allow(clippy::too_many_arguments)]
fn emit_wire_core_call(
    out: &mut CodeWriter,
    indent: &str,
    prefix: &str,
    mid: &str,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
    spec: &HybridFileSpec,
    on_done: Option<&str>,
    dec: &str,
    map_e: &str,
) {
    let done_arg = on_done.map_or(String::new(), |d| format!("{d}, "));
    match shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}self.0.{prefix}_bytes({mid}, &[], {done_arg}{dec}, {map_e})");
        }
        WirePayloadShape::RawStr => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "{indent}self.0.{prefix}_bytes({mid}, {p}.as_bytes(), {done_arg}{dec}, {map_e})");
        }
        WirePayloadShape::RawBytes => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "{indent}self.0.{prefix}_bytes({mid}, {p}, {done_arg}{dec}, {map_e})");
        }
        WirePayloadShape::FixedScalar(ty) => {
            let p = rust_ident(&params[0].name);
            let sz = fixed_wire_size(ty, spec).unwrap_or(8);
            writeln!(out, "{indent}self.0.{prefix}_fixed::<{sz}, _, _>({mid}, |_nv_w| nativeview_abi::codec::NvEncode::encode(&{p}, _nv_w), {done_arg}{dec}, {map_e})");
        }
        WirePayloadShape::FixedStruct { size, .. } => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "{indent}self.0.{prefix}_fixed::<{size}, _, _>({mid}, |_nv_w| nativeview_abi::codec::NvEncode::encode(&{p}, _nv_w), {done_arg}{dec}, {map_e})");
        }
        WirePayloadShape::OptRawStr => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "{indent}self.0.{prefix}_opt_bytes({mid}, {p}.as_deref().map(str::as_bytes), {done_arg}{dec}, {map_e})");
        }
        WirePayloadShape::OptRawBytes => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "{indent}self.0.{prefix}_opt_bytes({mid}, {p}.as_deref(), {done_arg}{dec}, {map_e})");
        }
        WirePayloadShape::Positional => {
            writeln!(out, "{indent}self.0.{prefix}_encoded({mid}, |_nv_w| {{");
            for p in params {
                let pn = rust_ident(&p.name);
                emit_wire_encode_stmt(out, &format!("{indent}    "), "_nv_w", &pn, &p.ty);
            }
            writeln!(out, "{indent}    {RESULT}::Ok(())");
            writeln!(out, "{indent}}}, {done_arg}{dec}, {map_e})");
        }
    }
}

fn map_backend_err_to_transport(err: &DirectErrKind) -> &'static str {
    match err {
        DirectErrKind::ModStatus => "nativeview_abi::codec::TransportError::from",
        DirectErrKind::CustomEnum(_) => "|_e| nativeview_abi::codec::TransportError::Status(_e.as_i32())",
        DirectErrKind::String => "nativeview_abi::codec::TransportError::Internal",
        DirectErrKind::None => "|_| nativeview_abi::codec::TransportError::Internal(::std::string::String::new())",
    }
}

fn emit_wire_sync_dispatcher(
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

fn emit_wire_async_dispatcher(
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
