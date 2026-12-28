//! Per-node listener storage buckets and `T::LISTENERS` sync helpers for [`super::EventRegistry`].

use std::borrow::Cow;

use nativeview_abi::{EventId, EventSet};
use nativeview_reactive::ScopeId;
use nativeview_store::{HasEvents, NodeId, TableKey, Transaction};
use smallvec::SmallVec;

use super::EventListener;

/// Opaque handle uniquely identifying one registered listener for O(1) removal on scope disposal.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ListenerToken(pub(super) u64);

pub(crate) type SyncListenersFn = fn(&mut Transaction<'_>, NodeId, u32);

pub(super) fn sync_typed_listeners<T: HasEvents>(
    tx: &mut Transaction<'_>,
    node: NodeId,
    mask: u32,
) {
    if tx.store().is_live(node) {
        tx.set(node, T::LISTENERS, EventSet::<T::Event>::from_raw(mask));
    }
}

pub(super) fn sync_typed_listeners_if_attached<T: HasEvents>(
    tx: &mut Transaction<'_>,
    node: NodeId,
    mask: u32,
) {
    if tx.store().is_live(node) && tx.store().has::<T>(node) {
        tx.set(node, T::LISTENERS, EventSet::<T::Event>::from_raw(mask));
    }
}

pub(crate) struct PassiveSubscription {
    pub(crate) token: ListenerToken,
    pub(crate) table: TableKey,
    pub(crate) event: EventId,
    pub(crate) sync_fn: SyncListenersFn,
}

pub(crate) struct RegisteredListener {
    pub(crate) token: ListenerToken,
    pub(crate) scope: ScopeId,
    pub(crate) handler: EventListener,
}

pub(crate) struct ListenerBucket {
    pub(crate) table: TableKey,
    pub(crate) event: EventId,
    pub(crate) sync_fn: Option<SyncListenersFn>,
    pub(crate) listeners: SmallVec<[RegisteredListener; 1]>,
}

pub(crate) struct CustomListenerBucket {
    pub(crate) name: Cow<'static, str>,
    pub(crate) listeners: SmallVec<[RegisteredListener; 1]>,
}

#[derive(Default)]
pub(crate) struct NodeListeners {
    pub(crate) buckets: SmallVec<[ListenerBucket; 2]>,
    pub(crate) custom: SmallVec<[CustomListenerBucket; 1]>,
    pub(crate) passive: SmallVec<[PassiveSubscription; 1]>,
}

impl NodeListeners {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.buckets.is_empty() && self.custom.is_empty() && self.passive.is_empty()
    }

    pub(crate) fn table_mask_and_sync(&self, table: TableKey) -> (u32, Option<SyncListenersFn>) {
        let mut mask = 0u32;
        let mut sync_fn = None;
        for b in &self.buckets {
            if b.table == table && !b.listeners.is_empty() {
                if b.event.raw() < 32 {
                    mask |= 1u32 << b.event.raw();
                }
                if sync_fn.is_none() {
                    sync_fn = b.sync_fn;
                }
            }
        }
        for p in &self.passive {
            if p.table == table {
                if p.event.raw() < 32 {
                    mask |= 1u32 << p.event.raw();
                }
                if sync_fn.is_none() {
                    sync_fn = Some(p.sync_fn);
                }
            }
        }
        (mask, sync_fn)
    }
}
