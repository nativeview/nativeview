//! Shared Direct-First Rust codegen helpers: module events (`emit_<snake>_<ev>`,
//! `decode_<snake>_<ev>`), C-ABI parameter lists/decoding, and sync/async result delivery.

use crate::naming::{rust_ident, sanitize_single_line_comment, to_pascal_case, to_snake_case};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridModuleSpec, HybridParamSpec, HybridType,
};
use crate::targets::direct_model::{
    DirectErrKind, DirectOkKind, DirectParamKind, DirectReturnSpec, WirePayloadShape,
    classify_direct_param, classify_wire_params, fixed_wire_size, mod_event_id_const,
    mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::emit_doc_comments;
use super::type_map::{
    RESULT, raw_c_type, raw_decode_expr, raw_encode_expr, rust_owned_type, rust_param_type,
};
use super::types_emitter::{RecordField, emit_record};
use super::wire_codec_gen::{
    ValAccess, emit_wire_encode_stmt, wire_decode_exact_expr, wire_decode_expr,
};

pub(super) fn emit_direct_module_event(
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
            doc: None,
        })
        .collect();
    emit_record(out, &[], "Debug, Clone, PartialEq", &ev_struct, &fields);

    writeln!(out, "impl {ev_struct} {{");
    let w_arg = if ev.params.is_empty() { "_nve_w" } else { "w" };
    writeln!(
        out,
        "    pub fn encode_wire(&self, {w_arg}: &mut impl nve_abi::codec::ByteSink) -> {RESULT}<(), nve_abi::codec::CodecError> {{"
    );
    for p in &ev.params {
        let f = rust_ident(&p.name);
        emit_wire_encode_stmt(
            out,
            "        ",
            w_arg,
            &format!("&self.{f}"),
            &p.ty,
            ValAccess::Ref,
        );
    }
    writeln!(out, "        {RESULT}::Ok(())");
    writeln!(out, "    }}");
    writeln!(out);
    let r_arg = if ev.params.is_empty() { "_nve_r" } else { "r" };
    writeln!(
        out,
        "    pub fn decode_wire({r_arg}: &mut nve_abi::codec::ByteReader<'_>) -> {RESULT}<Self, nve_abi::codec::CodecError> {{"
    );
    writeln!(out, "        {RESULT}::Ok(Self {{");
    for p in &ev.params {
        let f = rust_ident(&p.name);
        writeln!(
            out,
            "            {f}: {},",
            wire_decode_expr(r_arg, &p.ty, spec, false)
        );
    }
    writeln!(out, "        }})");
    writeln!(out, "    }}");
    writeln!(out, "}}");
    writeln!(out);

    let svc_const = mod_service_id_const(&m.name);
    let ev_const = mod_event_id_const(&m.name, &ev.name);
    let shape = classify_wire_params(&ev.params, spec);
    writeln!(
        out,
        "/// Emits `{pascal}::{}` directly into `sink` (zero heap allocation on small/fixed payloads).",
        sanitize_single_line_comment(&ev.name)
    );
    write!(
        out,
        "pub fn emit_{mod_snake}_{ev_snake}(_nve_sink: nve_abi::NveDirectEventSink, _nve_target: nve_abi::SurfaceToken"
    );
    for p in &ev.params {
        write!(out, ", {}: {}", rust_ident(&p.name), rust_param_type(&p.ty));
    }
    writeln!(out, ") -> nve_abi::NveModStatus {{");
    emit_event_send_body(out, &svc_const, &ev_const, ev.retained, &ev.params, &shape, spec);
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "/// Decodes a direct push event payload for `{pascal}::{}`.",
        sanitize_single_line_comment(&ev.name)
    );
    writeln!(
        out,
        "pub fn decode_{mod_snake}_{ev_snake}(_nve_bytes: &[u8]) -> {RESULT}<{ev_struct}, nve_abi::codec::CodecError> {{"
    );
    emit_event_decode_body(out, &ev_struct, &ev.params, &shape);
    writeln!(out, "}}");
    writeln!(out);
}

