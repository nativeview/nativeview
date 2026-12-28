//! Container and item registration, layout/scroll rect updates (including nested descendant
//! translation on host scroll updates), and mid-drag unmount safety for
//! [`super::engine::DragDropEngine`].

mod metrics;

use metrics::apply_scroll_fields;
pub(super) use metrics::{cross_axis_fitted_size, rect_after_slot};

use nativeview_store::NodeId;

use super::auto_scroll::AutoScrollRemainder;
use super::engine::{ContainerEntry, ContainerLayoutMetrics, DragDropEngine, ItemEntry};
use super::geometry::{DndContainerId, DndItemId, DndRect};
use super::types::{ContainerDescriptor, DndEvent, ItemDescriptor};

impl DragDropEngine {
    /// Registers or updates a droppable container, preserving previously measured layout/scroll
    /// geometry across reactive re-registrations.
    pub fn register_container(&mut self, mut desc: ContainerDescriptor) {
        if let Some(entry) = self.containers.iter_mut().find(|c| c.desc.id == desc.id) {
            if !desc.rect.is_valid() && entry.desc.rect.is_valid() {
                desc.rect = entry.desc.rect;
            }
            let mut reset_rem = desc.scroll.is_none();
            if let (Some(next_sc), Some(prev_sc)) = (desc.scroll.as_mut(), entry.desc.scroll) {
                if !next_sc.viewport_rect.is_valid() && prev_sc.viewport_rect.is_valid() {
                    next_sc.viewport_rect = prev_sc.viewport_rect;
                }
                if next_sc.content_width <= 0.0 && prev_sc.content_width > 0.0 {
                    next_sc.content_width = prev_sc.content_width;
                }
                if next_sc.content_height <= 0.0 && prev_sc.content_height > 0.0 {
                    next_sc.content_height = prev_sc.content_height;
                }
                if next_sc.scroll_x == 0.0 && prev_sc.scroll_x != 0.0 {
                    next_sc.scroll_x = prev_sc.scroll_x;
                }
                if next_sc.scroll_y == 0.0 && prev_sc.scroll_y != 0.0 {
                    next_sc.scroll_y = prev_sc.scroll_y;
                }
                if (next_sc.scroll_x - prev_sc.scroll_x).abs() > 1e-6
                    || (next_sc.scroll_y - prev_sc.scroll_y).abs() > 1e-6
                {
                    reset_rem = true;
                }
            }
            if reset_rem {
                entry.scroll_rem = AutoScrollRemainder::default();
            }
            entry.desc = desc;
        } else {
            let order = self.next_order;
            self.next_order = self.next_order.saturating_add(1);
            self.containers.push(ContainerEntry {
                desc,
                order,
                metrics: ContainerLayoutMetrics::default(),
                scroll_rem: AutoScrollRemainder::default(),
            });
        }
        self.rebuild_caches();
        self.reserve_announcement_capacity();
        self.validate_active_target_and_hover();
    }

    /// Unregisters a container (e.g. on unmount). Cancels if the source container unmounts, or
    /// restores a valid keyboard cursor and clears stale targets if another container unmounts.
    pub fn unregister_container(&mut self, id: DndContainerId, now_ms: u64) -> Option<DndEvent> {
        self.containers.retain(|c| c.desc.id != id);
        if self.hover_expand.current_target() == Some(id.0) {
            self.hover_expand.reset();
        }
        let mut cancel_event = None;
        if let Some(active) = self.active {
            if active.origin_container == id {
                cancel_event = self.cancel(now_ms);
            } else {
                if active.target.is_some_and(|h| h.container == id)
                    && let Some(a) = self.active.as_mut()
                {
                    a.target = None;
                }
                if active.kbd_container == id {
                    let fallback = active.origin_container;
                    let slot = self.enabled_rank_before(fallback, active.item, active.origin_index);
                    if let Some(a) = self.active.as_mut() {
                        a.kbd_container = fallback;
                        a.kbd_slot = slot;
                    }
                }
            }
        }
        self.rebuild_caches();
        self.validate_active_target_and_hover();
        cancel_event
    }

