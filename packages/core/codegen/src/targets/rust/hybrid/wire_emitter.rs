//! Zero-waste `pub mod wire` Rust emitter (`ByteTransport`, `call_sync_decode` `FnOnce`,
//! stack-first `StackWriter::<512>` / `try_write_fixed` / raw-slice zero-framing, and Delta 4
//! `FnOnce` `dispatch_<snake>_wire`).

use crate::naming::{rust_ident, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{
    HybridBinding, HybridFileSpec, HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridParamSpec,
    HybridType,
};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectErrKind, DirectReturnSpec, WirePayloadShape, classify_wire_params, classify_wire_single,
    fixed_wire_size, mod_method_id_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::direct_batch_wire_emitter::{
    emit_wire_client_batch_methods, emit_wire_client_execute_batch_impl,
    emit_wire_dispatch_batch_arm,
};
use super::type_map::{RESULT, rust_owned_type_with_prefix};
use super::wire_codec_gen::{ValAccess, emit_wire_encode_stmt, wire_decode_expr_with_prefix};
use super::GENERATED_ALLOW_ATTR;

/// Emits `pub mod wire { ... }` for every `binding = "direct"` module with `emit_wire == true`.
pub(super) fn emit_wire_module(out: &mut CodeWriter, spec: &HybridFileSpec) {
    let wire_mods: Vec<&HybridModuleSpec> = spec
        .modules
        .iter()
        .filter(|m| m.binding == HybridBinding::Direct && m.emit_wire)
        .collect();
    if wire_mods.is_empty() {
        return;
    }

    writeln!(
        out,
        "// ==========================================================================="
    );
    writeln!(out, "// Zero-Waste ByteTransport Wire Bindings");
    writeln!(
        out,
        "// ==========================================================================="
    );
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
    let sync_methods: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| !mt.is_async).collect();
    let async_methods: Vec<&HybridMethodSpec> = m.methods.iter().filter(|mt| mt.is_async).collect();

    writeln!(out, "    pub struct {client}<T: nve_abi::codec::ByteTransport> {{");
    writeln!(out, "        transport: T,");
    writeln!(out, "    }}");
    writeln!(out);
    writeln!(out, "    impl<T: nve_abi::codec::ByteTransport> {client}<T> {{");
    writeln!(out, "        #[inline]");
    writeln!(out, "        pub const fn new(transport: T) -> Self {{ Self {{ transport }} }}");
    writeln!(out, "        #[inline]");
    writeln!(out, "        pub fn transport(&self) -> &T {{ &self.transport }}");
    writeln!(out, "        #[inline]");
    writeln!(out, "        pub fn into_inner(self) -> T {{ self.transport }}");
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
                "    impl<T: nve_abi::codec::ByteTransport> super::{pascal}Backend for {client}<T> {{"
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
                "    impl<T: nve_abi::codec::ByteTransport> super::{pascal}AsyncBackend for {client}<T> {{"
            );
            for method in &async_methods {
                emit_wire_client_async_method(out, "        ", m, method, false, spec);
            }
            writeln!(out, "        fn cancel(&self, request_id: u64) {{");
            writeln!(out, "            self.transport.cancel_async(request_id);");
            writeln!(out, "        }}");
            writeln!(out, "    }}");
            writeln!(out);
        }
    }

    if !sync_methods.is_empty() {
        emit_wire_sync_dispatcher(out, m, &sync_methods, &pascal, &snake, spec);
    }
    if !async_methods.is_empty() && m.implementation == HybridImpl::Host {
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

fn wire_decode_super_expr(r: &str, ty: &HybridType, spec: &HybridFileSpec, borrow_leaf: bool) -> String {
    wire_decode_expr_with_prefix(r, ty, spec, borrow_leaf, "super::")
}

fn map_transport_err_expr(err: &DirectErrKind, e: &str) -> String {
    match err {
        DirectErrKind::None => e.to_owned(),
        DirectErrKind::ModStatus => format!("<nve_abi::NveModStatus as ::core::convert::From<nve_abi::codec::TransportError>>::from({e})"),
        DirectErrKind::CustomEnum(name) => format!(
            "match {e} {{ nve_abi::codec::TransportError::Status(_nve_c) => super::{name}::from_status_code(_nve_c), _nve_other => super::{name}::from_status_code(<nve_abi::NveModStatus as ::core::convert::From<nve_abi::codec::TransportError>>::from(_nve_other).as_i32()) }}"
        ),
        DirectErrKind::String => format!("match {e} {{ nve_abi::codec::TransportError::Internal(_nve_m) | nve_abi::codec::TransportError::Invalid(_nve_m) | nve_abi::codec::TransportError::Io(_nve_m) => _nve_m, _nve_other => ::std::string::ToString::to_string(&_nve_other) }}"),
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
        format!("{RESULT}<{}, nve_abi::codec::TransportError>", qualify_super_type(ok_ty))
    } else {
        qualify_super_type(&method.return_type)
    };
    write!(out, "{vis}fn {mname}(&self");
    if !for_rust_impl && m.surface_scoped {
        write!(out, ", _surface: nve_abi::SurfaceToken");
    }
    for p in &method.params {
        write!(out, ", {}: {}", rust_ident(&p.name), qualify_super_param_type(&p.ty));
    }
    writeln!(out, ") -> {ret_sig} {{");

    let svc = format!("super::{}.0", mod_service_id_const(&m.name));
    let mid = format!("super::{}", mod_method_id_const(&m.name, &method.name));
    let req_shape = classify_wire_params(&method.params, spec);
    let reply_shape = classify_wire_single(ok_ty, spec);
    let reply_decode = build_wire_slice_decode("_nve_reply", ok_ty, &reply_shape, spec);

    let call_expr = format!(
        "nve_abi::codec::call_sync_decode(&self.transport, {svc}, {mid}, _nve_req_buf, move |_nve_reply| {{ {reply_decode} }})"
    );
    emit_encode_params_into(out, "            ", &method.params, &req_shape, spec, &call_expr, "_nve_res");
    if for_rust_impl && ret.err == DirectErrKind::None {
        writeln!(out, "            _nve_res");
    } else {
        let map_e = map_transport_err_expr(&ret.err, "_nve_te");
        writeln!(out, "            _nve_res.map_err(|_nve_te| {map_e})");
    }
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
        format!("{RESULT}<{}, nve_abi::codec::TransportError>", qualify_super_type(ok_ty))
    } else {
        qualify_super_type(&method.return_type)
    };
    write!(out, "{vis}fn {mname}(&self");
    if !for_rust_impl && m.surface_scoped {
        write!(out, ", _surface: nve_abi::SurfaceToken");
    }
    for p in &method.params {
        write!(out, ", {}: {}", rust_ident(&p.name), qualify_super_param_type(&p.ty));
    }
    writeln!(
        out,
        ", on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({cb_ret}) + ::core::marker::Send>) -> ::core::option::Option<u64> {{"
    );
    let svc = format!("super::{}.0", mod_service_id_const(&m.name));
    let mid = format!("super::{}", mod_method_id_const(&m.name, &method.name));
    let req_shape = classify_wire_params(&method.params, spec);
    let reply_shape = classify_wire_single(ok_ty, spec);
    let reply_decode = build_wire_slice_decode("_nve_reply", ok_ty, &reply_shape, spec);
    let map_e = map_transport_err_expr(&ret.err, "_nve_te");

    writeln!(out, "            let mut _nve_on_done = ::core::option::Option::Some(on_done);");
    let map_cb_err = if for_rust_impl && ret.err == DirectErrKind::None {
        "_nve_r.and_then(|_nve_reply| {{ {reply_decode} }})".replace("{reply_decode}", &reply_decode)
    } else {
        format!("_nve_r.and_then(|_nve_reply| {{ {reply_decode} }}).map_err(|_nve_te| {map_e})")
    };
    let send_call = format!(
        "{{ let mut _nve_cid = ::core::option::Option::None; if let ::core::option::Option::Some(_nve_done) = _nve_on_done.take() {{ let _nve_cb: nve_abi::codec::TransportDoneFn = ::std::boxed::Box::new(move |_nve_r| {{ let _nve_v = {map_cb_err}; _nve_done(_nve_v); }}); _nve_cid = self.transport.call_async_cancellable({svc}, {mid}, _nve_req_buf, _nve_cb); }} {RESULT}::<::core::option::Option<u64>, nve_abi::codec::TransportError>::Ok(_nve_cid) }}"
    );
    emit_encode_params_into(out, "            ", &method.params, &req_shape, spec, &send_call, "_nve_send");
    writeln!(out, "            match _nve_send {{");
    writeln!(out, "                {RESULT}::Ok(_nve_cid) => _nve_cid,");
    writeln!(out, "                {RESULT}::Err(_nve_te) => {{");
    writeln!(out, "                    if let ::core::option::Option::Some(_nve_done) = _nve_on_done.take() {{");
    if for_rust_impl && ret.err == DirectErrKind::None {
        writeln!(out, "                        _nve_done({RESULT}::Err(_nve_te));");
    } else {
        writeln!(out, "                        _nve_done({RESULT}::Err({map_e}));");
    }
    writeln!(out, "                    }}");
    writeln!(out, "                    ::core::option::Option::None");
    writeln!(out, "                }}");
    writeln!(out, "            }}");
    writeln!(out, "        }}");
}

