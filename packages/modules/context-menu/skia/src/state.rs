//! Interactive Skia popup menu state, pointer hit-testing, and keyboard navigation for
//! `nativeview-context-menu-skia`.

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::policy::{
    clamp_menu_origin, menu_item_height, menu_max_width, menu_min_width, menu_padding_x,
    menu_padding_y, menu_separator_height,
};
use nativeview_context_menu::{
    ContextMenu, ContextMenuEventBufExt, read_context_menu_deferred, read_context_menu_spec,
};
use nativeview_layout::overlay::Point;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::Interaction;

use crate::cascade::CascadePanel;
use crate::layout::{active_level, build_items, flatten_skia_level};
pub use crate::layout::{SkiaMenuItem, SkiaMenuRow, SkiaMenuRowKind};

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

/// Live interactive popup state managed by [`crate::ContextMenuSkiaSystem`].
#[derive(Debug, Clone)]
pub struct ContextMenuPopupState {
    /// Target node owning this context menu.
    pub node: NodeId,
    /// Menu header title.
    pub title: String,
    /// Root menu tree (with resolved deferred items spliced in).
    pub items: Vec<SkiaMenuItem>,
    /// Stack of open submenu IDs (`empty` = root).
    pub submenu_path: Vec<u32>,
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
    /// Deferred placeholder IDs already requested for this open session.
    pub requested_deferred: Vec<u32>,
    /// Newly discovered deferred IDs waiting to be emitted on next event flush.
    pub unemitted_deferred: Vec<u32>,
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
        let row = store.try_row::<ContextMenu>(node)?;
        if row.disabled() || is_subtree_disabled(store, node) {
            return None;
        }
        let spec = read_context_menu_spec(store, row.spec())?;
        let deferred = read_context_menu_deferred(store, row.deferred_resolution());
        let mut pending = Vec::new();
        let mut visited = Vec::new();
        let items = build_items(spec.items(), deferred, &mut pending, &mut visited, 0);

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
            origin_x: x,
            origin_y: y,
            width: menu_min_width(),
            height: 0.0,
            view_w,
            view_h,
            requested_deferred: pending,
            unemitted_deferred: Vec::new(),
            cascade: None,
            last_pointer: None,
        };
        st.rebuild_layout();
        st.active_row = st.rows.iter().position(|r| r.kind.is_interactive());
        events.push_context_menu_did_open(surface, node, timestamp);
        Some(st)
    }

    /// Re-reads `ContextMenuSpec` + `ContextMenuDeferred` from `store` so live deferred items
    /// replace placeholders immediately while the menu stays open. Any newly discovered deferred
    /// placeholder IDs are queued in [`Self::unemitted_deferred`] (or emitted immediately via
    /// [`Self::sync_from_store_with_events`]).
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
        self.items = build_items(spec.items(), deferred, &mut pending, &mut visited, 0);
        for deferred_id in pending {
            if !self.requested_deferred.contains(&deferred_id) {
                self.requested_deferred.push(deferred_id);
                self.unemitted_deferred.push(deferred_id);
            }
        }
        self.cascade = None;
        self.last_pointer = None;
        self.rebuild_layout();
        if self
            .active_row
            .is_none_or(|i| i >= self.rows.len() || !self.rows[i].kind.is_interactive())
        {
            self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
        }
        true
    }

    /// Refreshes state from `store` and emits any newly introduced `DeferredRequest`s into
    /// `events` (or `WillClose` + `DidClose` if the owning node was removed or disabled).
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

    /// Hit-tests `(x, y)` in surface logical px against the popup bounds and returns the row index.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        if x < self.origin_x
            || x > self.origin_x + self.width
            || y < self.origin_y
            || y > self.origin_y + self.height
        {
            return None;
        }
        let ly = y - self.origin_y;
        self.rows
            .iter()
            .position(|r| ly >= r.y && ly < r.y + r.height)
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
                matches!(self.rows[i].kind, SkiaMenuRowKind::Submenu { id, .. } if id == cas.submenu_id)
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
            && let SkiaMenuRowKind::Submenu { id, .. } = self.rows[idx].kind
        {
            if self.cascade.as_ref().is_none_or(|c| c.submenu_id != id) {
                let mut sub_path = self.submenu_path.clone();
                sub_path.push(id);
                let kids = active_level(&self.items, &sub_path);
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
            if matches!(row.kind, SkiaMenuRowKind::Submenu { .. }) {
                self.submenu_path.push(cas_sub_id);
            }
            return self.activate_row_kind(row.kind, surface, timestamp, events);
        }
        self.cascade = None;
        self.last_pointer = None;
        let Some(idx) = self.hit_test(x, y) else {
            events.push_context_menu_will_close(surface, self.node, timestamp);
            events.push_context_menu_did_close(surface, self.node, timestamp);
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
                        kind: SkiaMenuRowKind::Submenu { id, .. },
                        ..
                    }) = self.rows.get(idx)
                {
                    let sub_id = *id;
                    self.submenu_path.push(sub_id);
                    self.cascade = None;
        self.last_pointer = None;
        self.rebuild_layout();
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
        kind: SkiaMenuRowKind,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        match kind {
            SkiaMenuRowKind::Action { id, attributes, .. } if !attributes.is_disabled() => {
                events.push_context_menu_action(surface, self.node, timestamp, id);
                if attributes.keeps_menu_presented() {
                    true
                } else {
                    events.push_context_menu_will_close(surface, self.node, timestamp);
                    events.push_context_menu_did_close(surface, self.node, timestamp);
                    false
                }
            }
            SkiaMenuRowKind::Submenu { id, .. } => {
                self.submenu_path.push(id);
                self.cascade = None;
        self.last_pointer = None;
        self.rebuild_layout();
                self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
                true
            }
            SkiaMenuRowKind::Back => {
                self.pop_submenu();
                true
            }
            _ => true,
        }
    }

    fn pop_submenu(&mut self) {
        if let Some(closed) = self.submenu_path.pop() {
            self.cascade = None;
        self.last_pointer = None;
        self.rebuild_layout();
            self.active_row = self
                .rows
                .iter()
                .position(|r| matches!(r.kind, SkiaMenuRowKind::Submenu { id, .. } if id == closed))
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

    fn rebuild_layout(&mut self) {
        self.rows.clear();
        let mut y = menu_padding_y();
        let item_h = menu_item_height();
        let sep_h = menu_separator_height();
        let mut max_chars = 16usize;

        if !self.submenu_path.is_empty() {
            self.rows.push(SkiaMenuRow {
                y,
                height: item_h,
                kind: SkiaMenuRowKind::Back,
            });
            y += item_h;
        } else if !self.title.is_empty() {
            max_chars = max_chars.max(self.title.chars().count());
            self.rows.push(SkiaMenuRow {
                y,
                height: 26.0,
                kind: SkiaMenuRowKind::Header(self.title.clone()),
            });
            y += 26.0;
        }

        let level = active_level(&self.items, &self.submenu_path);
        flatten_skia_level(level, &mut self.rows, &mut y, item_h, sep_h, &mut max_chars);
        while matches!(
            self.rows.last(),
            Some(SkiaMenuRow {
                kind: SkiaMenuRowKind::Separator,
                ..
            })
        ) {
            if let Some(removed) = self.rows.pop() {
                y -= removed.height;
            }
        }
        y += menu_padding_y();

        let est_w = (max_chars as f32) * 8.2 + menu_padding_x() * 2.0 + 36.0;
        self.width = est_w.clamp(menu_min_width(), menu_max_width());
        self.height = y.max(item_h);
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
