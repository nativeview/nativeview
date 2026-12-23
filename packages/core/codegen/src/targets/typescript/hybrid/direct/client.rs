//! Unified TypeScript `<Pascal>Client` emitter over transport (`NvServiceTransport`, in-process
//! `<Pascal>Provider`, or zero-copy WASM exports for `impl = "rust"`) + structured
//! [`GeneratedApi`] recording. Replaces and merges `<Pascal>DirectWasmClient` for every
//! `binding = "direct"` module regardless of `impl`.

use crate::naming::{to_camel_case, to_snake_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_block_doc};
use crate::schema::hybrid::{HybridEventSpec, HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientEvent, DirectClientMethod, DirectClientModel, WirePayloadShape, handle_closed_by,
    mod_schema_hash_const, mod_service_id_const, type_has_bound_handle,
};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::{ts_param_ident, ts_type};
use super::codec::{emit_ts_wire_read, emit_ts_wire_write};
use super::host::{ts_async_options_param, ts_direct_method_sig};

fn emit_ts_bind_returned_handles(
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
            writeln!(out, "{ind}this._nvBind{name}({expr});");
        }
        HybridType::Optional(inner) => {
            writeln!(out, "{ind}if ({expr} !== null) {{");
            emit_ts_bind_returned_handles(out, &format!("{ind}  "), expr, inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        HybridType::Vec(inner) => {
            writeln!(out, "{ind}for (const _nvBh of {expr}) {{");
            emit_ts_bind_returned_handles(out, &format!("{ind}  "), "_nvBh", inner, model, spec);
            writeln!(out, "{ind}}}");
        }
        _ => {}
    }
}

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
    write_sdk_block_doc(out, "", ev.doc.as_deref(), "typescript");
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
    let pascal = &model.pascal;
    let client = &model.client_name;
    let provider = &model.provider_name;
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

    write_sdk_block_doc(out, "", model.module.doc.as_deref(), "typescript");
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
        writeln!(out, "  private _host: {provider} | null;");
        if model.module.surface_scoped {
            writeln!(out, "  private _surface: bigint;");
        }
        if model.methods.iter().any(|m| m.is_async) {
            // Shared by every instance: clients of one host must never reuse each other's ids.
            writeln!(out, "  private static _nextReqId = 1;");
        }
    }
    if model.is_rust_impl {
        writeln!(out, "  private _wasm: _Nv{pascal}WasmBackend | null;");
        if !model.events.is_empty() {
            writeln!(out, "  private _wasmHost: DirectWasmHost | null;");
        }
    }
    writeln!(out, "  private _transport: NvServiceTransport | null;");
    if !model.events.is_empty() {
        writeln!(out, "  private _useRegistryEvents: boolean;");
    }
    writeln!(out);

    writeln!(out, "  /** Uses the app's registered provider or default runtime transport. */");
    writeln!(out, "  constructor() {{");
    writeln!(out, "    _nv.NvServiceRegistry.ensureModuleLoaded({client}.SERVICE_ID);");
    writeln!(out, "    this._transport = _nv.NvServiceRegistry.defaultTransport();");
    if !model.events.is_empty() {
        writeln!(out, "    this._useRegistryEvents = true;");
    }
    if model.has_in_process_host {
        writeln!(
            out,
            "    this._host = _nv.NvServiceRegistry.provider<{provider}>({client}.SERVICE_ID);"
        );
        if model.module.surface_scoped {
            writeln!(out, "    this._surface = 0n;");
        }
    }
    if model.is_rust_impl {
        writeln!(out, "    this._wasm = null;");
        if !model.events.is_empty() {
            writeln!(out, "    this._wasmHost = null;");
        }
    }
    writeln!(out, "  }}");
    writeln!(out);
    api.push_member(
        client,
        "constructor",
        GeneratedApiKind::Method,
        "constructor()".to_owned(),
        Some("Uses the app's registered provider or default runtime transport."),
    );

    if model.has_in_process_host {
        let has_events = !model.events.is_empty();
        let sig = match (model.module.surface_scoped, has_events) {
            (true, true) => format!(
                "static fromProvider(provider: {provider}, surface = 0n, events: NvServiceTransport | null = null): {client}"
            ),
            (true, false) => format!("static fromProvider(provider: {provider}, surface = 0n): {client}"),
            (false, true) => format!(
                "static fromProvider(provider: {provider}, events: NvServiceTransport | null = null): {client}"
            ),
            (false, false) => format!("static fromProvider(provider: {provider}): {client}"),
        };
        writeln!(out, "  /** Uses an explicit in-process provider (tests and custom setups). */");
        writeln!(out, "  {sig} {{");
        writeln!(out, "    const _c = new {client}();");
        writeln!(out, "    _c._host = provider;");
        writeln!(out, "    _c._transport = {};", if has_events { "events" } else { "null" });
        if has_events {
            writeln!(out, "    _c._useRegistryEvents = false;");
        }
        if model.module.surface_scoped {
            writeln!(out, "    _c._surface = surface;");
        }
        writeln!(out, "    return _c;");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "fromProvider",
            GeneratedApiKind::Method,
            sig,
            Some("Uses an explicit in-process provider (tests and custom setups)."),
        );
    }

    if model.is_rust_impl {
        imports.ty("DirectWasmHost");
        let sig = format!(
            "static fromWasm(wasm: {pascal}DirectWasmExports, host: DirectWasmHost): {client}"
        );
        writeln!(out, "  /** Connects to the WebAssembly module instance. */");
        writeln!(out, "  {sig} {{");
        writeln!(out, "    const _c = new {client}();");
        writeln!(out, "    _c._transport = null;");
        writeln!(out, "    _c._wasm = new _Nv{pascal}WasmBackend(wasm, host);");
        if !model.events.is_empty() {
            writeln!(out, "    _c._wasmHost = host;");
            writeln!(out, "    _c._useRegistryEvents = false;");
        }
        writeln!(out, "    return _c;");
        writeln!(out, "  }}");
        writeln!(out);
        api.push_member(
            client,
            "fromWasm",
            GeneratedApiKind::Method,
            sig,
            Some("Connects to the WebAssembly module instance."),
        );
    }

    let transport_sig = format!("static fromTransport(transport: NvServiceTransport): {client}");
    writeln!(out, "  /** Calls through an explicit transport. */");
    writeln!(out, "  {transport_sig} {{");
    writeln!(out, "    const _c = new {client}();");
    writeln!(out, "    _c._transport = transport;");
    if !model.events.is_empty() {
        writeln!(out, "    _c._useRegistryEvents = false;");
    }
    if model.has_in_process_host {
        writeln!(out, "    _c._host = null;");
        if model.module.surface_scoped {
            writeln!(out, "    _c._surface = 0n;");
        }
    }
    if model.is_rust_impl {
        writeln!(out, "    _c._wasm = null;");
        if !model.events.is_empty() {
            writeln!(out, "    _c._wasmHost = null;");
        }
    }
    writeln!(out, "    return _c;");
    writeln!(out, "  }}");
    writeln!(out);
    api.push_member(
        client,
        "fromTransport",
        GeneratedApiKind::Method,
        transport_sig,
        Some("Calls through an explicit transport."),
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
            let (ret, kw) = if b.has_replies { ("_nv.BatchReplyTable", "return ") } else { ("void", "") };
            let sig = format!("submitBatch(batch: {b_name}): {ret}");
            writeln!(out, "  {sig} {{");
            writeln!(out, "    if (!this._wasm) throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'submitBatch requires WASM backend');");
            writeln!(out, "    {kw}this._wasm.submitBatch(batch);");
            writeln!(out, "  }}");
            writeln!(out);
            api.push_member(client, "submitBatch", GeneratedApiKind::Method, sig, None);
        }
        let _ = b;
    }

    for ev in &model.events {
        emit_ts_client_event(out, imports, api, model, ev, spec);
    }

    for alias in spec.serializable_handles() {
        let Some(close_name) = alias.close_method.as_deref() else {
            continue;
        };
        if !model.module.methods.iter().any(|mt| mt.name == close_name) {
            continue;
        }
        let hname = &alias.name;
        let close_camel = to_camel_case(close_name);
        writeln!(out, "  private _nvBind{hname}(_h: {hname}): void {{");
        writeln!(out, "    _h.bindCloser((_id: bigint) => {{");
        if model.is_rust_impl {
            writeln!(out, "      if (this._wasm) {{ this._wasm.{close_camel}(new {hname}(_id)); return; }}");
        }
        writeln!(out, "      if (this._transport) {{");
        writeln!(out, "        const _w = new _nv.WireWriter(); _w.putU64(_id);");
        writeln!(out, "        this._transport.invokeSync({client}.SERVICE_ID, {pascal}Methods.{close_camel}, _w.asView());");
        writeln!(out, "      }}");
        writeln!(out, "    }});");
        writeln!(out, "  }}");
        writeln!(out);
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
        cm.spec.params.first().map(|p| (ts_param_ident(&p.name), alias.name.clone()))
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
                _ => pn,
            }
        }));
        if cm.is_async {
            writeln!(out, "      const _sig = {opt}?.signal;");
            writeln!(out, "      if (_sig?.aborted) throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');");
            writeln!(out, "      const _reqId = {client}._nextReqId++;");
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
                writeln!(out, "      const _res = await this._wasm.{mname}({});", args.join(", "));
                emit_ts_bind_returned_handles(out, "      ", "_res", cm.ok_ty, model, spec);
                writeln!(out, "      return _res;");
            } else {
                writeln!(out, "      return await this._wasm.{mname}({});", args.join(", "));
            }
        } else if cm.is_void_ok {
            writeln!(out, "      this._wasm.{mname}({});", args.join(", "));
            writeln!(out, "      return;");
        } else if has_bound_ret {
            writeln!(out, "      const _res = this._wasm.{mname}({});", args.join(", "));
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
        writeln!(out, "    const _w = new _nv.WireWriter(); _w.putU64(_nvTakenId);");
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
    write_sdk_block_doc(out, "  ", ev.spec.doc.as_deref(), "typescript");
    writeln!(out, "  async *{sig} {{");
    api.push_member(client, ename, GeneratedApiKind::Event, sig, ev.spec.doc.as_deref());
    let kebab = to_snake_case(&model.module.name).replace('_', "-");
    if model.is_rust_impl {
        writeln!(out, "    const _t = this._transport ?? this._wasmHost ?? (this._useRegistryEvents ? _nv.NvServiceRegistry.eventTransport({client}.SERVICE_ID) : null);");
    } else {
        writeln!(out, "    const _t = this._transport ?? (this._useRegistryEvents ? _nv.NvServiceRegistry.eventTransport({client}.SERVICE_ID) : null);");
    }
    writeln!(out, "    if (!_t) {{");
    if model.has_in_process_host {
        writeln!(out, "      const _msg = this._host ? '{pascal} events are not available: no event source or Native View runtime attached.' : '{pascal} is not available: import @nativeview/{kebab} or attach a Native View runtime.';");
    } else {
        writeln!(out, "      const _msg = '{pascal} is not available: import @nativeview/{kebab} or attach a Native View runtime.';");
    }
    writeln!(out, "      throw new _nv.DirectError(_nv.ModStatus.Unsupported, _msg);");
    writeln!(out, "    }}");
    writeln!(out, "    for await (const _item of _t.events({client}.SERVICE_ID, signal)) {{");
    writeln!(out, "      if (_item.eventId !== {pascal}Events.{ename}) continue;");
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "      if (_item.payload.length !== 0) continue;");
            writeln!(out, "      yield {{}};");
        }
        WirePayloadShape::RawStr => {
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(out, "      try {{ _ev = {{ {}: _nv.decodeRawStr(_item.payload) }}; }} catch {{ continue; }}", ts_param_ident(&ev.spec.params[0].name));
            writeln!(out, "      yield _ev;");
        }
        WirePayloadShape::RawBytes => writeln!(out, "      yield {{ {}: _item.payload }};", ts_param_ident(&ev.spec.params[0].name)),
        WirePayloadShape::OptRawStr => {
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(out, "      try {{ _ev = {{ {}: _nv.decodeOptRawStr(_item.payload) }}; }} catch {{ continue; }}", ts_param_ident(&ev.spec.params[0].name));
            writeln!(out, "      yield _ev;");
        }
        WirePayloadShape::OptRawBytes => {
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(out, "      try {{ _ev = {{ {}: _nv.decodeOptRawBytes(_item.payload) }}; }} catch {{ continue; }}", ts_param_ident(&ev.spec.params[0].name));
            writeln!(out, "      yield _ev;");
        }
        WirePayloadShape::FixedScalar(_) | WirePayloadShape::FixedStruct { .. } | WirePayloadShape::Positional => {
            writeln!(out, "      let _ev: {ev_struct};");
            writeln!(out, "      try {{");
            writeln!(out, "        const _r = new _nv.WireReader(_item.payload);");
            for (idx, p) in ev.spec.params.iter().enumerate() {
                writeln!(out, "        let _ef{idx}!: {};", ts_type(&p.ty, imports));
                emit_ts_wire_read(out, imports, "        ", "_r", &format!("_ef{idx}"), &p.ty, spec);
            }
            writeln!(out, "        _r.requireEnd();");
            let fields: Vec<String> = ev.spec.params.iter().enumerate().map(|(idx, p)| format!("{}: _ef{idx}", ts_param_ident(&p.name))).collect();
            writeln!(out, "        _ev = {{ {} }};", fields.join(", "));
            writeln!(out, "      }} catch {{ continue; }}");
            writeln!(out, "      yield _ev;");
        }
    }
    writeln!(out, "    }}");
    writeln!(out, "  }}");
    writeln!(out);
}