fn emit_event_send_body(
    out: &mut CodeWriter,
    svc_const: &str,
    ev_const: &str,
    retained: bool,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
    spec: &HybridFileSpec,
) {
    let emit_call = |slice_expr: &str| {
        format!("_nve_sink.emit_bytes(_nve_target, {svc_const}, {ev_const}, {retained}, {slice_expr})")
    };
    match shape {
        WirePayloadShape::Empty => writeln!(out, "    {}", emit_call("&[]")),
        WirePayloadShape::RawStr => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "    {}", emit_call(&format!("{p}.as_bytes()")));
        }
        WirePayloadShape::RawBytes => {
            let p = rust_ident(&params[0].name);
            writeln!(out, "    {}", emit_call(&p));
        }
        WirePayloadShape::FixedScalar(ty) => {
            let p = rust_ident(&params[0].name);
            let sz = fixed_wire_size(ty, spec).unwrap_or(8);
            writeln!(
                out,
                "    match nve_abi::codec::try_write_fixed::<{sz}>(|_nve_w| {{"
            );
            emit_wire_encode_stmt(out, "        ", "_nve_w", &p, ty, ValAccess::Param);
            writeln!(out, "        {RESULT}::Ok(())");
            writeln!(out, "    }}) {{");
            writeln!(
                out,
                "        {RESULT}::Ok(_nve_buf) => {},",
                emit_call("&_nve_buf")
            );
            writeln!(
                out,
                "        {RESULT}::Err(_) => nve_abi::NveModStatus::Codec,"
            );
            writeln!(out, "    }}");
        }
        WirePayloadShape::FixedStruct { size, .. } => {
            let p = rust_ident(&params[0].name);
            writeln!(
                out,
                "    match nve_abi::codec::try_write_fixed::<{size}>(|_nve_w| {p}.encode_wire(_nve_w)) {{"
            );
            writeln!(
                out,
                "        {RESULT}::Ok(_nve_buf) => {},",
                emit_call("&_nve_buf")
            );
            writeln!(
                out,
                "        {RESULT}::Err(_) => nve_abi::NveModStatus::Codec,"
            );
            writeln!(out, "    }}");
        }
        WirePayloadShape::OptRawStr | WirePayloadShape::OptRawBytes => {
            let p = rust_ident(&params[0].name);
            let bytes_expr = if matches!(shape, WirePayloadShape::OptRawStr) {
                "_nve_v.as_bytes()"
            } else {
                "_nve_v.as_slice()"
            };
            writeln!(out, "    match &{p} {{");
            writeln!(
                out,
                "        ::core::option::Option::None => {},",
                emit_call("&[0u8]")
            );
            writeln!(
                out,
                "        ::core::option::Option::Some(_nve_v) => match nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{ nve_abi::codec::ByteSink::put_u8(_nve_w, 1)?; nve_abi::codec::ByteSink::put_raw(_nve_w, {bytes_expr}) }}, |_nve_b| {}) {{",
                emit_call("_nve_b")
            );
            writeln!(out, "            {RESULT}::Ok(_nve_st) => _nve_st,");
            writeln!(
                out,
                "            {RESULT}::Err(_) => nve_abi::NveModStatus::Codec,"
            );
            writeln!(out, "        }}");
            writeln!(out, "    }}");
        }
        WirePayloadShape::Positional => {
            writeln!(
                out,
                "    match nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{"
            );
            for p in params {
                let pn = rust_ident(&p.name);
                emit_wire_encode_stmt(out, "        ", "_nve_w", &pn, &p.ty, ValAccess::Param);
            }
            writeln!(out, "        {RESULT}::Ok(())");
            writeln!(out, "    }}, |_nve_b| {}) {{", emit_call("_nve_b"));
            writeln!(out, "        {RESULT}::Ok(_nve_st) => _nve_st,");
            writeln!(
                out,
                "        {RESULT}::Err(_) => nve_abi::NveModStatus::Codec,"
            );
            writeln!(out, "    }}");
        }
    }
}

