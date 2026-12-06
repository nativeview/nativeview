//! TypeScript / WASM Direct-First Hybrid emitter (`<stem>_hybrid.generated.ts` additions):
//! - Erasable TS (`as const`, explicit class fields, 53-bit-safe `Key64`)
//! - `impl = "rust"`: `Hybrid<Pascal>Spec`, `<Pascal>DirectWasmExports`, `<Pascal>DirectWasmClient`
//!   over the per-instance `DirectWasmHost` runtime ([`super::wasm_client`])
//! - Delegates host wire dispatchers, wire clients, and event helpers to [`super::host`].

use crate::naming::to_pascal_case;
use crate::schema::hybrid::{HybridFileSpec, HybridImpl, HybridModuleSpec};
use crate::targets::batch_model::DirectBatchSpec;
use crate::targets::direct_model::{
    mod_event_id_const, mod_method_id_const, mod_schema_hash_const, mod_service_id_const,
};
use crate::writer::CodeWriter;

use super::batch::emit_ts_batch_builder;
use super::host::{emit_ts_direct_host_dispatcher, emit_ts_module_event, emit_ts_wire_client};
use super::super::{TsImports, format_key64};

pub(crate) fn emit_ts_direct_module(
    out: &mut CodeWriter,
    imports: &mut TsImports,
    m: &HybridModuleSpec,
    spec: &HybridFileSpec,
) {
    let pascal = to_pascal_case(&m.name);
    let svc_const = mod_service_id_const(&m.name);
    let hash_const = mod_schema_hash_const(&m.name);

    writeln!(out, "export const {svc_const} = 0x{:08X} as const;", m.interface_id());
    writeln!(out, "export const {hash_const} = {};", format_key64(m.schema_hash(spec)));
    for (idx, method) in m.methods.iter().enumerate() {
        writeln!(
            out,
            "export const {} = {} as const;",
            mod_method_id_const(&m.name, &method.name),
            idx + 1
        );
    }
    for (idx, ev) in m.events.iter().enumerate() {
        writeln!(
            out,
            "export const {} = {} as const;",
            mod_event_id_const(&m.name, &ev.name),
            idx + 1
        );
    }
    writeln!(out);

    for ev in &m.events {
        emit_ts_module_event(out, imports, m, &pascal, ev, spec);
    }

    let batch = DirectBatchSpec::from_module(m, spec);
    if let Some(ref b) = batch {
        emit_ts_batch_builder(out, imports, b, spec);
    }

    match m.implementation {
        HybridImpl::Rust => {
            super::wasm_client::emit_ts_direct_wasm_client(out, imports, m, &pascal, spec);
            if m.emit_wire {
                emit_ts_wire_client(out, imports, m, &pascal, spec);
            }
        }
        HybridImpl::Host => {
            emit_ts_direct_host_dispatcher(out, imports, m, &pascal, spec);
            if m.emit_wire {
                emit_ts_wire_client(out, imports, m, &pascal, spec);
            }
        }
    }
}
