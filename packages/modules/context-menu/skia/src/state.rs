//! Interactive Skia popup menu state, pointer hit-testing, and keyboard navigation for
//! `nativeview-context-menu-skia`.

use core::num::NonZeroU32;

use nativeview_abi::{EventBatchBuf, ScrubTarget, SurfaceId, TimestampUs};
use nativeview_backend_skia::SkiaBackend;
use nativeview_context_menu::policy::menu_min_width;
use nativeview_context_menu::{
    ContextMenuEventBufExt, MenuElementSize, MenuRowKind, MenuSession, StackRect,
    active_level_with_size,
};
use nativeview_layout::overlay::{CorridorDecision, HoverCorridor, PointerSample, Rect};
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::is_node_rtl;

use crate::cascade::CascadePanel;
use crate::hit_cache::AccessoryLiveHitCache;
pub use crate::layout::SkiaMenuRow;
use crate::layout::{PanelMetrics, hit_row};
pub use crate::placement::{ContextMenuHit, PlacedAccessory, PlacedChildHit, PlacedPreview};
use crate::placement::{AccessoryHit, SubtreeSource, hit_accessory_in_scratch};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PopupSyncOutcome {
    Closed,
    Unchanged,
    Changed,
}

/// Live interactive popup state managed by [`crate::ContextMenuSkiaSystem`].
#[derive(Debug, Clone)]
pub struct ContextMenuPopupState {
    /// Open menu tree, navigation path, preview, accessories, dismiss revision, and deferred state.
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
    /// Viewport-clamped touch-lifted preview surface.
    pub preview: Option<PlacedPreview>,
    /// Viewport-clamped companion [`nativeview_context_menu::MenuAccessory`] overlays.
    pub accessories: Vec<PlacedAccessory>,
    /// Side-by-side desktop cascading submenu panel opened on pointer hover.
    pub cascade: Option<CascadePanel>,
    pub(crate) anchor_x: f32,
    pub(crate) anchor_y: f32,
    pub(crate) trigger_rect: Option<StackRect>,
    pub(crate) implicit_trigger_lift: bool,
    pub(crate) metrics: PanelMetrics,
    corridor: HoverCorridor,
    last_trigger_sample: Option<PointerSample>,
    last_sample: Option<PointerSample>,
    pending_row: Option<usize>,
}

impl ContextMenuPopupState {
    /// Opens a context menu for `node` from `store` at `(x, y)` clamped inside `(view_w, view_h)`.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        store: &NodeStore, node: NodeId, x: f32, y: f32, view_w: f32, view_h: f32,
        surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> Option<Self> {
        Self::open_with_source::<TaffyStoreLayout>(
            SubtreeSource::Store(store), node, None, x, y, view_w, view_h, surface, timestamp, events, false,
        )
    }

