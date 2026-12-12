//! Interactive TUI popup menu state, submenu navigation, and deferred item merging.

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::{
    ContextMenu, ContextMenuDeferredView, ContextMenuElementRef, ContextMenuEventBufExt,
    ContextMenuItemsView, MAX_CONTEXT_MENU_DEPTH, MenuActionAttributes, MenuItemState,
    MenuSubmenuOptions, read_context_menu_deferred, read_context_menu_spec,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::Interaction;

fn is_subtree_disabled(store: &NodeStore, node: NodeId) -> bool {
    let mut cur = Some(node);
    while let Some(n) = cur {
        if store
            .try_row::<Interaction>(n)
            .is_some_and(|i| i.disabled())
        {
            return true;
        }
        cur = store.parent(n);
    }
    false
}

/// Owned menu tree element stored inside [`ContextMenuTuiState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiMenuItem {
    /// Action leaf.
    Action {
        /// Action ID.
        id: u32,
        /// Display label.
        title: String,
        /// Action flags.
        attributes: MenuActionAttributes,
        /// Checkmark state.
        state: MenuItemState,
    },
    /// Submenu or inline section.
    Submenu {
        /// Submenu ID.
        id: u32,
        /// Submenu title.
        title: String,
        /// Submenu flags.
        options: MenuSubmenuOptions,
        /// Child entries.
        children: Vec<TuiMenuItem>,
    },
    /// Separator row.
    Separator,
    /// Pending deferred entry.
    Deferred {
        /// Deferred placeholder ID.
        deferred_id: u32,
    },
}

/// Flattened row rendered inside the active TUI popup box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiMenuRow {
    /// Back navigation row inside a submenu.
    Back,
    /// Non-interactive heading.
    Header(String),
    /// Horizontal divider line.
    Separator,
    /// Action entry.
    Action {
        /// Action ID.
        id: u32,
        /// Display label.
        title: String,
        /// Flags.
        attributes: MenuActionAttributes,
        /// Check state.
        state: MenuItemState,
    },
    /// Submenu trigger entry.
    Submenu {
        /// Submenu ID.
        id: u32,
        /// Submenu title.
        title: String,
        /// Destructive styling flag.
        destructive: bool,
    },
    /// Unresolved deferred loading entry.
    Deferred {
        /// Deferred ID.
        deferred_id: u32,
    },
}

impl TuiMenuRow {
    /// Returns `true` when this row can be highlighted and activated via keyboard.
    #[inline]
    pub const fn is_focusable(&self) -> bool {
        match self {
            Self::Action { attributes, .. } => !attributes.is_disabled(),
            Self::Submenu { .. } | Self::Back => true,
            Self::Header(_) | Self::Separator | Self::Deferred { .. } => false,
        }
    }
}

/// Open context menu state for [`crate::ContextMenuTuiSystem`].
#[derive(Debug, Clone)]
pub struct ContextMenuTuiState {
    /// Target node owning this context menu.
    pub node: NodeId,
    /// Optional menu title.
    pub title: String,
    /// Menu item tree.
    pub items: Vec<TuiMenuItem>,
    /// Stack of entered submenu IDs.
    pub submenu_path: Vec<u32>,
    /// Flattened rows of the currently visible menu level.
    pub rows: Vec<TuiMenuRow>,
    /// Highlighted row index in `rows`.
    pub active_row: Option<usize>,
    /// Deferred placeholder IDs already requested for this open session.
    pub requested_deferred: Vec<u32>,
    /// Newly discovered deferred IDs waiting to be emitted on next event flush.
    pub unemitted_deferred: Vec<u32>,
}

