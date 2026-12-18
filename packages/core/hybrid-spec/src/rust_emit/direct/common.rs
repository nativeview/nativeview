//! Shared Direct-First Rust codegen helpers: module events (`DirectEvent`, `emit_<snake>_<ev>`,
//! `decode_<snake>_<ev>`), C-ABI parameter lists/decoding, and sync/async result delivery.

use crate::naming::{rust_ident, sanitize_single_line_comment, to_pascal_case, to_snake_case};
use crate::schema::{
    HybridEventSpec, HybridFileSpec, HybridImpl, HybridModuleSpec, HybridParamSpec, HybridType,
};
use crate::model::direct::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, WirePayloadShape,
    classify_direct_param, classify_wire_params, fixed_wire_size, mod_event_id_const,
    mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::{emit_doc_comments, GENERATED_ALLOW_ATTR};
use super::super::type_map::{
    RESULT, raw_c_type_with_prefix, raw_decode_expr_with_prefix, raw_encode_expr_with_prefix,
    rust_owned_type, rust_owned_type_with_prefix, rust_param_type,
};
use super::super::types_emitter::{RecordField, emit_record_with_default};
use super::super::wire::codec_gen::emit_wire_encode_stmt;

pub(crate) fn emit_direct_module_event(
    out: &mut CodeWriter,
    m: &HybridModuleSpec,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let mod_snake = to_snake_case(&m.name);
    let ev_snake = to_snake_case(&ev.name);
    let ev_struct = format!("{pascal}{}Event", to_pascal_case(&ev.name));
    emit_doc_comments(out, "", ev.doc.as_deref());
    let fields: Vec<_> = ev
        .params
        .iter()
        .map(|p| RecordField {
            ident: rust_ident(&p.name),
            ty: rust_owned_type(&p.ty),
            hybrid: &p.ty,
            doc: p.doc.as_deref(),
        })
        .collect();
    let eq_hash = ev.params.iter().all(|p| p.ty.supports_eq_and_hash(spec));
    let emit_default = ev.params.iter().all(|p| p.ty.supports_default(spec));
    let derives = if eq_hash {
        "Debug, Clone, PartialEq, Eq, Hash, nativeview_abi::NvCodec"
    } else {
        "Debug, Clone, PartialEq, nativeview_abi::NvCodec"
    };
    emit_record_with_default(
        out,
        &["#[nativeview_codec(crate_path = \"nativeview_abi::codec\")]"],
        derives,
        &ev_struct,
        &fields,
        emit_default,
    );

    let svc_const = mod_service_id_const(&m.name);
    let ev_const = mod_event_id_const(&m.name, &ev.name);
    let shape = classify_wire_params(&ev.params, spec);
    emit_direct_event_trait_impl(out, &ev_struct, &svc_const, &ev_const, ev.retained, &ev.params, &shape, spec);

    writeln!(
        out,
        "/// Emits `{pascal}::{}` directly into `sink` (zero heap allocation on small/fixed payloads).",
        sanitize_single_line_comment(&ev.name)
    );
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    write!(
        out,
        "pub fn emit_{mod_snake}_{ev_snake}(_nv_sink: nativeview_abi::NvDirectEventSink, _nv_target: nativeview_abi::SurfaceToken"
    );
    for p in &ev.params {
        write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
    }
    writeln!(out, ") -> nativeview_abi::NvModStatus {{");
    emit_event_send_body(out, &ev_struct, &svc_const, &ev_const, ev.retained, &ev.params, &shape);
    writeln!(out, "}}");
    writeln!(out);

    if m.implementation == HybridImpl::Rust {
        writeln!(
            out,
            "/// Pushes `{pascal}::{}` to the active runtime or WASM event sink (`nativeview_abi::rust_module_event_sink()`).",
            sanitize_single_line_comment(&ev.name)
        );
        writeln!(out, "{GENERATED_ALLOW_ATTR}");
        write!(out, "pub fn push_{mod_snake}_{ev_snake}(");
        for (idx, p) in ev.params.iter().enumerate() {
            if idx > 0 {
                write!(out, ", ");
            }
            write!(out, "{}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
        }
        writeln!(out, ") -> nativeview_abi::NvModStatus {{");
        write!(
            out,
            "    emit_{mod_snake}_{ev_snake}(nativeview_abi::rust_module_event_sink(), nativeview_abi::SurfaceToken::NULL"
        );
        for p in &ev.params {
            write!(out, ", {}", rust_ident(&p.name));
        }
        writeln!(out, ")");
        writeln!(out, "}}");
        writeln!(out);
    }

    writeln!(
        out,
        "/// Decodes a direct push event payload for `{pascal}::{}`.",
        sanitize_single_line_comment(&ev.name)
    );
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(
        out,
        "pub fn decode_{mod_snake}_{ev_snake}(_nv_bytes: &[u8]) -> {RESULT}<{ev_struct}, nativeview_abi::codec::CodecError> {{ nativeview_abi::decode_event::<{ev_struct}>(_nv_bytes) }}"
    );
    writeln!(out);
}

#[allow(clippy::too_many_arguments)]
fn emit_direct_event_trait_impl(
    out: &mut CodeWriter,
    ev_struct: &str,
    svc_const: &str,
    ev_const: &str,
    retained: bool,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
    spec: &HybridFileSpec,
) {
    let fixed_size_expr = match shape {
        WirePayloadShape::Empty => "::core::option::Option::Some(0usize)".to_owned(),
        WirePayloadShape::FixedScalar(ty) => match fixed_wire_size(ty, spec) {
            Some(sz) => format!("::core::option::Option::Some({sz}usize)"),
            None => "::core::option::Option::None".to_owned(),
        },
        WirePayloadShape::FixedStruct { size, .. } => {
            format!("::core::option::Option::Some({size}usize)")
        }
        WirePayloadShape::Positional => {
            let mut total = Some(0usize);
            for p in params {
                total = total.and_then(|t| t.checked_add(fixed_wire_size(&p.ty, spec)?));
            }
            match total.filter(|&n| n <= 64) {
                Some(sz) => format!("::core::option::Option::Some({sz}usize)"),
                None => "::core::option::Option::None".to_owned(),
            }
        }
        WirePayloadShape::RawStr
        | WirePayloadShape::RawBytes
        | WirePayloadShape::OptRawStr
        | WirePayloadShape::OptRawBytes => "::core::option::Option::None".to_owned(),
    };
    writeln!(out, "{GENERATED_ALLOW_ATTR}");
    writeln!(out, "impl nativeview_abi::DirectEvent for {ev_struct} {{");
    writeln!(out, "    const SERVICE_ID: nativeview_abi::HostServiceId = {svc_const};");
    writeln!(out, "    const EVENT_ID: u32 = {ev_const};");
    writeln!(out, "    const RETAINED: bool = {retained};");
    writeln!(out, "    const FIXED_SIZE: ::core::option::Option<usize> = {fixed_size_expr};");
    match shape {
        WirePayloadShape::RawStr => {
            let f = rust_ident(&params[0].name);
            writeln!(out, "    #[inline] fn emit_to(&self, sink: nativeview_abi::NvDirectEventSink, target: nativeview_abi::SurfaceToken) -> nativeview_abi::NvModStatus {{ sink.emit_bytes(target, Self::SERVICE_ID, Self::EVENT_ID, Self::RETAINED, self.{f}.as_bytes()) }}");
            writeln!(out, "    #[inline] fn decode_payload(bytes: &[u8]) -> {RESULT}<Self, nativeview_abi::codec::CodecError> {{ {RESULT}::Ok(Self {{ {f}: nativeview_abi::decode_raw_str_event(bytes)? }}) }}");
        }
        WirePayloadShape::RawBytes => {
            let f = rust_ident(&params[0].name);
            writeln!(out, "    #[inline] fn emit_to(&self, sink: nativeview_abi::NvDirectEventSink, target: nativeview_abi::SurfaceToken) -> nativeview_abi::NvModStatus {{ sink.emit_bytes(target, Self::SERVICE_ID, Self::EVENT_ID, Self::RETAINED, self.{f}.as_slice()) }}");
            writeln!(out, "    #[inline] fn decode_payload(bytes: &[u8]) -> {RESULT}<Self, nativeview_abi::codec::CodecError> {{ {RESULT}::Ok(Self {{ {f}: bytes.to_vec() }}) }}");
        }
        WirePayloadShape::OptRawStr => {
            let f = rust_ident(&params[0].name);
            writeln!(out, "    #[inline] fn emit_to(&self, sink: nativeview_abi::NvDirectEventSink, target: nativeview_abi::SurfaceToken) -> nativeview_abi::NvModStatus {{ nativeview_abi::emit_opt_raw_event(sink, target, Self::SERVICE_ID, Self::EVENT_ID, Self::RETAINED, self.{f}.as_deref().map(str::as_bytes)) }}");
            writeln!(out, "    #[inline] fn decode_payload(bytes: &[u8]) -> {RESULT}<Self, nativeview_abi::codec::CodecError> {{ {RESULT}::Ok(Self {{ {f}: nativeview_abi::codec::decode_opt_raw_str(bytes)? }}) }}");
        }
        WirePayloadShape::OptRawBytes => {
            let f = rust_ident(&params[0].name);
            writeln!(out, "    #[inline] fn emit_to(&self, sink: nativeview_abi::NvDirectEventSink, target: nativeview_abi::SurfaceToken) -> nativeview_abi::NvModStatus {{ nativeview_abi::emit_opt_raw_event(sink, target, Self::SERVICE_ID, Self::EVENT_ID, Self::RETAINED, self.{f}.as_deref()) }}");
            writeln!(out, "    #[inline] fn decode_payload(bytes: &[u8]) -> {RESULT}<Self, nativeview_abi::codec::CodecError> {{ {RESULT}::Ok(Self {{ {f}: nativeview_abi::decode_opt_raw_bytes_event(bytes)? }}) }}");
        }
        _ => {}
    }
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_event_send_body(
    out: &mut CodeWriter,
    ev_struct: &str,
    svc_const: &str,
    ev_const: &str,
    retained: bool,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
) {
    let has_borrowed = params
        .iter()
        .any(|p| matches!(p.ty, HybridType::String | HybridType::Bytes));
    match shape {
        WirePayloadShape::RawStr => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "    _nv_sink.emit_bytes(_nv_target, {svc_const}, {ev_const}, {retained}, {p}.as_bytes())");
        }
        WirePayloadShape::RawBytes => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "    _nv_sink.emit_bytes(_nv_target, {svc_const}, {ev_const}, {retained}, {p})");
        }
        WirePayloadShape::OptRawStr => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "    nativeview_abi::emit_opt_raw_event(_nv_sink, _nv_target, {svc_const}, {ev_const}, {retained}, {p}.as_deref().map(str::as_bytes))");
        }
        WirePayloadShape::OptRawBytes => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "    nativeview_abi::emit_opt_raw_event(_nv_sink, _nv_target, {svc_const}, {ev_const}, {retained}, {p}.as_deref())");
        }
        WirePayloadShape::Positional if has_borrowed => {
            writeln!(out, "    nativeview_abi::emit_encoded_event(_nv_sink, _nv_target, {svc_const}, {ev_const}, {retained}, |_nv_w| {{");
            for p in params {
                let pn = rust_ident(&p.name);
                emit_wire_encode_stmt(out, "        ", "_nv_w", &pn, &p.ty);
            }
            writeln!(out, "        {RESULT}::Ok(())");
            writeln!(out, "    }})");
        }
        _ => {
            let fields: Vec<String> = params.iter().map(|p| rust_ident(&p.name)).collect();
            writeln!(
                out,
                "    nativeview_abi::emit_event(_nv_sink, _nv_target, &{ev_struct} {{ {} }})",
                fields.join(", ")
            );
        }
    }
}

