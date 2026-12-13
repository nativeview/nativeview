//! Live ephemeral field-override and reset handlers extracted from [`super::agent`].

use nativeview_abi::NodeId;
use nativeview_store::inspect::{find_table_slot_by_name, OverrideLedger, OverrideValue};

use super::agent::{DevToolsEffects, DevToolsStore};
use super::types::{DevToolsResponse, WireValue};

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_field_override<S: DevToolsStore + ?Sized>(
    ledger: &mut OverrideLedger,
    store_host: &mut S,
    raw_id: u32,
    table_name: &str,
    field_name: &str,
    wire_value: &WireValue,
    raw_text: Option<&str>,
    effects: &mut DevToolsEffects,
) -> DevToolsResponse {
    let Some(id) = NodeId::from_raw(raw_id) else {
        return DevToolsResponse::Error {
            code: 400,
            message: "invalid node id 0".to_owned(),
        };
    };
    if !store_host.store().is_live(id) {
        return DevToolsResponse::Error {
            code: 404,
            message: format!("node {raw_id} is not live"),
        };
    }
    // Ensure all core tables are registered before name lookup so field overrides work on
    // core tables not yet touched by direct in-process `ReactiveSurface` sessions.
    nativeview_tables::tables::register_core_tables();
    let Some(slot) = find_table_slot_by_name(table_name) else {
        return DevToolsResponse::Error {
            code: 404,
            message: format!("unknown table `{table_name}`"),
        };
    };
    let tdesc = nativeview_store::desc(slot);
    let Some(field_desc) = tdesc.fields.iter().find(|f| f.name == field_name) else {
        return DevToolsResponse::Error {
            code: 404,
            message: format!("table `{table_name}` has no field `{field_name}`"),
        };
    };

    let override_val = if let Some(text) = raw_text {
        match OverrideValue::parse_for_field(field_desc, text) {
            Ok(v) => v,
            Err(err) => {
                return DevToolsResponse::Error {
                    code: 400,
                    message: err.to_string(),
                };
            }
        }
    } else {
        match wire_value.to_override_value() {
            Some(v) => v,
            None => {
                return DevToolsResponse::Error {
                    code: 400,
                    message: format!("unsupported override value for `{table_name}.{field_name}`"),
                };
            }
        }
    };

    let mut apply_result = Ok(());
    let commit_res = store_host.edit(&mut |tx| {
        apply_result = ledger.apply(tx, id, slot, field_name, &override_val);
    });
    if let Err(err) = apply_result {
        return DevToolsResponse::Error {
            code: 400,
            message: err.to_string(),
        };
    }
    if let Err(err) = commit_res {
        return DevToolsResponse::Error {
            code: 500,
            message: format!("failed to commit override: {err}"),
        };
    }
    effects.mutated_store = true;
    DevToolsResponse::Ack {
        ok: true,
        message: format!("set #{raw_id} {table_name}.{field_name}"),
    }
}

pub(super) fn reset_overrides<S: DevToolsStore + ?Sized>(
    ledger: &mut OverrideLedger,
    store_host: &mut S,
    node_id: Option<u32>,
    effects: &mut DevToolsEffects,
) -> DevToolsResponse {
    let mut restored = 0usize;
    let commit_res = store_host.edit(&mut |tx| {
        if let Some(raw) = node_id {
            if let Some(id) = NodeId::from_raw(raw)
                && ledger.reset_node(tx, id)
            {
                restored = 1;
            }
        } else {
            restored = ledger.reset_all(tx);
        }
    });
    if let Err(err) = commit_res {
        return DevToolsResponse::Error {
            code: 500,
            message: format!("failed to reset overrides: {err}"),
        };
    }
    effects.mutated_store = restored > 0;
    DevToolsResponse::Ack {
        ok: true,
        message: format!("restored {restored} overridden row(s)"),
    }
}
