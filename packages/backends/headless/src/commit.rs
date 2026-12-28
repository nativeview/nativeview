//! [`StoreBackend`] commit, diff, and lifecycle implementation for [`HeadlessBackend`].

use std::time::Instant;

use nativeview_abi::table::effect;
use nativeview_abi::{LayoutEvent, LayoutEventInput, ScrollEvent, ScrollEventInput, TimestampUs};
use nativeview_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, Viewport};
use nativeview_layout::{CommitHooks, CommitOutcome, NoCommitHooks, StoreLayoutEngine};
use nativeview_store::{ChangeSet, EventBatchBuf, NodeId, NodeStore, SurfaceId};
use nativeview_tables::tables::{Scroll, TextContent};

use crate::{HeadlessBackend, HeadlessMutation, MAX_TREE_DEPTH};

impl<L: StoreLayoutEngine> HeadlessBackend<L> {
    /// Commits through [`nativeview_layout::LaidOutScene::commit_frame_with`] (the one commit pipeline)
    /// with backend `hooks` and optional mutation-rect diffing, WITHOUT populating `pending_events`
    /// or `pending_layout_entries`. Embedded hosts (e.g. `SkiaBackend`) that collect post-commit
    /// layout/scroll/visibility events directly with live [`nativeview_layout::HitOverrides`] call
    /// this to avoid double visibility scans and undrained `pending_events` growth.
    pub fn commit_scene_with<H: CommitHooks<L>>(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        hooks: &mut H,
    ) -> (BackendApplyStats, CommitOutcome) {
        self.commit_inner(store, changes, hooks, false)
    }

    /// Commits through [`nativeview_layout::LaidOutScene::commit_frame_with`] (the one commit pipeline)
    /// with backend `hooks`, queues changed layout/scroll/visibility events for [`StoreBackend::drain_events`],
    /// and diffs rects for mutation tracking.
    pub fn commit_with<H: CommitHooks<L>>(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        hooks: &mut H,
    ) -> (BackendApplyStats, CommitOutcome) {
        self.commit_inner(store, changes, hooks, true)
    }

    fn commit_inner<H: CommitHooks<L>>(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        hooks: &mut H,
        queue_pending_events: bool,
    ) -> (BackendApplyStats, CommitOutcome) {
        let t0 = Instant::now();
        if self.track_mutations {
            self.last_mutations.clear();
        }

        for &id in &changes.removed {
            let idx = id.index();
            if idx < self.prev_rects.len() {
                self.prev_rects[idx] = (0, LayoutRect::default());
            }
            if idx < self.pending_layout_slots.len() {
                let slot = self.pending_layout_slots[idx];
                if slot != 0 {
                    self.pending_layout_entries[(slot - 1) as usize].0 = NodeId::NULL;
                    self.pending_layout_slots[idx] = 0;
                }
            }
            if self.track_mutations {
                self.last_mutations.push(HeadlessMutation::Remove(id));
            }
        }
        for &id in &changes.created {
            let idx = id.index();
            if idx < self.prev_rects.len() {
                self.prev_rects[idx] = (0, LayoutRect::default());
            }
            if self.track_mutations {
                self.last_mutations
                    .push(HeadlessMutation::Create(id, store.primary_slot(id)));
            }
        }
        if self.track_mutations {
            for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
                if fx & effect::MEASURE != 0
                    && let Some(t) = store.try_row::<TextContent>(id)
                {
                    self.last_mutations.push(HeadlessMutation::UpdateText(
                        id,
                        t.text().to_owned(),
                    ));
                }
                if fx & (effect::PAINT | effect::COMPOSITE) != 0 {
                    self.last_mutations
                        .push(HeadlessMutation::UpdateStyle(id));
                }
            }
        }

