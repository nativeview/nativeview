//! Per-node `LayoutEvent::Layout` and size-only `LayoutEvent::Resize` emission on [`LaidOutScene`].
//!
//! Backed by `nativeview_store::SurfaceEventTracker` for O(1) zero-listener early exit (skipping
//! tree walks even on `changed_rects() == None` fallback engines) and a dense per-`NodeId::index()`
//! scratch cache of last-emitted `(width, height)` so `LayoutEvent::Resize` suppresses pure
//! `(x, y)` translation shifts and sub-pixel jitter with zero steady-state allocations.

use nativeview_abi::{
    EventBatchBuf, EventSet, LayoutEvent, LayoutEventInput, NodeId, ScrollEventInput, SurfaceId,
    TimestampUs,
};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeStore, NvTable};
use nativeview_tables::tables::{Display, Layout as NvLayout};

use crate::StoreLayoutEngine;

use super::{LaidOutScene, OverlayState};
use super::style_cascade::StyleCascade;

/// Sub-pixel hysteresis threshold in CSS/logical pixels shared with Web `ResizeObserver`:
/// subsequent `LayoutEvent::Resize` observations with `|new_w - old_w| < 0.25 && |new_h - old_h| < 0.25`
/// are suppressed. The initial measurement for a newly subscribed node always emits.
pub const LAYOUT_HYSTERESIS_PX: f32 = 0.25;

/// The rect a layout listener observes for `id`: its committed absolute pre-scroll layout box,
/// except that a node in an open top-layer overlay reports where the overlay is placed (the
/// resolved top-layer box, which never scrolls), as the browser's client rect does. Without this
/// an anchored popover / hover card reported its unplaced `(0, 0)` origin on every core-overlay
/// host, so geometry built from it (the hover corridor) pointed at the wrong place.
pub(crate) fn listener_rect(
    store: &NodeStore,
    overlays: &OverlayState,
    layout_of: impl Fn(NodeId) -> Option<LayoutRect>,
    id: NodeId,
) -> Option<LayoutRect> {
    let mut rect = layout_of(id)?;
    if overlays.open_overlays().is_empty() {
        return Some(rect);
    }
    let mut cur = Some(id);
    for _ in 0..crate::MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        if let Some(ro) = overlays.get(n) {
            let base = layout_of(n)?;
            rect.x += ro.origin_x - base.x;
            rect.y += ro.origin_y - base.y;
            break;
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    Some(rect)
}

/// Per-`NodeId::index()` `LayoutEvent::Resize` baseline and latest emitted size, keyed by
/// `node` (generation-safe against slot reuse) and `layout_commit_epoch` so repeated listener
/// scans within the same commit (e.g. `HeadlessBackend::commit_with` followed by
/// `scene.push_changed_layout_events`) stay idempotent.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ResizeTrackSlot {
    node: NodeId,
    prev_w: f32,
    prev_h: f32,
    cur_w: f32,
    cur_h: f32,
    epoch: u64,
}

impl ResizeTrackSlot {
    pub(crate) const UNEMITTED: Self = Self {
        node: NodeId::NULL,
        prev_w: f32::NAN,
        prev_h: f32::NAN,
        cur_w: f32::NAN,
        cur_h: f32::NAN,
        epoch: 0,
    };
}

#[inline]
fn layout_listener_set(store: &NodeStore, id: NodeId) -> EventSet<LayoutEvent> {
    EventSet::<LayoutEvent>::from_raw(store.node_events_mask(NvLayout::slot(), id))
}