fn emit_event_decode_body(
    out: &mut CodeWriter,
    ev_struct: &str,
    params: &[HybridParamSpec],
    shape: &WirePayloadShape,
) {
    match shape {
        WirePayloadShape::Empty => {
            writeln!(
                out,
                "    if !_nve_bytes.is_empty() {{ return {RESULT}::Err(nve_abi::codec::CodecError::TrailingBytes(_nve_bytes.len())); }}"
            );
            writeln!(out, "    {RESULT}::Ok({ev_struct} {{}})");
        }
        WirePayloadShape::RawStr => {
            let f = rust_ident(&params[0].name);
            writeln!(
                out,
                "    let _nve_s = ::core::str::from_utf8(_nve_bytes).map_err(|_| nve_abi::codec::CodecError::InvalidUtf8)?;"
            );
            writeln!(
                out,
                "    {RESULT}::Ok({ev_struct} {{ {f}: ::std::string::String::from(_nve_s) }})"
            );
        }
        WirePayloadShape::RawBytes => {
            let f = rust_ident(&params[0].name);
            writeln!(
                out,
                "    {RESULT}::Ok({ev_struct} {{ {f}: _nve_bytes.to_vec() }})"
            );
        }
        WirePayloadShape::OptRawStr => {
            let f = rust_ident(&params[0].name);
            writeln!(out, "    match _nve_bytes.split_first() {{");
            writeln!(
                out,
                "        ::core::option::Option::None => {RESULT}::Err(nve_abi::codec::CodecError::Truncated {{ needed: 1, remaining: 0 }}),"
            );
            writeln!(
                out,
                "        ::core::option::Option::Some((0, &[])) => {RESULT}::Ok({ev_struct} {{ {f}: ::core::option::Option::None }}),"
            );
            writeln!(
                out,
                "        ::core::option::Option::Some((0, _nve_rest)) => {RESULT}::Err(nve_abi::codec::CodecError::TrailingBytes(_nve_rest.len())),"
            );
            writeln!(out, "        ::core::option::Option::Some((1, _nve_rest)) => {{");
            writeln!(
                out,
                "            let _nve_s = ::core::str::from_utf8(_nve_rest).map_err(|_| nve_abi::codec::CodecError::InvalidUtf8)?;"
            );
            writeln!(
                out,
                "            {RESULT}::Ok({ev_struct} {{ {f}: ::core::option::Option::Some(::std::string::String::from(_nve_s)) }})"
            );
            writeln!(out, "        }}");
            writeln!(
                out,
                "        ::core::option::Option::Some((&_nve_b, _)) => {RESULT}::Err(nve_abi::codec::CodecError::BadBool(_nve_b)),"
            );
            writeln!(out, "    }}");
        }
        WirePayloadShape::OptRawBytes => {
            let f = rust_ident(&params[0].name);
            writeln!(out, "    match _nve_bytes.split_first() {{");
            writeln!(
                out,
                "        ::core::option::Option::None => {RESULT}::Err(nve_abi::codec::CodecError::Truncated {{ needed: 1, remaining: 0 }}),"
            );
            writeln!(
                out,
                "        ::core::option::Option::Some((0, &[])) => {RESULT}::Ok({ev_struct} {{ {f}: ::core::option::Option::None }}),"
            );
            writeln!(
                out,
                "        ::core::option::Option::Some((0, _nve_rest)) => {RESULT}::Err(nve_abi::codec::CodecError::TrailingBytes(_nve_rest.len())),"
            );
            writeln!(
                out,
                "        ::core::option::Option::Some((1, _nve_rest)) => {RESULT}::Ok({ev_struct} {{ {f}: ::core::option::Option::Some(_nve_rest.to_vec()) }}),"
            );
            writeln!(
                out,
                "        ::core::option::Option::Some((&_nve_b, _)) => {RESULT}::Err(nve_abi::codec::CodecError::BadBool(_nve_b)),"
            );
            writeln!(out, "    }}");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(
                out,
                "    let mut _nve_r = nve_abi::codec::ByteReader::new(_nve_bytes);"
            );
            writeln!(out, "    let _nve_ev = {ev_struct}::decode_wire(&mut _nve_r)?;");
            writeln!(out, "    _nve_r.finish()?;");
            writeln!(out, "    {RESULT}::Ok(_nve_ev)");
        }
    }
}

