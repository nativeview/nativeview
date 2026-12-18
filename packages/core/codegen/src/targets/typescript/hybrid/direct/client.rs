//! Unified TypeScript `<Pascal>Client` emitter over transport (`NvServiceTransport`, in-process
//! `Hybrid<Pascal>Host`, or zero-copy WASM exports for `impl = "rust"`) + structured
//! [`GeneratedApi`] recording. Replaces and merges `<Pascal>DirectWasmClient` for every
//! `binding = "direct"` module regardless of `impl`.

use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_block_doc};
use crate::schema::hybrid::{HybridEventSpec, HybridFileSpec};
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape,
    mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::{ts_param_ident, ts_type};
use super::codec::{emit_ts_wire_read, emit_ts_wire_write};
use super::host::ts_direct_method_sig;

/// Emits typed event interfaces (`<Pascal><Event>Event`) for a direct module.
pub(crate) fn emit_ts_module_events(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
) {
    for ev in &model.events {
        emit_ts_module_event(out, imports, api, &ev.event_struct_name, ev.spec);
    }
}

fn emit_ts_module_event(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    ev_name: &str,
    ev: &HybridEventSpec,
) {
    write_block_doc(out, "", ev.doc.as_deref());
    writeln!(out, "export interface {ev_name} {{");
    api.push(
        ev_name,
        GeneratedApiKind::Struct,
        format!("export interface {ev_name}"),
        ev.doc.as_deref(),
    );
    for p in &ev.params {
        let field = ts_param_ident(&p.name);
        let ty = ts_type(&p.ty, imports);
        writeln!(out, "  {field}: {ty};");
        api.push_member(
            ev_name,
            &field,
            GeneratedApiKind::Field,
            format!("{field}: {ty}"),
            None,
        );
    }
    writeln!(out, "}}");
    writeln!(out);
}

