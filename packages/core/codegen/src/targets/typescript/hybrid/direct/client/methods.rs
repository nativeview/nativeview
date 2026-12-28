//! Method and event emitters for unified TypeScript `<Pascal>Client` classes.

use crate::naming::to_snake_case;
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_block_doc};
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape, handle_closed_by,
    type_has_bound_handle,
};
use crate::writer::CodeWriter;

use super::super::super::TsImports;
use super::super::super::bin_emitter::{ts_param_ident, ts_type};
use super::super::super::defaults::{ts_normalize_expr, ts_type_contains_struct};
use super::super::codec::{emit_ts_wire_read, emit_ts_wire_write};
use super::super::host::{ts_async_options_param, ts_direct_method_sig};
use super::emit_ts_bind_returned_handles;

pub(super) fn emit_ts_client_method(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let mname = &cm.camel_name;
    let sig = ts_direct_method_sig(cm.spec, imports, true);
    let async_kw = if cm.is_async { "async " } else { "" };
    let closed_handle = handle_closed_by(cm, spec);
    let has_bound_ret = !cm.is_void_ok && type_has_bound_handle(cm.ok_ty, model, spec);

    let opt = ts_async_options_param(cm.spec);
    write_sdk_block_doc(out, "  ", cm.spec.doc.as_deref(), "typescript");
    writeln!(out, "  {async_kw}{sig} {{");
    api.push_member(
        client,
        mname,
        GeneratedApiKind::Method,
        format!("{async_kw}{sig}"),
        cm.spec.doc.as_deref(),
    );

    let consumed_param = closed_handle.and_then(|alias| {
        cm.spec
            .params
            .first()
            .map(|p| (ts_param_ident(&p.name), alias.name.clone()))
    });
    if let Some((ref pn, ref hname)) = consumed_param {
        writeln!(out, "    const _nvTakenId = {pn}.takeRawValue();");
        writeln!(out, "    const _nvUnmanagedH = new {hname}(_nvTakenId);");
    }

    // 1. In-process host branch (zero FFI hop)
    if model.has_in_process_host {
        writeln!(out, "    if (this._host) {{");
        let mut args: Vec<String> = model
            .module
            .surface_scoped
            .then(|| "this._surface".to_owned())
            .into_iter()
            .collect();
        args.extend(cm.spec.params.iter().map(|p| {
            let pn = ts_param_ident(&p.name);
            match &p.ty {
                HybridType::Bytes => format!("_nv.toWireBytes({pn})"),
                HybridType::Optional(inner) if matches!(inner.as_ref(), HybridType::Bytes) => {
                    format!("{pn} === null ? null : _nv.toWireBytes({pn})")
                }
                ty if ts_type_contains_struct(ty) => ts_normalize_expr(&pn, ty, 0),
                _ => pn,
            }
        }));
        if cm.is_async {
            writeln!(out, "      const _sig = {opt}?.signal;");
            writeln!(
                out,
                "      if (_sig?.aborted) throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');"
            );
            writeln!(out, "      const _reqId = {client}._nextReqId++;");
            args.push("_reqId".to_owned());
            writeln!(
                out,
                "      const _onAbort = () => this._host?.cancel?.(_reqId);"
            );
            writeln!(
                out,
                "      _sig?.addEventListener('abort', _onAbort, {{ once: true }});"
            );
            writeln!(out, "      try {{");
            writeln!(
                out,
                "        return await this._host.{mname}({});",
                args.join(", ")
            );
            writeln!(out, "      }} catch (_e) {{");
            writeln!(out, "        if (_e instanceof _nv.DirectError) throw _e;");
            writeln!(
                out,
                "        const _code = typeof (_e as {{ code?: unknown }})?.code === 'number' ? (_e as {{ code: number }}).code : _nv.ModStatus.InternalError;"
            );
            writeln!(
                out,
                "        throw new _nv.DirectError(_code, _e instanceof Error ? _e.message : String(_e));"
            );
            writeln!(out, "      }} finally {{");
            writeln!(out, "        _sig?.removeEventListener('abort', _onAbort);");
            writeln!(out, "      }}");
        } else {
            writeln!(out, "      try {{");
            if cm.is_void_ok {
                writeln!(out, "        this._host.{mname}({});", args.join(", "));
                writeln!(out, "        return;");
            } else {
                writeln!(
                    out,
                    "        return this._host.{mname}({});",
                    args.join(", ")
                );
            }
            writeln!(out, "      }} catch (_e) {{");
            writeln!(out, "        if (_e instanceof _nv.DirectError) throw _e;");
            writeln!(
                out,
                "        const _code = typeof (_e as {{ code?: unknown }})?.code === 'number' ? (_e as {{ code: number }}).code : _nv.ModStatus.InternalError;"
            );
            writeln!(
                out,
                "        throw new _nv.DirectError(_code, _e instanceof Error ? _e.message : String(_e));"
            );
            writeln!(out, "      }}");
        }
        writeln!(out, "    }}");
    }

    // 2. Direct WASM exports branch (`impl = "rust"`)
    if model.is_rust_impl {
        writeln!(out, "    if (this._wasm) {{");
        let mut args: Vec<String> = cm
            .spec
            .params
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                if idx == 0 && consumed_param.is_some() {
                    "_nvUnmanagedH".to_owned()
                } else {
                    ts_param_ident(&p.name)
                }
            })
            .collect();
        if cm.is_async {
            args.push(opt.to_owned());
            if has_bound_ret {
                writeln!(
                    out,
                    "      const _res = await this._wasm.{mname}({});",
                    args.join(", ")
                );
                emit_ts_bind_returned_handles(out, "      ", "_res", cm.ok_ty, model, spec);
                writeln!(out, "      return _res;");
            } else {
                writeln!(
                    out,
                    "      return await this._wasm.{mname}({});",
                    args.join(", ")
                );
            }
        } else if cm.is_void_ok {
            writeln!(out, "      this._wasm.{mname}({});", args.join(", "));
            writeln!(out, "      return;");
        } else if has_bound_ret {
            writeln!(
                out,
                "      const _res = this._wasm.{mname}({});",
                args.join(", ")
            );
            emit_ts_bind_returned_handles(out, "      ", "_res", cm.ok_ty, model, spec);
            writeln!(out, "      return _res;");
        } else {
            writeln!(out, "      return this._wasm.{mname}({});", args.join(", "));
        }
        writeln!(out, "    }}");
    }

    // 3. Transport branch
    let kebab = to_snake_case(&model.module.name).replace('_', "-");
    writeln!(out, "    const _t = this._transport;");
    writeln!(
        out,
        "    if (!_t) throw new _nv.DirectError(_nv.ModStatus.Unsupported, '{pascal} is not available: import @nativeview/{kebab} or attach a Native View runtime.');"
    );
    writeln!(
        out,
        "    _t.verifySchema?.({client}.SERVICE_ID, {client}.SCHEMA_HASH, '{}');",
        model.module.name
    );
    if consumed_param.is_some() {
        writeln!(
            out,
            "    const _w = new _nv.WireWriter(); _w.putU64(_nvTakenId);"
        );
        writeln!(out, "    const _req = _w.asView();");
    } else {
        emit_ts_req_encode(out, imports, "    ", cm, spec);
    }
    if cm.is_async {
        writeln!(
            out,
            "    const _reply = await _t.invokeAsync({client}.SERVICE_ID, {pascal}Methods.{mname}, _req, {opt});"
        );
    } else {
        writeln!(
            out,
            "    const _reply = _t.invokeSync({client}.SERVICE_ID, {pascal}Methods.{mname}, _req);"
        );
    }
    emit_ts_reply_decode(out, imports, "    ", cm, model, spec);
    writeln!(out, "  }}");
    writeln!(out);
}

