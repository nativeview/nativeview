//! Reactive normalized entity, durable outbox, and realtime connection hooks built on
//! [`QueryBridge`] and [`nativeview_query::EntityStore`].

pub(crate) mod bridge;
mod hooks;
mod outbox;
mod realtime;

use nativeview_query::EntityStore;

use crate::bridge::QueryBridge;

pub use self::hooks::{use_entities, use_entity, UseEntities, UseEntity};
pub use self::outbox::{use_outbox, UseOutbox};
pub use self::realtime::{use_realtime, UseRealtime};

/// Returns the provider-scoped [`EntityStore`] from the nearest [`crate::QueryClientProvider`].
#[inline]
pub fn use_entity_store() -> EntityStore {
    QueryBridge::current().entity_store().clone()
}