/// Emits the unified `<Pascal>Client` class for any `binding = "direct"` module (`impl = "host"`
/// or `impl = "rust"`), plus method/event ID constants and [`GeneratedApi`] entries.
pub(crate) fn emit_ts_unified_client(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    imports.ty("NvServiceTransport");
    if model.methods.iter().any(|m| m.is_async) {
        imports.ty("DirectCallOptions");
    }
    let pascal = &model.pascal;
    let client = &model.client_name;
    let host = &model.host_name;
    let svc_const = mod_service_id_const(&model.module.name);
    let hash_const = mod_schema_hash_const(&model.module.name);

    writeln!(out, "export const {pascal}Methods = {{");
    for cm in &model.methods {
        writeln!(out, "  {}: {},", cm.camel_name, cm.method_id);
    }
    writeln!(out, "}} as const;");
    if !model.events.is_empty() {
        writeln!(out, "export const {pascal}Events = {{");
        for ev in &model.events {
            writeln!(out, "  {}: {},", ev.camel_name, ev.event_id);
        }
        writeln!(out, "}} as const;");
    }
    writeln!(out);

    write_block_doc(out, "", model.module.doc.as_deref());
    writeln!(out, "export class {client} {{");
    writeln!(out, "  static readonly SERVICE_ID = {svc_const};");
    writeln!(out, "  static readonly SCHEMA_HASH = {hash_const};");
    api.push(
        client,
        GeneratedApiKind::Client,
        format!("export class {client}"),
        model.module.doc.as_deref(),
    );

    if model.has_in_process_host {
        writeln!(out, "  private readonly _host: {host} | null;");
        if model.module.surface_scoped {
            writeln!(out, "  private readonly _surface: bigint;");
        }
        if model.methods.iter().any(|m| m.is_async) {
            writeln!(out, "  private _nextReqId = 1;");
        }
    }
    if model.is_rust_impl {
        writeln!(out, "  private readonly _wasm: _Nv{pascal}WasmBackend | null;");
    }
    writeln!(out, "  private readonly _transport: NvServiceTransport | null;");
    writeln!(out);

    // Private constructor backing static factories
    let mut ctor_params = vec!["transport: NvServiceTransport | null".to_owned()];
    if model.has_in_process_host {
        ctor_params.push(format!("host: {host} | null"));
        if model.module.surface_scoped {
            ctor_params.push("surface = 0n".to_owned());
        }
    }
    if model.is_rust_impl {
        ctor_params.push(format!("wasm: _Nv{pascal}WasmBackend | null"));
    }
    writeln!(out, "  private constructor({}) {{", ctor_params.join(", "));
    writeln!(out, "    this._transport = transport;");
    if model.has_in_process_host {
        writeln!(out, "    this._host = host;");
        if model.module.surface_scoped {
            writeln!(out, "    this._surface = surface;");
        }
    }
    if model.is_rust_impl {
        writeln!(out, "    this._wasm = wasm;");
    }
    writeln!(out, "  }}");
    writeln!(out);

    if model.has_in_process_host {
        let has_events = !model.events.is_empty();
        let sig = match (model.module.surface_scoped, has_events) {
            (true, true) => format!(
                "static fromHost(host: {host}, surface = 0n, events: NvServiceTransport | null = null): {client}"
            ),
            (true, false) => format!("static fromHost(host: {host}, surface = 0n): {client}"),
            (false, true) => format!(
                "static fromHost(host: {host}, events: NvServiceTransport | null = null): {client}"
            ),
            (false, false) => format!("static fromHost(host: {host}): {client}"),
        };
        writeln!(out, "  /** Calls a same-language `{host}` directly in process (zero FFI hop). */");
        writeln!(out, "  {sig} {{");
        let args = match (model.module.surface_scoped, has_events) {
            (true, true) => "events, host, surface",
            (true, false) => "null, host, surface",
            (false, true) => "events, host",
            (false, false) => "null, host",
        };
        writeln!(out, "    return new {client}({args});");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "fromHost",
            GeneratedApiKind::Method,
            sig,
            Some("Calls a same-language host directly in process with zero FFI hop."),
        );
    }

    if model.is_rust_impl {
        imports.ty("DirectWasmHost");
        let sig = format!(
            "static fromWasm(wasm: {pascal}DirectWasmExports, host: DirectWasmHost): {client}"
        );
        writeln!(out, "  /** Calls Rust `wasm32` exports directly over `DirectWasmHost` (zero-copy). */");
        writeln!(out, "  {sig} {{");
        writeln!(out, "    return new {client}(null, new _Nv{pascal}WasmBackend(wasm, host));");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "fromWasm",
            GeneratedApiKind::Method,
            sig,
            Some("Calls compiled Rust wasm32 exports over DirectWasmHost."),
        );
    }

    let transport_sig = format!("static fromTransport(transport: NvServiceTransport): {client}");
    writeln!(out, "  /** Routes calls through `transport` (e.g. runtime router or test fixture). */");
    writeln!(out, "  {transport_sig} {{");
    let t_args = match (model.has_in_process_host, model.is_rust_impl, model.module.surface_scoped) {
        (true, false, true) => "transport, null, 0n",
        (true, false, false) => "transport, null",
        (false, true, _) => "transport, null",
        _ => "transport",
    };
    writeln!(out, "    return new {client}({t_args});");
    writeln!(out, "  }}");
    writeln!(out);
    api.push_member(
        client,
        "fromTransport",
        GeneratedApiKind::Method,
        transport_sig,
        Some("Routes calls through an NvServiceTransport."),
    );

    if model.is_rust_impl {
        let sig = "dispose(): void".to_owned();
        writeln!(out, "  {sig} {{");
        writeln!(out, "    this._wasm?.dispose();");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(client, "dispose", GeneratedApiKind::Method, sig, None);
    }

    for cm in &model.methods {
        emit_ts_client_method(out, imports, api, model, cm, spec);
    }

    if let Some(ref b) = model.batch {
        if model.is_rust_impl {
            let b_name = format!("{pascal}Batch");
            let sig = format!("submitBatch(batch: {b_name}): _nv.BatchReplyTable");
            writeln!(out, "  {sig} {{");
            writeln!(out, "    if (!this._wasm) throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'submitBatch requires WASM backend');");
            writeln!(out, "    return this._wasm.submitBatch(batch);");
            writeln!(out, "  }}");
            writeln!(out);
            api.push_member(client, "submitBatch", GeneratedApiKind::Method, sig, None);
        }
        let _ = b;
    }

    for ev in &model.events {
        emit_ts_client_event(out, imports, api, model, ev, spec);
    }

    writeln!(out, "}}");
    writeln!(out);
}