        let t_layout = Instant::now();
        let outcome = self.scene.commit_frame_with(store, changes, hooks);
        let laid_out = outcome.layout_ran;
        let layout_us = t_layout.elapsed().as_micros() as u64;
        if queue_pending_events {
            let entries = &mut self.pending_layout_entries;
            let slots = &mut self.pending_layout_slots;
            let mut resized_scrollers = std::mem::take(&mut self.resized_scrollers_scratch);
            resized_scrollers.clear();
            self.scene
                .for_each_changed_layout_listener(store, changes, |id, rect, events| {
                    let idx = id.index();
                    if slots.len() <= idx {
                        slots.resize(store.capacity().max(idx + 1), 0);
                    }
                    let slot = slots[idx];
                    if slot != 0 {
                        let entry = &mut entries[(slot - 1) as usize];
                        entry.1 = rect;
                        entry.2 |= events;
                    } else {
                        entries.push((id, rect, events));
                        slots[idx] = entries.len() as u32;
                    }
                    if events.contains(LayoutEvent::Resize)
                        && store
                            .try_row::<Scroll>(id)
                            .is_some_and(|sc| sc.listeners().contains(ScrollEvent::Scroll))
                    {
                        resized_scrollers.push(id);
                    }
                });
            for &id in &resized_scrollers {
                let (sx, sy) = self.scene.scroll_offset(id);
                let (cw, ch) = self.scene.scroll_content_size(store, id).unwrap_or((0.0, 0.0));
                self.pending_events.push_scroll(ScrollEventInput {
                    surface: self.surface_id,
                    node: id,
                    timestamp: TimestampUs::ZERO,
                    x: sx,
                    y: sy,
                    content_width: cw,
                    content_height: ch,
                });
            }
            self.scene.push_newly_subscribed_scroll_events(
                store,
                changes,
                &resized_scrollers,
                self.surface_id,
                TimestampUs::ZERO,
                &mut self.pending_events,
            );
            resized_scrollers.clear();
            self.resized_scrollers_scratch = resized_scrollers;
            self.scene.push_commit_visibility_events(
                store,
                self.surface_id,
                TimestampUs::ZERO,
                &mut self.pending_events,
            );
        }

        let t_diff = Instant::now();
        if self.track_mutations && laid_out {
            let cap = store.capacity();
            if self.prev_rects.len() < cap {
                self.prev_rects.resize(cap, (0, LayoutRect::default()));
            }
            self.rect_gen = self.rect_gen.wrapping_add(1).max(1);
            let cur_gen = self.rect_gen;
            self.walk_stack.clear();
            if store.is_live(NodeId::ROOT) {
                self.walk_stack.push((NodeId::ROOT, 0));
            }
            while let Some((id, depth)) = self.walk_stack.pop() {
                if depth > MAX_TREE_DEPTH || !store.is_live(id) {
                    continue;
                }
                if let Some(rect) = self.scene.layout_of(id) {
                    let idx = id.index();
                    let (prev_gen, prev_rect) = self.prev_rects[idx];
                    if prev_gen == 0 || prev_rect != rect {
                        self.last_mutations
                            .push(HeadlessMutation::UpdateLayout(id, rect));
                    }
                    self.prev_rects[idx] = (cur_gen, rect);
                }
                for &cid in store.children(id).iter().rev() {
                    self.walk_stack.push((cid, depth + 1));
                }
            }
        }
        let diff_us = t_diff.elapsed().as_micros() as u64;
        let _ = t0;

        let op_count = (changes.created.len()
            + changes.removed.len()
            + changes.touched.len()
            + changes.children.len()) as u32;
        let stats = BackendApplyStats {
            op_count,
            mutation_count: self.last_mutations.len() as u32,
            decode_us: nativeview_abi::DurationUs::ZERO,
            layout_us: nativeview_abi::DurationUs(layout_us),
            diff_us: nativeview_abi::DurationUs(diff_us),
            mount_us: nativeview_abi::DurationUs::ZERO,
        };
        (stats, outcome)
    }
}

impl<L: StoreLayoutEngine> StoreBackend for HeadlessBackend<L> {
    fn name(&self) -> &'static str {
        "headless"
    }

    fn set_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport) {
        self.surface_id = surface_id;
        self.scene.set_viewport(viewport);
    }

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        Ok(self.commit_with(store, changes, &mut NoCommitHooks).0)
    }

    fn drain_events(&mut self, out: &mut EventBatchBuf) {
        // Emit `Layout` and `Resize` BEFORE resize-generated `Scroll` and `Visibility` events,
        // matching `LaidOutScene::push_changed_layout_events` so listeners observe consistent
        // resize -> scroll metric ordering across headless and native hosts.
        if !self.pending_layout_entries.is_empty() {
            for (id, r, events) in self.pending_layout_entries.drain(..) {
                if id != NodeId::NULL {
                    let idx = id.index();
                    if idx < self.pending_layout_slots.len() {
                        self.pending_layout_slots[idx] = 0;
                    }
                    if events.contains(LayoutEvent::Layout) {
                        out.push_layout(LayoutEventInput {
                            surface: self.surface_id,
                            node: id,
                            timestamp: TimestampUs::ZERO,
                            x: r.x,
                            y: r.y,
                            width: r.width,
                            height: r.height,
                        });
                    }
                    if events.contains(LayoutEvent::Resize) {
                        out.push_resize(
                            self.surface_id,
                            id,
                            TimestampUs::ZERO,
                            r.width.max(0.0),
                            r.height.max(0.0),
                        );
                    }
                }
            }
        }
        if !self.pending_events.is_empty() {
            out.extend_from_validated(self.pending_events.as_validated());
            self.pending_events.clear();
        }
    }

    fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        self.scene.layout_of(node_id)
    }

    #[inline]
    fn host_text_measurer(&self) -> Option<nativeview_engine::HostTextMeasurer> {
        Some(self.host_measurer.clone())
    }

    fn reset(&mut self) {
        self.scene.reset();
        self.prev_rects.clear();
        self.rect_gen = 0;
        self.last_mutations.clear();
        self.pending_events.clear();
        self.pending_layout_entries.clear();
        self.pending_layout_slots.clear();
        self.resized_scrollers_scratch.clear();
    }
}

