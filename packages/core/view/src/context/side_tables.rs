//! Internal side-table registries and deferred hook queues owned by `ReactiveSurface` and
//! borrowed by `MountCx` during reconciliation.

use core::any::Any;

use nativeview_engine::LayoutRect;
use nativeview_reactive::{ScopeId, WriteSignal, current_scope_id};
use nativeview_store::{NodeId, NodeSlotTable, Transaction};
use smallvec::SmallVec;

use crate::origins::WrittenBy;

/// Deferred one-shot backend extension callback queued via
/// `MountCx::register_backend_extension_once` and drained via `StoreBackend::apply_extension`
/// right before `StoreBackend::commit`.
pub(crate) type PendingExtension = Box<dyn FnOnce(&mut dyn Any)>;

/// Deferred FIFO post-mount callback registered via [`crate::MountCx::on_post_mount`] or
/// [`crate::MountCx::on_node_post_mount`].
pub(crate) struct PostMountEntry {
    pub(crate) owner_scope: ScopeId,
    pub(crate) node: Option<NodeId>,
    pub(crate) hook: Box<dyn FnOnce(&mut Transaction<'_>)>,
    pub(crate) written_by: WrittenBy,
}

impl PostMountEntry {
    /// `hook` of the current scope and writer.
    pub(crate) fn new(
        node: Option<NodeId>,
        hook: impl FnOnce(&mut Transaction<'_>) + 'static,
    ) -> Self {
        Self {
            owner_scope: current_scope_id(),
            node,
            hook: Box::new(hook),
            written_by: WrittenBy::now(),
        }
    }
}

/// Per-node [`LayoutRect`] observer registry and last-delivered scroll-offset cache backing
/// [`crate::use_node_rect`] and [`crate::MountCx::last_scroll_offset`].
#[derive(Default)]
pub(crate) struct NodeRectRegistry {
    slots: NodeSlotTable<SmallVec<[WriteSignal<Option<LayoutRect>>; 1]>>,
    scroll_offsets: NodeSlotTable<(f32, f32)>,
}

impl NodeRectRegistry {
    pub(crate) fn register(&mut self, node: NodeId, writer: WriteSignal<Option<LayoutRect>>) {
        if node.is_null() {
            return;
        }
        if let Some(list) = self.slots.get_mut(node) {
            if !list.contains(&writer) {
                list.push(writer);
            }
        } else {
            let mut list = SmallVec::new();
            list.push(writer);
            self.slots.insert(node, list);
        }
    }

    pub(crate) fn unregister(&mut self, node: NodeId, writer: WriteSignal<Option<LayoutRect>>) {
        if let Some(list) = self.slots.get_mut(node) {
            list.retain(|w| *w != writer);
            if list.is_empty() {
                let _ = self.slots.remove(node);
            }
        }
    }

    pub(crate) fn update_rect(&mut self, node: NodeId, rect: LayoutRect) -> bool {
        let Some(list) = self.slots.get_mut(node) else {
            return false;
        };
        let mut updated = false;
        list.retain(|writer| {
            if writer.is_alive() {
                let _ = writer.try_set(Some(rect));
                updated = true;
                true
            } else {
                false
            }
        });
        if list.is_empty() {
            let _ = self.slots.remove(node);
        }
        updated
    }

    #[inline]
    pub(crate) fn has_observers(&self, node: NodeId) -> bool {
        self.slots.get(node).is_some_and(|list| !list.is_empty())
    }

    #[inline]
    pub(crate) fn record_scroll_offset(&mut self, node: NodeId, x: f32, y: f32) {
        if node.is_null() {
            return;
        }
        self.scroll_offsets.insert(node, (x, y));
    }

    #[inline]
    pub(crate) fn last_scroll_offset(&self, node: NodeId) -> Option<(f32, f32)> {
        self.scroll_offsets.get(node).copied()
    }

    pub(crate) fn clear_node(&mut self, node: NodeId) {
        let _ = self.scroll_offsets.remove(node);
        if let Some(list) = self.slots.remove(node) {
            for writer in list {
                if writer.is_alive() {
                    let _ = writer.try_set(None);
                }
            }
        }
    }
}