pub(super) fn push_rust_direct_c_params(
    out: &mut Vec<String>,
    name: &str,
    ty: &HybridType,
    spec: &HybridFileSpec,
    crate_prefix: &str,
) {
    let pn = rust_ident(name);
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => {
            let c_ty = raw_c_type(ty, spec);
            let q_ty = if !crate_prefix.is_empty() && c_ty.starts_with("NveHybridRaw") {
                format!("{crate_prefix}{c_ty}")
            } else {
                c_ty
            };
            out.push(format!("{pn}: {q_ty}"));
        }
        DirectParamKind::OptPod { suffix, .. } => {
            out.push(format!("{pn}: {crate_prefix}NveHybridOpt{suffix}"));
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

pub(super) fn emit_rust_direct_param_decode(
    out: &mut CodeWriter,
    indent: &str,
    idx: usize,
    param: &crate::schema::hybrid::HybridParamSpec,
    spec: &HybridFileSpec,
    bail_stmt: &str,
    crate_prefix: &str,
) -> String {
    let ty = &param.ty;
    let pn = rust_ident(&param.name);
    let var = format!("_nve_arg_{idx}");
    let qualify = |expr: String| -> String {
        if crate_prefix.is_empty() {
            return expr;
        }
        let mut s = expr;
        for e in &spec.enums {
            s = s.replace(&format!("{}::from_", e.name), &format!("{crate_prefix}{}::from_", e.name));
            s = s.replace(&format!("{}::decode_wire(", e.name), &format!("{crate_prefix}{}::decode_wire(", e.name));
        }
        for st in &spec.structs {
            s = s.replace(&format!("{}::decode_wire(", st.name), &format!("{crate_prefix}{}::decode_wire(", st.name));
            s = s.replace(&format!("Result<{}, ", st.name), &format!("Result<{crate_prefix}{}, ", st.name));
        }
        s
    };
    match classify_direct_param(ty, spec) {
        DirectParamKind::Scalar => match raw_decode_expr(&pn, ty, spec) {
            Some(expr) => {
                let expr = qualify(expr);
                writeln!(out, "{indent}let {var} = match {expr} {{ {RESULT}::Ok(_nve_v) => _nve_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
                var
            }
            None => pn,
        },
        DirectParamKind::OptPod { inner, .. } => {
            let dec = raw_decode_expr(&format!("{pn}.value"), &inner, spec)
                .map(qualify)
                .unwrap_or_else(|| format!("{RESULT}::<_, nve_abi::DecodeError>::Ok({pn}.value)"));
            writeln!(out, "{indent}let {var} = match {pn}.is_some {{");
            writeln!(out, "{indent}    0 => ::core::option::Option::None,");
            writeln!(out, "{indent}    1 => match {dec} {{ {RESULT}::Ok(_nve_v) => ::core::option::Option::Some(_nve_v), {RESULT}::Err(_) => {{ {bail_stmt} }} }},");
            writeln!(out, "{indent}    _ => {{ {bail_stmt} }}");
            writeln!(out, "{indent}}};");
            var
        }
        DirectParamKind::Str => {
            writeln!(out, "{indent}let {var} = match unsafe {{ nve_abi::direct_str_arg({pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nve_v) => _nve_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
            var
        }
        DirectParamKind::Bytes => {
            writeln!(out, "{indent}let {var} = match unsafe {{ nve_abi::direct_bytes_arg({pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nve_v) => _nve_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
            var
        }
        DirectParamKind::OptStr => {
            writeln!(out, "{indent}let {var} = match {pn}_is_some {{");
            writeln!(out, "{indent}    0 => ::core::option::Option::None,");
            writeln!(out, "{indent}    1 => match unsafe {{ nve_abi::direct_str_arg({pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nve_s) => ::core::option::Option::Some(::std::string::String::from(_nve_s)), {RESULT}::Err(_) => {{ {bail_stmt} }} }},");
            writeln!(out, "{indent}    _ => {{ {bail_stmt} }}");
            writeln!(out, "{indent}}};");
            var
        }
        DirectParamKind::OptBytes => {
            writeln!(out, "{indent}let {var} = match {pn}_is_some {{");
            writeln!(out, "{indent}    0 => ::core::option::Option::None,");
            writeln!(out, "{indent}    1 => match unsafe {{ nve_abi::direct_bytes_arg({pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nve_b) => ::core::option::Option::Some(_nve_b.to_vec()), {RESULT}::Err(_) => {{ {bail_stmt} }} }},");
            writeln!(out, "{indent}    _ => {{ {bail_stmt} }}");
            writeln!(out, "{indent}}};");
            var
        }
        DirectParamKind::WireEncoded => {
            writeln!(out, "{indent}let _nve_raw_{idx} = match unsafe {{ nve_abi::direct_bytes_arg({pn}_ptr, {pn}_len) }} {{ {RESULT}::Ok(_nve_b) => _nve_b, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
            let dec = qualify(wire_decode_exact_expr(&format!("_nve_raw_{idx}"), ty, spec));
            writeln!(out, "{indent}let {var} = match {dec} {{ {RESULT}::Ok(_nve_v) => _nve_v, {RESULT}::Err(_) => {{ {bail_stmt} }} }};");
            var
        }
    }
}

pub(super) fn emit_sync_ok_delivery(
    out: &mut CodeWriter,
    indent: &str,
    var: &str,
    ok: &DirectOkKind,
    spec: &HybridFileSpec,
    crate_prefix: &str,
) {
    match ok {
        DirectOkKind::Void => writeln!(out, "{indent}nve_abi::NveModStatus::Ok.as_i32()"),
        DirectOkKind::Scalar(ty) => {
            let enc = qualify_raw_encode(raw_encode_expr(var, ty, spec), spec, crate_prefix);
            writeln!(out, "{indent}if _nve_out_ok.is_null() {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }}");
            writeln!(out, "{indent}unsafe {{ *_nve_out_ok = {enc}; }}");
            writeln!(out, "{indent}nve_abi::NveModStatus::Ok.as_i32()");
        }
        DirectOkKind::OptPod { inner, .. } => {
            let enc = qualify_raw_encode(raw_encode_expr("_nve_v", inner, spec), spec, crate_prefix);
            writeln!(out, "{indent}match {var} {{");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_v) => {{");
            writeln!(out, "{indent}        if _nve_out_ok.is_null() {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }}");
            writeln!(out, "{indent}        unsafe {{ *_nve_out_ok = {enc}; }}");
            writeln!(out, "{indent}        nve_abi::NveModStatus::Ok.as_i32()");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}    ::core::option::Option::None => nve_abi::NveModStatus::OkNone.as_i32(),");
            writeln!(out, "{indent}}}");
        }
        DirectOkKind::Str => {
            writeln!(out, "{indent}if !unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, {var}.as_bytes()) }} {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }}");
            writeln!(out, "{indent}nve_abi::NveModStatus::Ok.as_i32()");
        }
        DirectOkKind::Bytes => {
            writeln!(out, "{indent}if !unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, {var}.as_slice()) }} {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }}");
            writeln!(out, "{indent}nve_abi::NveModStatus::Ok.as_i32()");
        }
        DirectOkKind::OptStr => {
            writeln!(out, "{indent}match {var} {{");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_s) => {{ if !unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, _nve_s.as_bytes()) }} {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }} nve_abi::NveModStatus::Ok.as_i32() }}");
            writeln!(out, "{indent}    ::core::option::Option::None => nve_abi::NveModStatus::OkNone.as_i32(),");
            writeln!(out, "{indent}}}");
        }
        DirectOkKind::OptBytes => {
            writeln!(out, "{indent}match {var} {{");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_b) => {{ if !unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, _nve_b.as_slice()) }} {{ return nve_abi::NveModStatus::InvalidArg.as_i32(); }} nve_abi::NveModStatus::Ok.as_i32() }}");
            writeln!(out, "{indent}    ::core::option::Option::None => nve_abi::NveModStatus::OkNone.as_i32(),");
            writeln!(out, "{indent}}}");
        }
        DirectOkKind::WireEncoded(ty) => {
            writeln!(out, "{indent}match nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{");
            emit_wire_encode_stmt(out, &format!("{indent}    "), "_nve_w", var, ty, ValAccess::Owned);
            writeln!(out, "{indent}    {RESULT}::Ok(())");
            writeln!(out, "{indent}}}, |_nve_b| unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, _nve_b) }}) {{");
            writeln!(out, "{indent}    {RESULT}::Ok(true) => nve_abi::NveModStatus::Ok.as_i32(),");
            writeln!(out, "{indent}    {RESULT}::Ok(false) => nve_abi::NveModStatus::InvalidArg.as_i32(),");
            writeln!(out, "{indent}    {RESULT}::Err(_) => nve_abi::NveModStatus::Codec.as_i32(),");
            writeln!(out, "{indent}}}");
        }
        DirectOkKind::OptWireEncoded(inner) => {
            writeln!(out, "{indent}match {var} {{");
            writeln!(out, "{indent}    ::core::option::Option::None => nve_abi::NveModStatus::OkNone.as_i32(),");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_v) => match nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{");
            emit_wire_encode_stmt(out, &format!("{indent}        "), "_nve_w", "_nve_v", inner, ValAccess::Owned);
            writeln!(out, "{indent}        {RESULT}::Ok(())");
            writeln!(out, "{indent}    }}, |_nve_b| unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_ok, _nve_ok_ctx, _nve_b) }}) {{");
            writeln!(out, "{indent}        {RESULT}::Ok(true) => nve_abi::NveModStatus::Ok.as_i32(),");
            writeln!(out, "{indent}        {RESULT}::Ok(false) => nve_abi::NveModStatus::InvalidArg.as_i32(),");
            writeln!(out, "{indent}        {RESULT}::Err(_) => nve_abi::NveModStatus::Codec.as_i32(),");
            writeln!(out, "{indent}    }}");
            writeln!(out, "{indent}}}");
        }
    }
}