fn emit_ts_client_method(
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

    write_block_doc(out, "  ", cm.spec.doc.as_deref());
    writeln!(out, "  {async_kw}{sig} {{");
    api.push_member(
        client,
        mname,
        GeneratedApiKind::Method,
        format!("{async_kw}{sig}"),
        cm.spec.doc.as_deref(),
    );

    // 1. In-process host branch (zero FFI hop)
    if model.has_in_process_host {
        writeln!(out, "    if (this._host) {{");
        let mut args: Vec<String> = model
            .module
            .surface_scoped
            .then(|| "this._surface".to_owned())
            .into_iter()
            .collect();
        args.extend(cm.spec.params.iter().map(|p| ts_param_ident(&p.name)));
        if cm.is_async {
            writeln!(out, "      const _sig = nvCallOptions?.signal;");
            writeln!(out, "      if (_sig?.aborted) throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');");
            writeln!(out, "      const _reqId = this._nextReqId++;");
            args.push("_reqId".to_owned());
            writeln!(out, "      const _onAbort = () => this._host?.cancel?.(_reqId);");
            writeln!(out, "      _sig?.addEventListener('abort', _onAbort, {{ once: true }});");
            writeln!(out, "      try {{");
            writeln!(out, "        return await this._host.{mname}({});", args.join(", "));
            writeln!(out, "      }} catch (_e) {{");
            writeln!(out, "        if (_e instanceof _nv.DirectError) throw _e;");
            writeln!(out, "        const _code = typeof (_e as {{ code?: unknown }})?.code === 'number' ? (_e as {{ code: number }}).code : _nv.ModStatus.InternalError;");
            writeln!(out, "        throw new _nv.DirectError(_code, _e instanceof Error ? _e.message : String(_e));");
            writeln!(out, "      }} finally {{");
            writeln!(out, "        _sig?.removeEventListener('abort', _onAbort);");
            writeln!(out, "      }}");
        } else {
            writeln!(out, "      try {{");
            if cm.is_void_ok {
                writeln!(out, "        this._host.{mname}({});", args.join(", "));
                writeln!(out, "        return;");
            } else {
                writeln!(out, "        return this._host.{mname}({});", args.join(", "));
            }
            writeln!(out, "      }} catch (_e) {{");
            writeln!(out, "        if (_e instanceof _nv.DirectError) throw _e;");
            writeln!(out, "        const _code = typeof (_e as {{ code?: unknown }})?.code === 'number' ? (_e as {{ code: number }}).code : _nv.ModStatus.InternalError;");
            writeln!(out, "        throw new _nv.DirectError(_code, _e instanceof Error ? _e.message : String(_e));");
            writeln!(out, "      }}");
        }
        writeln!(out, "    }}");
    }

    // 2. Direct WASM exports branch (`impl = "rust"`)
    if model.is_rust_impl {
        writeln!(out, "    if (this._wasm) {{");
        let mut args: Vec<String> = cm.spec.params.iter().map(|p| ts_param_ident(&p.name)).collect();
        if cm.is_async {
            args.push("nvCallOptions".to_owned());
            writeln!(out, "      return await this._wasm.{mname}({});", args.join(", "));
        } else if cm.is_void_ok {
            writeln!(out, "      this._wasm.{mname}({});", args.join(", "));
            writeln!(out, "      return;");
        } else {
            writeln!(out, "      return this._wasm.{mname}({});", args.join(", "));
        }
        writeln!(out, "    }}");
    }

    // 3. Transport branch
    writeln!(out, "    const _t = this._transport;");
    writeln!(out, "    if (!_t) throw new _nv.DirectError(_nv.ModStatus.NullHandle, '{client} has no transport');");
    emit_ts_req_encode(out, imports, "    ", cm, spec);
    if cm.is_async {
        writeln!(
            out,
            "    const _reply = await _t.invokeAsync({client}.SERVICE_ID, {pascal}Methods.{mname}, _req, nvCallOptions);"
        );
    } else {
        writeln!(
            out,
            "    const _reply = _t.invokeSync({client}.SERVICE_ID, {pascal}Methods.{mname}, _req);"
        );
    }
    emit_ts_reply_decode(out, imports, "    ", cm, spec);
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
            writeln!(out, "{ind}const _req = new Uint8Array(0);");
        }
        WirePayloadShape::RawStr => {
            let pn = ts_param_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}const _req = _nv.encodeUtf8Strict({pn});");
        }
        WirePayloadShape::RawBytes => {
            let pn = ts_param_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}const _req = {pn};");
        }
        WirePayloadShape::OptRawStr => {
            let pn = ts_param_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}let _req: Uint8Array;");
            writeln!(out, "{ind}if ({pn} === null || {pn} === void 0) {{ _req = new Uint8Array([0]); }} else {{ const _b = _nv.encodeUtf8Strict({pn}); _req = new Uint8Array(1 + _b.length); _req[0] = 1; _req.set(_b, 1); }}");
        }
        WirePayloadShape::OptRawBytes => {
            let pn = ts_param_ident(&cm.spec.params[0].name);
            writeln!(out, "{ind}let _req: Uint8Array;");
            writeln!(out, "{ind}if ({pn} === null || {pn} === void 0) {{ _req = new Uint8Array([0]); }} else {{ _req = new Uint8Array(1 + {pn}.length); _req[0] = 1; _req.set({pn}, 1); }}");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "{ind}const _w = new _nv.WireWriter();");
            for p in &cm.spec.params {
                let pn = ts_param_ident(&p.name);
                emit_ts_wire_write(out, ind, "_w", &pn, &p.ty, spec);
            }
            writeln!(out, "{ind}const _req = _w.toBytes();");
        }
    }
}