#[inline]
fn check_resize_changed(
    last_resize_sizes: &mut Vec<ResizeTrackSlot>,
    cap: usize,
    commit_epoch: u64,
    id: NodeId,
    r: LayoutRect,
) -> bool {
    if !r.width.is_finite() || !r.height.is_finite() {
        return false;
    }
    let w = r.width.max(0.0);
    let h = r.height.max(0.0);
    let idx = id.index();
    let mut slot = last_resize_sizes
        .get(idx)
        .copied()
        .filter(|s| s.node == id)
        .unwrap_or(ResizeTrackSlot::UNEMITTED);
    let (base_w, base_h) = if slot.epoch == commit_epoch {
        (slot.prev_w, slot.prev_h)
    } else {
        (slot.cur_w, slot.cur_h)
    };
    let changed = base_w.is_nan()
        || (w - base_w).abs() >= LAYOUT_HYSTERESIS_PX
        || (h - base_h).abs() >= LAYOUT_HYSTERESIS_PX;
    if changed {
        if last_resize_sizes.len() <= idx {
            last_resize_sizes.resize(cap.max(idx + 1), ResizeTrackSlot::UNEMITTED);
        }
        if slot.epoch != commit_epoch {
            slot.prev_w = slot.cur_w;
            slot.prev_h = slot.cur_h;
            slot.epoch = commit_epoch;
        }
        slot.node = id;
        slot.cur_w = w;
        slot.cur_h = h;
        last_resize_sizes[idx] = slot;
    }
    changed
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Incrementally syncs `NvLayout` event listener counts and invalidates cached `Resize`
    /// sizes on store adoption/reset, node removal, `Layout` table detach, `Display::None`
    /// transitions, or `LayoutEvent::Resize` attach/detach.
    pub(crate) fn sync_layout_listeners(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let store_id = super::LayoutStoreInstanceId(store.instance_id());
        if self.layout_listeners_store_id != store_id {
            self.layout_listeners_store_id = store_id;
            self.last_resize_sizes.fill(ResizeTrackSlot::UNEMITTED);
            self.layout_listeners.seed_table::<NvLayout>(store);
            self.seed_visibility_listeners(store);
            return;
        }
        let resize_bit = 1u32 << LayoutEvent::Resize.event_id().raw();
        self.sync_visibility_observer_changes(changes);
        let cascade = StyleCascade {
            responsive: &self.layout,
            interaction: Some(&self.interaction),
            inert: Some(&self.overlays),
        };
        let last_sizes = &mut self.last_resize_sizes;
        if !last_sizes.is_empty() {
            for &id in &changes.removed {
                let idx = id.index();
                if idx < last_sizes.len() {
                    last_sizes[idx] = ResizeTrackSlot::UNEMITTED;
                }
            }
            if let Some(tc) = changes.table(NvLayout::slot()) {
                let disp_bit = 1u32 << NvLayout::DISPLAY.word();
                for (id, dirty_mask) in tc.iter() {
                    if (dirty_mask & disp_bit) != 0 {
                        let idx = id.index();
                        if idx < last_sizes.len()
                            && cascade.display(store, id) == Display::None
                        {
                            last_sizes[idx] = ResizeTrackSlot::UNEMITTED;
                        }
                    }
                }
            }
        }
        let vis_states = &mut self.visibility_states;
        let vis_nodes = &mut self.visibility_nodes;
        for &id in &changes.created {
            super::visibility::on_visibility_node_created(vis_states, vis_nodes, store, id);
        }
        self.layout_listeners
            .sync_table::<NvLayout>(store, changes, |id, old_mask, new_mask| {
                if ((old_mask ^ new_mask) & resize_bit) != 0 {
                    let idx = id.index();
                    if idx < last_sizes.len() {
                        last_sizes[idx] = ResizeTrackSlot::UNEMITTED;
                    }
                }
                super::visibility::on_visibility_listener_mask_changed(
                    vis_states, vis_nodes, id, old_mask, new_mask,
                );
            });
    }

    /// Visits every live node carrying a `LayoutEvent::Layout` or `LayoutEvent::Resize` listener
    /// whose geometry changed during the latest layout pass (or whose [`NvLayout`] row changed in
    /// `changes`).
    ///
    /// Returns `0` in O(1) with zero tree walks when no live node subscribes to either event.
    /// `LayoutEvent::Resize` is included in the emitted [`EventSet`] only when `(width, height)`
    /// changed by at least [`LAYOUT_HYSTERESIS_PX`] (or on initial emit after subscribing),
    /// suppressing pure `(x, y)` translation shifts. Deduplicated in O(1) via generation-stamped
    /// marks and reusing internal scratch buffers (0 steady-state allocs).
    pub fn for_each_changed_layout_listener(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        mut f: impl FnMut(NodeId, LayoutRect, EventSet<LayoutEvent>),
    ) -> usize {
        if !self.layout_listeners.has_active_of::<NvLayout>(LayoutEvent::Layout)
            && !self.layout_listeners.has_active_of::<NvLayout>(LayoutEvent::Resize)
        {
            return 0;
        }
        let layout_changes = changes.table(NvLayout::slot());
        if !self.last_layout_ran && layout_changes.is_none() {
            return 0;
        }
        let cap = store.capacity();
        let commit_epoch = self.layout_commit_epoch;
        let mut emitted = 0usize;

        #[inline]
        fn emit_candidate(
            store: &NodeStore,
            layout_rect: Option<LayoutRect>,
            last_resize_sizes: &mut Vec<ResizeTrackSlot>,
            cap: usize,
            commit_epoch: u64,
            id: NodeId,
            f: &mut impl FnMut(NodeId, LayoutRect, EventSet<LayoutEvent>),
        ) -> usize {
            let listeners = layout_listener_set(store, id);
            if listeners.is_empty() {
                return 0;
            }
            let Some(r) = layout_rect else {
                let idx = id.index();
                if idx < last_resize_sizes.len() {
                    last_resize_sizes[idx] = ResizeTrackSlot::UNEMITTED;
                }
                return 0;
            };
            let mut emit = EventSet::<LayoutEvent>::EMPTY;
            if listeners.contains(LayoutEvent::Layout) {
                emit |= LayoutEvent::Layout;
            }
            if listeners.contains(LayoutEvent::Resize)
                && check_resize_changed(last_resize_sizes, cap, commit_epoch, id, r)
            {
                emit |= LayoutEvent::Resize;
            }
            if emit.is_empty() {
                return 0;
            }
            f(id, r, emit);
            emit.len() as usize
        }

        if self.last_layout_ran {
            let rects_opt: Option<&[NodeId]> = match self.commit_changed_override {
                None => self.layout.changed_rects(),
                Some(true) => Some(self.commit_changed_rects.as_slice()),
                Some(false) => None,
            };
            match rects_opt {
                Some(rects) => {
                    if let Some(td) = layout_changes {
                        self.layout_emit_epoch = self.layout_emit_epoch.wrapping_add(1);
                        if self.layout_emit_epoch == 0 {
                            self.layout_emit_marks.fill(0);
                            self.layout_emit_epoch = 1;
                        }
                        let epoch = self.layout_emit_epoch;
                        let marks = &mut self.layout_emit_marks;
                        let last_sizes = &mut self.last_resize_sizes;
                        let layout = &self.layout;
                        let overlays = &self.overlays;
                        for &id in rects.iter().chain(&td.nodes) {
                            if !store.is_live(id) || layout_listener_set(store, id).is_empty() {
                                continue;
                            }
                            let idx = id.index();
                            if marks.len() <= idx {
                                marks.resize(cap.max(idx + 1), 0);
                            }
                            if marks[idx] == epoch {
                                continue;
                            }
                            marks[idx] = epoch;
                            emitted += emit_candidate(
                                store,
                                listener_rect(store, overlays, |n| layout.layout_of(n), id),
                                last_sizes,
                                cap,
                                commit_epoch,
                                id,
                                &mut f,
                            );
                        }
                    } else {
                        let last_sizes = &mut self.last_resize_sizes;
                        let layout = &self.layout;
                        let overlays = &self.overlays;
                        for &id in rects {
                            if store.is_live(id) {
                                emitted += emit_candidate(
                                    store,
                                    listener_rect(store, overlays, |n| layout.layout_of(n), id),
                                    last_sizes,
                                    cap,
                                    commit_epoch,
                                    id,
                                    &mut f,
                                );
                            }
                        }
                    }
                }
                None => {
                    if store.is_live(NodeId::ROOT) {
                        self.layout_dfs_scratch.clear();
                        self.layout_dfs_scratch.push(NodeId::ROOT);
                        while let Some(id) = self.layout_dfs_scratch.pop() {
                            if store.is_live(id) {
                                emitted += emit_candidate(
                                    store,
                                    listener_rect(store, &self.overlays, |n| self.layout.layout_of(n), id),
                                    &mut self.last_resize_sizes,
                                    cap,
                                    commit_epoch,
                                    id,
                                    &mut f,
                                );
                            }
                            for &cid in store.children(id).iter().rev() {
                                self.layout_dfs_scratch.push(cid);
                            }
                        }
                    }
                }
            }
        } else if let Some(td) = layout_changes {
            let last_sizes = &mut self.last_resize_sizes;
            let layout = &self.layout;
            let overlays = &self.overlays;
            for &id in &td.nodes {
                if store.is_live(id) {
                    emitted += emit_candidate(
                        store,
                        listener_rect(store, overlays, |n| layout.layout_of(n), id),
                        last_sizes,
                        cap,
                        commit_epoch,
                        id,
                        &mut f,
                    );
                }
            }
        }
        emitted
    }

    /// The box of `id` in its surface, or where the words of an inline node stand in their paragraph.
    fn box_or_words(&self, store: &NodeStore, id: NodeId) -> Option<LayoutRect> {
        self.resolve_box_and_target_rect_with_rect(store, id, &|_, rect| rect).map(|(_, rect, _)| rect)
    }

    /// `LayoutEvent::Layout` for the words inside of every paragraph that layout has moved or sized, or whose text has changed:
    /// words can move inside of a paragraph that keeps its box.
    fn push_words_layout_events(
        &mut self, store: &NodeStore, surface: SurfaceId, timestamp: TimestampUs, out: &mut EventBatchBuf,
    ) -> usize {
        if !self.layout_listeners.has_active_of::<NvLayout>(LayoutEvent::Layout) {
            return 0;
        }
        let mut words = std::mem::take(&mut self.layout_dfs_scratch);
        words.clear();
        let changed = match self.commit_changed_override {
            None => self.layout.changed_rects(),
            Some(true) => Some(self.commit_changed_rects.as_slice()),
            Some(false) => None,
        };
        let paragraph = |id: &NodeId| store.is_live(*id) && store.is_inline_context_root(*id);
        words.extend(self.changed_paragraphs().iter().copied().filter(paragraph));
        match changed {
            _ if !self.last_layout_ran => {}
            Some(changed) => words.extend(changed.iter().copied().filter(paragraph)),
            None => words.extend(store.live_nodes().filter(paragraph)),
        }
        words.sort_unstable();
        words.dedup();
        let mut emitted = 0usize;
        while let Some(id) = words.pop() {
            words.extend_from_slice(store.children(id));
            if store.is_inline(id)
                && layout_listener_set(store, id).contains(LayoutEvent::Layout)
                && let Some(r) = listener_rect(store, &self.overlays, |n| self.box_or_words(store, n), id)
            {
                out.push_layout(LayoutEventInput { surface, node: id, timestamp, x: r.x, y: r.y, width: r.width, height: r.height });
                emitted += 1;
            }
        }
        self.layout_dfs_scratch = words;
        emitted
    }

    /// Appends `LayoutEvent::{Layout, Resize, Visibility}` events using live [`super::hit::HitOverrides`].
    pub fn push_changed_layout_events_with_overrides(
        &mut self, store: &NodeStore, changes: &ChangeSet, surface: SurfaceId,
        timestamp: TimestampUs, ov: &impl super::hit::HitOverrides, out: &mut EventBatchBuf,
    ) -> usize {
        let mut resized_scrollers = std::mem::take(&mut self.resized_scrollers_scratch);
        resized_scrollers.clear();
        let emitted = self.for_each_changed_layout_listener(store, changes, |id, r, events| {
            if events.contains(LayoutEvent::Layout) {
                out.push_layout(LayoutEventInput { surface, node: id, timestamp, x: r.x, y: r.y, width: r.width, height: r.height });
            }
            if events.contains(LayoutEvent::Resize) {
                out.push_resize(surface, id, timestamp, r.width.max(0.0), r.height.max(0.0));
                if store.try_row::<nativeview_tables::tables::Scroll>(id)
                    .is_some_and(|sc| sc.listeners().contains(nativeview_abi::ScrollEvent::Scroll))
                {
                    resized_scrollers.push(id);
                }
            }
        });
        let emitted = emitted + self.push_words_layout_events(store, surface, timestamp, out);
        let scrolled = self.push_commit_scroll_events(store, changes, &resized_scrollers, surface, timestamp, out);
        resized_scrollers.clear();
        self.resized_scrollers_scratch = resized_scrollers;
        emitted + scrolled + self.push_commit_visibility_events_with_overrides(store, surface, timestamp, ov, out)
    }

    /// Appends `LayoutEvent::{Layout, Resize, Visibility}` events without external compositor overrides.
    #[inline]
    pub fn push_changed_layout_events(
        &mut self, store: &NodeStore, changes: &ChangeSet, surface: SurfaceId,
        timestamp: TimestampUs, out: &mut EventBatchBuf,
    ) -> usize {
        self.push_changed_layout_events_with_overrides(
            store, changes, surface, timestamp, &super::visibility::NoVisibilityOverrides, out,
        )
    }

    /// Emits the offset of every container in `resized`, of those that a commit left at a place that nobody asked for just
    /// then, because their content got shorter or grew or is too short for the request, and of those newly subscribed in
    /// `changes`. Each once, and never as an echo of a `requested_scroll_seq` that is not held. Returns the number of events.
    pub fn push_commit_scroll_events(
        &mut self, store: &NodeStore, changes: &ChangeSet, resized: &[NodeId],
        surface: SurfaceId, timestamp: TimestampUs, out: &mut EventBatchBuf,
    ) -> usize {
        use nativeview_store::NvTable;
        use nativeview_tables::tables::Scroll;
        self.layout_emit_epoch = self.layout_emit_epoch.wrapping_add(1);
        if self.layout_emit_epoch == 0 { self.layout_emit_marks.fill(0); self.layout_emit_epoch = 1; }
        let listens = |id: NodeId| {
            let scroll = store.is_live(id).then(|| store.try_row::<Scroll>(id)).flatten();
            scroll.is_some_and(|sc| sc.listeners().contains(nativeview_abi::ScrollEvent::Scroll))
        };
        let table = changes.table(Scroll::slot());
        for &id in changes.removed.iter().chain(table.iter().flat_map(|tc| &tc.detached)) {
            if let Some(s) = self.scroll_seeded_gen.get_mut(id.index()) { *s = 0; }
        }
        let mut emitted = 0usize;
        let mut untold = std::mem::take(&mut self.scroll.untold);
        for &id in resized.iter().chain(&untold).filter(|id| listens(**id)) {
            emitted += self.push_scroll_offset(store, id, surface, timestamp, out);
        }
        untold.clear();
        self.scroll.untold = untold;
        for &id in table.iter().flat_map(|tc| &tc.nodes) {
            let seeded = self.scroll_seeded_gen.get(id.index()).copied().unwrap_or(0);
            if !listens(id) {
                if let Some(s) = self.scroll_seeded_gen.get_mut(id.index()) { *s = 0; }
            } else if seeded != u32::from(id.generation()) + 1 {
                emitted += self.push_scroll_offset(store, id, surface, timestamp, out);
            }
        }
        emitted
    }

    /// Emits where `node` is, unless this pass did already. Returns the number of events.
    fn push_scroll_offset(
        &mut self, store: &NodeStore, node: NodeId, surface: SurfaceId, timestamp: TimestampUs, out: &mut EventBatchBuf,
    ) -> usize {
        let len = node.index() + 1;
        if self.scroll_seeded_gen.len() < len { self.scroll_seeded_gen.resize(len, 0); }
        if self.layout_emit_marks.len() < len { self.layout_emit_marks.resize(len, 0); }
        self.scroll_seeded_gen[len - 1] = u32::from(node.generation()) + 1;
        let epoch = self.layout_emit_epoch;
        if std::mem::replace(&mut self.layout_emit_marks[len - 1], epoch) == epoch { return 0; }
        let ((x, y), size) = (self.scroll_offset(node), self.scroll_content_size(store, node));
        let (content_width, content_height) = size.unwrap_or((0.0, 0.0));
        let input = ScrollEventInput { surface, node, timestamp, x, y, content_width, content_height };
        out.push_scroll_held(input, self.scroll.is_held(node));
        1
    }
}