fn emit_encode_params_into(
    out: &mut CodeWriter,
    indent: &str,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
    spec: &HybridFileSpec,
    use_req_expr: &str,
    result_var: &str,
) {
    match shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}let _nve_req_buf: &[u8] = &[];");
            writeln!(out, "{indent}let {result_var} = {use_req_expr};");
        }
        WirePayloadShape::RawStr => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "{indent}let _nve_req_buf: &[u8] = {p}.as_bytes();");
            writeln!(out, "{indent}let {result_var} = {use_req_expr};");
        }
        WirePayloadShape::RawBytes => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "{indent}let _nve_req_buf: &[u8] = {p};");
            writeln!(out, "{indent}let {result_var} = {use_req_expr};");
        }
        WirePayloadShape::FixedScalar(ty) => {
            let p = rust_ident(&params[0].name);
            let sz = fixed_wire_size(ty, spec).unwrap_or(8);
            writeln!(out, "{indent}let {result_var} = match nve_abi::codec::try_write_fixed::<{sz}>(|_nve_w| {{");
            emit_wire_encode_stmt(out, &format!("{indent}    "), "_nve_w", &p, ty, ValAccess::Param);
            writeln!(out, "{indent}    {RESULT}::Ok(())");
            writeln!(out, "{indent}}}) {{");
            writeln!(out, "{indent}    {RESULT}::Ok(_nve_arr) => {{ let _nve_req_buf: &[u8] = &_nve_arr; {use_req_expr} }}");
            writeln!(out, "{indent}    {RESULT}::Err(_nve_ce) => {RESULT}::Err(nve_abi::codec::TransportError::Codec(_nve_ce)),");
            writeln!(out, "{indent}}};");
        }
        WirePayloadShape::FixedStruct { size, .. } => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "{indent}let {result_var} = match nve_abi::codec::try_write_fixed::<{size}>(|_nve_w| {p}.encode_wire(_nve_w)) {{");
            writeln!(out, "{indent}    {RESULT}::Ok(_nve_arr) => {{ let _nve_req_buf: &[u8] = &_nve_arr; {use_req_expr} }}");
            writeln!(out, "{indent}    {RESULT}::Err(_nve_ce) => {RESULT}::Err(nve_abi::codec::TransportError::Codec(_nve_ce)),");
            writeln!(out, "{indent}}};");
        }
        WirePayloadShape::OptRawStr | WirePayloadShape::OptRawBytes => {
            let p = rust_ident(&params[0].name);
            let slice_expr = if matches!(shape, WirePayloadShape::OptRawStr) {
                "_nve_v.as_bytes()"
            } else {
                "_nve_v.as_slice()"
            };
            writeln!(out, "{indent}let {result_var} = match &{p} {{");
            writeln!(out, "{indent}    ::core::option::Option::None => {{ let _nve_req_buf: &[u8] = &[0u8]; {use_req_expr} }}");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_v) => nve_abi::codec::try_with_stack_writer::<512, _, nve_abi::codec::TransportError>(|_nve_w| {{ nve_abi::codec::ByteSink::put_u8(_nve_w, 1)?; nve_abi::codec::ByteSink::put_raw(_nve_w, {slice_expr}) }}, |_nve_req_buf| {use_req_expr}),");
            writeln!(out, "{indent}}};");
        }
        WirePayloadShape::Positional => {
            writeln!(out, "{indent}let {result_var} = nve_abi::codec::try_with_stack_writer::<512, _, nve_abi::codec::TransportError>(|_nve_w| {{");
            for p in params {
                let pn = rust_ident(&p.name);
                emit_wire_encode_stmt(out, &format!("{indent}    "), "_nve_w", &pn, &p.ty, ValAccess::Param);
            }
            writeln!(out, "{indent}    {RESULT}::Ok(())");
            writeln!(out, "{indent}}}, |_nve_req_buf| {use_req_expr});");
        }
    }
}

