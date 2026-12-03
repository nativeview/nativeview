//! TypeScript Direct-First host wire dispatchers (`create<Pascal>HostWireDispatcher`),
//! `<Pascal>WireClient`, and typed `#[event]` codecs + `DirectEventBus` publishers.

use crate::naming::{to_camel_case, to_pascal_case};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    classify_wire_params, classify_wire_single, mod_event_id_const, mod_method_id_const,
    mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::{ts_param_ident, ts_type};
use super::batch::{
    emit_ts_host_batch_interface_members, emit_ts_host_wire_batch_case,
    emit_ts_wire_client_submit_batch,
};
use super::codec::{
    emit_ts_decode_params, emit_ts_decode_single_shape, emit_ts_encode_shape,
};

pub(crate) fn ts_direct_method_sig(
    m: &HybridMethodSpec,
    imports: &mut TsImports,
    async_promise: bool,
) -> String {
    let mname = to_camel_case(&m.name);
    let params: Vec<String> = m
        .params
        .iter()
        .map(|p| format!("{}: {}", ts_param_ident(&p.name), ts_type(&p.ty, imports)))
        .collect();
    let ok_ty = match &m.return_type {
        HybridType::Result { ok, .. } => ts_type(ok, imports),
        other => ts_type(other, imports),
    };
    let ret = if m.is_async && async_promise {
        format!("Promise<{ok_ty}>")
    } else if m.is_async {
        format!("{ok_ty} | Promise<{ok_ty}>")
    } else {
        ok_ty
    };
    format!("{mname}({}): {ret}", params.join(", "))
}

pub(crate) fn emit_ts_module_event(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    pascal: &str,
    ev: &HybridEventSpec,
    spec: &HybridFileSpec,
) {
    imports.ty("DirectEventBus");
    let ev_pascal = to_pascal_case(&ev.name);
    let ev_name = format!("{pascal}{ev_pascal}Event");
    let svc_const = mod_service_id_const(&m.name);
    let ev_const = mod_event_id_const(&m.name, &ev.name);
    let retained = if ev.retained { "true" } else { "false" };

    writeln!(out, "export interface {ev_name} {{");
    for p in &ev.params {
        writeln!(out, "  {}: {};", to_camel_case(&p.name), ts_type(&p.ty, imports));
    }
    writeln!(out, "}}");
    writeln!(out);

    let shape = classify_wire_params(&ev.params, spec);
    let param_refs: Vec<(String, &HybridType)> = ev
        .params
        .iter()
        .map(|p| (format!("value.{}", to_camel_case(&p.name)), &p.ty))
        .collect();
    let item_slices: Vec<(&str, &HybridType)> =
        param_refs.iter().map(|(s, t)| (s.as_str(), *t)).collect();
    let val_param = if ev.params.is_empty() { "_value" } else { "value" };
    writeln!(out, "export function encode{ev_name}({val_param}: {ev_name}): Uint8Array {{");
    emit_ts_encode_shape(out, "  ", "_nveOut", &shape, &item_slices, spec);
    writeln!(out, "  return _nveOut;");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "export function decode{ev_name}(bytes: Uint8Array): {ev_name} {{");
    let locals = emit_ts_decode_params(out, imports, "  ", "bytes", &ev.params, spec);
    writeln!(out, "  return {{");
    for (p, loc) in ev.params.iter().zip(&locals) {
        writeln!(out, "    {}: {loc},", to_camel_case(&p.name));
    }
    writeln!(out, "  }};");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "export function publish{pascal}{ev_pascal}(bus: DirectEventBus, value: {ev_name}): void {{"
    );
    writeln!(
        out,
        "  bus.publish({svc_const}, {ev_const}, {retained}, encode{ev_name}(value));"
    );
    writeln!(out, "}}");
    writeln!(out);
}

