//! Interactive Skia popup menu state, pointer hit-testing, and keyboard navigation for
//! `nativeview-context-menu-skia`.

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::policy::{
    clamp_menu_origin, menu_item_height, menu_max_width, menu_min_width, menu_padding_x,
    menu_padding_y,
};
use nativeview_context_menu::{
    ContextMenuEventBufExt, MenuPopup, MenuRowKind, MenuSession, active_level,
};
use nativeview_layout::overlay::Point;
use nativeview_store::{NodeId, NodeStore};

use crate::cascade::CascadePanel;
pub use crate::layout::SkiaMenuRow;
use crate::layout::{hit_row, layout_rows};

/// Live interactive popup state managed by [`crate::ContextMenuSkiaSystem`].
#[derive(Debug, Clone)]
pub struct ContextMenuPopupState {
    /// The open menu's tree, navigation path, and deferred bookkeeping.
    pub session: MenuSession,
    /// Laid-out rows of the currently visible panel.
    pub rows: Vec<SkiaMenuRow>,
    /// Currently focused/hovered row index in `rows`.
    pub active_row: Option<usize>,
    /// Viewport-clamped popup origin X in logical px.
    pub origin_x: f32,
    /// Viewport-clamped popup origin Y in logical px.
    pub origin_y: f32,
    /// Computed popup width in logical px.
    pub width: f32,
    /// Computed popup height in logical px.
    pub height: f32,
    /// Viewport width used for clamping on submenu transitions.
    pub view_w: f32,
    /// Viewport height used for clamping on submenu transitions.
    pub view_h: f32,
    /// Side-by-side desktop cascading submenu panel opened on pointer hover.
    pub cascade: Option<CascadePanel>,
    /// Last pointer position on the parent panel for safe-polygon hover corridor checks.
    last_pointer: Option<Point>,
}

impl ContextMenuPopupState {
    /// Opens a context menu for `node` from `store` at `(x, y)` clamped inside `(view_w, view_h)`,
    /// pushing `WillOpen`, any unresolved `DeferredRequest`s, and `DidOpen` into `events`.
    pub fn open(
        store: &NodeStore,
        node: NodeId,
        x: f32,
        y: f32,
        view_w: f32,
        view_h: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> Option<Self> {
        let session = MenuSession::open(store, node, surface, timestamp, events)?;
        let mut st = Self {
            session,
            rows: Vec::new(),
            active_row: None,
            origin_x: x,
            origin_y: y,
            width: menu_min_width(),
            height: 0.0,
            view_w,
            view_h,
            cascade: None,
            last_pointer: None,
        };
        st.rebuild_layout();
        st.active_row = st.rows.iter().position(|r| r.kind.is_interactive());
        Some(st)
    }

    /// Target node owning this context menu.
    #[inline]
    pub const fn node(&self) -> NodeId {
        self.session.node
    }


    /// Hit-tests `(x, y)` in surface logical px against the popup bounds and returns the row index.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        hit_row(&self.rows, (self.origin_x, self.origin_y, self.width, self.height), x, y)
    }

    /// Updates hovered row from pointer coordinates with safe-polygon corridor protection for
    /// desktop cascading submenus; returns `true` when focus or cascade state changed.
    pub fn handle_pointer_move(&mut self, x: f32, y: f32) -> bool {
        let cur = Point::new(x, y);
        if let Some(cas) = self.cascade.as_mut() {
            if let Some(cidx) = cas.hit_test(x, y) {
                self.last_pointer = None;
                let next = cas.rows[cidx].kind.is_interactive().then_some(cidx);
                let changed = next != cas.active_row;
                cas.active_row = next;
                return changed;
            }
            cas.active_row = None;
        }

        let next = self
            .hit_test(x, y)
            .filter(|&i| self.rows[i].kind.is_interactive());

        if let (Some(cas), Some(anchor)) = (self.cascade.as_ref(), self.last_pointer) {
            let hovered_same_sub = next.is_some_and(|i| {
                matches!(self.rows[i].kind, MenuRowKind::Submenu { id, .. } if id == cas.submenu_id)
            });
            if !hovered_same_sub && cas.holds_pointer(cur, anchor) {
                if cas.moved_closer(cur, anchor) {
                    self.last_pointer = Some(cur);
                }
                return false;
            }
        }

        let mut changed = next != self.active_row;
        self.active_row = next;
        if next.is_some() {
            self.last_pointer = Some(cur);
        }

        if let Some(idx) = next
            && self.view_w >= 480.0
            && let MenuRowKind::Submenu { id, .. } = self.rows[idx].kind
        {
            if self.cascade.as_ref().is_none_or(|c| c.submenu_id != id) {
                let mut sub_path = self.session.submenu_path.clone();
                sub_path.push(id);
                let kids = active_level(&self.session.items, &sub_path);
                let trigger_y = self.origin_y + self.rows[idx].y;
                self.cascade = Some(CascadePanel::build(
                    id,
                    kids,
                    self.origin_x,
                    self.width,
                    trigger_y,
                    self.view_w,
                    self.view_h,
                ));
                changed = true;
            }
        } else if next.is_some() && self.cascade.is_some() {
            self.cascade = None;
            changed = true;
        }
        changed
    }