pub(crate) fn push_rust_direct_c_params(
    out: &mut Vec<String>,
    name: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    crate_prefix: &str,
) {
    let pn = rust_ident(name);
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => {
            out.push(format!("{pn}: {}", raw_c_type_with_prefix(ty, spec, crate_prefix)));
        }
        DirectParamKind::OptPod { suffix, .. } => {
            out.push(format!("{pn}: {crate_prefix}NvHybridOpt{suffix}"));
        }
        DirectParamKind::Str | DirectParamKind::Bytes | DirectParamKind::WireEncoded => {
            out.push(format!("{pn}_ptr: *const u8"));
            out.push(format!("{pn}_len: usize"));
        }
        DirectParamKind::OptStr | DirectParamKind::OptBytes => {
            out.push(format!("{pn}_is_some: u8"));
            out.push(format!("{pn}_ptr: *const u8"));
            out.push(format!("{pn}_len: usize"));
        }
    }
}

pub(crate) fn emit_rust_direct_param_decode(
    out: &mut CodeWriter,
    indent: &str,
    idx: usize,
    param: &HybridParamSpec,
    spec: &HybridFileSpec,
    bail_stmt: &str,
    crate_prefix: &str,
) -> String {
    let ty = &param.ty;
    let pn = rust_ident(&param.name);
    let var = format!("_nv_arg_{idx}");
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => match raw_decode_expr_with_prefix(&pn, ty, spec, crate_prefix) {
            Some(expr) => {
                writeln!(out, "{indent}let {var} = match {expr} {{ {RESULT}::Ok(_nv_v) => _nv_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
                var
            }
            None => pn,
        },
        DirectParamKind::OptPod { inner, .. } => {
            let dec = raw_decode_expr_with_prefix(&format!("{pn}.value"), &inner, spec, crate_prefix)
                .unwrap_or_else(|| format!("{RESULT}::<_, nativeview_abi::DecodeError>::Ok({pn}.value)"));
            writeln!(out, "{indent}let {var} = match {pn}.is_some {{ 0 => ::core::option::Option::None, 1 => match {dec} {{ {RESULT}::Ok(_nv_v) => ::core::option::Option::Some(_nv_v), {RESULT}::Err(_) => {{ {bail_stmt} }} }}, _ => {{ {bail_stmt} }} }};");
            var
        }
        DirectParamKind::Str => {
            writeln!(out, "{indent}let {var} = match unsafe {{ nativeview_abi::direct_str_arg({pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nv_v) => _nv_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
            var
        }
        DirectParamKind::Bytes => {
            writeln!(out, "{indent}let {var} = match unsafe {{ nativeview_abi::direct_bytes_arg({pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nv_v) => _nv_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
            var
        }
        DirectParamKind::OptStr => {
            writeln!(out, "{indent}let {var} = match unsafe {{ nativeview_abi::direct_opt_str_arg({pn}_is_some, {pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nv_v) => _nv_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
            var
        }
        DirectParamKind::OptBytes => {
            writeln!(out, "{indent}let {var} = match unsafe {{ nativeview_abi::direct_opt_bytes_arg({pn}_is_some, {pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nv_v) => _nv_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
            var
        }
        DirectParamKind::WireEncoded => {
            let owned_ty = rust_owned_type_with_prefix(ty, crate_prefix);
            writeln!(out, "{indent}let {var} = match unsafe {{ nativeview_abi::direct_wire_arg::<{owned_ty}>({pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nv_v) => _nv_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
            var
        }
    }
}

pub(crate) fn sync_ok_delivery_expr(
    var: &str,
    ok: &DirectOkKind,
    spec: &HybridFileSpec,
    crate_prefix: &str,
) -> String {
    match ok {
        DirectOkKind::Void => "nativeview_abi::NvModStatus::Ok.as_i32()".to_owned(),
        DirectOkKind::Scalar(ty) => {
            let enc = raw_encode_expr_with_prefix(var, ty, spec, crate_prefix);
            format!("unsafe {{ nativeview_abi::deliver_sync_pod(_nv_out_ok, {enc}) }}")
        }
        DirectOkKind::OptPod { inner, .. } => {
            let enc = raw_encode_expr_with_prefix("_nv_v", inner, spec, crate_prefix);
            format!("unsafe {{ nativeview_abi::deliver_sync_opt_pod(_nv_out_ok, {var}.map(|_nv_v| {enc})) }}")
        }
        DirectOkKind::Str => {
            format!("unsafe {{ nativeview_abi::deliver_sync_bytes(_nv_on_ok, _nv_ok_ctx, {var}.as_bytes()) }}")
        }
        DirectOkKind::Bytes => {
            format!("unsafe {{ nativeview_abi::deliver_sync_bytes(_nv_on_ok, _nv_ok_ctx, {var}.as_slice()) }}")
        }
        DirectOkKind::OptStr | DirectOkKind::OptBytes => {
            format!("unsafe {{ nativeview_abi::deliver_sync_opt_bytes(_nv_on_ok, _nv_ok_ctx, {var}) }}")
        }
        DirectOkKind::WireEncoded(_) => {
            format!("unsafe {{ nativeview_abi::deliver_sync_wire(_nv_on_ok, _nv_ok_ctx, |_nv_w| nativeview_abi::codec::NvEncode::encode(&{var}, _nv_w)) }}")
        }
        DirectOkKind::OptWireEncoded(_) => {
            format!("unsafe {{ nativeview_abi::deliver_sync_opt_wire(_nv_on_ok, _nv_ok_ctx, {var}, |_nv_v, _nv_w| nativeview_abi::codec::NvEncode::encode(&_nv_v, _nv_w)) }}")
        }
    }
}

pub(crate) fn sync_err_delivery_expr(var: &str, err: &DirectErrKind) -> String {
    match err {
        DirectErrKind::None => "nativeview_abi::NvModStatus::InternalError.as_i32()".to_owned(),
        DirectErrKind::ModStatus => format!("{var}.or_codec_err().as_i32()"),
        DirectErrKind::CustomEnum(_) => format!(
            "{{ let _nv_ec = {var}.as_i32(); if _nv_ec < 0 {{ _nv_ec }} else {{ nativeview_abi::NvModStatus::Codec.as_i32() }} }}"
        ),
        DirectErrKind::String => {
            format!("unsafe {{ nativeview_abi::deliver_sync_err_string(_nv_on_err, _nv_err_ctx, {var}.as_str()) }}")
        }
    }
}

pub(crate) fn emit_sync_ok_delivery(
    out: &mut CodeWriter,
    indent: &str,
    var: &str,
    ok: &DirectOkKind,
    spec: &HybridFileSpec,
    crate_prefix: &str,
) {
    writeln!(out, "{indent}{}", sync_ok_delivery_expr(var, ok, spec, crate_prefix));
}

pub(crate) fn emit_sync_err_delivery(
    out: &mut CodeWriter,
    indent: &str,
    var: &str,
    err: &DirectErrKind,
) {
    writeln!(out, "{indent}{}", sync_err_delivery_expr(var, err));
}

pub(crate) fn async_send_result_expr(
    sender: &str,
    res_var: &str,
    ret: &DirectReturnSpec,
) -> String {
    if ret.err == DirectErrKind::None {
        return async_ok_send_expr(sender, res_var, &ret.ok);
    }
    let ok_e = async_ok_send_expr("_nv_s", "_nv_ok", &ret.ok);
    let err_e = match &ret.err {
        DirectErrKind::ModStatus => "_nv_s.send(_nv_err.or_codec_err().as_i32(), &[])",
        DirectErrKind::CustomEnum(_) => "nativeview_abi::send_async_err_code(_nv_s, _nv_err.as_i32())",
        DirectErrKind::String => "_nv_s.send(nativeview_abi::NvModStatus::ErrMessage.as_i32(), _nv_err.as_bytes())",
        DirectErrKind::None => "_nv_s.send(nativeview_abi::NvModStatus::InternalError.as_i32(), &[])",
    };
    format!("nativeview_abi::send_async_result({sender}, {res_var}, |_nv_s, _nv_ok| {ok_e}, |_nv_s, _nv_err| {err_e})")
}

pub(crate) fn emit_async_send_result(
    out: &mut CodeWriter,
    indent: &str,
    sender: &str,
    res_var: &str,
    ret: &DirectReturnSpec,
) {
    writeln!(out, "{indent}{};", async_send_result_expr(sender, res_var, ret));
}

fn async_ok_send_expr(sender: &str, var: &str, ok: &DirectOkKind) -> String {
    match ok {
        DirectOkKind::Void => format!("{sender}.send(nativeview_abi::NvModStatus::Ok.as_i32(), &[])"),
        DirectOkKind::Str => format!("{sender}.send(nativeview_abi::NvModStatus::Ok.as_i32(), {var}.as_bytes())"),
        DirectOkKind::Bytes => format!("{sender}.send(nativeview_abi::NvModStatus::Ok.as_i32(), {var}.as_slice())"),
        DirectOkKind::OptStr | DirectOkKind::OptBytes => {
            format!("nativeview_abi::send_async_opt_bytes({sender}, {var})")
        }
        DirectOkKind::Scalar(_) | DirectOkKind::WireEncoded(_) => {
            format!("nativeview_abi::send_async_wire({sender}, |_nv_w| nativeview_abi::codec::NvEncode::encode(&{var}, _nv_w))")
        }
        DirectOkKind::OptPod { .. } | DirectOkKind::OptWireEncoded(_) => {
            format!("nativeview_abi::send_async_opt_wire({sender}, {var}, |_nv_v, _nv_w| nativeview_abi::codec::NvEncode::encode(&_nv_v, _nv_w))")
        }
    }
}