impl ContextMenuTuiState {
    /// Opens a TUI context menu for `node`, emitting `WillOpen`, `DeferredRequest`s, and `DidOpen`.
    pub fn open(
        store: &NodeStore,
        node: NodeId,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> Option<Self> {
        let row = store.try_row::<ContextMenu>(node)?;
        if row.disabled() || is_subtree_disabled(store, node) {
            return None;
        }
        let spec = read_context_menu_spec(store, row.spec())?;
        let deferred = read_context_menu_deferred(store, row.deferred_resolution());
        let mut pending = Vec::new();
        let mut visited = Vec::new();
        let items = collect_tui_items(spec.items(), deferred, &mut pending, &mut visited, 0);

        events.push_context_menu_will_open(surface, node, timestamp);
        for &deferred_id in &pending {
            events.push_context_menu_deferred_request(surface, node, timestamp, deferred_id);
        }

        let mut st = Self {
            node,
            title: spec.title().to_owned(),
            items,
            submenu_path: Vec::new(),
            rows: Vec::new(),
            active_row: None,
            requested_deferred: pending,
            unemitted_deferred: Vec::new(),
        };
        st.rebuild_rows();
        st.active_row = st.rows.iter().position(TuiMenuRow::is_focusable);
        events.push_context_menu_did_open(surface, node, timestamp);
        Some(st)
    }

    /// Re-reads `ContextMenuSpec` + `ContextMenuDeferred` from `store` to apply live updates.
    pub fn sync_from_store(&mut self, store: &NodeStore) -> bool {
        let Some(row) = store.try_row::<ContextMenu>(self.node) else {
            return false;
        };
        if row.disabled() || is_subtree_disabled(store, self.node) {
            return false;
        }
        let Some(spec) = read_context_menu_spec(store, row.spec()) else {
            return false;
        };
        let deferred = read_context_menu_deferred(store, row.deferred_resolution());
        let mut pending = Vec::new();
        let mut visited = Vec::new();
        self.title = spec.title().to_owned();
        self.items = collect_tui_items(spec.items(), deferred, &mut pending, &mut visited, 0);
        for deferred_id in pending {
            if !self.requested_deferred.contains(&deferred_id) {
                self.requested_deferred.push(deferred_id);
                self.unemitted_deferred.push(deferred_id);
            }
        }
        self.rebuild_rows();
        if self
            .active_row
            .is_none_or(|i| i >= self.rows.len() || !self.rows[i].is_focusable())
        {
            self.active_row = self.rows.iter().position(TuiMenuRow::is_focusable);
        }
        true
    }

    /// Refreshes state from `store` and emits any newly discovered `DeferredRequest`s into
    /// `events` (or `WillClose` + `DidClose` if disabled/detached).
    pub fn sync_from_store_with_events(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        if !self.sync_from_store(store) {
            events.push_context_menu_will_close(surface, self.node, timestamp);
            events.push_context_menu_did_close(surface, self.node, timestamp);
            return false;
        }
        for deferred_id in self.unemitted_deferred.drain(..) {
            events.push_context_menu_deferred_request(surface, self.node, timestamp, deferred_id);
        }
        true
    }

    /// Handles keyboard navigation. Returns `false` when the popup should close.
    pub fn handle_key(
        &mut self,
        key: &str,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        match key {
            "Escape" => {
                events.push_context_menu_will_close(surface, self.node, timestamp);
                events.push_context_menu_did_close(surface, self.node, timestamp);
                false
            }
            "ArrowDown" => {
                self.move_active(1);
                true
            }
            "ArrowUp" => {
                self.move_active(-1);
                true
            }
            "Home" => {
                self.active_row = self.rows.iter().position(TuiMenuRow::is_focusable);
                true
            }
            "End" => {
                self.active_row = self.rows.iter().rposition(TuiMenuRow::is_focusable);
                true
            }
            "ArrowRight" => {
                if let Some(idx) = self.active_row
                    && let Some(TuiMenuRow::Submenu { id, .. }) = self.rows.get(idx)
                {
                    let sub_id = *id;
                    self.submenu_path.push(sub_id);
                    self.rebuild_rows();
                    self.active_row = self.rows.iter().position(TuiMenuRow::is_focusable);
                }
                true
            }
            "ArrowLeft" => {
                self.pop_submenu();
                true
            }
            "Enter" | " " => {
                let Some(idx) = self.active_row else {
                    return true;
                };
                match self.rows.get(idx).cloned() {
                    Some(TuiMenuRow::Action { id, attributes, .. }) if !attributes.is_disabled() => {
                        events.push_context_menu_action(surface, self.node, timestamp, id);
                        if attributes.keeps_menu_presented() {
                            true
                        } else {
                            events.push_context_menu_will_close(surface, self.node, timestamp);
                            events.push_context_menu_did_close(surface, self.node, timestamp);
                            false
                        }
                    }
                    Some(TuiMenuRow::Submenu { id, .. }) => {
                        self.submenu_path.push(id);
                        self.rebuild_rows();
                        self.active_row = self.rows.iter().position(TuiMenuRow::is_focusable);
                        true
                    }
                    Some(TuiMenuRow::Back) => {
                        self.pop_submenu();
                        true
                    }
                    _ => true,
                }
            }
            _ => true,
        }
    }

    fn pop_submenu(&mut self) {
        if let Some(closed) = self.submenu_path.pop() {
            self.rebuild_rows();
            self.active_row = self
                .rows
                .iter()
                .position(|r| matches!(r, TuiMenuRow::Submenu { id, .. } if *id == closed))
                .or_else(|| self.rows.iter().position(TuiMenuRow::is_focusable));
        }
    }

    fn move_active(&mut self, delta: isize) {
        let len = self.rows.len();
        if len == 0 {
            self.active_row = None;
            return;
        }
        let start = match self.active_row {
            Some(i) => i,
            None => {
                self.active_row = if delta >= 0 {
                    self.rows.iter().position(TuiMenuRow::is_focusable)
                } else {
                    self.rows.iter().rposition(TuiMenuRow::is_focusable)
                };
                return;
            }
        };
        for step in 1..=len {
            let next = if delta >= 0 {
                (start + step) % len
            } else {
                (start + len - (step % len)) % len
            };
            if self.rows[next].is_focusable() {
                self.active_row = Some(next);
                return;
            }
        }
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        if !self.submenu_path.is_empty() {
            self.rows.push(TuiMenuRow::Back);
        } else if !self.title.is_empty() {
            self.rows.push(TuiMenuRow::Header(self.title.clone()));
        }
        let level = active_tui_level(&self.items, &self.submenu_path);
        flatten_tui_level(level, &mut self.rows);
        while matches!(self.rows.last(), Some(TuiMenuRow::Separator)) {
            self.rows.pop();
        }
    }
}

fn active_tui_level<'a>(root: &'a [TuiMenuItem], path: &[u32]) -> &'a [TuiMenuItem] {
    let mut cur = root;
    for &sub_id in path {
        if let Some(next) = find_tui_sub(cur, sub_id) {
            cur = next;
        } else {
            break;
        }
    }
    cur
}