fn build_wire_slice_decode(
    slice: &str,
    ty: &HybridType,
    shape: &WirePayloadShape,
    spec: &HybridFileSpec,
) -> String {
    match shape {
        WirePayloadShape::Empty => format!(
            "if {slice}.is_empty() {{ {RESULT}::Ok(()) }} else {{ {RESULT}::Err(nve_abi::codec::TransportError::Codec(nve_abi::codec::CodecError::TrailingBytes({slice}.len()))) }}"
        ),
        WirePayloadShape::RawStr => format!(
            "::core::str::from_utf8({slice}).map(|_nve_s| ::std::string::String::from(_nve_s)).map_err(|_| nve_abi::codec::TransportError::Codec(nve_abi::codec::CodecError::InvalidUtf8))"
        ),
        WirePayloadShape::RawBytes => format!("{RESULT}::Ok({slice}.to_vec())"),
        WirePayloadShape::OptRawStr => format!(
            "nve_abi::codec::decode_opt_raw_str({slice}).map_err(nve_abi::codec::TransportError::Codec)"
        ),
        WirePayloadShape::OptRawBytes => format!(
            "match {slice}.split_first() {{ ::core::option::Option::None => {RESULT}::Err(nve_abi::codec::TransportError::Codec(nve_abi::codec::CodecError::Truncated {{ needed: 1, remaining: 0 }})), ::core::option::Option::Some((0, &[])) => {RESULT}::Ok(::core::option::Option::None), ::core::option::Option::Some((0, _nve_rest)) => {RESULT}::Err(nve_abi::codec::TransportError::Codec(nve_abi::codec::CodecError::TrailingBytes(_nve_rest.len()))), ::core::option::Option::Some((1, _nve_rest)) => {RESULT}::Ok(::core::option::Option::Some(_nve_rest.to_vec())), ::core::option::Option::Some((&_nve_b, _)) => {RESULT}::Err(nve_abi::codec::TransportError::Codec(nve_abi::codec::CodecError::BadBool(_nve_b))) }}"
        ),
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            let dec = wire_decode_super_expr("_nve_r", ty, spec, false);
            format!(
                "let mut _nve_rb = nve_abi::codec::ByteReader::new({slice}); let _nve_r = &mut _nve_rb; let _nve_v = {dec}; _nve_rb.finish()?; {RESULT}::Ok(_nve_v)"
            )
        }
    }
}

