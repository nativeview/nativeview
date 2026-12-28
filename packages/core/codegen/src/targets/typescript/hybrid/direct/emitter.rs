//! TypeScript / WASM Direct-First Hybrid emitter (`<stem>_hybrid.generated.ts` additions):
//! - Erasable TS (`as const`, explicit class fields, 53-bit-safe `Key64`)
//! - `impl = "rust"`: `Hybrid<Pascal>Spec`, `<Pascal>DirectWasmExports`, internal `_Nv<Pascal>WasmBackend`
//!   backing `<Pascal>Client.fromWasm(...)` over `DirectWasmHost` ([`super::wasm_client`])
//! - `impl = "host"`: the `<Pascal>Provider` / `Hybrid<Pascal>Events` / `Create<Pascal>Host`
//!   types of the web host binding ([`super::host`], ADR-018)

use crate::naming::to_pascal_case;
use crate::schema::api::{GeneratedApi, GeneratedApiKind};
use crate::schema::hybrid::{HybridFileSpec, HybridImpl, HybridModuleSpec};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    DirectClientModel, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::super::{TsImports, format_key64};
use super::batch::emit_ts_batch_builder;
use super::client::emit_ts_unified_client;
use super::host::{emit_ts_module_events, emit_ts_web_host_interface};

pub(crate) fn emit_ts_direct_module(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    api: &mut GeneratedApi,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    writeln!(
        out,
        "export const {svc_const} = 0x{:08X} as const;",
        m.interface_id()
    );
    writeln!(
        out,
        "export const {hash_const} = {};",
        format_key64(m.schema_hash(spec))
    );
    writeln!(out);

    match m.implementation {
        HybridImpl::Rust => {
            if let Some(ref b) = DirectBatchSpec::from_module(m, spec) {
                emit_ts_batch_builder(out, imports, b, spec);
            }
            super::wasm_client::emit_ts_direct_wasm_client(out, imports, m, &pascal, spec);
        }
        HybridImpl::Host => {
            emit_ts_web_host_interface(out, imports, m);
            api.push(
                format!("{pascal}Provider"),
                GeneratedApiKind::HostProtocol,
                format!("export interface {pascal}Provider"),
                m.doc.as_deref(),
            );
        }
    }

    if let Some(model) = DirectClientModel::from_module(m, spec) {
        emit_ts_module_events(out, imports, api, &model, spec);
        emit_ts_unified_client(out, imports, api, &model, spec);
    }
}
