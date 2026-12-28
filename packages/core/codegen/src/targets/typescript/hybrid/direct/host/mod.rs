//! TypeScript side of `impl = "host"` web bindings (ADR-018): the `<Pascal>Provider` interface a
//! browser JS host module implements, its `Hybrid<Pascal>Events` sink, and the
//! `Create<Pascal>Host` factory type the generated Rust `export_<snake>_web_host!` glue calls.

mod wire_cap;

use crate::naming::{to_camel_case, to_pascal_case};
use crate::schema::api::{GeneratedApi, GeneratedApiKind, write_sdk_block_doc};
use crate::schema::hybrid::{
    HybridEventSpec, HybridFileSpec, HybridMethodSpec, HybridModuleSpec, HybridType,
};
use crate::targets::direct_model::{DirectClientEvent, DirectClientModel, WirePayloadShape};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::{ts_param_ident, ts_param_type, ts_type};
use super::codec::emit_ts_wire_write;
use wire_cap::{collect_cyclic_types, emit_ts_recursive_size_helper, ts_event_wire_cap_expr};

/// Parameter type on `<Pascal>Provider` interfaces: uses `ReadonlyArray<T>` for slice/vec
/// parameters so callers can pass readonly arrays without copying while TypeScript method
/// bivariance still accepts existing `T[]` provider implementations.
fn ts_provider_param_type(ty: &HybridType, imports: &mut TsImports) -> String {
    match ty {
        HybridType::Vec(inner) | HybridType::FixedArray { elem: inner, .. } => {
            format!("ReadonlyArray<{}>", ts_provider_param_type(inner, imports))
        }
        HybridType::Optional(inner) => format!("{} | null", ts_provider_param_type(inner, imports)),
        HybridType::Box(inner) => ts_provider_param_type(inner, imports),
        other => ts_type(other, imports),
    }
}

/// Parameter name for the optional trailing `DirectCallOptions` argument on async TS methods.
pub(crate) fn ts_async_options_param(m: &HybridMethodSpec) -> &'static str {
    if m.params
        .iter()
        .any(|p| ts_param_ident(&p.name) == "options")
    {
        "callOptions"
    } else {
        "options"
    }
}

/// `name(params): Ok` (`Promise<Ok>` for async methods when `async_promise`).
pub(crate) fn ts_direct_method_sig(
    m: &HybridMethodSpec,
    imports: &mut TsImports,
    async_promise: bool,
) -> String {
    let mname = to_camel_case(&m.name);
    let params: Vec<String> = m
        .params
        .iter()
        .map(|p| {
            format!(
                "{}: {}",
                ts_param_ident(&p.name),
                ts_param_type(&p.ty, imports)
            )
        })
        .collect();
    let ok_ty = ts_ok_type(m, imports);
    let mut params = params;
    let ret = if m.is_async && async_promise {
        let opt = ts_async_options_param(m);
        params.push(format!("{opt}?: _nv.DirectCallOptions"));
        format!("Promise<{ok_ty}>")
    } else {
        ok_ty
    };
    format!("{mname}({}): {ret}", params.join(", "))
}

fn ts_ok_type(m: &HybridMethodSpec, imports: &mut TsImports) -> String {
    match &m.return_type {
        HybridType::Result { ok, .. } => ts_type(ok, imports),
        other => ts_type(other, imports),
    }
}

/// Emits `<Pascal>Provider`, `Hybrid<Pascal>Events`, and `Create<Pascal>Host`. Methods throw an
/// object whose numeric `code` is a negative `ModStatus` to fail; async methods receive the
/// request id `cancel(requestId)` names and may return a value or a promise.
pub(crate) fn emit_ts_web_host_interface(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
) {
    let pascal = to_pascal_case(&m.name);
    writeln!(
        out,
        "/** Browser provider of `{pascal}`: implemented by `web/js/host.js`, called by the generated Rust glue. */"
    );
    writeln!(out, "export interface {pascal}Provider {{");
    for method in &m.methods {
        let mut params: Vec<String> = m
            .surface_scoped
            .then(|| "surface: bigint".to_owned())
            .into_iter()
            .collect();
        params.extend(method.params.iter().map(|p| {
            format!(
                "{}: {}",
                ts_param_ident(&p.name),
                ts_provider_param_type(&p.ty, imports)
            )
        }));
        let ok = ts_ok_type(method, imports);
        let ret = if method.is_async {
            params.push("requestId: number".to_owned());
            format!("{ok} | Promise<{ok}>")
        } else {
            ok
        };
        writeln!(
            out,
            "  {}({}): {ret};",
            to_camel_case(&method.name),
            params.join(", ")
        );
    }
    if m.methods.iter().any(|mt| mt.is_async) {
        writeln!(out, "  cancel?(requestId: number): void;");
    }
    writeln!(
        out,
        "  /** Called when `Web<Cap>Host::install` replaces this host. */"
    );
    writeln!(out, "  dispose?(): void;");
    if m.surface_scoped {
        writeln!(out, "  onSurfaceTeardown?(surface: bigint): void;");
    }
    writeln!(out, "}}");
    writeln!(out);
    let events_ty = if m.events.is_empty() {
        "undefined".to_owned()
    } else {
        writeln!(
            out,
            "/** Events a `{pascal}Provider` emits; each returns the delivery `ModStatus`. */"
        );
        writeln!(out, "export interface Hybrid{pascal}Events {{");
        for ev in &m.events {
            let mut params: Vec<String> = m
                .surface_scoped
                .then(|| "surface: bigint".to_owned())
                .into_iter()
                .collect();
            params.extend(
                ev.params
                    .iter()
                    .map(|p| format!("{}: {}", ts_param_ident(&p.name), ts_type(&p.ty, imports))),
            );
            writeln!(
                out,
                "  {}({}): number;",
                to_camel_case(&ev.name),
                params.join(", ")
            );
        }
        writeln!(out, "}}");
        writeln!(out);
        format!("Hybrid{pascal}Events")
    };
    writeln!(
        out,
        "/** The `create{pascal}Host` export of a `{pascal}` web host module. */"
    );
    let config = m
        .web_config
        .as_ref()
        .map_or_else(String::new, |c| format!(", config: {c}"));
    writeln!(
        out,
        "export type Create{pascal}Host = (events: {events_ty}, rt: _nv.HybridHostRuntime{config}) => {pascal}Provider;"
    );
    writeln!(out);
}