fn emit_ts_reply_decode(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    ind: &str,
    cm: &DirectClientMethod<'_>,
    spec: &HybridFileSpec,
) {
    match &cm.reply_wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "{ind}void _reply;");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "{ind}return _nv.decodeUtf8Strict(_reply);");
        }
        WirePayloadShape::RawBytes => {
            writeln!(out, "{ind}return _reply;");
        }
        WirePayloadShape::OptRawStr => {
            writeln!(out, "{ind}if (_reply.length === 0) throw new _nv.DirectError(_nv.ModStatus.Codec, 'empty Option<String> reply');");
            writeln!(out, "{ind}if (_reply[0] === 0) {{ if (_reply.length !== 1) throw new _nv.DirectError(_nv.ModStatus.Codec, 'trailing bytes'); return null; }}");
            writeln!(out, "{ind}if (_reply[0] !== 1) throw new _nv.DirectError(_nv.ModStatus.Codec, 'invalid Option tag');");
            writeln!(out, "{ind}return _nv.decodeUtf8Strict(_reply.subarray(1));");
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "{ind}if (_reply.length === 0) throw new _nv.DirectError(_nv.ModStatus.Codec, 'empty Option<Bytes> reply');");
            writeln!(out, "{ind}if (_reply[0] === 0) {{ if (_reply.length !== 1) throw new _nv.DirectError(_nv.ModStatus.Codec, 'trailing bytes'); return null; }}");
            writeln!(out, "{ind}if (_reply[0] !== 1) throw new _nv.DirectError(_nv.ModStatus.Codec, 'invalid Option tag');");
            writeln!(out, "{ind}return _reply.slice(1);");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            let ok_ty = ts_type(cm.ok_ty, imports);
            writeln!(out, "{ind}const _r = new _nv.WireReader(_reply);");
            writeln!(out, "{ind}let _val!: {ok_ty};");
            emit_ts_wire_read(out, imports, ind, "_r", "_val", cm.ok_ty, spec);
            writeln!(out, "{ind}_r.requireEnd();");
            writeln!(out, "{ind}return _val;");
        }
    }
}

fn emit_ts_client_event(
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

    write_block_doc(out, "  ", ev.spec.doc.as_deref());
    writeln!(out, "  async *{sig} {{");
    api.push_member(
        client,
        ename,
        GeneratedApiKind::Event,
        sig,
        ev.spec.doc.as_deref(),
    );
    writeln!(out, "    const _t = this._transport;");
    writeln!(out, "    if (!_t) return;");
    writeln!(out, "    for await (const _item of _t.events({client}.SERVICE_ID, signal)) {{");
    writeln!(out, "      if (_item.eventId !== {pascal}Events.{ename}) continue;");
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "      if (_item.payload.length !== 0) continue;");
            writeln!(out, "      yield {{}};");
        }
        WirePayloadShape::RawStr => {
            let f = ts_param_ident(&ev.spec.params[0].name);
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(out, "      try {{ _ev = {{ {f}: _nv.decodeUtf8Strict(_item.payload) }}; }} catch {{ continue; }}");
            writeln!(out, "      yield _ev;");
        }
        WirePayloadShape::RawBytes => {
            let f = ts_param_ident(&ev.spec.params[0].name);
            writeln!(out, "      yield {{ {f}: _item.payload }};");
        }
        WirePayloadShape::OptRawStr => {
            let f = ts_param_ident(&ev.spec.params[0].name);
            writeln!(out, "      if (_item.payload.length === 1 && _item.payload[0] === 0) {{ yield {{ {f}: null }}; }}");
            writeln!(out, "      else if (_item.payload[0] === 1) {{ let _ev: {ev_struct}; try {{ _ev = {{ {f}: _nv.decodeUtf8Strict(_item.payload.subarray(1)) }}; }} catch {{ continue; }} yield _ev; }}");
        }
        WirePayloadShape::OptRawBytes => {
            let f = ts_param_ident(&ev.spec.params[0].name);
            writeln!(out, "      if (_item.payload.length === 1 && _item.payload[0] === 0) {{ yield {{ {f}: null }}; }}");
            writeln!(out, "      else if (_item.payload[0] === 1) {{ yield {{ {f}: _item.payload.slice(1) }}; }}");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(out, "      try {{");
            writeln!(out, "        const _r = new _nv.WireReader(_item.payload);");
            for (idx, p) in ev.spec.params.iter().enumerate() {
                let ty = ts_type(&p.ty, imports);
                writeln!(out, "        let _ef{idx}!: {ty};");
                emit_ts_wire_read(out, imports, "        ", "_r", &format!("_ef{idx}"), &p.ty, spec);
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