pub(crate) fn emit_ts_direct_host_dispatcher(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
) {
    let has_async = m.methods.iter().any(|mt| mt.is_async);
    let batch = DirectBatchSpec::from_module(m, spec);
    writeln!(out, "export interface Hybrid{pascal}Host {{");
    for method in &m.methods {
        writeln!(out, "  {};", ts_direct_method_sig(method, imports, false));
    }
    if m.surface_scoped {
        writeln!(out, "  onSurfaceTeardown?(surfaceToken: bigint): void;");
    }
    if has_async {
        writeln!(out, "  cancel?(requestId: bigint): void;");
    }
    if let Some(ref b) = batch {
        emit_ts_host_batch_interface_members(out, b);
    }
    writeln!(out, "}}");
    writeln!(out);

    writeln!(out, "export interface {pascal}HostWireDispatcher {{");
    writeln!(out, "  dispatchSync(methodId: number, request: Uint8Array): Uint8Array;");
    writeln!(out, "  dispatchAsync(methodId: number, request: Uint8Array): Promise<Uint8Array>;");
    writeln!(out, "}}");
    writeln!(out);

    writeln!(
        out,
        "export function create{pascal}HostWireDispatcher(impl: Hybrid{pascal}Host): {pascal}HostWireDispatcher {{"
    );
    let has_sync = m.methods.iter().any(|mt| !mt.is_async);
    let sync_req_name = if has_sync { "request" } else { "_request" };
    writeln!(
        out,
        "  const dispatchSync = (methodId: number, {sync_req_name}: Uint8Array): Uint8Array => {{"
    );
    writeln!(out, "    switch (methodId) {{");
    for method in m.methods.iter().filter(|mt| !mt.is_async) {
        let mconst = mod_method_id_const(&m.name, &method.name);
        let mname = to_camel_case(&method.name);
        let ok_ty = match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        };
        let reply_shape = classify_wire_single(ok_ty, spec);
        writeln!(out, "      case {mconst}: {{");
        let locals = emit_ts_decode_params(out, imports, "        ", "request", &method.params, spec);
        if matches!(ok_ty, HybridType::Void) {
            writeln!(out, "        impl.{mname}({});", locals.join(", "));
            writeln!(out, "        return new Uint8Array(0);");
        } else {
            writeln!(out, "        const _nveRes = impl.{mname}({});", locals.join(", "));
            emit_ts_encode_shape(out, "        ", "_nveReply", &reply_shape, &[("_nveRes", ok_ty)], spec);
            writeln!(out, "        return _nveReply;");
        }
        writeln!(out, "      }}");
    }
    if let Some(ref b) = batch {
        emit_ts_host_wire_batch_case(out, imports, b, spec);
    }
    writeln!(out, "      default: throw new _nve.DirectError(_nve.ModStatus.Unsupported, `unknown sync method ${{methodId}}`);");
    writeln!(out, "    }}");
    writeln!(out, "  }};");

    writeln!(out, "  const dispatchAsync = async (methodId: number, request: Uint8Array): Promise<Uint8Array> => {{");
    writeln!(out, "    switch (methodId) {{");
    for method in m.methods.iter().filter(|mt| mt.is_async) {
        let mconst = mod_method_id_const(&m.name, &method.name);
        let mname = to_camel_case(&method.name);
        let ok_ty = match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        };
        let reply_shape = classify_wire_single(ok_ty, spec);
        writeln!(out, "      case {mconst}: {{");
        let locals = emit_ts_decode_params(out, imports, "        ", "request", &method.params, spec);
        if matches!(ok_ty, HybridType::Void) {
            writeln!(out, "        await impl.{mname}({});", locals.join(", "));
            writeln!(out, "        return new Uint8Array(0);");
        } else {
            writeln!(out, "        const _nveRes = await impl.{mname}({});", locals.join(", "));
            emit_ts_encode_shape(out, "        ", "_nveReply", &reply_shape, &[("_nveRes", ok_ty)], spec);
            writeln!(out, "        return _nveReply;");
        }
        writeln!(out, "      }}");
    }
    writeln!(out, "      default: return dispatchSync(methodId, request);");
    writeln!(out, "    }}");
    writeln!(out, "  }};");
    writeln!(out, "  return {{ dispatchSync, dispatchAsync }};");
    writeln!(out, "}}");
    writeln!(out);
}

pub(crate) fn emit_ts_wire_client(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    pascal: &str,
    spec: &HybridFileSpec,
) {
    imports.ty("DirectByteTransport");
    let svc_const = mod_service_id_const(&m.name);
    writeln!(out, "export class {pascal}WireClient {{");
    writeln!(out, "  private readonly transport: DirectByteTransport;");
    writeln!(out, "  constructor(transport: DirectByteTransport) {{ this.transport = transport; }}");
    for method in &m.methods {
        let mconst = mod_method_id_const(&m.name, &method.name);
        let req_shape = classify_wire_params(&method.params, spec);
        let ok_ty = match &method.return_type {
            HybridType::Result { ok, .. } => ok.as_ref(),
            other => other,
        };
        let prefix = if method.is_async { "async " } else { "" };
        writeln!(out, "  {prefix}{} {{", ts_direct_method_sig(method, imports, true));
        let param_refs: Vec<(String, &HybridType)> = method
            .params
            .iter()
            .map(|p| (ts_param_ident(&p.name), &p.ty))
            .collect();
        let item_slices: Vec<(&str, &HybridType)> =
            param_refs.iter().map(|(s, t)| (s.as_str(), *t)).collect();
        emit_ts_encode_shape(out, "    ", "_nveReq", &req_shape, &item_slices, spec);
        if method.is_async {
            writeln!(out, "    if (!this.transport.callAsync) throw new _nve.DirectError(_nve.ModStatus.Unsupported, 'transport has no callAsync');");
            writeln!(out, "    const _nveResp = await this.transport.callAsync({svc_const}, {mconst}, _nveReq);");
        } else {
            writeln!(out, "    const _nveResp = this.transport.callSync({svc_const}, {mconst}, _nveReq);");
        }
        if matches!(ok_ty, HybridType::Void) {
            emit_ts_decode_single_shape(out, imports, "    ", "_nveResp", "_nveVoid", ok_ty, spec);
        } else {
            writeln!(out, "    let _nveOut!: {};", ts_type(ok_ty, imports));
            emit_ts_decode_single_shape(out, imports, "    ", "_nveResp", "_nveOut", ok_ty, spec);
            writeln!(out, "    return _nveOut;");
        }
        writeln!(out, "  }}");
    }
    if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
        emit_ts_wire_client_submit_batch(out, imports, b);
    }
    writeln!(out, "}}");
    writeln!(out);
}
