//! Store synchronization, backend-aware relayout, and RTL-aware panel/extras placement for
//! [`ContextMenuPopupState`].

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_backend_skia::{SkiaBackend, SubtreeScratch};
use nativeview_context_menu::policy::{clamp_menu_origin, menu_viewport_margin};
use nativeview_context_menu::{MenuPopup, MenuSession, StackRect};
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::is_node_rtl;

use crate::layout::layout_rows;
use crate::placement::{SubtreeSource, place_stack_extras, resolve_lifted_preview};
use crate::state::{ContextMenuPopupState, PopupSyncOutcome};

impl ContextMenuPopupState {
    /// Re-measures and re-places panel labels, preview size, trigger rect, and accessories against
    /// live `backend` + `store` (updating viewport bounds and dismissing stale cascades).
    pub(crate) fn refresh_layout_in_backend<L: StoreLayoutEngine>(
        &mut self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
    ) {
        let vp = backend.viewport();
        if vp.width.is_finite() && vp.width > 0.0 && vp.height.is_finite() && vp.height > 0.0 {
            self.view_w = vp.width;
            self.view_h = vp.height;
        }
        self.metrics.is_rtl = is_node_rtl(store, self.session.node);
        self.trigger_rect = backend
            .visual_rect_of(store, self.session.node)
            .filter(|r| r.width > 0.5 && r.height > 0.5)
            .map(|r| StackRect::new(r.x, r.y, r.width, r.height))
            .or(self.trigger_rect);
        self.relayout_with_source(Some(SubtreeSource::Backend(backend, store)));
        self.clamp_active_row();
    }

    /// Refreshes ONLY preview/accessory placement (preserving any open cascading submenu and hover
    /// corridor when menu structure, RTL, viewport, and menu panel geometry did not change).
    /// Returns `true` when placed geometry changed.
    pub(crate) fn refresh_extras_in_backend<L: StoreLayoutEngine>(
        &mut self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
    ) -> bool {
        let next_trig = backend
            .visual_rect_of(store, self.session.node)
            .filter(|r| r.width > 0.5 && r.height > 0.5)
            .map(|r| StackRect::new(r.x, r.y, r.width, r.height))
            .or(self.trigger_rect);
        let trig_changed = next_trig != self.trigger_rect;
        if !trig_changed
            && self.preview.is_none()
            && self.accessories.is_empty()
            && self.session.preview.is_none()
            && self.session.accessories.is_empty()
        {
            return false;
        }
        self.trigger_rect = next_trig;
        let (prev_ox, prev_oy, prev_pv) = (self.origin_x, self.origin_y, self.preview);
        let prev_acc_boxes: Vec<(NodeId, f32, f32, f32, f32, usize)> = self
            .accessories
            .iter()
            .map(|a| (a.node_id, a.x, a.y, a.width, a.height, a.child_hits.len()))
            .collect();
        self.place_current_stack(Some(SubtreeSource::Backend(backend, store)));
        let panel_moved =
            (self.origin_x - prev_ox).abs() > 0.5 || (self.origin_y - prev_oy).abs() > 0.5;
        if panel_moved {
            self.cascade = None;
            self.reset_corridor();
        }
        panel_moved
            || trig_changed
            || self.preview != prev_pv
            || self.accessories.len() != prev_acc_boxes.len()
            || self.accessories.iter().zip(prev_acc_boxes.iter()).any(|(a, &(id, x, y, w, h, n))| {
                a.node_id != id
                    || (a.x - x).abs() > 0.5
                    || (a.y - y).abs() > 0.5
                    || (a.width - w).abs() > 0.5
                    || (a.height - h).abs() > 0.5
                    || a.child_hits.len() != n
            })
    }

    /// Re-reads `ContextMenuSpec`, `ContextMenuDeferred`, and `dismiss_revision` from `store`
    /// while preserving live `backend` layout, scale factor, `MediaEnv`, measure hooks, and trigger
    /// rect. Unrelated commits leave open cascading submenus and hover corridors untouched.
    pub fn sync_from_store_in_backend<L: StoreLayoutEngine>(
        &mut self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        self.sync_from_store_in_backend_outcome(backend, store, surface, timestamp, events)
            != PopupSyncOutcome::Closed
    }