fn emit_ts_req_encode(
    out: &mut CodeWriter,
    _imports: &mut TsImports,
    ind: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    match &cm.req_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}const _req = _nv.EMPTY_BYTES;");
        }
        WirePayloadShape::RawStr => {
            let pn = ts_param_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}const _req = _nv.encodeUtf8Strict({pn});");
        }
        WirePayloadShape::RawBytes => {
            let pn = ts_param_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}const _req = _nv.toWireBytes({pn});");
        }
        WirePayloadShape::OptRawStr => {
            let pn = ts_param_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}const _req = _nv.encodeOptRawStr({pn});");
        }
        WirePayloadShape::OptRawBytes => {
            let pn = ts_param_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}const _req = _nv.encodeOptRawBytes({pn});");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{ind}const _w = new _nv.WireWriter();");
            for p in &cm.spec.params {
                let pn = ts_param_ident(&p.name);
                emit_ts_wire_write(out, ind, "_w", &pn, &p.ty, spec);
            }
            writeln!(out, "{ind}const _req = _w.asView();");
        }
    }
}

fn emit_ts_reply_decode(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    ind: &str,
    cm: &DirectClientMethod<'_>,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}void _reply;");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{ind}return _nv.decodeRawStr(_reply);");
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{ind}return _reply;");
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{ind}return _nv.decodeOptRawStr(_reply);");
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{ind}return _nv.decodeOptRawBytes(_reply);");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            let ok_ty = ts_type(cm.ok_ty, imports);
            writeln!(out, "{ind}const _r = new _nv.WireReader(_reply);");
            writeln!(out, "{ind}let _val!: {ok_ty};");
            emit_ts_wire_read(out, imports, ind, "_r", "_val", cm.ok_ty, spec);
            writeln!(out, "{ind}_r.requireEnd();");
            emit_ts_bind_returned_handles(out, ind, "_val", cm.ok_ty, model, spec);
            writeln!(out, "{ind}return _val;");
        }
    }
}