fn find_tui_sub(items: &[TuiMenuItem], target_id: u32) -> Option<&[TuiMenuItem]> {
    for item in items {
        if let TuiMenuItem::Submenu {
            id,
            options,
            children,
            ..
        } = item
        {
            if *id == target_id {
                return Some(children);
            }
            if options.is_display_inline()
                && let Some(found) = find_tui_sub(children, target_id)
            {
                return Some(found);
            }
        }
    }
    None
}

fn flatten_tui_level(items: &[TuiMenuItem], out: &mut Vec<TuiMenuRow>) {
    for item in items {
        match item {
            TuiMenuItem::Action {
                id,
                title,
                attributes,
                state,
            } => {
                if !attributes.is_hidden() {
                    out.push(TuiMenuRow::Action {
                        id: *id,
                        title: title.clone(),
                        attributes: *attributes,
                        state: *state,
                    });
                }
            }
            TuiMenuItem::Submenu {
                id,
                title,
                options,
                children,
            } => {
                if options.is_display_inline() {
                    if !out.is_empty() && !matches!(out.last(), Some(TuiMenuRow::Separator)) {
                        out.push(TuiMenuRow::Separator);
                    }
                    if !title.is_empty() {
                        out.push(TuiMenuRow::Header(title.clone()));
                    }
                    flatten_tui_level(children, out);
                    if !out.is_empty() {
                        out.push(TuiMenuRow::Separator);
                    }
                } else {
                    out.push(TuiMenuRow::Submenu {
                        id: *id,
                        title: title.clone(),
                        destructive: options.is_destructive(),
                    });
                }
            }
            TuiMenuItem::Separator => {
                if !out.is_empty() && !matches!(out.last(), Some(TuiMenuRow::Separator)) {
                    out.push(TuiMenuRow::Separator);
                }
            }
            TuiMenuItem::Deferred { deferred_id } => {
                out.push(TuiMenuRow::Deferred {
                    deferred_id: *deferred_id,
                });
            }
        }
    }
}

fn collect_tui_items(
    view: ContextMenuItemsView<'_>,
    deferred: Option<ContextMenuDeferredView<'_>>,
    pending: &mut Vec<u32>,
    visited_deferred: &mut Vec<u32>,
    depth: usize,
) -> Vec<TuiMenuItem> {
    if depth > MAX_CONTEXT_MENU_DEPTH {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(view.len());
    for elem in view.iter() {
        match elem {
            ContextMenuElementRef::Action {
                id,
                title,
                attributes,
                state,
                ..
            } => {
                if !attributes.is_hidden() {
                    out.push(TuiMenuItem::Action {
                        id,
                        title: title.to_owned(),
                        attributes,
                        state,
                    });
                }
            }
            ContextMenuElementRef::Submenu {
                id,
                title,
                options,
                children,
                ..
            } => {
                let kids = collect_tui_items(children, deferred, pending, visited_deferred, depth + 1);
                out.push(TuiMenuItem::Submenu {
                    id,
                    title: title.to_owned(),
                    options,
                    children: kids,
                });
            }
            ContextMenuElementRef::Separator => out.push(TuiMenuItem::Separator),
            ContextMenuElementRef::Deferred { deferred_id } => {
                if visited_deferred.contains(&deferred_id) {
                    continue;
                }
                if let Some(resolved) = deferred.and_then(|d| d.find(deferred_id)) {
                    visited_deferred.push(deferred_id);
                    out.extend(collect_tui_items(
                        resolved,
                        deferred,
                        pending,
                        visited_deferred,
                        depth + 1,
                    ));
                    visited_deferred.pop();
                } else {
                    if !pending.contains(&deferred_id) {
                        pending.push(deferred_id);
                    }
                    out.push(TuiMenuItem::Deferred { deferred_id });
                }
            }
        }
    }
    out
}
