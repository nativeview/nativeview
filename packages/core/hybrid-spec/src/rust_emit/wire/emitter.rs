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
};
use super::super::type_map::{RESULT, rust_owned_type_with_prefix};
use super::codec_gen::emit_wire_encode_stmt;
use super::dispatch::{emit_wire_async_dispatcher, emit_wire_sync_dispatcher};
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
            emit_wire_client_method(out, "        pub ", m, method, true, spec);
        }
        for method in &async_methods {
            emit_wire_client_method(out, "        pub ", m, method, true, spec);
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
                emit_wire_client_method(out, "        ", m, method, false, spec);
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
                emit_wire_client_method(out, "        ", m, method, false, spec);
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

pub(super) fn qualify_super_type(ty: &HybridType) -> String {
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

fn emit_wire_client_method(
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
    if method.is_async {
        writeln!(
            out,
            ", on_done: ::std::boxed::Box<dyn ::core::ops::FnOnce({ret_sig}) + ::core::marker::Send>) -> ::core::option::Option<u64> {{"
        );
    } else {
        writeln!(out, ") -> {ret_sig} {{");
    }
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
    let (prefix, on_done) = if method.is_async {
        ("call_async", Some("on_done"))
    } else {
        ("call_sync", None)
    };
    emit_wire_core_call(out, "            ", prefix, &mid, &method.params, &req_shape, spec, on_done, &dec, &map_e);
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