pub(super) fn emit_ts_client_event(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    ev: &DirectClientEvent<'_>,
    spec: &HybridFileSpec,
) {
    let pascal = &model.pascal;
    let client = &model.client_name;
    let ename = &ev.camel_name;
    let ev_struct = &ev.event_struct_name;
    let sig = format!("{ename}(signal?: AbortSignal): AsyncIterable<{ev_struct}>");
    write_sdk_block_doc(out, "  ", ev.spec.doc.as_deref(), "typescript");
    writeln!(out, "  async *{sig} {{");
    api.push_member(
        client,
        ename,
        GeneratedApiKind::Event,
        sig,
        ev.spec.doc.as_deref(),
    );
    let kebab = to_snake_case(&model.module.name).replace('_', "-");
    if model.is_rust_impl {
        writeln!(
            out,
            "    const _t = this._transport ?? this._wasmHost ?? (this._useRegistryEvents ? _nv.NvServiceRegistry.eventTransport({client}.SERVICE_ID) : null);"
        );
    } else {
        writeln!(
            out,
            "    const _t = this._transport ?? (this._useRegistryEvents ? _nv.NvServiceRegistry.eventTransport({client}.SERVICE_ID) : null);"
        );
    }
    writeln!(out, "    if (!_t) {{");
    if model.has_in_process_host {
        writeln!(
            out,
            "      const _msg = this._host ? '{pascal} events are not available: no event source or Native View runtime attached.' : '{pascal} is not available: import @nativeview/{kebab} or attach a Native View runtime.';"
        );
    } else {
        writeln!(
            out,
            "      const _msg = '{pascal} is not available: import @nativeview/{kebab} or attach a Native View runtime.';"
        );
    }
    writeln!(
        out,
        "      throw new _nv.DirectError(_nv.ModStatus.Unsupported, _msg);"
    );
    writeln!(out, "    }}");
    writeln!(
        out,
        "    for await (const _item of _t.events({client}.SERVICE_ID, signal)) {{"
    );
    writeln!(
        out,
        "      if (_item.eventId !== {pascal}Events.{ename}) continue;"
    );
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "      if (_item.payload.length !== 0) continue;");
            writeln!(out, "      yield {{}};");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(
                out,
                "      try {{ _ev = {{ {}: _nv.decodeRawStr(_item.payload) }}; }} catch {{ continue; }}",
                ts_param_ident(&ev.spec.params[0].name)
            );
            writeln!(out, "      yield _ev;");
        }
        WirePayloadShape::RawBytes => writeln!(
            out,
            "      yield {{ {}: _item.payload }};",
            ts_param_ident(&ev.spec.params[0].name)
        ),
        WirePayloadShape::OptRawStr => {
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(
                out,
                "      try {{ _ev = {{ {}: _nv.decodeOptRawStr(_item.payload) }}; }} catch {{ continue; }}",
                ts_param_ident(&ev.spec.params[0].name)
            );
            writeln!(out, "      yield _ev;");
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(
                out,
                "      try {{ _ev = {{ {}: _nv.decodeOptRawBytes(_item.payload) }}; }} catch {{ continue; }}",
                ts_param_ident(&ev.spec.params[0].name)
            );
            writeln!(out, "      yield _ev;");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(out, "      try {{");
            writeln!(out, "        const _r = new _nv.WireReader(_item.payload);");
            for (idx, p) in ev.spec.params.iter().enumerate() {
                writeln!(out, "        let _ef{idx}!: {};", ts_type(&p.ty, imports));
                emit_ts_wire_read(
                    out,
                    imports,
                    "        ",
                    "_r",
                    &format!("_ef{idx}"),
                    &p.ty,
                    spec,
                );
            }
            writeln!(out, "        _r.requireEnd();");
            let fields: Vec<String> = ev
                .spec
                .params
                .iter()
                .enumerate()
                .map(|(idx, p)| format!("{}: _ef{idx}", ts_param_ident(&p.name)))
                .collect();
            writeln!(out, "        _ev = {{ {} }};", fields.join(", "));
            writeln!(out, "      }} catch {{ continue; }}");
            writeln!(out, "      yield _ev;");
        }
    }
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);
}