pub(super) fn qualify_raw_encode(expr: String, spec: &HybridFileSpec, crate_prefix: &str) -> String {
    if crate_prefix.is_empty() {
        return expr;
    }
    let mut s = expr.replace("<NveHybridRaw", &format!("<{crate_prefix}NveHybridRaw"));
    for st in &spec.structs {
        s = s.replace(&format!("From<{}>", st.name), &format!("From<{crate_prefix}{}>", st.name));
    }
    s
}

pub(super) fn emit_sync_err_delivery(
    out: &mut CodeWriter,
    indent: &str,
    var: &str,
    err: &DirectErrKind,
) {
    match err {
        DirectErrKind::None => writeln!(out, "{indent}nve_abi::NveModStatus::InternalError.as_i32()"),
        DirectErrKind::ModStatus => writeln!(out, "{indent}{var}.as_i32()"),
        DirectErrKind::CustomEnum(_) => writeln!(out, "{indent}{var}.to_i32()"),
        DirectErrKind::String => {
            writeln!(out, "{indent}let _ = unsafe {{ nve_abi::invoke_bytes_sink(_nve_on_err, _nve_err_ctx, {var}.as_bytes()) }};");
            writeln!(out, "{indent}nve_abi::NveModStatus::ErrMessage.as_i32()");
        }
    }
}