    /// Updates a container's measured bounding rectangle using the engine's latest timestamp.
    pub fn update_container_rect(&mut self, id: DndContainerId, rect: DndRect) -> Option<DndEvent> {
        self.update_container_rect_at(id, rect, self.last_event_ms)
    }

    /// Updates a container's measured bounding rectangle and optional scroll viewport at
    /// `now_ms`, cleanly removing invalidated rectangles and re-evaluating collision under a
    /// stationary pointer without backdating hover-expand deadlines.
    pub fn update_container_rect_at(
        &mut self,
        id: DndContainerId,
        rect: DndRect,
        now_ms: u64,
    ) -> Option<DndEvent> {
        let effective_ms = self.advance_event_ms(now_ms);
        let mut was_valid = false;
        let mut found = false;
        if let Some(entry) = self.containers.iter_mut().find(|c| c.desc.id == id) {
            found = true;
            was_valid = entry.desc.rect.is_valid();
            entry.desc.rect = rect;
            if let Some(scroll) = entry.desc.scroll.as_mut() {
                scroll.viewport_rect = rect;
            }
        }
        if !found {
            return None;
        }
        let is_valid = rect.is_valid();
        if was_valid != is_valid {
            self.rebuild_caches();
        } else if is_valid {
            self.sync_container_rect_in_caches(id, rect);
        }
        if is_valid {
            self.refresh_container_inset_from_first(id);
        }
        self.validate_active_target_and_hover();
        self.retarget_under_stationary_pointer(effective_ms)
    }

    /// Updates a container's scroll state using the engine's latest timestamp.
    pub fn update_container_scroll(
        &mut self,
        id: DndContainerId,
        scroll_x: f32,
        scroll_y: f32,
        content_width: f32,
        content_height: f32,
    ) -> Option<DndEvent> {
        self.update_container_scroll_at(
            id,
            scroll_x,
            scroll_y,
            content_width,
            content_height,
            self.last_event_ms,
        )
    }

    /// Updates a container's scroll state from host `ScrollEvent::Scroll` at `now_ms`,
    /// translating descendant items and nested child scrollports by the scroll delta and
    /// re-evaluating collision under a stationary pointer without backdating hover timers.
    pub fn update_container_scroll_at(
        &mut self,
        id: DndContainerId,
        scroll_x: f32,
        scroll_y: f32,
        content_width: f32,
        content_height: f32,
        now_ms: u64,
    ) -> Option<DndEvent> {
        let effective_ms = self.advance_event_ms(now_ms);
        let mut dx = 0.0f32;
        let mut dy = 0.0f32;
        if let Some(entry) = self.containers.iter_mut().find(|c| c.desc.id == id)
            && let Some(scroll) = entry.desc.scroll.as_mut()
        {
            if scroll_x.is_finite() {
                dx = scroll_x - scroll.scroll_x;
            }
            if scroll_y.is_finite() {
                dy = scroll_y - scroll.scroll_y;
            }
            apply_scroll_fields(scroll, scroll_x, scroll_y, content_width, content_height);
            if dx != 0.0 || dy != 0.0 {
                entry.scroll_rem = AutoScrollRemainder::default();
            }
        }
        if let Some((slot_idx, scroll)) = self
            .scroll_cache
            .iter_mut()
            .enumerate()
            .find(|(_, s)| s.container_id == id)
        {
            apply_scroll_fields(scroll, scroll_x, scroll_y, content_width, content_height);
            if (dx != 0.0 || dy != 0.0)
                && let Some(rem) = self.scroll_remainders.get_mut(slot_idx)
            {
                *rem = AutoScrollRemainder::default();
            }
        }
        if dx.abs() > 1e-3 || dy.abs() > 1e-3 {
            self.shift_scrolled_subtree(id, dx, dy);
            self.validate_active_target_and_hover();
            return self.retarget_under_stationary_pointer(effective_ms);
        }
        None
    }

