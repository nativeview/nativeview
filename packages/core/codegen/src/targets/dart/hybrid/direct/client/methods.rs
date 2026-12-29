//! Method, handle-binding, wire request/reply codec, and event stream emitters for the
//! unified Dart `<Pascal>Client`.

use crate::naming::{dart_ident, to_pascal_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_triple_slash_doc};
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape, handle_closed_by,
    type_has_bound_handle,
};
use crate::writer::CodeWriter;

use super::super::super::type_helpers::{dart_type, emit_dart_bytes_param_doc};
use super::super::codec::{emit_dart_wire_read, emit_dart_wire_write};
use super::{dart_cancel_token_param, dart_client_method_sig};

fn emit_dart_bind_returned_handles(
    out: &mut CodeWriter,
    ind: &str,
    expr: &str,
    ty: &HybridType,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    if !type_has_bound_handle(ty, model, spec) {
        return;
    }
    match ty {
        HybridType::Handle(name) => {
            writeln!(out, "{ind}_nvBind{name}({expr});");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{ind}if ({expr} != null) {{");
            emit_dart_bind_returned_handles(out, &format!("{ind}  "), expr, inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{ind}for (final _nvBh in {expr}) {{");
            emit_dart_bind_returned_handles(out, &format!("{ind}  "), "_nvBh", inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        _ => {}
    }
}

pub(super) fn emit_dart_client_method(
    out: &mut CodeWriter,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let mname = dart_ident(&cm.camel_name);
    let sig = dart_client_method_sig(cm);
    let closed_handle = handle_closed_by(cm, spec);
    let has_bound_ret = !cm.is_void_ok && type_has_bound_handle(cm.ok_ty, model, spec);

    write_sdk_triple_slash_doc(out, "  ", cm.spec.doc.as_deref(), "dart");
    emit_dart_bytes_param_doc(out, "  ", &cm.spec.params);
    let async_kw = if cm.is_async { " async" } else { "" };
    writeln!(out, "  {sig}{async_kw} {{");
    api.push_member(
        client,
        &cm.camel_name,
        GeneratedApiKind::Method,
        sig,
        cm.spec.doc.as_deref(),
    );

    let consumed_param = closed_handle.and_then(|alias| {
        cm.spec.params.first().map(|p| (dart_ident(&p.name), alias.name.clone()))
    });
    if let Some((ref pn, ref hname)) = consumed_param {
        writeln!(out, "    final _nvTakenId = {pn}.takeRawValue();");
        writeln!(out, "    final _nvUnmanagedH = {hname}(_nvTakenId);");
    }

    let call_args: Vec<String> = cm
        .spec
        .params
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            if idx == 0 && consumed_param.is_some() {
                "_nvUnmanagedH".to_owned()
            } else {
                dart_ident(&p.name)
            }
        })
        .collect();
    if model.has_in_process_host {
        writeln!(out, "    final _h = _inProcess;");
        writeln!(out, "    if (_h != null) {{");
        let host_args: Vec<String> = cm.spec.params.iter().enumerate().map(|(idx, p)| {
            let a = &call_args[idx];
            match &p.ty {
                HybridType::Bytes => format!("nvWireBytes({a})"),
                HybridType::Optional(inner) if matches!(inner.as_ref(), HybridType::Bytes) => {
                    format!("{a} == null ? null : nvWireBytes({a})")
                }
                _ => a.clone(),
            }
        }).collect();
        if cm.is_async {
            let tok = dart_cancel_token_param(cm);
            let mut in_proc_args = host_args;
            in_proc_args.push(format!("{tok}: {tok}"));
            if cm.is_void_ok {
                writeln!(out, "      await _h.{mname}({});", in_proc_args.join(", "));
                writeln!(out, "      return;");
            } else {
                writeln!(out, "      return await _h.{mname}({});", in_proc_args.join(", "));
            }
        } else if cm.is_void_ok {
            writeln!(out, "      _h.{mname}({});", host_args.join(", "));
            writeln!(out, "      return;");
        } else {
            writeln!(out, "      return _h.{mname}({});", host_args.join(", "));
        }
        writeln!(out, "    }}");
    }

    if model.is_rust_impl {
        writeln!(out, "    final _d = _directFfi;");
        writeln!(out, "    if (_d != null) {{");
        if cm.is_async {
            let tok = dart_cancel_token_param(cm);
            let mut d_args = call_args.clone();
            d_args.push(format!("{tok}: {tok}"));
            if cm.is_void_ok {
                writeln!(out, "      await _d.{mname}({});", d_args.join(", "));
                writeln!(out, "      return;");
            } else if has_bound_ret {
                writeln!(out, "      final _res = await _d.{mname}({});", d_args.join(", "));
                emit_dart_bind_returned_handles(out, "      ", "_res", cm.ok_ty, model, spec);
                writeln!(out, "      return _res;");
            } else {
                writeln!(out, "      return await _d.{mname}({});", d_args.join(", "));
            }
        } else if cm.is_void_ok {
            writeln!(out, "      _d.{mname}({});", call_args.join(", "));
            writeln!(out, "      return;");
        } else if has_bound_ret {
            writeln!(out, "      final _res = _d.{mname}({});", call_args.join(", "));
            emit_dart_bind_returned_handles(out, "      ", "_res", cm.ok_ty, model, spec);
            writeln!(out, "      return _res;");
        } else {
            writeln!(out, "      return _d.{mname}({});", call_args.join(", "));
        }
        writeln!(out, "    }}");
    }

    let snake = to_snake_case(&model.module.name);
    writeln!(out, "    final _t = _transport;");
    writeln!(
        out,
        "    if (_t == null) throw DirectException(ModStatus.unsupported.code, '{pascal} is not available: add the nativeview_{snake}_flutter (or nativeview_{snake}_dart) dependency or attach a Native View runtime.');"
    );
    writeln!(
        out,
        "    _t.verifySchema({pascal}DirectConstants.serviceId, {pascal}DirectConstants.schemaHash, '{}');",
        model.module.name
    );
    if consumed_param.is_some() {
        writeln!(out, "    final _w = WireWriter(); _w.putU64(_nvTakenId);");
        writeln!(out, "    final _req = _w.asView();");
    } else {
        emit_dart_req_encode(out, "    ", cm, spec);
    }
    let m_pascal = to_pascal_case(&cm.spec.name);
    let ok_ty = dart_type(cm.ok_ty);
    let keep_owned_reply = matches!(
        cm.reply_wire_shape,
        WirePayloadShape::RawBytes | WirePayloadShape::OptRawBytes
    );
    if cm.is_async {
        let tok = dart_cancel_token_param(cm);
        let rel_arg = if keep_owned_reply {
            ", releaseAfterDecode: false"
        } else {
            ""
        };
        let ret_kw = if cm.is_void_ok { "await " } else { "return await " };
        writeln!(
            out,
            "    {ret_kw}_t.invokeAsyncDecoded<{ok_ty}>({pascal}DirectConstants.serviceId, {pascal}DirectConstants.method{m_pascal}, _req, (_reply, _borrowed) {{"
        );
        emit_dart_reply_decode(out, "      ", cm, model, spec);
        writeln!(out, "    }}, cancelToken: {tok}{rel_arg});");
    } else {
        let ret_kw = if cm.is_void_ok { "" } else { "return " };
        writeln!(
            out,
            "    {ret_kw}_t.invokeSyncDecoded<{ok_ty}>({pascal}DirectConstants.serviceId, {pascal}DirectConstants.method{m_pascal}, _req, (_reply, _borrowed) {{"
        );
        emit_dart_reply_decode(out, "      ", cm, model, spec);
        writeln!(out, "    }});");
    }
    writeln!(out, "  }}");
    writeln!(out);
}

fn emit_dart_req_encode(
    out: &mut CodeWriter,
    ind: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    match &cm.req_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}final _req = emptyWireBytes;");
        }
        WirePayloadShape::RawStr => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = encodeUtf8Strict({pn});");
        }
        WirePayloadShape::RawBytes => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = nvWireBytes({pn});");
        }
        WirePayloadShape::OptRawStr => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = nvEncodeOptRawStr({pn});");
        }
        WirePayloadShape::OptRawBytes => {
            let pn = dart_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}final _req = nvEncodeOptRawBytes({pn});");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{ind}final _w = WireWriter();");
            for p in &cm.spec.params {
                let pn = dart_ident(&p.name);
                emit_dart_wire_write(out, ind, "_w", &pn, &p.ty, spec);
            }
            writeln!(out, "{ind}final _req = _w.asView();");
        }
    }
}