    /// Handles a pointer click at `(x, y)`. Returns `false` when the menu should close.
    pub fn handle_pointer_down(
        &mut self,
        x: f32,
        y: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        if let Some((cas_sub_id, row)) = self.cascade.as_ref().and_then(|cas| {
            let cidx = cas.hit_test(x, y)?;
            Some((cas.submenu_id, cas.rows.get(cidx)?.clone()))
        }) {
            self.cascade = None;
            self.last_pointer = None;
            if matches!(row.kind, MenuRowKind::Submenu { .. }) {
                self.session.submenu_path.push(cas_sub_id);
            }
            return self.activate_row_kind(row.kind, surface, timestamp, events);
        }
        self.cascade = None;
        self.last_pointer = None;
        let Some(idx) = self.hit_test(x, y) else {
            events.push_context_menu_will_close(surface, self.session.node, timestamp);
            events.push_context_menu_did_close(surface, self.session.node, timestamp);
            return false;
        };
        self.activate_row(idx, surface, timestamp, events)
    }

    /// Handles a W3C key name. Returns `false` when the menu should close.
    pub fn handle_key(
        &mut self,
        key: &str,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        self.cascade = None;
        self.last_pointer = None;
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
                self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
                true
            }
            "End" => {
                self.active_row = self.rows.iter().rposition(|r| r.kind.is_interactive());
                true
            }
            "ArrowRight" => {
                if let Some(idx) = self.active_row
                    && let Some(SkiaMenuRow {
                        kind: MenuRowKind::Submenu { id, .. },
                        ..
                    }) = self.rows.get(idx)
                {
                    let sub_id = *id;
                    self.session.submenu_path.push(sub_id);
                    self.relayout();
                    self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
                }
                true
            }
            "ArrowLeft" => {
                self.pop_submenu();
                true
            }
            "Enter" | " " => {
                if let Some(idx) = self.active_row {
                    self.activate_row(idx, surface, timestamp, events)
                } else {
                    true
                }
            }
            _ => true,
        }
    }

    fn activate_row(
        &mut self,
        idx: usize,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        let Some(row) = self.rows.get(idx).cloned() else {
            return true;
        };
        self.activate_row_kind(row.kind, surface, timestamp, events)
    }

    fn activate_row_kind(
        &mut self,
        kind: MenuRowKind,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        match kind {
            MenuRowKind::Action { id, attributes, .. } if !attributes.is_disabled() => {
                events.push_context_menu_action(surface, self.session.node, timestamp, id);
                if attributes.keeps_menu_presented() {
                    true
                } else {
                    events.push_context_menu_will_close(surface, self.session.node, timestamp);
                    events.push_context_menu_did_close(surface, self.session.node, timestamp);
                    false
                }
            }
            MenuRowKind::Submenu { id, .. } => {
                self.session.submenu_path.push(id);
                self.relayout();
                self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
                true
            }
            MenuRowKind::Back => {
                self.pop_submenu();
                true
            }
            _ => true,
        }
    }

    fn pop_submenu(&mut self) {
        if let Some(closed) = self.session.submenu_path.pop() {
            self.relayout();
            self.active_row = self
                .rows
                .iter()
                .position(|r| matches!(r.kind, MenuRowKind::Submenu { id, .. } if id == closed))
                .or_else(|| self.rows.iter().position(|r| r.kind.is_interactive()));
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
                    self.rows.iter().position(|r| r.kind.is_interactive())
                } else {
                    self.rows.iter().rposition(|r| r.kind.is_interactive())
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
            if self.rows[next].kind.is_interactive() {
                self.active_row = Some(next);
                return;
            }
        }
    }


    /// Closes the cascade panel and lays the visible level out again.
    fn relayout(&mut self) {
        self.cascade = None;
        self.last_pointer = None;
        self.rebuild_layout();
    }

    fn rebuild_layout(&mut self) {
        let mut kinds = Vec::new();
        self.session.level_rows(&mut kinds);
        let titled = self.session.submenu_path.is_empty() && !self.session.title.is_empty();
        let laid = layout_rows(kinds, menu_padding_y(), titled, 16);
        self.rows = laid.rows;
        let item_h = menu_item_height();
        let est_w = (laid.max_chars as f32) * 8.2 + menu_padding_x() * 2.0 + 36.0;
        self.width = est_w.clamp(menu_min_width(), menu_max_width());
        self.height = (laid.bottom + menu_padding_y()).max(item_h);
        let (cx, cy) = clamp_menu_origin(
            self.origin_x,
            self.origin_y,
            self.width,
            self.height,
            self.view_w,
            self.view_h,
        );
        self.origin_x = cx;
        self.origin_y = cy;
    }
}

impl MenuPopup for ContextMenuPopupState {
    #[inline]
    fn session_mut(&mut self) -> &mut MenuSession {
        &mut self.session
    }

    /// Re-reads `ContextMenuSpec` + `ContextMenuDeferred` from `store` so live deferred items
    /// replace placeholders immediately while the menu stays open.
    fn sync_from_store(&mut self, store: &NodeStore) -> bool {
        if !self.session.sync_from_store(store) {
            return false;
        }
        self.relayout();
        if self
            .active_row
            .is_none_or(|i| i >= self.rows.len() || !self.rows[i].kind.is_interactive())
        {
            self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
        }
        true
    }
}