fn map_backend_err_to_transport(err: &DirectErrKind) -> &'static str {
    match err {
        DirectErrKind::ModStatus => "<nve_abi::codec::TransportError as ::core::convert::From<nve_abi::NveModStatus>>::from(_nve_e)",
        DirectErrKind::CustomEnum(_) => "nve_abi::codec::TransportError::Status(_nve_e.to_i32())",
        DirectErrKind::String => "nve_abi::codec::TransportError::Internal(_nve_e)",
        DirectErrKind::None => "nve_abi::codec::TransportError::Internal(::std::string::String::new())",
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
        writeln!(
            out,
            "    pub fn dispatch_{snake}_wire<B: super::{pascal}Backend + ?Sized>("
        );
        writeln!(out, "        backend: &B,");
        if m.surface_scoped {
            writeln!(out, "        surface: nve_abi::SurfaceToken,");
        }
    } else if m.stateless {
        writeln!(out, "    pub fn dispatch_{snake}_wire<B: super::{pascal}Hybrid>(");
    } else {
        writeln!(
            out,
            "    pub fn dispatch_{snake}_wire<B: super::{pascal}Hybrid + ?Sized>("
        );
        writeln!(out, "        backend: &mut B,");
    }
    writeln!(out, "        method_id: u32,");
    writeln!(out, "        req: &[u8],");
    writeln!(out, "        on_reply: impl ::core::ops::FnOnce(&[u8]),");
    writeln!(out, "    ) -> {RESULT}<(), nve_abi::codec::TransportError> {{");
    writeln!(out, "        match method_id {{");
    for method in sync_methods {
        let mid = format!("super::{}", mod_method_id_const(&m.name, &method.name));
        let mn = rust_ident(&method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let ok_ty = ret.ok_hybrid_type(method);
        let req_shape = classify_wire_params(&method.params, spec);
        let reply_shape = classify_wire_single(ok_ty, spec);
        writeln!(out, "            {mid} => {{");
        let args = emit_dispatch_req_decode(out, "                ", &method.params, &req_shape, spec);
        let call = if is_host {
            let mut host_args = Vec::new();
            if m.surface_scoped {
                host_args.push("surface".to_owned());
            }
            host_args.extend(args.iter().cloned());
            format!("backend.{mn}({})", host_args.join(", "))
        } else if m.stateless {
            format!("<B as super::{pascal}Hybrid>::{mn}({})", args.join(", "))
        } else {
            let mut a = vec!["backend".to_owned()];
            a.extend(args);
            format!("<B as super::{pascal}Hybrid>::{mn}({})", a.join(", "))
        };
        if ret.err == DirectErrKind::None {
            writeln!(out, "                let _nve_ok = {call};");
        } else {
            let map_e = map_backend_err_to_transport(&ret.err);
            writeln!(out, "                let _nve_ok = {call}.map_err(|_nve_e| {map_e})?;");
        }
        emit_dispatch_reply_encode(out, "                ", "_nve_ok", ok_ty, &reply_shape, spec);
        writeln!(out, "            }}");
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_wire_dispatch_batch_arm(out, b);
    }
    writeln!(out, "            _ => {RESULT}::Err(nve_abi::codec::TransportError::Unsupported),");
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
    writeln!(
        out,
        "    pub fn dispatch_{snake}_wire_async<B: super::{pascal}AsyncBackend + ?Sized>("
    );
    writeln!(out, "        backend: &B,");
    if m.surface_scoped {
        writeln!(out, "        surface: nve_abi::SurfaceToken,");
    }
    writeln!(out, "        method_id: u32,");
    writeln!(out, "        req: &[u8],");
    writeln!(out, "        on_done: nve_abi::codec::TransportDoneFn,");
    writeln!(out, "    ) {{");
    writeln!(out, "        match method_id {{");
    for method in async_methods {
        let mid = format!("super::{}", mod_method_id_const(&m.name, &method.name));
        let mn = rust_ident(&method.name);
        let ret = DirectReturnSpec::classify(method, spec);
        let ok_ty = ret.ok_hybrid_type(method);
        let req_shape = classify_wire_params(&method.params, spec);
        let reply_shape = classify_wire_single(ok_ty, spec);
        writeln!(out, "            {mid} => {{");
        writeln!(out, "                let _nve_parsed = (|| -> {RESULT}<_, nve_abi::codec::TransportError> {{");
        let args = emit_dispatch_req_decode(out, "                    ", &method.params, &req_shape, spec);
        let ok_tuple = if args.len() == 1 {
            args[0].clone()
        } else {
            format!("({})", args.join(", "))
        };
        writeln!(out, "                    {RESULT}::Ok({ok_tuple})");
        writeln!(out, "                }})();");
        let tuple_bind = if method.params.len() == 1 {
            format!("let {} = _nve_t;", args[0])
        } else {
            format!("let ({}) = _nve_t;", args.join(", "))
        };
        writeln!(out, "                let _nve_t = match _nve_parsed {{ {RESULT}::Ok(_nve_v) => _nve_v, {RESULT}::Err(_nve_e) => {{ on_done({RESULT}::Err(_nve_e)); return; }} }};");
        writeln!(out, "                {tuple_bind}");
        let map_e = map_backend_err_to_transport(&ret.err);
        let ret_ty = qualify_super_type(&method.return_type);
        writeln!(out, "                let _nve_cb = ::std::boxed::Box::new(move |_nve_res: {ret_ty}| {{");
        writeln!(out, "                    match _nve_res {{");
        match &reply_shape {
            WirePayloadShape::Empty => {
                writeln!(out, "                        {RESULT}::Ok(()) => on_done({RESULT}::Ok(&[])),");
            }
            WirePayloadShape::RawStr => {
                writeln!(out, "                        {RESULT}::Ok(_nve_ok) => on_done({RESULT}::Ok(_nve_ok.as_bytes())),");
            }
            WirePayloadShape::RawBytes => {
                writeln!(out, "                        {RESULT}::Ok(_nve_ok) => on_done({RESULT}::Ok(_nve_ok.as_slice())),");
            }
            _ => {
                writeln!(out, "                        {RESULT}::Ok(_nve_ok) => {{");
                writeln!(out, "                            let mut _nve_done = ::core::option::Option::Some(on_done);");
                writeln!(out, "                            let _nve_enc = (|| -> {RESULT}<(), nve_abi::codec::TransportError> {{");
                emit_dispatch_async_reply_encode(out, "                                ", "_nve_ok", ok_ty, &reply_shape, spec);
                writeln!(out, "                            }})();");
                writeln!(out, "                            if let {RESULT}::Err(_nve_err) = _nve_enc && let ::core::option::Option::Some(_nve_f) = _nve_done.take() {{ _nve_f({RESULT}::Err(_nve_err)); }}");
                writeln!(out, "                        }}");
            }
        }
        writeln!(out, "                        {RESULT}::Err(_nve_e) => on_done({RESULT}::Err({map_e})),");
        writeln!(out, "                    }}");
        writeln!(out, "                }});");
        let mut call_a = Vec::new();
        if m.surface_scoped {
            call_a.push("surface".to_owned());
        }
        call_a.extend(args);
        call_a.push("_nve_cb".to_owned());
        writeln!(out, "                let _ = backend.{mn}({});", call_a.join(", "));
        writeln!(out, "            }}");
    }
    writeln!(out, "            _ => on_done({RESULT}::Err(nve_abi::codec::TransportError::Unsupported)),");
    writeln!(out, "        }}");
    writeln!(out, "    }}");
    writeln!(out);
}

