//! TypeScript side of `impl = "host"` web bindings (ADR-018): the `<Pascal>Provider` interface a
//! browser JS host module implements, its `Hybrid<Pascal>Events` sink, and the
//! `Create<Pascal>Host` factory type the generated Rust `export_<snake>_web_host!` glue calls.

use crate::naming::{to_camel_case, to_pascal_case};
use crate::schema::hybrid::{HybridMethodSpec, HybridModuleSpec, HybridType};
use crate::writer::CodeWriter;

use super::super::TsImports;
use super::super::bin_emitter::{ts_param_ident, ts_param_type, ts_type};

/// Parameter name for the optional trailing `DirectCallOptions` argument on async TS methods.
pub(crate) fn ts_async_options_param(m: &HybridMethodSpec) -> &'static str {
    if m.params.iter().any(|p| ts_param_ident(&p.name) == "options") {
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
        .map(|p| format!("{}: {}", ts_param_ident(&p.name), ts_param_type(&p.ty, imports)))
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
    writeln!(out, "/** Browser provider of `{pascal}`: implemented by `web/js/host.js`, called by the generated Rust glue. */");
    writeln!(out, "export interface {pascal}Provider {{");
    for method in &m.methods {
        let mut params: Vec<String> = m.surface_scoped.then(|| "surface: bigint".to_owned()).into_iter().collect();
        params.extend(method.params.iter().map(|p| format!("{}: {}", ts_param_ident(&p.name), ts_type(&p.ty, imports))));
        let ok = ts_ok_type(method, imports);
        let ret = if method.is_async {
            params.push("requestId: number".to_owned());
            format!("{ok} | Promise<{ok}>")
        } else {
            ok
        };
        writeln!(out, "  {}({}): {ret};", to_camel_case(&method.name), params.join(", "));
    }
    if m.methods.iter().any(|mt| mt.is_async) {
        writeln!(out, "  cancel?(requestId: number): void;");
    }
    writeln!(out, "  /** Called when `Web<Cap>Host::install` replaces this host. */");
    writeln!(out, "  dispose?(): void;");
    if m.surface_scoped {
        writeln!(out, "  onSurfaceTeardown?(surface: bigint): void;");
    }
    writeln!(out, "}}");
    writeln!(out);
    let events_ty = if m.events.is_empty() {
        "undefined".to_owned()
    } else {
        writeln!(out, "/** Events a `{pascal}Provider` emits; each returns the delivery `ModStatus`. */");
        writeln!(out, "export interface Hybrid{pascal}Events {{");
        for ev in &m.events {
            let mut params: Vec<String> = m.surface_scoped.then(|| "surface: bigint".to_owned()).into_iter().collect();
            params.extend(ev.params.iter().map(|p| format!("{}: {}", ts_param_ident(&p.name), ts_type(&p.ty, imports))));
            writeln!(out, "  {}({}): number;", to_camel_case(&ev.name), params.join(", "));
        }
        writeln!(out, "}}");
        writeln!(out);
        format!("Hybrid{pascal}Events")
    };
    writeln!(out, "/** The `create{pascal}Host` export of a `{pascal}` web host module. */");
    let config = m.web_config.as_ref().map_or_else(String::new, |c| format!(", config: {c}"));
    writeln!(
        out,
        "export type Create{pascal}Host = (events: {events_ty}, rt: _nv.HybridHostRuntime{config}) => {pascal}Provider;"
    );
    writeln!(out);
}
