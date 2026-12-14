//! Reactive signal commit and mounted row/slot synchronization methods for
//! [`super::ops::ControllerEngine`].

use nativeview_reactive::{batch, untrack};

use crate::anchor::RevealPhase;
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{Axis, InlineDirection, PlacedItem, PositioningMode, VisibleWindow};
use crate::px::{Px16, Px16Sum};
use crate::recycle::SlotId;
use crate::size_model::ItemLoadState;
use crate::view::engine::ops::ControllerEngine;
use crate::view::engine::types::{
    ControllerSignals, MountedItemInit, PersistedAnchor, ScrollCommand, SpacerSnapshot,
};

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
        if self.config.lifecycle.is_recycled() {
            self.sync_render_stack();
        }
        let existing_scroll_cmd = untrack(|| signals.scroll_cmd.get());
        self.commit_signals(
            signals,
            &window,
            logical_scroll,
            align_end_px16,
            spacer_snap,
            existing_scroll_cmd,
        );
    }

    pub(crate) fn commit_signals(
        &self,
        signals: ControllerSignals,
        window: &VisibleWindow,
        logical_scroll: Px16Sum,
        align_end_px16: Px16Sum,
        spacer_snap: SpacerSnapshot,
        next_scroll_cmd: ScrollCommand,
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
        let is_recycled = self.config.lifecycle.is_recycled();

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
            if is_recycled {
                self.sync_recycled_slot_signals(signals, align_end_px16, axis, dir);
            } else {
                self.sync_keyed_row_signals(signals, align_end_px16, axis, dir);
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

    fn sync_keyed_row_signals(
        &self,
        signals: ControllerSignals,
        align_end_px16: Px16Sum,
        axis: Axis,
        dir: InlineDirection,
    ) {
        for &(key, row_sigs) in &self.keyed_rows {
            if let Some(placed) = self.visible_buf.iter().find(|it| it.key == key) {
                if untrack(|| row_sigs.index.get()) != placed.index {
                    row_sigs.index.set(placed.index);
                }
                let main_off = self.item_visual_main_offset(placed, align_end_px16, axis, dir);
                if (untrack(|| row_sigs.main_offset.get()) - main_off).abs() > 1e-4 {
                    row_sigs.main_offset.set(main_off);
                }
                let cross_off = placed.cross_offset_px16.to_f32();
                if (untrack(|| row_sigs.cross_offset.get()) - cross_off).abs() > 1e-4 {
                    row_sigs.cross_offset.set(cross_off);
                }
                let cross_sz = self.item_explicit_cross_size(placed);
                if (untrack(|| row_sigs.cross_size.get()) - cross_sz).abs() > 1e-4 {
                    row_sigs.cross_size.set(cross_sz);
                }
                let fixed_sz = self.fixed_main_for_index(placed.index);
                if untrack(|| row_sigs.fixed_main_size.get()) != fixed_sz {
                    row_sigs.fixed_main_size.set(fixed_sz);
                }
                let ls = self.load_state_for(placed.index);
                if untrack(|| row_sigs.load_state.get()) != ls {
                    row_sigs.load_state.set(ls);
                }
            }
        }

        let keys_changed = untrack(|| {
            signals.visible_keys.with(|cur| {
                cur.len() != self.visible_buf.len()
                    || cur
                        .iter()
                        .zip(self.visible_buf.iter())
                        .any(|(&k, it)| k != it.key)
            })
        });
        if keys_changed {
            signals.visible_keys.with_mut(|cur| {
                cur.clear();
                for it in &self.visible_buf {
                    cur.push(it.key);
                }
            });
        }
    }

    fn sync_recycled_slot_signals(
        &self,
        signals: ControllerSignals,
        align_end_px16: Px16Sum,
        axis: Axis,
        dir: InlineDirection,
    ) {
        let active_slots = self.render_stack.active_slots();
        for slot_sigs in &self.recycled_slots {
            if let Some((pos, assigned)) = active_slots
                .iter()
                .enumerate()
                .find(|(_, a)| a.slot_id == slot_sigs.slot_id)
            {
                let placed = &self.visible_buf[pos];
                if !untrack(|| slot_sigs.active.get()) {
                    slot_sigs.active.set(true);
                }
                if untrack(|| slot_sigs.index.get()) != assigned.index {
                    slot_sigs.index.set(assigned.index);
                }
                if untrack(|| slot_sigs.key.get()) != assigned.key {
                    slot_sigs.key.set(assigned.key);
                }
                let next_epoch = u64::from(assigned.recycle_epoch);
                if untrack(|| slot_sigs.epoch.get()) != next_epoch {
                    slot_sigs.epoch.set(next_epoch);
                }
                let main_off = self.item_visual_main_offset(placed, align_end_px16, axis, dir);
                if (untrack(|| slot_sigs.main_offset.get()) - main_off).abs() > 1e-4 {
                    slot_sigs.main_offset.set(main_off);
                }
                let cross_off = placed.cross_offset_px16.to_f32();
                if (untrack(|| slot_sigs.cross_offset.get()) - cross_off).abs() > 1e-4 {
                    slot_sigs.cross_offset.set(cross_off);
                }
                let cross_sz = self.item_explicit_cross_size(placed);
                if (untrack(|| slot_sigs.cross_size.get()) - cross_sz).abs() > 1e-4 {
                    slot_sigs.cross_size.set(cross_sz);
                }
                let fixed_sz = self.fixed_main_for_index(assigned.index);
                if untrack(|| slot_sigs.fixed_main_size.get()) != fixed_sz {
                    slot_sigs.fixed_main_size.set(fixed_sz);
                }
                let ls = self.load_state_for(assigned.index);
                if untrack(|| slot_sigs.load_state.get()) != ls {
                    slot_sigs.load_state.set(ls);
                }
            } else if untrack(|| slot_sigs.active.get()) {
                slot_sigs.active.set(false);
            }
        }

        let order_changed = untrack(|| {
            signals
                .slot_order
                .with(|cur| cur.as_slice() != self.next_slot_order_buf.as_slice())
        });
        if order_changed {
            signals.slot_order.with_mut(|cur| {
                cur.clear();
                cur.extend_from_slice(&self.next_slot_order_buf);
            });
        }
    }

    pub(crate) fn initial_for_key(&self, key: ItemKey) -> Option<MountedItemInit> {
        let placed = self.visible_buf.iter().find(|it| it.key == key)?;
        let align_end = self
            .anchor
            .align_items_at_end_spacer(self.last_window.total_extent_px16);
        let main_offset = self.item_visual_main_offset(
            placed,
            align_end,
            self.layout.axis(),
            self.layout.direction(),
        );
        Some(MountedItemInit {
            index: placed.index,
            key: placed.key,
            item_type: placed.item_type,
            epoch: 0,
            active: true,
            main_offset,
            cross_offset: placed.cross_offset_px16.to_f32(),
            cross_size: self.item_explicit_cross_size(placed),
            fixed_main_size: self.fixed_main_for_index(placed.index),
            load_state: self.load_state_for(placed.index),
        })
    }

    pub(crate) fn initial_for_slot(&self, slot_id: SlotId) -> MountedItemInit {
        let active_slots = self.render_stack.active_slots();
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
                cross_size: self.item_explicit_cross_size(placed),
                fixed_main_size: self.fixed_main_for_index(assigned.index),
                load_state: self.load_state_for(assigned.index),
            };
        }
        let (pooled_type, pooled_epoch) = self
            .render_stack
            .pooled_slot_meta(slot_id)
            .unwrap_or((ItemType::DEFAULT, 0));
        MountedItemInit {
            index: 0,
            key: ItemKey(0),
            item_type: pooled_type,
            epoch: u64::from(pooled_epoch),
            active: false,
            main_offset: 0.0,
            cross_offset: 0.0,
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

    pub(crate) fn sync_render_stack(&mut self) {
        let _ = self.render_stack.sync(&self.visible_buf);
        self.pooled_ids_buf.clear();
        self.render_stack
            .collect_pooled_ids(&mut self.pooled_ids_buf);

        self.next_slot_order_buf.clear();
        for slot in self.render_stack.active_slots() {
            self.next_slot_order_buf.push(slot.slot_id);
        }
        for &pooled_id in &self.pooled_ids_buf {
            self.next_slot_order_buf.push(pooled_id);
        }
        if self.layout.positioning() == PositioningMode::PositionedCanvas {
            self.next_slot_order_buf.sort_unstable();
        }
    }
}
