//! Reactive signal commit and mounted row/slot synchronization methods for
//! [`super::ops::ControllerEngine`].

use nativeview_reactive::{batch, untrack};

use crate::anchor::{RevealPhase, UserScrollState};
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{Axis, InlineDirection, PlacedItem, PositioningMode, VisibleWindow};
use crate::px::{Px16, Px16Sum};
use crate::recycle::{SlotId, SlotRequest};
use crate::size_model::ItemLoadState;
use crate::view::engine::ops::ControllerEngine;
use crate::view::engine::types::{
    ControllerSignals, MountedItemInit, PersistedAnchor, ScrollCommand, SpacerSnapshot,
};
use crate::view::hold::PlacedSpan;
use crate::view::recycled::SlotSignals;
use crate::view::slot::set_if_changed;
use crate::view::sync_signal_vec;

impl ControllerEngine {
    /// Updates mounted rows and signals for a speculative `ScrollEvent::Prepare` rect without
    /// mutating `logical_scroll`, `anchor`, `edge_latch`, `velocity`, or `scroll_cmd`.
    pub(crate) fn sync_for_prepared_window(&mut self, signals: ControllerSignals) {
        if self.viewport_main_px16.raw() == 0 {
            return;
        }
        let logical_scroll = self.anchor.session().scroll_clamped();
        let (base_before, base_after) = self.velocity.overscan_px16(&self.config.overscan);
        let (ov_before, ov_after, keep) =
            crate::view::engine::types::expand_overscan_with_prepared_window(
                logical_scroll,
                self.viewport_main_px16,
                base_before,
                base_after,
                self.prepared_window.range,
                self.config.row_content,
            );
        if !keep {
            self.prepared_window.clear();
        }
        let catalog = self.catalog();
        let vp_geom = crate::layout::ViewportGeometry::new(
            logical_scroll,
            self.viewport_main_px16,
            self.viewport_cross_px16,
            ov_before,
            ov_after,
        );
        let mut window =
            self.layout
                .compute_visible(&self.sizes, &catalog, &vp_geom, &mut self.visible_buf);
        if !self.visible_buf.is_empty() {
            let before_total = self.sizes.total_extent();
            self.hydrate_range(window.start_index, window.end_index);
            if self.sizes.total_extent() != before_total {
                self.layout.sync_sizes(&self.sizes);
                let updated_total = self.layout.total_extent(&self.sizes);
                self.coord_mapper
                    .update_metrics(updated_total, self.viewport_main_px16);
                window = self.layout.compute_visible(
                    &self.sizes,
                    &catalog,
                    &vp_geom,
                    &mut self.visible_buf,
                );
            }
        }
        self.last_window = window;
        let align_end_px16 = self
            .anchor
            .align_items_at_end_spacer(window.total_extent_px16);
        let spacer_snap = self.compute_spacer_snapshot(&window, align_end_px16);
        self.assign_slots();
        let existing_scroll_cmd = untrack(|| signals.scroll_cmd.get());
        self.commit_signals(
            signals,
            &window,
            logical_scroll,
            align_end_px16,
            spacer_snap,
            existing_scroll_cmd,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_signals(
        &self,
        signals: ControllerSignals,
        window: &VisibleWindow,
        logical_scroll: Px16Sum,
        align_end_px16: Px16Sum,
        spacer_snap: SpacerSnapshot,
        next_scroll_cmd: ScrollCommand,
        reindexed: bool,
    ) {
        let next_range = window.start_index..window.end_index;
        let next_scroll_f64 = logical_scroll.to_f64();
        let next_total_f64 = window.total_extent_px16.to_f64();
        let next_vp_f32 = self.viewport_main_px16.to_f32();
        let next_cross_f32 = self.viewport_cross_px16.to_f32();
        let next_cols = self.layout.active_columns();
        let next_count = self.sizes.len();
        let next_reveal = self.anchor.reveal_phase();
        let threshold = Px16Sum::from_px16(self.config.anchor.stick_to_end.threshold_px16);
        let next_at_end =
            self.anchor.is_stuck_to_end() || self.anchor.session().distance_from_end() <= threshold;
        let axis = self.layout.axis();
        let dir = self.layout.direction();

        batch(|| {
            if untrack(|| signals.visible_range.get()) != next_range {
                signals.visible_range.set(next_range);
            }
            if (untrack(|| signals.scroll_offset.get()) - next_scroll_f64).abs() > 1e-6 {
                signals.scroll_offset.set(next_scroll_f64);
            }
            if untrack(|| signals.is_at_end.get()) != next_at_end {
                signals.is_at_end.set(next_at_end);
            }
            if untrack(|| signals.reveal_phase.get()) != next_reveal {
                signals.reveal_phase.set(next_reveal);
            }
            if next_reveal == RevealPhase::Revealed
                && let Some(snap) = self.anchor.current_anchor()
            {
                let next_persisted = PersistedAnchor::from_snapshot(snap);
                if signals.persisted_anchor.peek() != next_persisted {
                    signals.persisted_anchor.set(next_persisted);
                }
            }
            if (untrack(|| signals.total_extent.get()) - next_total_f64).abs() > 1e-6 {
                signals.total_extent.set(next_total_f64);
            }
            if (untrack(|| signals.viewport_main.get()) - next_vp_f32).abs() > 1e-4 {
                signals.viewport_main.set(next_vp_f32);
            }
            if (untrack(|| signals.viewport_cross.get()) - next_cross_f32).abs() > 1e-4 {
                signals.viewport_cross.set(next_cross_f32);
            }
            if untrack(|| signals.active_columns.get()) != next_cols {
                signals.active_columns.set(next_cols);
            }
            if untrack(|| signals.item_count.get()) != next_count {
                signals.item_count.set(next_count);
            }
            if untrack(|| signals.spacers.get()) != spacer_snap {
                signals.spacers.set(spacer_snap);
            }
            if untrack(|| signals.scroll_cmd.get()) != next_scroll_cmd {
                signals.scroll_cmd.set(next_scroll_cmd);
            }
            self.sync_slot_signals(signals, logical_scroll, align_end_px16, axis, dir, reindexed);
            if let Some(placed) = signals.placed {
                set_if_changed(placed, self.placed_span(logical_scroll, align_end_px16, spacer_snap));
            }
            let sticky_changed = untrack(|| {
                signals
                    .sticky_placements
                    .with(|cur| cur.as_slice() != self.sticky_buf.as_slice())
            });
            if sticky_changed {
                signals.sticky_placements.with_mut(|cur| {
                    cur.clear();
                    cur.extend_from_slice(&self.sticky_buf);
                });
            }
            if untrack(|| signals.sticky_scroll_px16.get()) != logical_scroll {
                signals.sticky_scroll_px16.set(logical_scroll);
            }
        });
    }

    fn item_visual_main_offset(
        &self,
        item: &PlacedItem,
        align_end_px16: Px16Sum,
        axis: Axis,
        dir: InlineDirection,
    ) -> f32 {
        if self.coord_mapper.is_compressed() {
            let vis_logical = self
                .coord_mapper
                .item_logical_to_visual(item.main_offset_px16);
            if (axis, dir) == (Axis::Horizontal, InlineDirection::Rtl) {
                self.coord_mapper
                    .visual_extent()
                    .saturating_sub(vis_logical)
                    .saturating_sub_px16(item.main_size_px16)
                    .to_f32()
            } else {
                vis_logical.saturating_add(align_end_px16).to_f32()
            }
        } else {
            let base = item.visual_main_offset(self.last_window.total_extent_px16, axis, dir);
            if (axis, dir) == (Axis::Horizontal, InlineDirection::Rtl) {
                base.to_f32()
            } else {
                base.saturating_add(align_end_px16).to_f32()
            }
        }
    }

    #[inline]
    fn item_explicit_cross_size(&self, item: &PlacedItem) -> f32 {
        let cross_sz = item.cross_size_px16.to_f32();
        let vp_cross = self.viewport_cross_px16.to_f32();
        if cross_sz > 0.0
            && (item.cross_offset_px16.raw() > 0
                || (vp_cross > 0.0 && (cross_sz - vp_cross).abs() > 0.5))
        {
            cross_sz
        } else {
            0.0
        }
    }

    /// What the hold layer covers: the viewport and the placed items, which in the flow lie between
    /// the spacers.
    fn placed_span(
        &self,
        logical_scroll: Px16Sum,
        align_end_px16: Px16Sum,
        spacers: SpacerSnapshot,
    ) -> PlacedSpan {
        let (axis, dir) = (self.layout.axis(), self.layout.direction());
        let mirrored = (axis, dir) == (Axis::Horizontal, InlineDirection::Rtl);
        let mut span = PlacedSpan::of_viewport(
            self.coord_mapper.item_logical_to_visual(logical_scroll).to_f64(),
            self.viewport_main_px16.to_f32(),
            f64::from(spacers.visual_total_px),
            mirrored,
        );
        if self.layout.positioning() == PositioningMode::FlowSpacers {
            let size = spacers.visual_total_px - spacers.leading_px - spacers.trailing_px;
            span.include(if mirrored { spacers.trailing_px } else { spacers.leading_px }, size);
        } else {
            for item in &self.visible_buf {
                let start = self.item_visual_main_offset(item, align_end_px16, axis, dir);
                span.include(start, item.main_size_px16.to_f32());
            }
        }
        span
    }

    /// Moves every mounted slot to the item it is assigned to. What it shows follows through
    /// [`crate::view::slot::SlotBinding`].
    #[allow(clippy::too_many_arguments)]
    fn sync_slot_signals(
        &self,
        signals: ControllerSignals,
        logical_scroll: Px16Sum,
        align_end_px16: Px16Sum,
        axis: Axis,
        dir: InlineDirection,
        reindexed: bool,
    ) {
        let viewport_end = logical_scroll.saturating_add_px16(self.viewport_main_px16);
        for (assigned, placed) in self.slots.active().iter().zip(&self.visible_buf) {
            let main_offset = self.item_visual_main_offset(placed, align_end_px16, axis, dir);
            let Some(slot) = self.slots.get(assigned.slot_id) else {
                continue;
            };
            set_if_changed(slot.active, true);
            set_if_changed(slot.binding.assigned, Some(assigned.key));
            slot.binding.on_screen.with_mut(|on| {
                *on = placed.main_offset_px16 < viewport_end
                    && placed.main_offset_px16.saturating_add_px16(placed.main_size_px16)
                        > logical_scroll;
            });
            set_if_changed(slot.main_offset, main_offset);
            set_if_changed(slot.cross_offset, placed.cross_offset_px16.to_f32());
            set_if_changed(slot.main_size, placed.main_size_px16.to_f32());
            set_if_changed(slot.cross_size, self.item_explicit_cross_size(placed));
            let fixed = self.fixed_main_for_index(assigned.index);
            set_if_changed(slot.fixed_main_size, fixed);
            if slot.binding.is_stale() {
                if reindexed {
                    slot.binding.must_show.with_mut(|must| *must = true);
                    // Reaches the queued rebind also when the assignment did not change.
                    slot.binding.assigned.set(Some(assigned.key));
                }
                set_if_changed(slot.held_main_size, Some(placed.main_size_px16.to_f32()));
            } else {
                set_if_changed(slot.held_main_size, None);
                set_if_changed(slot.index, assigned.index);
                set_if_changed(slot.load_state, self.load_state_for(assigned.index));
            }
        }
        for slot in self.slots.pooled() {
            set_if_changed(slot.active, false);
            set_if_changed(slot.binding.assigned, None);
        }
        sync_signal_vec(signals.slot_order, self.slots.order());
    }

    /// Points `slot`'s item signals at `key`, whose content (or placeholder, when it `waits`) it is
    /// about to show.
    pub(crate) fn show_slot(&self, slot: SlotSignals, key: ItemKey, waits: bool) {
        let Some(assigned) = self.slots.active_slot(slot.slot_id).filter(|a| a.key == key) else {
            return;
        };
        set_if_changed(slot.index, assigned.index);
        set_if_changed(slot.key, assigned.key);
        set_if_changed(slot.epoch, u64::from(assigned.recycle_epoch));
        set_if_changed(slot.load_state, self.load_state_for(assigned.index));
        if !waits {
            set_if_changed(slot.held_main_size, None);
        }
    }

    pub(crate) fn initial_for_slot(&self, slot_id: SlotId) -> MountedItemInit {
        let active_slots = self.slots.active();
        if let Some((pos, assigned)) = active_slots
            .iter()
            .enumerate()
            .find(|(_, a)| a.slot_id == slot_id)
        {
            let placed = &self.visible_buf[pos];
            let align_end = self
                .anchor
                .align_items_at_end_spacer(self.last_window.total_extent_px16);
            let main_offset = self.item_visual_main_offset(
                placed,
                align_end,
                self.layout.axis(),
                self.layout.direction(),
            );
            return MountedItemInit {
                index: assigned.index,
                key: assigned.key,
                item_type: assigned.item_type,
                epoch: u64::from(assigned.recycle_epoch),
                active: true,
                main_offset,
                cross_offset: placed.cross_offset_px16.to_f32(),
                main_size: placed.main_size_px16.to_f32(),
                cross_size: self.item_explicit_cross_size(placed),
                fixed_main_size: self.fixed_main_for_index(assigned.index),
                load_state: self.load_state_for(assigned.index),
            };
        }
        let (pooled_type, pooled_epoch) = self
            .slots
            .pooled_meta(slot_id)
            .unwrap_or((ItemType::DEFAULT, 0));
        MountedItemInit {
            index: 0,
            key: ItemKey(0),
            item_type: pooled_type,
            epoch: u64::from(pooled_epoch),
            active: false,
            main_offset: 0.0,
            cross_offset: 0.0,
            main_size: 0.0,
            cross_size: 0.0,
            fixed_main_size: self.fixed_item_size_px16.map(Px16::to_f32),
            load_state: ItemLoadState::Ready,
        }
    }

    pub(crate) fn compute_spacer_snapshot(
        &self,
        window: &VisibleWindow,
        align_end_px16: Px16Sum,
    ) -> SpacerSnapshot {
        let visual_extent = self.coord_mapper.visual_extent();
        let visual_total_with_align = visual_extent.saturating_add(align_end_px16);
        if self.layout.positioning() == PositioningMode::PositionedCanvas {
            return SpacerSnapshot {
                leading_px: 0.0,
                trailing_px: 0.0,
                visual_total_px: visual_total_with_align.to_f32(),
            };
        }
        let (visual_leading, visual_trailing) = if self.coord_mapper.is_compressed() {
            let raw_lead = self
                .coord_mapper
                .item_logical_to_visual(window.leading_spacer_px16)
                .saturating_add(align_end_px16);
            let max_lead = visual_extent.saturating_sub(window.rendered_extent_px16);
            let lead = raw_lead.min(max_lead);
            let trail = visual_extent
                .saturating_sub(lead)
                .saturating_sub(window.rendered_extent_px16);
            (lead, trail)
        } else {
            (
                window.leading_spacer_px16.saturating_add(align_end_px16),
                window.trailing_spacer_px16,
            )
        };
        SpacerSnapshot {
            leading_px: visual_leading.to_f32(),
            trailing_px: visual_trailing.to_f32(),
            visual_total_px: visual_total_with_align.to_f32(),
        }
    }

    pub(crate) fn assign_slots(&mut self) {
        let positioned_scroll = self.layout.positioning() == PositioningMode::PositionedCanvas
            && self.anchor.session().user_state != UserScrollState::Idle;
        self.slots.assign(
            self.visible_buf.iter().map(|item| SlotRequest {
                index: item.index,
                key: item.key,
                item_type: item.item_type,
            }),
            |_, _| 0,
            positioned_scroll,
        );
    }
}
