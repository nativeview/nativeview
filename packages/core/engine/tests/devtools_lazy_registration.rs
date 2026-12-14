//! Regression test verifying DevTools `SetFieldOverride` lazily registers untouched core tables
//! in direct in-process sessions (runs in its own fresh OS process with zero prior
//! `register_core_tables()` calls).

use nativeview_engine::devtools::{
    DevToolsAgent, DevToolsContext, DevToolsRequest, DevToolsResponse, DevToolsStore, WireValue,
};
use nativeview_engine::Viewport;
use nativeview_store::inspect::find_table_slot_by_name;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::Visual;

struct DirectStore {
    store: NodeStore,
    changes: ChangeSet,
}

impl DevToolsStore for DirectStore {
    fn store(&self) -> &NodeStore {
        &self.store
    }

    fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
        let mut tx = self.store.tx();
        f(&mut tx);
        tx.commit_into(&mut self.changes);
        Ok(())
    }
}

#[test]
fn devtools_set_field_override_registers_untouched_core_tables() {
    assert!(
        find_table_slot_by_name(Visual::DESC.name).is_none(),
        "Visual must be unregistered before apply_field_override"
    );

    let mut host = DirectStore {
        store: NodeStore::new(),
        changes: ChangeSet::default(),
    };
    let node = {
        let mut tx = host.store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut host.changes);
        n
    };

    let mut agent = DevToolsAgent::new();
    let ctx = DevToolsContext::noop(Viewport::default());
    let req = DevToolsRequest::SetFieldOverride {
        node_id: node.raw(),
        table: Visual::DESC.name.to_owned(),
        field: "opacity".to_owned(),
        value: WireValue::F32(0.5),
        raw_text: None,
    };

    let (resp, effects) = agent.handle(&req, &mut host, &ctx);
    assert!(
        matches!(resp, DevToolsResponse::Ack { ok: true, .. }),
        "expected Ack from SetFieldOverride on fresh core table, got {resp:?}"
    );
    assert!(effects.mutated_store);
    assert!(
        find_table_slot_by_name(Visual::DESC.name).is_some(),
        "apply_field_override must register core tables"
    );
    let opacity = host
        .store
        .try_row::<Visual>(node)
        .expect("Visual row written by override")
        .opacity();
    assert!((opacity - 0.5).abs() < 1e-5, "expected opacity 0.5, got {opacity}");
}
