//! Item slots of [`super::SliverScrollView`]: where each one is and which item it shows.

use nativeview_reactive::LocalSignal;

use crate::layout::{Axis, InlineDirection};
use crate::px::Px16Sum;
use crate::estimator::ItemType;
use crate::recycle::SlotId;
use crate::view::hold::PlacedSpan;
use crate::view::sliver::descriptors::SliverRenderSpec;
use crate::view::sliver::engine::{SliverEngine, SliverItemKey, SliverItemSignals};
use crate::view::slot::{SlotBinding, set_if_changed};

impl SliverEngine {
    fn fixed_item_size(&self, sliver_index: usize) -> Option<f32> {
        match self.specs.get(sliver_index) {
            Some(SliverRenderSpec::Items { fixed_item_size, .. }) => *fixed_item_size,
            _ => None,
        }
    }

    /// What the hold layer covers: the viewport and the placed boxes and items.
    pub(crate) fn placed_span(&self) -> PlacedSpan {
        let total = self.last_slice.total_extent_px16.to_f64();
        let mirrored =
            (self.config.axis, self.config.direction) == (Axis::Horizontal, InlineDirection::Rtl);
        let viewport = self.viewport_main_px16.to_f32();
        let mut span = PlacedSpan::of_viewport(self.scroll_px16.to_f64(), viewport, total, mirrored);
        let mut include = |start: Px16Sum, size: f32| {
            let start = start.to_f64();
            let start = if mirrored { total - start - f64::from(size) } else { start };
            span.include(start as f32, size);
        };
        for active in &self.buffers.active_slivers {
            if self.next_box_keys.contains(&active.sliver_key) {
                include(active.global_offset_px16, active.extent_px16.to_f32());
            }
        }
        for item in &self.buffers.items {
            include(item.global_main_offset_px16, item.local.main_size_px16.to_f32());
        }
        span
    }

    /// Moves every mounted item slot to the item it is assigned to.
    pub(crate) fn sync_items(&self) {
        let view_end = self.scroll_px16.saturating_add_px16(self.viewport_main_px16);
        for (assigned, placed) in self.items.active().iter().zip(&self.buffers.items) {
            let Some(slot) = self.items.get(assigned.slot_id) else {
                continue;
            };
            set_if_changed(slot.binding.assigned, Some(assigned.key));
            slot.binding.on_screen.with_mut(|on| {
                *on = placed.global_main_offset_px16 < view_end
                    && placed.global_main_offset_px16.saturating_add_px16(placed.local.main_size_px16)
                        > self.scroll_px16;
            });
            set_if_changed(
                slot.main_offset,
                self.visual_offset(
                    placed.global_main_offset_px16,
                    placed.local.main_size_px16,
                    self.last_slice.total_extent_px16,
                ),
            );
            set_if_changed(slot.cross_offset, placed.local.cross_offset_px16.to_f32());
            set_if_changed(slot.cross_size, placed.local.cross_size_px16.to_f32());
            set_if_changed(slot.fixed_main_size, self.fixed_item_size(placed.sliver_index));
            if slot.binding.is_stale() {
                set_if_changed(slot.held_main_size, Some(placed.local.main_size_px16.to_f32()));
            } else {
                set_if_changed(slot.held_main_size, None);
                set_if_changed(slot.sliver_index, placed.sliver_index);
                set_if_changed(slot.item_index, placed.local.index);
            }
        }
        for slot in self.items.pooled() {
            set_if_changed(slot.binding.assigned, None);
        }
    }

    pub(crate) fn initial_item(&self, slot_id: SlotId) -> SliverItemSignals {
        let assigned = self.items.active_slot(slot_id);
        let placed = assigned.and_then(|slot| self.buffers.items.get(slot.index));
        let item_type = assigned
            .map(|slot| slot.item_type)
            .or_else(|| self.items.pooled_meta(slot_id).map(|(item_type, _)| item_type));
        SliverItemSignals {
            slot_id,
            binding: SlotBinding::new(assigned.map(|slot| slot.key)),
            sliver_index: LocalSignal::new(placed.map_or(0, |p| p.sliver_index)),
            item_index: LocalSignal::new(placed.map_or(0, |p| p.local.index)),
            item_type: item_type.unwrap_or(ItemType::DEFAULT),
            main_offset: LocalSignal::new(placed.map_or(0.0, |p| {
                self.visual_offset(
                    p.global_main_offset_px16,
                    p.local.main_size_px16,
                    self.last_slice.total_extent_px16,
                )
            })),
            cross_offset: LocalSignal::new(placed.map_or(0.0, |p| p.local.cross_offset_px16.to_f32())),
            cross_size: LocalSignal::new(placed.map_or(0.0, |p| p.local.cross_size_px16.to_f32())),
            fixed_main_size: LocalSignal::new(placed.and_then(|p| self.fixed_item_size(p.sliver_index))),
            held_main_size: LocalSignal::new(None),
        }
    }

    /// Points `slot`'s indices at `key`, whose content it is about to show.
    pub(crate) fn show_item(&self, slot: SliverItemSignals, key: SliverItemKey, waits: bool) {
        let placed = self
            .items
            .active_slot(slot.slot_id)
            .filter(|assigned| assigned.key == key)
            .and_then(|assigned| self.buffers.items.get(assigned.index));
        if let Some(placed) = placed {
            set_if_changed(slot.sliver_index, placed.sliver_index);
            set_if_changed(slot.item_index, placed.local.index);
            if !waits {
                set_if_changed(slot.held_main_size, None);
            }
        }
    }
}
