//! Unified TypeScript `<Pascal>Client` emitter over transport (`NvServiceTransport`, in-process
//! `<Pascal>Provider`, or zero-copy WASM exports for `impl = "rust"`) + structured
//! [`GeneratedApi`] recording. Replaces and merges `<Pascal>DirectWasmClient` for every
//! `binding = "direct"` module regardless of `impl`.

mod methods;

use crate::naming::to_camel_case;
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_block_doc};
use crate::schema::hybrid::{HybridFileSpec, HybridType};
use crate::targets::direct_model::{
    DirectClientModel, mod_schema_hash_const, mod_service_id_const, type_has_bound_handle,
};
use crate::writer::CodeWriter;

use super::super::TsImports;
use methods::{emit_ts_client_event, emit_ts_client_method};

pub(super) fn emit_ts_bind_returned_handles(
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

    writeln!(
        out,
        "  /** Uses the app's registered provider or default runtime transport. */"
    );
    writeln!(out, "  constructor() {{");
    writeln!(
        out,
        "    _nv.NvServiceRegistry.ensureModuleLoaded({client}.SERVICE_ID);"
    );
    writeln!(
        out,
        "    this._transport = _nv.NvServiceRegistry.defaultTransport();"
    );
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
            (true, false) => {
                format!("static fromProvider(provider: {provider}, surface = 0n): {client}")
            }
            (false, true) => format!(
                "static fromProvider(provider: {provider}, events: NvServiceTransport | null = null): {client}"
            ),
            (false, false) => format!("static fromProvider(provider: {provider}): {client}"),
        };
        writeln!(
            out,
            "  /** Uses an explicit in-process provider (tests and custom setups). */"
        );
        writeln!(out, "  {sig} {{");
        writeln!(out, "    const _c = new {client}();");
        writeln!(out, "    _c._host = provider;");
        writeln!(
            out,
            "    _c._transport = {};",
            if has_events { "events" } else { "null" }
        );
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
        writeln!(
            out,
            "    _c._wasm = new _Nv{pascal}WasmBackend(wasm, host);"
        );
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
            let (ret, kw) = if b.has_replies {
                ("_nv.BatchReplyTable", "return ")
            } else {
                ("void", "")
            };
            let sig = format!("submitBatch(batch: {b_name}): {ret}");
            writeln!(out, "  {sig} {{");
            writeln!(
                out,
                "    if (!this._wasm) throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'submitBatch requires WASM backend');"
            );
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
            writeln!(
                out,
                "      if (this._wasm) {{ this._wasm.{close_camel}(new {hname}(_id)); return; }}"
            );
        }
        writeln!(out, "      if (this._transport) {{");
        writeln!(
            out,
            "        const _w = new _nv.WireWriter(); _w.putU64(_id);"
        );
        writeln!(
            out,
            "        this._transport.invokeSync({client}.SERVICE_ID, {pascal}Methods.{close_camel}, _w.asView());"
        );
        writeln!(out, "      }}");
        writeln!(out, "    }});");
        writeln!(out, "  }}");
        writeln!(out);
    }

    writeln!(out, "}}");
    writeln!(out);
}
