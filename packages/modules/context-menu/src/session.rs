//! One open context-menu session ([`MenuSession`]): the resolved tree, submenu navigation, and
//! deferred-request bookkeeping every drawn leaf (Skia, TUI) shares.

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_store::NodeStore;
use nativeview_engine::semantics::is_subtree_disabled;

use crate::tree::{
    MenuNode, MenuRowKind, active_level_with_size, build_menu_nodes, flatten_menu_level_sized,
    submenu_title,
};
use crate::{
    ContextMenu, ContextMenuEventBufExt, MenuAccessory, MenuElementSize, PreviewConfig,
    read_context_menu_deferred, read_context_menu_spec,
};

/// The menu tree of an open context menu, re-read from the store while it stays open.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuSession {
    /// Target node owning this context menu.
    pub node: NodeId,
    /// Menu header title.
    pub title: String,
    /// Preferred element layout size hint for top-level items.
    pub preferred_element_size: MenuElementSize,
    /// Root menu tree (with resolved deferred items spliced in).
    pub items: Vec<MenuNode>,
    /// Optional lifted preview configuration decoded from `ContextMenuSpec`.
    pub preview: Option<PreviewConfig>,
    /// Companion [`MenuAccessory`] overlays decoded from `ContextMenuSpec`.
    pub accessories: Vec<MenuAccessory>,
    /// `ContextMenu::dismiss_revision` observed when the menu opened; any change triggers dismissal.
    pub dismiss_revision: u32,
    /// Stack of entered submenu IDs (`empty` = root).
    pub submenu_path: Vec<u32>,
    /// Deferred placeholder IDs already requested for this open session.
    pub requested_deferred: Vec<u32>,
    /// Newly discovered deferred IDs waiting to be emitted on the next event flush.
    pub unemitted_deferred: Vec<u32>,
}

struct ReadMenuSnapshot {
    title: String,
    preferred_element_size: MenuElementSize,
    items: Vec<MenuNode>,
    preview: Option<PreviewConfig>,
    accessories: Vec<MenuAccessory>,
    dismiss_revision: u32,
}

/// Title, resolved tree, preview, accessories, and dismiss revision of `node`'s menu, or `None`
/// while it is missing or disabled.
fn read_menu(store: &NodeStore, node: NodeId, pending: &mut Vec<u32>) -> Option<ReadMenuSnapshot> {
    let row = store.try_row::<ContextMenu>(node)?;
    if row.disabled() || is_subtree_disabled(store, node) {
        return None;
    }
    let spec = read_context_menu_spec(store, row.spec())?;
    let deferred = read_context_menu_deferred(store, row.deferred_resolution());
    Some(ReadMenuSnapshot {
        title: spec.title().to_owned(),
        preferred_element_size: spec.preferred_element_size(),
        items: build_menu_nodes(spec.items(), deferred, pending),
        preview: spec.preview(),
        accessories: spec.accessories().iter().map(|a| a.to_owned()).collect(),
        dismiss_revision: row.dismiss_revision(),
    })
}