/// Emits typed event interfaces (`<Pascal><Event>Event`) and single-source wire payload encoders
/// (`encode<Pascal><Event>EventPayload`) for a direct module.
pub(crate) fn emit_ts_module_events(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    model: &DirectClientModel<'_>,
    spec: &HybridFileSpec,
) {
    for ev in &model.events {
        emit_ts_module_event(out, imports, api, ev, spec);
    }
}

fn emit_ts_module_event(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    ev: &DirectClientEvent<'_>,
    spec: &HybridFileSpec,
) {
    let ev_name = &ev.event_struct_name;
    let spec_ev: &HybridEventSpec = ev.spec;
    write_sdk_block_doc(out, "", spec_ev.doc.as_deref(), "typescript");
    writeln!(out, "export interface {ev_name} {{");
    api.push(
        ev_name,
        GeneratedApiKind::Struct,
        format!("export interface {ev_name}"),
        spec_ev.doc.as_deref(),
    );
    for p in &spec_ev.params {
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

    let enc_fn = format!("encode{ev_name}Payload");
    let param_name = if matches!(ev.wire_shape, WirePayloadShape::Empty) {
        "_ev"
    } else {
        "ev"
    };
    let sig = format!("export function {enc_fn}({param_name}: {ev_name}): Uint8Array");
    writeln!(
        out,
        "/** Encodes `{ev_name}` into its canonical direct wire payload. */"
    );
    writeln!(out, "{sig} {{");
    api.push(&enc_fn, GeneratedApiKind::Method, sig, None);
    match &ev.wire_shape {
        WirePayloadShape::Empty => {
            writeln!(out, "  return _nv.EMPTY_BYTES;");
        }
        WirePayloadShape::RawStr => {
            let field = ts_param_ident(&spec_ev.params[0].name);
            writeln!(out, "  return _nv.encodeUtf8Strict(ev.{field});");
        }
        WirePayloadShape::RawBytes => {
            let field = ts_param_ident(&spec_ev.params[0].name);
            writeln!(out, "  return _nv.toWireBytes(ev.{field});");
        }
        WirePayloadShape::OptRawStr => {
            let field = ts_param_ident(&spec_ev.params[0].name);
            writeln!(out, "  return _nv.encodeOptRawStr(ev.{field});");
        }
        WirePayloadShape::OptRawBytes => {
            let field = ts_param_ident(&spec_ev.params[0].name);
            writeln!(out, "  return _nv.encodeOptRawBytes(ev.{field});");
        }
        WirePayloadShape::FixedScalar(_)
        | WirePayloadShape::FixedStruct { .. }
        | WirePayloadShape::Positional => {
            let cyclic = collect_cyclic_types(&spec_ev.params, spec);
            for type_name in &cyclic {
                emit_ts_recursive_size_helper(out, "  ", type_name, spec, &cyclic);
            }
            if let Some(cap) = ts_event_wire_cap_expr(&spec_ev.params, spec, &cyclic) {
                writeln!(out, "  const _w = new _nv.WireWriter({cap});");
            } else {
                writeln!(out, "  const _w = new _nv.WireWriter();");
            }
            for p in &spec_ev.params {
                let field = ts_param_ident(&p.name);
                emit_ts_wire_write(out, "  ", "_w", &format!("ev.{field}"), &p.ty, spec);
            }
            writeln!(out, "  return _w.asView();");
        }
    }
    writeln!(out, "}}");
    writeln!(out);
}