#[cfg(all(test, feature = "taffy"))]
mod tests {
    use nativeview_abi::{EventBatchBuf, EventSet, LayoutEvent, SurfaceId, TimestampUs};
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{Display, Layout as NvLayout, register_core_tables};

    use crate::{LaidOutScene, TaffyStoreLayout};

    fn collect_events(batch: &EventBatchBuf) -> Vec<(NodeId, LayoutEvent, f32, f32)> {
        batch
            .as_validated()
            .iter()
            .filter_map(|e| Some((e.node(), e.layout_event()?, e.width(), e.height())))
            .collect()
    }

    #[test]
    fn resize_slot_reuse_resubscribe_display_none_and_reset_adopt_store() {
        register_core_tables();
        let vp = Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 };
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(vp);

        // 1. Mount node `a` with Resize(200, 50).
        let a = {
            let mut tx = store.tx();
            let a = tx.create();
            tx.edit::<NvLayout>(a)
                .width(Length::points(200.0))
                .height(Length::points(50.0))
                .listeners(EventSet::one(LayoutEvent::Resize));
            tx.set_children(NodeId::ROOT, &[a]);
            tx.commit_into(&mut changes);
            a
        };
        scene.commit_frame(&store, &changes);
        let mut out = EventBatchBuf::new();
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
        assert_eq!(collect_events(&out), vec![(a, LayoutEvent::Resize, 200.0, 50.0)]);