fn emit_dart_reply_decode(out: &mut CodeWriter, ind: &str, cm: &DirectClientMethod<'_>, model: &DirectClientModel<'_>, spec: &HybridFileSpec) {
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => writeln!(out, "{ind}if (_reply.isNotEmpty) throw DirectException(ModStatus.codec.code, 'expected empty reply');"),
        WirePayloadShape::RawStr => writeln!(out, "{ind}return nvDecodeRawStr(_reply);"),
        WirePayloadShape::RawBytes => writeln!(out, "{ind}return _borrowed && _reply.isNotEmpty ? Uint8List.fromList(_reply) : _reply;"),
        WirePayloadShape::OptRawStr => writeln!(out, "{ind}return nvDecodeOptRawStr(_reply);"),
        WirePayloadShape::OptRawBytes => writeln!(out, "{ind}return nvDecodeOptRawBytes(_reply, copy: _borrowed);"),
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional => {
            writeln!(out, "{ind}final _r = WireReader(_reply, borrowed: _borrowed);");
            writeln!(out, "{ind}final {} _val;", dart_type(cm.ok_ty));
            emit_dart_wire_read(out, ind, "_r", "_val", cm.ok_ty, spec);
            writeln!(out, "{ind}_r.requireEnd();");
            emit_dart_bind_returned_handles(out, ind, "_val", cm.ok_ty, model, spec);
            writeln!(out, "{ind}return _val;");
        }
    }
}

