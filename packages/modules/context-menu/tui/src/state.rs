//! Interactive TUI popup menu state and submenu navigation over a shared [`MenuSession`].

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::{ContextMenuEventBufExt, MenuPopup, MenuRowKind, MenuSession};
use nativeview_store::{NodeId, NodeStore};

/// Open context menu state for [`crate::ContextMenuTuiSystem`].
#[derive(Debug, Clone)]
pub struct ContextMenuTuiState {
    /// The open menu's tree, navigation path, and deferred bookkeeping.
    pub session: MenuSession,
    /// Flattened rows of the currently visible menu level.
    pub rows: Vec<MenuRowKind>,
    /// Highlighted row index in `rows`.
    pub active_row: Option<usize>,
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
        let session = MenuSession::open(store, node, surface, timestamp, events)?;
        let mut st = Self { session, rows: Vec::new(), active_row: None };
        st.rebuild_rows();
        st.active_row = st.rows.iter().position(MenuRowKind::is_interactive);
        Some(st)
    }

    /// Target node owning this context menu.
    #[inline]
    pub const fn node(&self) -> NodeId {
        self.session.node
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
                events.push_context_menu_will_close(surface, self.session.node, timestamp);
                events.push_context_menu_did_close(surface, self.session.node, timestamp);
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
                self.active_row = self.rows.iter().position(MenuRowKind::is_interactive);
                true
            }
            "End" => {
                self.active_row = self.rows.iter().rposition(MenuRowKind::is_interactive);
                true
            }
            "ArrowRight" => {
                if let Some(idx) = self.active_row
                    && let Some(MenuRowKind::Submenu { id, .. }) = self.rows.get(idx)
                {
                    let sub_id = *id;
                    self.session.submenu_path.push(sub_id);
                    self.rebuild_rows();
                    self.active_row = self.rows.iter().position(MenuRowKind::is_interactive);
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
                    Some(MenuRowKind::Action { id, attributes, .. }) if !attributes.is_disabled() => {
                        events.push_context_menu_action(surface, self.session.node, timestamp, id);
                        if attributes.keeps_menu_presented() {
                            true
                        } else {
                            events.push_context_menu_will_close(surface, self.session.node, timestamp);
                            events.push_context_menu_did_close(surface, self.session.node, timestamp);
                            false
                        }
                    }
                    Some(MenuRowKind::Submenu { id, .. }) => {
                        self.session.submenu_path.push(id);
                        self.rebuild_rows();
                        self.active_row = self.rows.iter().position(MenuRowKind::is_interactive);
                        true
                    }
                    Some(MenuRowKind::Back { .. }) => {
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
        if let Some(closed) = self.session.submenu_path.pop() {
            self.rebuild_rows();
            self.active_row = self
                .rows
                .iter()
                .position(|r| matches!(r, MenuRowKind::Submenu { id, .. } if *id == closed))
                .or_else(|| self.rows.iter().position(MenuRowKind::is_interactive));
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
                    self.rows.iter().position(MenuRowKind::is_interactive)
                } else {
                    self.rows.iter().rposition(MenuRowKind::is_interactive)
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
            if self.rows[next].is_interactive() {
                self.active_row = Some(next);
                return;
            }
        }
    }

    fn rebuild_rows(&mut self) {
        self.session.level_rows(&mut self.rows);
    }
}

impl MenuPopup for ContextMenuTuiState {
    #[inline]
    fn session_mut(&mut self) -> &mut MenuSession {
        &mut self.session
    }

    /// Re-reads `ContextMenuSpec` + `ContextMenuDeferred` from `store` to apply live updates.
    fn sync_from_store(&mut self, store: &NodeStore) -> bool {
        if !self.session.sync_from_store(store) {
            return false;
        }
        self.rebuild_rows();
        if self
            .active_row
            .is_none_or(|i| i >= self.rows.len() || !self.rows[i].is_interactive())
        {
            self.active_row = self.rows.iter().position(MenuRowKind::is_interactive);
        }
        true
    }
}