    pub(crate) fn sync_from_store_in_backend_outcome<L: StoreLayoutEngine>(
        &mut self,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> PopupSyncOutcome {
        let prev_title = self.session.title.clone();
        let prev_size = self.session.preferred_element_size;
        let prev_items = self.session.items.clone();
        let prev_preview = self.session.preview;
        let prev_accs = self.session.accessories.clone();
        let alive = self.session.sync_from_store(store);
        if !self.session.flush_events(alive, surface, timestamp, events) {
            return PopupSyncOutcome::Closed;
        }
        let vp = backend.viewport();
        let vp_changed = vp.width.is_finite()
            && vp.width > 0.0
            && vp.height.is_finite()
            && vp.height > 0.0
            && ((vp.width - self.view_w).abs() > 0.5 || (vp.height - self.view_h).abs() > 0.5);
        let rtl_changed = is_node_rtl(store, self.session.node) != self.metrics.is_rtl;
        let trig_changed = backend
            .visual_rect_of(store, self.session.node)
            .filter(|r| r.width > 0.5 && r.height > 0.5)
            .map(|r| StackRect::new(r.x, r.y, r.width, r.height))
            .is_some_and(|r| Some(r) != self.trigger_rect);
        let spec_changed = prev_title != self.session.title
            || prev_size != self.session.preferred_element_size
            || prev_items != self.session.items
            || prev_preview != self.session.preview
            || prev_accs != self.session.accessories;
        if !spec_changed && !vp_changed && !rtl_changed && !trig_changed {
            return PopupSyncOutcome::Unchanged;
        }
        self.refresh_layout_in_backend(backend, store);
        PopupSyncOutcome::Changed
    }

    fn clamp_active_row(&mut self) {
        // Preserve intentional `active_row == None` (e.g. touch-opened menus before movement).
        if let Some(i) = self.active_row
            && (i >= self.rows.len() || !self.rows[i].kind.is_interactive())
        {
            self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
        }
    }

    pub(crate) fn relayout_with_source<L: StoreLayoutEngine>(
        &mut self,
        source: Option<SubtreeSource<'_, L>>,
    ) {
        self.cascade = None;
        self.reset_corridor();
        self.rebuild_layout_with_source(source);
    }

    pub(crate) fn rebuild_layout_with_source<L: StoreLayoutEngine>(
        &mut self,
        source: Option<SubtreeSource<'_, L>>,
    ) {
        let mut kinds = Vec::new();
        self.session.level_rows(&mut kinds);
        let laid = layout_rows(kinds, self.view_w, self.metrics);
        self.rows = laid.rows;
        self.width = laid.width;
        self.height = (laid.bottom + self.metrics.padding_y()).max(self.metrics.item_height());
        self.place_current_stack(source);
    }

    fn place_current_stack<L: StoreLayoutEngine>(&mut self, source: Option<SubtreeSource<'_, L>>) {
        let mut scratch = SubtreeScratch::new();
        let lifted_preview = resolve_lifted_preview(
            source,
            self.session.node,
            self.trigger_rect,
            self.session.preview,
            self.metrics.touch,
            self.implicit_trigger_lift,
            (self.view_w, self.view_h),
            &mut scratch,
        );
        if let Some((_, _, true, _)) = lifted_preview {
            self.implicit_trigger_lift = true;
        }
        if lifted_preview.is_none() && self.session.accessories.is_empty() {
            let margin = menu_viewport_margin();
            let fits_after = self.anchor_x + self.width + margin <= self.view_w;
            let raw_x = if (self.metrics.is_rtl && self.anchor_x - self.width >= margin) || !fits_after
            {
                self.anchor_x - self.width
            } else {
                self.anchor_x
            };
            (self.origin_x, self.origin_y) =
                clamp_menu_origin(raw_x, self.anchor_y, self.width, self.height, self.view_w, self.view_h);
            self.preview = None;
            self.accessories.clear();
            return;
        }
        let prev_accs = std::mem::take(&mut self.accessories);
        let (ox, oy, pv, accs) = place_stack_extras(
            source,
            lifted_preview,
            &self.session.accessories,
            self.preview,
            &prev_accs,
            (self.anchor_x, self.anchor_y),
            self.trigger_rect,
            (self.width, self.height),
            (self.view_w, self.view_h),
            self.metrics.is_rtl,
            self.metrics.touch,
            &mut scratch,
        );
        (self.origin_x, self.origin_y, self.preview, self.accessories) = (ox, oy, pv, accs);
    }
}

impl MenuPopup for ContextMenuPopupState {
    #[inline]
    fn session_mut(&mut self) -> &mut MenuSession {
        &mut self.session
    }

    fn sync_from_store(&mut self, store: &NodeStore) -> bool {
        if !self.session.sync_from_store(store) {
            return false;
        }
        self.metrics.is_rtl = is_node_rtl(store, self.session.node);
        self.relayout_with_source::<TaffyStoreLayout>(Some(SubtreeSource::Store(store)));
        self.clamp_active_row();
        true
    }
}