        // 2. Unsubscribe -> resubscribe on the same live node WITHOUT changing size or layout.
        {
            let mut tx = store.tx();
            tx.edit::<NvLayout>(a).listeners(EventSet::EMPTY);
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        out.clear();
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
        assert!(out.is_empty());

        {
            let mut tx = store.tx();
            tx.edit::<NvLayout>(a).listeners(EventSet::one(LayoutEvent::Resize));
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        out.clear();
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
        assert_eq!(
            collect_events(&out),
            vec![(a, LayoutEvent::Resize, 200.0, 50.0)],
            "resubscribing on same live node must emit initial Resize"
        );

        // 3. Display::None -> Display::Flex with same (200, 50) EVEN WHEN hidden frame is NOT drained.
        {
            let mut tx = store.tx();
            tx.edit::<NvLayout>(a).display(Display::None);
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        // Intentionally do NOT call push_changed_layout_events while hidden.
        {
            let mut tx = store.tx();
            tx.edit::<NvLayout>(a).display(Display::Flex);
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
        out.clear();
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
        assert_eq!(
            collect_events(&out),
            vec![(a, LayoutEvent::Resize, 200.0, 50.0)],
            "Display::None -> visible with same (w, h) must emit Resize even if hidden frame was undrained"
        );

        // 4. Node slot reuse: remove `a`, commit WITHOUT feeding `removed` to scene, then create `b`
        //    at recycled `a.index()` with a new generation and identical (200, 50) size.
        {
            let mut tx = store.tx();
            tx.remove(a);
            tx.commit_into(&mut ChangeSet::default());
        }
        let b = {
            let mut tx = store.tx();
            let b = tx.create();
            tx.edit::<NvLayout>(b)
                .width(Length::points(200.0))
                .height(Length::points(50.0))
                .listeners(EventSet::one(LayoutEvent::Resize));
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            b
        };
        assert_eq!(b.index(), a.index(), "store must recycle freed slot index");
        assert_ne!(b, a, "recycled slot must have a new generation");
        scene.commit_frame(&store, &changes);
        out.clear();
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
        assert_eq!(
            collect_events(&out),
            vec![(b, LayoutEvent::Resize, 200.0, 50.0)],
            "new node at recycled slot index with same (w, h) must emit initial Resize"
        );

        // 5. scene.reset() followed by commit_frame with ChangeSet::default() must re-seed listeners.
        scene.reset();
        let empty = ChangeSet::default();
        scene.commit_frame(&store, &empty);
        out.clear();
        scene.push_changed_layout_events(&store, &empty, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
        assert_eq!(
            collect_events(&out),
            vec![(b, LayoutEvent::Resize, 200.0, 50.0)],
            "reset() + empty ChangeSet commit must re-seed layout_listeners from store"
        );

        // 6. Adopting a brand-new pre-populated NodeStore (`reset()` + empty `ChangeSet`) must re-seed.
        let mut store2 = NodeStore::new();
        let c = {
            let mut tx = store2.tx();
            let c = tx.create();
            tx.edit::<NvLayout>(c)
                .width(Length::points(120.0))
                .height(Length::points(40.0))
                .listeners(LayoutEvent::Layout | LayoutEvent::Resize);
            tx.set_children(NodeId::ROOT, &[c]);
            tx.commit_into(&mut ChangeSet::default());
            c
        };
        scene.reset();
        scene.commit_frame(&store2, &empty);
        out.clear();
        scene.push_changed_layout_events(&store2, &empty, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
        assert_eq!(
            collect_events(&out),
            vec![
                (c, LayoutEvent::Layout, 120.0, 40.0),
                (c, LayoutEvent::Resize, 120.0, 40.0),
            ],
            "adopting a pre-populated NodeStore with empty ChangeSet must emit Layout and Resize"
        );
    }

    #[test]
    fn layout_events_inside_an_open_overlay_report_its_placed_box() {
        use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 });
        let (ov, child) = {
            let mut tx = store.tx();
            let ov = tx.create();
            let child = tx.create();
            tx.edit::<NvLayout>(ov)
                .width(Length::points(100.0))
                .height(Length::points(40.0))
                .padding_left(Length::points(10.0))
                .listeners(EventSet::one(LayoutEvent::Layout));
            tx.edit::<NvLayout>(child)
                .width(Length::points(20.0))
                .height(Length::points(20.0))
                .listeners(EventSet::one(LayoutEvent::Layout));
            tx.edit::<Overlay>(ov)
                .layer(OverlayLayer::Modal)
                .options(OverlayFlags::OPEN);
            tx.set_children(ov, &[child]);
            tx.set_children(NodeId::ROOT, &[ov]);
            tx.commit_into(&mut changes);
            (ov, child)
        };
        scene.commit_frame(&store, &changes);
        let ro = scene.resolved_overlay(ov).expect("open overlay resolves");
        assert!(ro.origin_x > 0.0 && ro.origin_y > 0.0, "a modal is centered: {ro:?}");
        let mut out = EventBatchBuf::new();
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs::ZERO, &mut out);
        let at = |n: NodeId| {
            out.as_validated().iter().find(|e| e.node() == n).map(|e| (e.x(), e.y())).expect("event")
        };
        assert_eq!(at(ov), (ro.origin_x, ro.origin_y), "the overlay reports its placed origin");
        assert_eq!(at(child), (ro.origin_x + 10.0, ro.origin_y), "descendants move with it");
    }
}
