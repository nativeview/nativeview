//! Interactive Skia popup menu state, pointer hit-testing, and keyboard navigation for
//! `nativeview-context-menu-skia`.

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_context_menu::policy::{
    CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX, clamp_menu_origin, menu_item_height, menu_min_width,
    menu_padding_y, menu_viewport_margin,
};
use nativeview_context_menu::{
    AccessoryPlacementInput, ContextMenuEventBufExt, DEFAULT_ACCESSORY_SIZE,
    DEFAULT_ACCESSORY_STACK_GAP, DEFAULT_PREVIEW_SIZE, DEFAULT_STACK_GAP, MenuElementSize,
    MenuPopup, MenuRowKind, MenuSession, MenuStackInput, PreviewSize, active_level_with_size,
    compute_menu_stack,
};
use nativeview_layout::overlay::Point;
use nativeview_store::{NodeId, NodeStore, Rgba};
use nativeview_tables::tables::is_node_rtl;

use crate::cascade::CascadePanel;
pub use crate::layout::{
    ContextMenuHit, PlacedAccessory, PlacedChildHit, PlacedPreview, SkiaMenuRow,
};
use crate::layout::{
    compute_accessory_child_hits, estimate_node_size, hit_row, layout_rows, rescale_child_hits,
};

/// Live interactive popup state managed by [`crate::ContextMenuSkiaSystem`].
#[derive(Debug, Clone)]
pub struct ContextMenuPopupState {
    /// The open menu's tree, navigation path, preview, accessories, dismiss revision, and deferred
    /// bookkeeping.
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
    /// Viewport-clamped lifted preview surface, when `spec.preview` has a `custom_node_id`.
    pub preview: Option<PlacedPreview>,
    /// Viewport-clamped companion [`nativeview_context_menu::MenuAccessory`] overlays.
    pub accessories: Vec<PlacedAccessory>,
    /// Side-by-side desktop cascading submenu panel opened on pointer hover.
    pub cascade: Option<CascadePanel>,
    /// Original open anchor X preserved across submenu/deferred relayouts.
    anchor_x: f32,
    /// Original open anchor Y preserved across submenu/deferred relayouts.
    anchor_y: f32,
    /// Resolved RTL layout direction for `Leading`/`Trailing` accessory placement.
    is_rtl: bool,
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
        let is_rtl = is_node_rtl(store, node);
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
            preview: None,
            accessories: Vec::new(),
            cascade: None,
            anchor_x: x,
            anchor_y: y,
            is_rtl,
            last_pointer: None,
        };
        st.rebuild_layout_with_store(Some(store));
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

    /// Hit-tests `(x, y)` against the entire open context menu overlay stack: cascade panel,
    /// primary menu panel, interactive [`PlacedAccessory`] overlays (skipping non-interactive
    /// ones), and lifted [`PlacedPreview`].
    pub fn hit_test_stack(&self, x: f32, y: f32) -> Option<ContextMenuHit> {
        if let Some(cas) = self.cascade.as_ref()
            && let Some(row_index) = cas.hit_test(x, y)
        {
            return Some(ContextMenuHit::CascadeRow {
                submenu_id: cas.submenu_id,
                row_index,
            });
        }
        if let Some(idx) = self.hit_test(x, y) {
            return Some(ContextMenuHit::MenuRow(idx));
        }
        for acc in self.accessories.iter().rev() {
            if let Some(target_node) = acc.hit_target(x, y) {
                return Some(ContextMenuHit::Accessory {
                    accessory_node: acc.node_id,
                    target_node,
                });
            }
        }
        if let Some(pv) = self.preview
            && pv.contains(x, y)
        {
            return Some(ContextMenuHit::Preview(pv.node_id));
        }
        None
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
                let (kids, elem_size) = active_level_with_size(
                    &self.session.items,
                    self.session.preferred_element_size,
                    &sub_path,
                );
                let trigger_y = self.origin_y + self.rows[idx].y;
                self.cascade = Some(CascadePanel::build(
                    id,
                    kids,
                    elem_size,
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
    ///
    /// - Hits inside an interactive [`PlacedAccessory`] dispatch `InteractionEvent::Press` to the
    ///   accessory's target `NodeId` and keep the menu open (until `dismiss_revision` bumps or
    ///   the user dismisses).
    /// - Hits inside [`PlacedPreview`] emit `ContextMenuEvent::PreviewCommit`, `WillClose`, and
    ///   `DidClose`, then close.
    /// - Hits outside the interactive stack (including non-interactive accessories) light-dismiss.
    pub fn handle_pointer_down(
        &mut self,
        x: f32,
        y: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        match self.hit_test_stack(x, y) {
            Some(ContextMenuHit::CascadeRow {
                submenu_id: cas_sub_id,
                row_index: cidx,
            }) => {
                let Some(row) = self.cascade.as_ref().and_then(|c| c.rows.get(cidx).cloned()) else {
                    return true;
                };
                self.cascade = None;
                self.last_pointer = None;
                if matches!(row.kind, MenuRowKind::Submenu { .. }) {
                    self.session.submenu_path.push(cas_sub_id);
                }
                self.activate_row_kind(row.kind, surface, timestamp, events)
            }
            Some(ContextMenuHit::MenuRow(idx)) => {
                self.cascade = None;
                self.last_pointer = None;
                self.activate_row(idx, surface, timestamp, events)
            }
            Some(ContextMenuHit::Accessory { target_node, .. }) => {
                self.cascade = None;
                self.last_pointer = None;
                events.push_press(surface, target_node, timestamp, x, y);
                true
            }
            Some(ContextMenuHit::Preview(_)) => {
                self.cascade = None;
                self.last_pointer = None;
                events.push_context_menu_preview_commit(surface, self.session.node, timestamp);
                events.push_context_menu_will_close(surface, self.session.node, timestamp);
                events.push_context_menu_did_close(surface, self.session.node, timestamp);
                false
            }
            None => {
                self.cascade = None;
                self.last_pointer = None;
                events.push_context_menu_will_close(surface, self.session.node, timestamp);
                events.push_context_menu_did_close(surface, self.session.node, timestamp);
                false
            }
        }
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
                if let Some(idx) = self.active_row {
                    match self.rows.get(idx).map(|r| &r.kind) {
                        Some(MenuRowKind::Submenu { id, .. }) => {
                            let sub_id = *id;
                            self.session.submenu_path.push(sub_id);
                            self.relayout();
                            self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
                        }
                        Some(MenuRowKind::Action {
                            element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium),
                            ..
                        }) => {
                            let target_sz = *sz;
                            if let Some(next) = ((idx + 1)..self.rows.len()).find(|&i| {
                                matches!(self.rows[i].kind, MenuRowKind::Action { element_size, .. } if element_size == target_sz)
                                    && self.rows[i].kind.is_interactive()
                            }) && self.rows[idx + 1..=next].iter().all(|r| {
                                matches!(r.kind, MenuRowKind::Action { element_size, .. } if element_size == target_sz)
                            }) {
                                self.active_row = Some(next);
                            }
                        }
                        _ => {}
                    }
                }
                true
            }
            "ArrowLeft" => {
                if let Some(idx) = self.active_row
                    && let Some(MenuRowKind::Action {
                        element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium),
                        ..
                    }) = self.rows.get(idx).map(|r| &r.kind)
                {
                    let target_sz = *sz;
                    if let Some(prev) = (0..idx).rev().find(|&i| {
                        matches!(self.rows[i].kind, MenuRowKind::Action { element_size, .. } if element_size == target_sz)
                            && self.rows[i].kind.is_interactive()
                    }) && self.rows[prev..idx].iter().all(|r| {
                        matches!(r.kind, MenuRowKind::Action { element_size, .. } if element_size == target_sz)
                    }) {
                        self.active_row = Some(prev);
                        return true;
                    }
                }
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
        self.relayout_with_store(None);
    }

    fn relayout_with_store(&mut self, store: Option<&NodeStore>) {
        self.cascade = None;
        self.last_pointer = None;
        self.rebuild_layout_with_store(store);
    }

    fn rebuild_layout_with_store(&mut self, store: Option<&NodeStore>) {
        let mut kinds = Vec::new();
        self.session.level_rows(&mut kinds);
        let titled = self.session.submenu_path.is_empty() && !self.session.title.is_empty();
        let laid = layout_rows(kinds, menu_padding_y(), titled, 16);
        self.rows = laid.rows;
        let item_h = menu_item_height();
        self.width = laid.width;
        self.height = (laid.bottom + menu_padding_y()).max(item_h);

        let custom_preview = self
            .session
            .preview
            .and_then(|pv| pv.custom_node_id.or(pv.target_node_id).map(|nid| (nid, pv)));
        if custom_preview.is_none() && self.session.accessories.is_empty() {
            let (cx, cy) = clamp_menu_origin(
                self.anchor_x,
                self.anchor_y,
                self.width,
                self.height,
                self.view_w,
                self.view_h,
            );
            self.origin_x = cx;
            self.origin_y = cy;
            self.preview = None;
            self.accessories.clear();
            return;
        }

        let margin = menu_viewport_margin();
        let preview_size = custom_preview.map(|(pv_nid, pv)| {
            let fallback = self
                .preview
                .filter(|prev| prev.node_id == pv_nid)
                .map_or(DEFAULT_PREVIEW_SIZE, |prev| (prev.width, prev.height));
            let est = store.map_or(fallback, |s| estimate_node_size(s, pv_nid, DEFAULT_PREVIEW_SIZE));
            let w = if pv.width.is_finite() && pv.width > 0.0 {
                pv.width
            } else if pv.size_mode == PreviewSize::Stretch {
                let avail_vw = (self.view_w - 2.0 * margin).max(0.0);
                if avail_vw > 0.0 {
                    self.width.max(est.0).min(avail_vw)
                } else {
                    self.width.max(est.0)
                }
            } else {
                est.0
            };
            let h = if pv.height.is_finite() && pv.height > 0.0 { pv.height } else { est.1 };
            (w, h)
        });

        let acc_inputs: Vec<AccessoryPlacementInput> = self
            .session
            .accessories
            .iter()
            .enumerate()
            .map(|(idx, acc)| {
                let prev_sz = self
                    .accessories
                    .iter()
                    .find(|p| p.node_id == acc.node_id)
                    .map_or(DEFAULT_ACCESSORY_SIZE, |p| (p.width, p.height));
                let size = store
                    .map_or(prev_sz, |s| estimate_node_size(s, acc.node_id, DEFAULT_ACCESSORY_SIZE));
                AccessoryPlacementInput {
                    key: idx,
                    location: acc.location,
                    edge: acc.edge,
                    alignment: acc.alignment,
                    offset_x: acc.offset_x,
                    offset_y: acc.offset_y,
                    size,
                }
            })
            .collect();

        let stack = compute_menu_stack(&MenuStackInput {
            anchor_point: Some((self.anchor_x, self.anchor_y)),
            trigger_rect: None,
            viewport: Some((self.view_w, self.view_h)),
            viewport_margin: menu_viewport_margin(),
            stack_gap: DEFAULT_STACK_GAP,
            accessory_stack_gap: DEFAULT_ACCESSORY_STACK_GAP,
            menu_size: (self.width, self.height),
            preview_size,
            accessories: &acc_inputs,
            is_rtl: self.is_rtl,
        });

        self.origin_x = stack.menu.x;
        self.origin_y = stack.menu.y;
        self.preview = match (custom_preview, stack.preview) {
            (Some((pv_nid, pv)), Some(r)) => {
                let border_radius = if pv.border_radius.is_finite() && pv.border_radius >= 0.0 {
                    pv.border_radius
                } else {
                    f32::from(CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX)
                };
                Some(PlacedPreview {
                    node_id: pv_nid,
                    x: r.x,
                    y: r.y,
                    width: r.w,
                    height: r.h,
                    border_radius,
                    background_color: pv.background_color.map(Rgba),
                })
            }
            _ => None,
        };

        let prev_accs = std::mem::take(&mut self.accessories);
        self.accessories = self
            .session
            .accessories
            .iter()
            .enumerate()
            .filter_map(|(idx, acc)| {
                let (_, r) = stack.accessories.iter().find(|(k, _)| *k == idx)?;
                let child_hits = if !acc.interactive {
                    Vec::new()
                } else if let Some(s) = store {
                    compute_accessory_child_hits(s, acc.node_id, *r)
                } else if let Some(old) = prev_accs.iter().find(|p| p.node_id == acc.node_id) {
                    rescale_child_hits(&old.child_hits, old.rect(), *r)
                } else {
                    Vec::new()
                };
                Some(PlacedAccessory {
                    node_id: acc.node_id,
                    x: r.x,
                    y: r.y,
                    width: r.w,
                    height: r.h,
                    interactive: acc.interactive,
                    child_hits,
                })
            })
            .collect();
    }
}

impl MenuPopup for ContextMenuPopupState {
    #[inline]
    fn session_mut(&mut self) -> &mut MenuSession {
        &mut self.session
    }

    /// Re-reads `ContextMenuSpec`, `ContextMenuDeferred`, and `dismiss_revision` from `store` so
    /// live deferred items replace placeholders and programmatic dismissal closes the popup.
    fn sync_from_store(&mut self, store: &NodeStore) -> bool {
        if !self.session.sync_from_store(store) {
            return false;
        }
        self.is_rtl = is_node_rtl(store, self.session.node);
        self.relayout_with_store(Some(store));
        if self
            .active_row
            .is_none_or(|i| i >= self.rows.len() || !self.rows[i].kind.is_interactive())
        {
            self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
        }
        true
    }
}