fn emit_dispatch_req_decode(
    out: &mut CodeWriter,
    indent: &str,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
    spec: &HybridFileSpec,
) -> Vec<String> {
    emit_dispatch_req_decode_with_prefix(out, indent, params, shape, spec, "super::")
}

pub(super) fn emit_dispatch_req_decode_with_prefix(
    out: &mut CodeWriter,
    indent: &str,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
    spec: &HybridFileSpec,
    type_prefix: &str,
) -> Vec<String> {
    match shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}if !req.is_empty() {{ return {RESULT}::Err(nve_abi::codec::TransportError::Codec(nve_abi::codec::CodecError::TrailingBytes(req.len()))); }}");
            Vec::new()
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{indent}let _nve_a0 = ::core::str::from_utf8(req).map_err(|_| nve_abi::codec::TransportError::Codec(nve_abi::codec::CodecError::InvalidUtf8))?;");
            vec!["_nve_a0".to_owned()]
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{indent}let _nve_a0 = req;");
            vec!["_nve_a0".to_owned()]
        }
        WirePayloadShape::OptRawStr | WirePayloadShape::OptRawBytes => {
            let dec = build_wire_slice_decode("req", &params[0].ty, shape, spec);
            writeln!(out, "{indent}let _nve_a0 = ({dec})?;");
            vec!["_nve_a0".to_owned()]
        }
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional => {
            writeln!(out, "{indent}let mut _nve_rb = nve_abi::codec::ByteReader::new(req);");
            writeln!(out, "{indent}let _nve_r = &mut _nve_rb;");
            let mut names = Vec::with_capacity(params.len());
            for (idx, p) in params.iter().enumerate() {
                let v = format!("_nve_a{idx}");
                // Zero-copy borrowed `&str`/`&[u8]` straight into backend trait!
                let dec = wire_decode_expr_with_prefix("_nve_r", &p.ty, spec, true, type_prefix);
                writeln!(out, "{indent}let {v} = {dec};");
                names.push(v);
            }
            writeln!(out, "{indent}_nve_rb.finish()?;");
            names
        }
    }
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
        WirePayloadShape::Empty => {
            writeln!(out, "{indent}on_reply(&[]);");
            writeln!(out, "{indent}{RESULT}::Ok(())");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{indent}on_reply({var}.as_bytes());");
            writeln!(out, "{indent}{RESULT}::Ok(())");
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{indent}on_reply({var}.as_slice());");
            writeln!(out, "{indent}{RESULT}::Ok(())");
        }
        WirePayloadShape::OptRawStr | WirePayloadShape::OptRawBytes => {
            let s = if matches!(shape, WirePayloadShape::OptRawStr) { "_nve_v.as_bytes()" } else { "_nve_v.as_slice()" };
            writeln!(out, "{indent}match {var} {{");
            writeln!(out, "{indent}    ::core::option::Option::None => {{ on_reply(&[0u8]); {RESULT}::Ok(()) }}");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_v) => {{ nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{ nve_abi::codec::ByteSink::put_u8(_nve_w, 1)?; nve_abi::codec::ByteSink::put_raw(_nve_w, {s}) }}, on_reply)?; {RESULT}::Ok(()) }}");
            writeln!(out, "{indent}}}");
        }
        WirePayloadShape::FixedScalar(_) => {
            let sz = fixed_wire_size(ty, spec).unwrap_or(8);
            writeln!(out, "{indent}let _nve_buf = nve_abi::codec::try_write_fixed::<{sz}>(|_nve_w| {{");
            emit_wire_encode_stmt(out, &format!("{indent}    "), "_nve_w", var, ty, ValAccess::Owned);
            writeln!(out, "{indent}    {RESULT}::Ok(())");
            writeln!(out, "{indent}}})?;");
            writeln!(out, "{indent}on_reply(&_nve_buf);");
            writeln!(out, "{indent}{RESULT}::Ok(())");
        }
        WirePayloadShape::FixedStruct { size, .. } => {
            writeln!(out, "{indent}let _nve_buf = nve_abi::codec::try_write_fixed::<{size}>(|_nve_w| {var}.encode_wire(_nve_w))?;");
            writeln!(out, "{indent}on_reply(&_nve_buf);");
            writeln!(out, "{indent}{RESULT}::Ok(())");
        }
        WirePayloadShape::Positional => {
            writeln!(out, "{indent}nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{");
            emit_wire_encode_stmt(out, &format!("{indent}    "), "_nve_w", var, ty, ValAccess::Owned);
            writeln!(out, "{indent}    {RESULT}::Ok(())");
            writeln!(out, "{indent}}}, on_reply)?;");
            writeln!(out, "{indent}{RESULT}::Ok(())");
        }
    }
}