    /// Allocates a unique monotonic item registration token for one mounted `Sortable` instance.
    #[inline]
    pub fn alloc_registration_token(&mut self) -> u64 {
        let token = self.next_reg_token;
        self.next_reg_token = self.next_reg_token.saturating_add(1).max(1);
        token
    }

    /// Registers or updates a draggable/sortable item, preserving its measured rect across
    /// reactive re-registrations.
    pub fn register_item(&mut self, desc: ItemDescriptor) {
        let token = self.alloc_registration_token();
        self.register_item_owned(desc, token);
    }

    /// Registers or updates an item owned by `reg_token`. Rejects superseded tokens
    /// (`reg_token < existing.reg_token`) so a stale source effect rerunning after destination
    /// mount can never reclaim ownership or allow old cleanup to delete the destination item.
    pub fn register_item_owned(&mut self, mut desc: ItemDescriptor, reg_token: u64) {
        let (cid, idx, item_rect) = (desc.container, desc.index, desc.rect);
        if let Some(entry) = self.items.iter_mut().find(|it| it.desc.id == desc.id) {
            if reg_token < entry.reg_token {
                return;
            }
            let same_container = entry.desc.container == desc.container;
            if !desc.rect.is_valid() && same_container && entry.desc.rect.is_valid() {
                desc.rect = entry.desc.rect;
            }
            entry.desc = desc;
            entry.reg_token = reg_token;
        } else {
            let order = self.next_order;
            self.next_order = self.next_order.saturating_add(1);
            self.items.push(ItemEntry {
                desc,
                order,
                reg_token,
            });
        }
        if item_rect.is_valid() {
            self.update_container_metrics_for_item(cid, idx, item_rect);
        }
        self.rebuild_caches();
        self.reserve_announcement_capacity();
        self.validate_active_target_and_hover();
    }

    /// Unregisters `id` only if `reg_token` still matches the active registration (preventing an
    /// old source row disposing after destination mount from removing the destination entry).
    /// Returns `(removed, optional_cancel_event)` so reactive coordinators can sync cleared hover
    /// targets even when no drag-cancel event is emitted.
    pub fn unregister_item_if(
        &mut self,
        id: DndItemId,
        reg_token: u64,
        now_ms: u64,
    ) -> (bool, Option<DndEvent>) {
        if !self
            .items
            .iter()
            .any(|it| it.desc.id == id && it.reg_token == reg_token)
        {
            return (false, None);
        }
        (true, self.unregister_item(id, now_ms))
    }

    /// Unregisters an item (e.g. on unmount). If the item is currently dragged, cancels cleanly.
    pub fn unregister_item(&mut self, id: DndItemId, now_ms: u64) -> Option<DndEvent> {
        self.items.retain(|it| it.desc.id != id);
        if self.pending_item == Some(id) {
            self.pending_item = None;
            self.activator.reset();
        }
        if self.hover_expand.current_target() == Some(id.0) {
            self.hover_expand.reset();
        }
        let mut cancel_event = None;
        if let Some(active) = self.active {
            if active.item == id {
                cancel_event = self.cancel(now_ms);
            } else if active.target.is_some_and(|h| h.item == Some(id))
                && let Some(a) = self.active.as_mut()
            {
                a.target = None;
            }
        }
        self.rebuild_caches();
        self.validate_active_target_and_hover();
        cancel_event
    }

    /// Updates an item's measured bounding rectangle using the engine's latest timestamp.
    pub fn update_item_rect(&mut self, id: DndItemId, rect: DndRect) -> Option<DndEvent> {
        self.update_item_rect_at(id, rect, self.last_event_ms)
    }

    /// Identity-free convenience wrapper around [`Self::update_item_rect_from`] for tests or
    /// callers without scene node/container metadata; prefers [`Self::update_item_rect_from`]
    /// when strict container + node ownership validation is needed.
    pub fn update_item_rect_at(
        &mut self,
        id: DndItemId,
        rect: DndRect,
        now_ms: u64,
    ) -> Option<DndEvent> {
        self.update_item_rect_from(id, None, NodeId::NULL, rect, now_ms)
    }