    /// Opens a context menu using the live `backend`'s layout, scale factor, `MediaEnv`,
    /// `TextMeasurer`, `LeafMeasureHook`s, and live trigger rect.
    #[allow(clippy::too_many_arguments)]
    pub fn open_in_backend<L: StoreLayoutEngine>(
        backend: &SkiaBackend<L>, store: &NodeStore, node: NodeId, x: f32, y: f32,
        view_w: f32, view_h: f32, surface: SurfaceId, timestamp: TimestampUs,
        events: &mut EventBatchBuf, touch: bool,
    ) -> Option<Self> {
        let tr = backend.visual_rect_of(store, node)
            .filter(|r| r.width > 0.5 && r.height > 0.5)
            .map(|r| StackRect::new(r.x, r.y, r.width, r.height));
        Self::open_with_source(
            SubtreeSource::Backend(backend, store), node, tr, x, y, view_w, view_h, surface, timestamp, events, touch,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn open_with_source<L: StoreLayoutEngine>(
        source: SubtreeSource<'_, L>, node: NodeId, trigger_rect: Option<StackRect>,
        x: f32, y: f32, view_w: f32, view_h: f32, surface: SurfaceId, timestamp: TimestampUs,
        events: &mut EventBatchBuf, touch: bool,
    ) -> Option<Self> {
        let store = source.store();
        let session = MenuSession::open(store, node, surface, timestamp, events)?;
        let metrics = PanelMetrics { touch, is_rtl: is_node_rtl(store, node) };
        let mut st = Self {
            session, rows: Vec::new(), active_row: None,
            origin_x: x, origin_y: y, width: menu_min_width(), height: 0.0,
            view_w, view_h, preview: None, accessories: Vec::new(), cascade: None,
            anchor_x: x, anchor_y: y, trigger_rect, implicit_trigger_lift: false, metrics,
            corridor: HoverCorridor::default(), last_trigger_sample: None,
            last_sample: None, pending_row: None,
        };
        st.rebuild_layout_with_source(Some(source));
        st.active_row = if touch { None } else { st.rows.iter().position(|r| r.kind.is_interactive()) };
        Some(st)
    }

    /// Re-lays the menu out for touch (touch target rows, scaled type/icons, no initial highlight).
    #[must_use]
    pub fn for_touch(mut self, store: &NodeStore) -> Self {
        self.metrics.touch = true;
        self.rebuild_layout_with_source::<TaffyStoreLayout>(Some(SubtreeSource::Store(store)));
        self.active_row = None;
        self
    }

    /// Whether a finger opened the menu.
    #[inline] #[must_use] pub const fn is_touch(&self) -> bool { self.metrics.touch }
    #[inline] #[must_use] pub(crate) const fn metrics(&self) -> PanelMetrics { self.metrics }
    /// Target node owning this context menu.
    #[inline] pub const fn node(&self) -> NodeId { self.session.node }

    /// Hit-tests `(x, y)` in surface logical px against the popup bounds and returns the row index.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        hit_row(&self.rows, Rect::new(self.origin_x, self.origin_y, self.width, self.height), x, y)
    }

    /// Hit-tests `(x, y)` against the open context menu overlay stack.
    pub fn hit_test_stack(&self, x: f32, y: f32) -> Option<ContextMenuHit> {
        self.hit_test_stack_with(|acc, px, py| acc.hit_outcome(px, py), x, y).0
    }

    /// Live backend-aware variant of [`Self::hit_test_stack`] using the engine's exact transform-,
    /// rounded-clip-, `clip-path`-, and `HookOverrides`-aware subtree walker against a retained
    /// [`AccessoryLiveHitCache`] (zero steady-state allocations).
    pub(crate) fn hit_test_stack_cached<L: StoreLayoutEngine>(
        &self, backend: &SkiaBackend<L>, store: &NodeStore, cache: &AccessoryLiveHitCache, x: f32, y: f32,
    ) -> (Option<ContextMenuHit>, bool) {
        self.hit_test_stack_with(|acc, px, py| {
            cache.scratch_for(acc.node_id)
                .map_or_else(|| acc.hit_outcome(px, py), |s| hit_accessory_in_scratch(backend, store, acc, px, py, s))
        }, x, y)
    }

    /// Live backend-aware variant of [`Self::hit_test_stack`].
    pub fn hit_test_stack_in_backend<L: StoreLayoutEngine>(
        &self, backend: &SkiaBackend<L>, store: &NodeStore, x: f32, y: f32,
    ) -> Option<ContextMenuHit> {
        let mut cache = AccessoryLiveHitCache::default();
        cache.sync_for_popup(self, 0, backend, store);
        self.hit_test_stack_cached(backend, store, &cache, x, y).0
    }

    fn hit_test_stack_with(
        &self, mut test_acc: impl FnMut(&PlacedAccessory, f32, f32) -> AccessoryHit, x: f32, y: f32,
    ) -> (Option<ContextMenuHit>, bool) {
        if let Some(cas) = self.cascade.as_ref() && let Some(row_index) = cas.hit_test(x, y) {
            return (Some(ContextMenuHit::CascadeRow { submenu_id: cas.submenu_id, row_index }), false);
        }
        if let Some(idx) = self.hit_test(x, y) {
            return (Some(ContextMenuHit::MenuRow(idx)), false);
        }
        for acc in self.accessories.iter().rev() {
            match test_acc(acc, x, y) {
                AccessoryHit::Target(target_node) => {
                    return (Some(ContextMenuHit::Accessory { accessory_node: acc.node_id, target_node }), false);
                }
                AccessoryHit::Blocked => return (None, true),
                AccessoryHit::Miss => {}
            }
        }
        if let Some(pv) = self.preview && pv.visible && pv.contains(x, y) {
            return (Some(ContextMenuHit::Preview(pv.node_id)), false);
        }
        (None, false)
    }

    /// What releasing a held pointer at `(x, y)` would activate.
    pub fn scrub_target(&self, x: f32, y: f32) -> Option<ScrubTarget> {
        self.scrub_target_from_hit(self.hit_test_stack(x, y)?)
    }

    /// Live backend-aware variant of [`Self::scrub_target`].
    pub fn scrub_target_in_backend<L: StoreLayoutEngine>(
        &self, backend: &SkiaBackend<L>, store: &NodeStore, x: f32, y: f32,
    ) -> Option<ScrubTarget> {
        self.scrub_target_from_hit(self.hit_test_stack_in_backend(backend, store, x, y)?)
    }

    pub(crate) fn scrub_target_cached<L: StoreLayoutEngine>(
        &self, backend: &SkiaBackend<L>, store: &NodeStore, cache: &AccessoryLiveHitCache, x: f32, y: f32,
    ) -> Option<ScrubTarget> {
        self.scrub_target_from_hit(self.hit_test_stack_cached(backend, store, cache, x, y).0?)
    }

    fn scrub_target_from_hit(&self, hit: ContextMenuHit) -> Option<ScrubTarget> {
        let row = |rows: &[SkiaMenuRow], i: usize, panel: u32| {
            let token = NonZeroU32::new(i as u32 + 1)?.saturating_add(panel);
            rows[i].kind.is_interactive().then_some(ScrubTarget::Host(token))
        };
        match hit {
            ContextMenuHit::MenuRow(i) => row(&self.rows, i, 0),
            ContextMenuHit::CascadeRow { row_index, .. } => row(&self.cascade.as_ref()?.rows, row_index, 1 << 16),
            ContextMenuHit::Accessory { target_node, .. } => Some(ScrubTarget::Node(target_node)),
            ContextMenuHit::Preview(_) => None,
        }
    }

    /// Updates hovered row from pointer coordinates with safe-polygon corridor protection.
    pub fn handle_pointer_move(&mut self, x: f32, y: f32) -> bool { self.handle_pointer_move_at(x, y, 0) }

    /// Updates hovered row from pointer coordinates at monotonic `now_us` with 140ms dwell protection.
    pub fn handle_pointer_move_at(&mut self, x: f32, y: f32, now_us: u64) -> bool {
        let sample = PointerSample::mouse(x, y, now_us);
        self.last_sample = Some(sample);

        let mut cleared_cascade_active = false;
        if let Some(cas) = self.cascade.as_mut() {
            if let Some(cidx) = cas.hit_test(x, y) {
                self.corridor.on_enter_safe_surface();
                self.last_trigger_sample = None;
                self.pending_row = None;
                let next = cas.rows[cidx].kind.is_interactive().then_some(cidx);
                let changed = next != cas.active_row;
                cas.active_row = next;
                return changed;
            }
            cleared_cascade_active = cas.active_row.take().is_some();
        }

        let next = self.hit_test(x, y).filter(|&i| self.rows[i].kind.is_interactive());
        if let Some(cas) = self.cascade.as_ref() {
            let same_sub = next.is_some_and(|i| matches!(self.rows[i].kind, MenuRowKind::Submenu { id, .. } if id == cas.submenu_id));
            if same_sub {
                self.corridor.on_enter_safe_surface();
                self.pending_row = None;
                self.last_trigger_sample = Some(sample);
                let changed = (next != self.active_row) || cleared_cascade_active;
                self.active_row = next;
                return changed;
            }
            let sub_rect = cas.rect();
            if !self.corridor.is_active() && let Some(trig) = self.last_trigger_sample {
                self.corridor.arm(PointerSample { pos: trig.pos, ..sample }, None, Some(sub_rect));
            }
            if self.corridor.is_active() {
                match self.corridor.on_pointer_move(sample, None, Some(sub_rect), &[]) {
                    CorridorDecision::Hold { .. } => { self.pending_row = next; return cleared_cascade_active; }
                    CorridorDecision::InsideTarget => { self.pending_row = None; return cleared_cascade_active; }
                    CorridorDecision::CommitNow | CorridorDecision::Inactive => {}
                }
            }
        }
        self.commit_hover_row(next, Some(sample)) || cleared_cascade_active
    }

    /// Commits a deferred hover transition once the 140ms corridor dwell timer expires at `now_us`.
    pub fn tick_at(&mut self, now_us: u64) -> bool {
        if self.corridor.on_dwell_timeout(now_us) != CorridorDecision::CommitNow { return false; }
        let next = self.pending_row.take();
        self.commit_hover_row(next, self.last_sample)
    }

    /// Remaining corridor dwell budget in milliseconds at `now_us`.
    #[inline]
    pub fn dwell_remaining_ms(&self, now_us: u64) -> Option<u32> { self.corridor.dwell_remaining_ms(now_us) }

    pub(crate) fn reset_corridor(&mut self) {
        self.corridor.reset();
        self.last_trigger_sample = None;
        self.pending_row = None;
    }

    fn commit_hover_row(&mut self, next: Option<usize>, sample: Option<PointerSample>) -> bool {
        self.corridor.reset();
        self.pending_row = None;
        let mut changed = next != self.active_row;
        self.active_row = next;
        if let Some(idx) = next && self.view_w >= 480.0 && let MenuRowKind::Submenu { id, .. } = self.rows[idx].kind {
            self.last_trigger_sample = sample;
            if self.cascade.as_ref().is_none_or(|c| c.submenu_id != id) {
                let mut sub_path = self.session.submenu_path.clone();
                sub_path.push(id);
                let (kids, elem_size) = active_level_with_size(&self.session.items, self.session.preferred_element_size, &sub_path);
                let trigger_y = self.origin_y + self.rows[idx].y;
                self.cascade = Some(CascadePanel::build(
                    id, kids, elem_size, self.origin_x, self.width, trigger_y, self.view_w, self.view_h, self.metrics,
                ));
                changed = true;
            }
        } else if next.is_some() && self.cascade.is_some() {
            self.cascade = None;
            self.last_trigger_sample = None;
            changed = true;
        }
        changed
    }

    /// Handles a pointer click at `(x, y)`. Returns `false` when the menu should close.
    pub fn handle_pointer_down(
        &mut self, x: f32, y: f32, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> bool {
        let (hit, blocked) = self.hit_test_stack_with(|a, px, py| a.hit_outcome(px, py), x, y);
        self.apply_pointer_down::<TaffyStoreLayout>(hit, blocked, None, x, y, surface, timestamp, events)
    }

    /// Backend-aware variant of [`Self::handle_pointer_down`] using live transform/clip hit-testing
    /// and live submenu relayout (keeping `StretchTarget` width exact).
    #[allow(clippy::too_many_arguments)]
    pub fn handle_pointer_down_in_backend<L: StoreLayoutEngine>(
        &mut self, backend: &SkiaBackend<L>, store: &NodeStore, x: f32, y: f32,
        surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> bool {
        let mut cache = AccessoryLiveHitCache::default();
        cache.sync_for_popup(self, 0, backend, store);
        self.handle_pointer_down_cached(backend, store, &cache, x, y, surface, timestamp, events)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_pointer_down_cached<L: StoreLayoutEngine>(
        &mut self, backend: &SkiaBackend<L>, store: &NodeStore, cache: &AccessoryLiveHitCache,
        x: f32, y: f32, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> bool {
        let (hit, blocked) = self.hit_test_stack_cached(backend, store, cache, x, y);
        self.apply_pointer_down(hit, blocked, Some(SubtreeSource::Backend(backend, store)), x, y, surface, timestamp, events)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_pointer_down<L: StoreLayoutEngine>(
        &mut self, hit: Option<ContextMenuHit>, blocked: bool, source: Option<SubtreeSource<'_, L>>,
        x: f32, y: f32, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> bool {
        let cas_row = match hit {
            Some(ContextMenuHit::CascadeRow { row_index, .. }) => {
                self.cascade.as_ref().and_then(|c| c.rows.get(row_index).cloned())
            }
            _ => None,
        };
        self.cascade = None;
        self.reset_corridor();
        if blocked { return true; }
        match hit {
            Some(ContextMenuHit::CascadeRow { submenu_id: cas_sub_id, .. }) => {
                let Some(row) = cas_row else { return true };
                if matches!(row.kind, MenuRowKind::Submenu { .. }) {
                    self.session.submenu_path.push(cas_sub_id);
                }
                self.activate_row_kind(row.kind, source, surface, timestamp, events)
            }
            Some(ContextMenuHit::MenuRow(idx)) => self.activate_row(idx, source, surface, timestamp, events),
            Some(ContextMenuHit::Accessory { target_node, .. }) => {
                events.push_press(surface, target_node, timestamp, x, y);
                true
            }
            Some(ContextMenuHit::Preview(_)) => {
                events.push_context_menu_preview_commit(surface, self.session.node, timestamp);
                events.push_context_menu_will_close(surface, self.session.node, timestamp);
                events.push_context_menu_did_close(surface, self.session.node, timestamp);
                false
            }
            None => {
                events.push_context_menu_will_close(surface, self.session.node, timestamp);
                events.push_context_menu_did_close(surface, self.session.node, timestamp);
                false
            }
        }
    }

    /// Handles a W3C key name. Returns `false` when the menu should close.
    pub fn handle_key(
        &mut self, key: &str, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> bool {
        self.handle_key_with::<TaffyStoreLayout>(None, key, surface, timestamp, events)
    }

    /// Backend-aware variant of [`Self::handle_key`] so submenu transitions recompute live subtrees.
    pub fn handle_key_in_backend<L: StoreLayoutEngine>(
        &mut self, backend: &SkiaBackend<L>, store: &NodeStore, key: &str,
        surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> bool {
        self.handle_key_with(Some(SubtreeSource::Backend(backend, store)), key, surface, timestamp, events)
    }

    fn handle_key_with<L: StoreLayoutEngine>(
        &mut self, source: Option<SubtreeSource<'_, L>>, key: &str,
        surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> bool {
        self.cascade = None;
        self.reset_corridor();
        match key {
            "Escape" => {
                events.push_context_menu_will_close(surface, self.session.node, timestamp);
                events.push_context_menu_did_close(surface, self.session.node, timestamp);
                false
            }
            "ArrowDown" => { self.move_active(1); true }
            "ArrowUp" => { self.move_active(-1); true }
            "Home" => { self.active_row = self.rows.iter().position(|r| r.kind.is_interactive()); true }
            "End" => { self.active_row = self.rows.iter().rposition(|r| r.kind.is_interactive()); true }
            "ArrowRight" => {
                if let Some(idx) = self.active_row {
                    match self.rows.get(idx).map(|r| &r.kind) {
                        Some(MenuRowKind::Submenu { id, .. }) => {
                            self.session.submenu_path.push(*id);
                            self.relayout_with_source(source);
                            self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
                        }
                        Some(MenuRowKind::Action { element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium), .. }) => {
                            if let Some(next) = self.adjacent_compact(idx, *sz, true) { self.active_row = Some(next); }
                        }
                        _ => {}
                    }
                }
                true
            }
            "ArrowLeft" => {
                if let Some(idx) = self.active_row
                    && let Some(MenuRowKind::Action { element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium), .. }) = self.rows.get(idx).map(|r| &r.kind)
                    && let Some(prev) = self.adjacent_compact(idx, *sz, false)
                {
                    self.active_row = Some(prev);
                    return true;
                }
                self.pop_submenu(source);
                true
            }
            "Enter" | " " => self.active_row.is_none_or(|i| self.activate_row(i, source, surface, timestamp, events)),
            _ => true,
        }
    }

    fn adjacent_compact(&self, idx: usize, sz: MenuElementSize, forward: bool) -> Option<usize> {
        let same = |r: &SkiaMenuRow| matches!(r.kind, MenuRowKind::Action { element_size, .. } if element_size == sz);
        if forward {
            let next = ((idx + 1)..self.rows.len()).find(|&i| same(&self.rows[i]) && self.rows[i].kind.is_interactive())?;
            self.rows[idx + 1..=next].iter().all(same).then_some(next)
        } else {
            let prev = (0..idx).rev().find(|&i| same(&self.rows[i]) && self.rows[i].kind.is_interactive())?;
            self.rows[prev..idx].iter().all(same).then_some(prev)
        }
    }

    fn activate_row<L: StoreLayoutEngine>(
        &mut self, idx: usize, source: Option<SubtreeSource<'_, L>>,
        surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> bool {
        let Some(row) = self.rows.get(idx).cloned() else { return true };
        self.activate_row_kind(row.kind, source, surface, timestamp, events)
    }

    fn activate_row_kind<L: StoreLayoutEngine>(
        &mut self, kind: MenuRowKind, source: Option<SubtreeSource<'_, L>>,
        surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf,
    ) -> bool {
        match kind {
            MenuRowKind::Action { id, attributes, .. } if !attributes.is_disabled() => {
                events.push_context_menu_action(surface, self.session.node, timestamp, id);
                if attributes.keeps_menu_presented() { true } else {
                    events.push_context_menu_will_close(surface, self.session.node, timestamp);
                    events.push_context_menu_did_close(surface, self.session.node, timestamp);
                    false
                }
            }
            MenuRowKind::Submenu { id, .. } => {
                self.session.submenu_path.push(id);
                self.relayout_with_source(source);
                self.active_row = self.rows.iter().position(|r| r.kind.is_interactive());
                true
            }
            MenuRowKind::Back { .. } => { self.pop_submenu(source); true }
            _ => true,
        }
    }

    fn pop_submenu<L: StoreLayoutEngine>(&mut self, source: Option<SubtreeSource<'_, L>>) {
        if let Some(closed) = self.session.submenu_path.pop() {
            self.relayout_with_source(source);
            self.active_row = self.rows.iter()
                .position(|r| matches!(r.kind, MenuRowKind::Submenu { id, .. } if id == closed))
                .or_else(|| self.rows.iter().position(|r| r.kind.is_interactive()));
        }
    }

    fn move_active(&mut self, delta: isize) {
        let len = self.rows.len();
        if len == 0 { self.active_row = None; return; }
        let Some(start) = self.active_row else {
            self.active_row = if delta >= 0 { self.rows.iter().position(|r| r.kind.is_interactive()) }
                else { self.rows.iter().rposition(|r| r.kind.is_interactive()) };
            return;
        };
        for step in 1..=len {
            let next = if delta >= 0 { (start + step) % len } else { (start + len - (step % len)) % len };
            if self.rows[next].kind.is_interactive() { self.active_row = Some(next); return; }
        }
    }

    #[inline]
    pub(crate) fn set_preview_visible(&mut self, visible: bool) {
        if let Some(pv) = self.preview.as_mut() {
            pv.visible = visible;
        }
    }
}