fn emit_dispatch_async_reply_encode(
    out: &mut CodeWriter,
    indent: &str,
    var: &str,
    ty: &HybridType,
    shape: &WirePayloadShape,
    _spec: &HybridFileSpec,
) {
    match shape {
        WirePayloadShape::OptRawStr | WirePayloadShape::OptRawBytes => {
            let s = if matches!(shape, WirePayloadShape::OptRawStr) { "_nve_v.as_bytes()" } else { "_nve_v.as_slice()" };
            writeln!(out, "{indent}match {var} {{");
            writeln!(out, "{indent}    ::core::option::Option::None => {{ if let ::core::option::Option::Some(_nve_f) = _nve_done.take() {{ _nve_f({RESULT}::Ok(&[0u8])); }} {RESULT}::Ok(()) }}");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_v) => {{ nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{ nve_abi::codec::ByteSink::put_u8(_nve_w, 1)?; nve_abi::codec::ByteSink::put_raw(_nve_w, {s}) }}, |_nve_b| {{ if let ::core::option::Option::Some(_nve_f) = _nve_done.take() {{ _nve_f({RESULT}::Ok(_nve_b)); }} }})?; {RESULT}::Ok(()) }}");
            writeln!(out, "{indent}}}");
        }
        _ => {
            writeln!(out, "{indent}nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{");
            emit_wire_encode_stmt(out, &format!("{indent}    "), "_nve_w", var, ty, ValAccess::Owned);
            writeln!(out, "{indent}    {RESULT}::Ok(())");
            writeln!(out, "{indent}}}, |_nve_b| {{ if let ::core::option::Option::Some(_nve_f) = _nve_done.take() {{ _nve_f({RESULT}::Ok(_nve_b)); }} }})?;");
            writeln!(out, "{indent}{RESULT}::Ok(())");
        }
    }
}