    /// Updates an item's measured bounding rectangle at `now_ms` carrying the measuring `container`
    /// and scene `node_id` identity. Validates ownership and active settlement destination BEFORE
    /// mutating clocks, `self.items`, or `self.settlement` (independently of the wait budget).
    /// When `container` is `None` (identity-free fallback), cross-container destination acceptance
    /// falls back to `reg_cid == dest_container` or geometric containment inside `dest_container`.
    pub fn update_item_rect_from(
        &mut self,
        id: DndItemId,
        container: Option<DndContainerId>,
        node_id: NodeId,
        rect: DndRect,
        now_ms: u64,
    ) -> Option<DndEvent> {
        let (entry_idx, reg_cid, reg_idx, was_valid) = {
            let (pos, entry) = self
                .items
                .iter()
                .enumerate()
                .find(|(_, it)| it.desc.id == id)?;
            if !node_id.is_null() && !entry.desc.node_id.is_null() && entry.desc.node_id != node_id
            {
                return None;
            }
            if let Some(meas_cid) = container
                && meas_cid != entry.desc.container
            {
                return None;
            }
            (
                pos,
                entry.desc.container,
                entry.desc.index,
                entry.desc.rect.is_valid(),
            )
        };

        let is_valid = rect.is_valid();
        // Enforce destination ownership independently of `awaiting_measured_rect` BEFORE mutating
        // `last_event_ms`, `self.items`, or `self.settlement`.
        if let Some(s) = self.settlement
            && s.item == id
            && !s.cancelled
            && is_valid
        {
            let stale_for_settlement = if s.dest_container != s.origin_container {
                match container {
                    Some(meas_cid) => meas_cid != s.dest_container,
                    None => {
                        reg_cid != s.dest_container
                            && !self
                                .containers
                                .iter()
                                .find(|c| c.desc.id == s.dest_container)
                                .is_some_and(|c| c.desc.rect.contains(rect.center()))
                    }
                }
            } else if s.dest_index != s.origin_index {
                reg_idx != s.dest_index
            } else {
                false
            };
            if stale_for_settlement {
                return None;
            }
        }

        let effective_ms = self.advance_event_ms(now_ms);
        self.items[entry_idx].desc.rect = rect;

        if let Some(mut s) = self.settlement
            && s.item == id
            && is_valid
        {
            if s.awaiting_measured_rect {
                if s.awaiting_frames == 0 {
                    self.settlement_driver.start(
                        s.from_rect,
                        rect,
                        self.config.drop_spring,
                        s.release_vel,
                        s.apply_release_vel,
                        self.config.reduced_motion,
                    );
                } else if self.settlement_driver.is_flying() {
                    self.settlement_driver.retarget(rect);
                } else {
                    self.settlement_driver.start(
                        s.last_pose_rect,
                        rect,
                        self.config.drop_spring,
                        (0.0, 0.0),
                        false,
                        self.config.reduced_motion,
                    );
                }
                s.awaiting_measured_rect = false;
                self.settlement = Some(s);
            } else {
                self.settlement_driver.retarget(rect);
            }
        }

        if is_valid {
            self.update_container_metrics_for_item(reg_cid, reg_idx, rect);
        }
        if was_valid != is_valid {
            self.rebuild_caches();
        } else if is_valid {
            for cand in &mut self.collision_cache {
                if cand.item == Some(id) {
                    cand.rect = rect;
                }
            }
        }
        self.validate_active_target_and_hover();
        self.retarget_under_stationary_pointer(effective_ms)
    }

    /// Returns an item's currently registered bounding rectangle, if present.
    #[inline]
    pub fn item_rect(&self, id: DndItemId) -> Option<DndRect> {
        self.items
            .iter()
            .find(|it| it.desc.id == id)
            .map(|it| it.desc.rect)
    }
}