#[cfg(test)]
mod tests {
    nativeview_test_support::install_counting_allocator!();

    use nativeview_abi::{EventBatchBuf, LayoutEvent, ScrollEvent, SurfaceId};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{FlexDirection, Layout, Scroll, ScrollAxes, register_core_tables};
    use nativeview_test_support::measure_allocs;

    use crate::HeadlessBackend;

    #[test]
    fn commit_reuses_resized_scrollers_scratch_for_16_17_and_32_simultaneous_scrollers() {
        register_core_tables();
        for count in [16usize, 17, 32] {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            let scrollers = {
                let mut tx = store.tx();
                tx.edit::<Layout>(NodeId::ROOT)
                    .width(Length::points(400.0))
                    .height(Length::points(4000.0))
                    .flex_direction(FlexDirection::Column);
                let mut ids = Vec::with_capacity(count);
                for _ in 0..count {
                    let sc = tx.create();
                    let child = tx.create();
                    tx.edit::<Layout>(sc)
                        .width(Length::points(200.0))
                        .height(Length::points(60.0))
                        .flex_shrink(0.0)
                        .listen(LayoutEvent::Resize);
                    tx.edit::<Scroll>(sc)
                        .axes(ScrollAxes::Vertical)
                        .listen(ScrollEvent::Scroll);
                    tx.edit::<Layout>(child)
                        .width(Length::points(200.0))
                        .height(Length::points(240.0))
                        .flex_shrink(0.0);
                    tx.set_children(sc, &[child]);
                    ids.push(sc);
                }
                tx.set_children(NodeId::ROOT, &ids);
                tx.commit_into(&mut changes);
                ids
            };
            let mut backend = HeadlessBackend::new().with_mutation_tracking(false);
            backend.set_viewport(
                SurfaceId::ROOT,
                Viewport { width: 400.0, height: 4000.0, scale_factor: 1.0 },
            );
            backend.commit(&store, &changes).expect("initial commit");
            let mut batch = EventBatchBuf::with_capacity(count * 3, 0);
            backend.drain_events(&mut batch);
            let scroll_count = batch
                .as_validated()
                .iter()
                .filter(|ev| ev.scroll_event() == Some(ScrollEvent::Scroll))
                .count();
            assert_eq!(scroll_count, count, "expected initial scroll metrics for all {count} scrollers");

            // Warm one resize pass so internal scene/backend buffers reach steady-state capacity.
            let mut warm_ch = ChangeSet::default();
            {
                let mut tx = store.tx();
                for &sc in &scrollers {
                    tx.edit::<Layout>(sc).width(Length::points(220.0));
                }
                tx.commit_into(&mut warm_ch);
            }
            backend.commit(&store, &warm_ch).expect("warm resize");
            batch.clear();
            backend.drain_events(&mut batch);

            let cap_after_warm = backend.resized_scrollers_scratch.capacity();
            assert!(cap_after_warm >= count);

            // Subsequent simultaneous resize commit across all scrollers must allocate zero heap memory.
            let mut resize_ch = ChangeSet::default();
            {
                let mut tx = store.tx();
                for &sc in &scrollers {
                    tx.edit::<Layout>(sc).width(Length::points(240.0));
                }
                tx.commit_into(&mut resize_ch);
            }
            let (res, stats) = measure_allocs(|| backend.commit(&store, &resize_ch));
            res.expect("second resize");
            assert_eq!(stats.allocs, 0, "warmed simultaneous resize of {count} scrollers allocated: {stats:?}");
            assert_eq!(backend.resized_scrollers_scratch.capacity(), cap_after_warm);
            batch.clear();
            backend.drain_events(&mut batch);
            let scroll_count2 = batch
                .as_validated()
                .iter()
                .filter(|ev| ev.scroll_event() == Some(ScrollEvent::Scroll))
                .count();
            assert_eq!(scroll_count2, count);
        }
    }
}