pub(super) fn emit_async_send_result(
    out: &mut CodeWriter,
    indent: &str,
    sender: &str,
    res_var: &str,
    ret: &DirectReturnSpec,
) {
    if ret.err == DirectErrKind::None {
        emit_async_ok_send(out, indent, sender, res_var, &ret.ok);
        return;
    }
    writeln!(out, "{indent}match {res_var} {{");
    writeln!(out, "{indent}    {RESULT}::Ok(_nve_ok) => {{");
    emit_async_ok_send(out, &format!("{indent}        "), sender, "_nve_ok", &ret.ok);
    writeln!(out, "{indent}    }}");
    writeln!(out, "{indent}    {RESULT}::Err(_nve_err) => {{");
    match &ret.err {
        DirectErrKind::ModStatus => writeln!(out, "{indent}        {sender}.send(_nve_err.as_i32(), &[]);"),
        DirectErrKind::CustomEnum(_) => writeln!(out, "{indent}        {sender}.send(_nve_err.to_i32(), &[]);"),
        DirectErrKind::String => writeln!(out, "{indent}        {sender}.send(nve_abi::NveModStatus::ErrMessage.as_i32(), _nve_err.as_bytes());"),
        DirectErrKind::None => writeln!(out, "{indent}        {sender}.send(nve_abi::NveModStatus::InternalError.as_i32(), &[]);"),
    }
    writeln!(out, "{indent}    }}");
    writeln!(out, "{indent}}}");
}