pub(super) fn emit_dart_client_event(out: &mut CodeWriter, api: &mut GeneratedApi, model: &DirectClientModel<'_>, ev: &DirectClientEvent<'_>) {
    let (pascal, client, ename, ev_struct) = (&model.pascal, &model.client_name, dart_ident(&ev.camel_name), &ev.event_struct_name);
    let sig = format!("Stream<{ev_struct}> get {ename}");
    write_sdk_triple_slash_doc(out, "  ", ev.spec.doc.as_deref(), "dart");
    writeln!(out, "  {sig} {{");
    api.push_member(client, &ev.camel_name, GeneratedApiKind::Event, sig, ev.spec.doc.as_deref());
    let snake = to_snake_case(&model.module.name);
    writeln!(out, "    final _t = _transport ?? (_useRegistryEvents ? NvServiceRegistry.eventTransport({pascal}DirectConstants.serviceId) : null);");
    if model.has_in_process_host {
        writeln!(out, "    if (_t == null) return Stream<{ev_struct}>.error(DirectException(ModStatus.unsupported.code, _inProcess != null ? '{pascal} events are not available: no event source or Native View runtime attached.' : '{pascal} is not available: add the nativeview_{snake}_flutter (or nativeview_{snake}_dart) dependency or attach a Native View runtime.'));");
    } else {
        writeln!(out, "    if (_t == null) return Stream<{ev_struct}>.error(DirectException(ModStatus.unsupported.code, '{pascal} is not available: add the nativeview_{snake}_flutter (or nativeview_{snake}_dart) dependency or attach a Native View runtime.'));");
    }
    writeln!(out, "    return _t.events({pascal}DirectConstants.serviceId).where((_e) => _e.eventId == {pascal}DirectConstants.event{}).expand((_e) {{", to_pascal_case(&ev.spec.name));
    writeln!(out, "      try {{");
    writeln!(out, "        return <{ev_struct}>[{ev_struct}.decodeWire(_e.payload)];");
    writeln!(out, "      }} on DirectException {{");
    writeln!(out, "        return const <{ev_struct}>[];");
    writeln!(out, "      }} on WireCodecException {{");
    writeln!(out, "        return const <{ev_struct}>[];");
    writeln!(out, "      }} on ArgumentError {{");
    writeln!(out, "        return const <{ev_struct}>[];");
    writeln!(out, "      }}");
    writeln!(out, "    }});");
    writeln!(out, "  }}");
    writeln!(out);
}
