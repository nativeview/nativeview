//! Hardening and adversarial regression test suite covering entity store recomputation,
//! dual-payload transitions, outbox flusher 401 suppression, query GC/hydration invariants,
//! and SSE pause/resume concurrency.

#![cfg(not(target_arch = "wasm32"))]

mod committed_and_remote_clear;
mod entity;
mod entity_server_ops;
mod outbox;
mod query_realtime;

use std::collections::BTreeMap;

use nativeview_query::{Entity, EntityId, EntityRecord, EntityValue, FieldMap, FieldOp, FieldPatch};

nativeview_test_support::install_counting_allocator!();

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub done: bool,
}

impl Entity for Task {
    const TABLE: &'static str = "tasks";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }

    fn rewrite_temp_id(&mut self, tmp: &EntityId, server: &EntityId) -> bool {
        let mut changed = false;
        if self.id == tmp.as_str() {
            self.id = server.as_str().to_owned();
            changed = true;
        }
        if self.project_id == tmp.as_str() {
            self.project_id = server.as_str().to_owned();
            changed = true;
        }
        changed
    }
}

impl EntityRecord for Task {
    fn to_fields(&self) -> FieldMap {
        let mut m = BTreeMap::new();
        m.insert(
            "project_id".to_owned(),
            EntityValue::Ref(EntityId::new(self.project_id.clone())),
        );
        m.insert("title".to_owned(), EntityValue::Text(self.title.clone()));
        m.insert("done".to_owned(), EntityValue::Bool(self.done));
        m
    }

    fn from_fields(id: &EntityId, fields: &FieldMap) -> Option<Self> {
        let project_id = fields
            .get("project_id")
            .and_then(|v| v.as_ref_id().map(EntityId::as_str).or_else(|| v.as_str()))?
            .to_owned();
        let title = fields.get("title")?.as_str()?.to_owned();
        let done = fields
            .get("done")
            .and_then(EntityValue::as_bool)
            .unwrap_or(false);
        Some(Self {
            id: id.as_str().to_owned(),
            project_id,
            title,
            done,
        })
    }
}

pub fn task(id: &str, title: &str, done: bool) -> Task {
    Task {
        id: id.into(),
        project_id: "p1".into(),
        title: title.into(),
        done,
    }
}

pub fn patch(pairs: &[(&str, FieldOp)]) -> FieldPatch {
    pairs
        .iter()
        .map(|(k, op)| ((*k).to_owned(), op.clone()))
        .collect()
}