fn emit_async_ok_send(
    out: &mut CodeWriter,
    indent: &str,
    sender: &str,
    var: &str,
    ok: &DirectOkKind,
) {
    match ok {
        DirectOkKind::Void => writeln!(out, "{indent}{sender}.send(nve_abi::NveModStatus::Ok.as_i32(), &[]);"),
        DirectOkKind::Str => writeln!(out, "{indent}{sender}.send(nve_abi::NveModStatus::Ok.as_i32(), {var}.as_bytes());"),
        DirectOkKind::Bytes => writeln!(out, "{indent}{sender}.send(nve_abi::NveModStatus::Ok.as_i32(), {var}.as_slice());"),
        DirectOkKind::OptStr => {
            writeln!(out, "{indent}match {var} {{");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_s) => {sender}.send(nve_abi::NveModStatus::Ok.as_i32(), _nve_s.as_bytes()),");
            writeln!(out, "{indent}    ::core::option::Option::None => {sender}.send(nve_abi::NveModStatus::OkNone.as_i32(), &[]),");
            writeln!(out, "{indent}}}");
        }
        DirectOkKind::OptBytes => {
            writeln!(out, "{indent}match {var} {{");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_b) => {sender}.send(nve_abi::NveModStatus::Ok.as_i32(), _nve_b.as_slice()),");
            writeln!(out, "{indent}    ::core::option::Option::None => {sender}.send(nve_abi::NveModStatus::OkNone.as_i32(), &[]),");
            writeln!(out, "{indent}}}");
        }
        DirectOkKind::Scalar(ty) | DirectOkKind::WireEncoded(ty) => {
            writeln!(out, "{indent}if nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{");
            emit_wire_encode_stmt(out, &format!("{indent}    "), "_nve_w", var, ty, ValAccess::Owned);
            writeln!(out, "{indent}    {RESULT}::Ok(())");
            writeln!(out, "{indent}}}, |_nve_b| {sender}.send(nve_abi::NveModStatus::Ok.as_i32(), _nve_b)).is_err() {{ {sender}.send(nve_abi::NveModStatus::Codec.as_i32(), &[]); }}");
        }
        DirectOkKind::OptPod { inner, .. } | DirectOkKind::OptWireEncoded(inner) => {
            writeln!(out, "{indent}match {var} {{");
            writeln!(out, "{indent}    ::core::option::Option::None => {sender}.send(nve_abi::NveModStatus::OkNone.as_i32(), &[]),");
            writeln!(out, "{indent}    ::core::option::Option::Some(_nve_v) => if nve_abi::codec::with_stack_writer::<512, _>(|_nve_w| {{");
            emit_wire_encode_stmt(out, &format!("{indent}        "), "_nve_w", "_nve_v", inner, ValAccess::Owned);
            writeln!(out, "{indent}        {RESULT}::Ok(())");
            writeln!(out, "{indent}    }}, |_nve_b| {sender}.send(nve_abi::NveModStatus::Ok.as_i32(), _nve_b)).is_err() {{ {sender}.send(nve_abi::NveModStatus::Codec.as_i32(), &[]); }}");
            writeln!(out, "{indent}}}");
        }
    }
}