impl MenuSession {
    /// Opens `node`'s menu, pushing `WillOpen`, one `DeferredRequest` per unresolved placeholder,
    /// and `DidOpen` into `events`; `None` (no events) while the menu is missing or disabled.
    pub fn open(
        store: &NodeStore,
        node: NodeId,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> Option<Self> {
        let mut pending = Vec::new();
        let snap = read_menu(store, node, &mut pending)?;
        events.push_context_menu_will_open(surface, node, timestamp);
        for &deferred_id in &pending {
            events.push_context_menu_deferred_request(surface, node, timestamp, deferred_id);
        }
        events.push_context_menu_did_open(surface, node, timestamp);
        Some(Self {
            node,
            title: snap.title,
            preferred_element_size: snap.preferred_element_size,
            items: snap.items,
            preview: snap.preview,
            accessories: snap.accessories,
            dismiss_revision: snap.dismiss_revision,
            submenu_path: Vec::new(),
            requested_deferred: pending,
            unemitted_deferred: Vec::new(),
        })
    }

    /// Re-reads the spec and deferred resolutions so live deferred items replace their
    /// placeholders while the menu stays open, queueing newly discovered placeholder IDs in
    /// [`Self::unemitted_deferred`]. Returns `false` when the menu must close (disabled,
    /// detached, or `dismiss_revision` changed).
    pub fn sync_from_store(&mut self, store: &NodeStore) -> bool {
        let mut pending = Vec::new();
        let Some(snap) = read_menu(store, self.node, &mut pending) else {
            return false;
        };
        if snap.dismiss_revision != self.dismiss_revision {
            return false;
        }
        self.title = snap.title;
        self.preferred_element_size = snap.preferred_element_size;
        self.items = snap.items;
        self.preview = snap.preview;
        self.accessories = snap.accessories;
        for deferred_id in pending {
            if !self.requested_deferred.contains(&deferred_id) {
                self.requested_deferred.push(deferred_id);
                self.unemitted_deferred.push(deferred_id);
            }
        }
        true
    }

    /// Emits queued `DeferredRequest`s while `alive`, else `WillClose` + `DidClose`; returns
    /// `alive`.
    pub fn flush_events(
        &mut self,
        alive: bool,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        if !alive {
            events.push_context_menu_will_close(surface, self.node, timestamp);
            events.push_context_menu_did_close(surface, self.node, timestamp);
            return false;
        }
        for deferred_id in self.unemitted_deferred.drain(..) {
            events.push_context_menu_deferred_request(surface, self.node, timestamp, deferred_id);
        }
        true
    }

    /// The items of the visible level.
    #[inline]
    pub fn level(&self) -> &[MenuNode] {
        active_level_with_size(&self.items, self.preferred_element_size, &self.submenu_path).0
    }

    /// Effective [`MenuElementSize`] of the visible level.
    #[inline]
    pub fn level_element_size(&self) -> MenuElementSize {
        active_level_with_size(&self.items, self.preferred_element_size, &self.submenu_path).1
    }

    /// Rows of the visible level into `out` (cleared first): a `Back` row inside a submenu, else
    /// a `Header` with the non-empty title, then the flattened level.
    pub fn level_rows(&self, out: &mut Vec<MenuRowKind>) {
        out.clear();
        if !self.submenu_path.is_empty() {
            out.push(MenuRowKind::Back {
                title: submenu_title(&self.items, &self.submenu_path).to_owned(),
            });
        } else if !self.title.is_empty() {
            out.push(MenuRowKind::Header(self.title.clone()));
        }
        let (items, size) =
            active_level_with_size(&self.items, self.preferred_element_size, &self.submenu_path);
        flatten_menu_level_sized(items, size, out);
    }
}

/// A leaf's open popup built on a [`MenuSession`].
pub trait MenuPopup {
    /// The popup's session.
    fn session_mut(&mut self) -> &mut MenuSession;

    /// Re-reads the menu from `store` and re-lays the popup out; `false` when it must close.
    fn sync_from_store(&mut self, store: &NodeStore) -> bool;

    /// [`Self::sync_from_store`], then emits newly discovered `DeferredRequest`s (or `WillClose` +
    /// `DidClose` when the menu closed). Returns `false` when the popup must close.
    fn sync_from_store_with_events(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        let alive = self.sync_from_store(store);
        self.session_mut().flush_events(alive, surface, timestamp, events)
    }
}

/// Syncs the open popup in `active` (if any) from `store`, dropping it when it closed.
pub fn sync_active_popup<P: MenuPopup>(
    active: &std::sync::Mutex<Option<P>>,
    store: &NodeStore,
    surface: SurfaceId,
    timestamp: TimestampUs,
    events: &mut EventBatchBuf,
) {
    let mut guard = active.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(popup) = guard.as_mut()
        && !popup.sync_from_store_with_events(store, surface, timestamp, events)
    {
        *guard = None;
    }
}
