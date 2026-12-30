//! Pointer tracking, drag activation, cancellation, and active collision updates for
//! [`DragDropEngine`].

use nativeview_engine::tracker::PointerKey;
use nativeview_physics::{VelocityTracker, VelocityTrackerConfig};
use nativeview_store::NodeId;

use super::super::activation::ActivationDecision;
use super::super::collision::{CollisionHit, detect_collision};
use super::super::geometry::{DndItemId, DndPoint, DndRect};
use super::super::types::{DndEvent, DragInputMode, DropAnimationKind};
use super::{ActiveDrag, DragDropEngine};

impl DragDropEngine {
    /// Handles primary pointer down on `item`. Rejects foreign secondary pointers cleanly.
    pub fn pointer_down(
        &mut self,
        item: DndItemId,
        pointer_id: u32,
        pointer_type: u8,
        point: DndPoint,
        now_ms: u64,
    ) -> Option<DndEvent> {
        self.last_event_ms = now_ms;
        if self.active.is_some() || self.activator.pointer_id().is_some() {
            return None;
        }
        self.cancelled = None;
        self.catch_up();
        let entry = self.items.iter().find(|it| it.desc.id == item)?;
        if entry.desc.disabled {
            return None;
        }
        let item_rect = entry.desc.rect;
        self.pending_item = Some(item);
        match self
            .activator
            .on_pointer_down(pointer_id, pointer_type, point, item_rect, now_ms)
        {
            ActivationDecision::Activated { point, grab_offset } => {
                self.activate_drag(item, DragInputMode::Pointer, point, grab_offset, now_ms)
            }
            _ => None,
        }
    }

    /// Activates a pending touch drag when the host gesture arena's `LongPress` recognizer fires.
    pub fn force_activate_touch_gesture(
        &mut self,
        item: DndItemId,
        point: DndPoint,
        now_ms: u64,
    ) -> Option<DndEvent> {
        self.last_event_ms = now_ms;
        if self.active.is_some() || self.pending_item != Some(item) {
            return None;
        }
        match self.activator.force_activate_touch(point, now_ms) {
            ActivationDecision::Activated { point, grab_offset } => {
                self.activate_drag(item, DragInputMode::Pointer, point, grab_offset, now_ms)
            }
            ActivationDecision::Cancelled { .. } => {
                self.pending_item = None;
                None
            }
            _ => None,
        }
    }

    /// Cancels a pending (unactivated) touch drag when the host scroll arena takes over.
    pub fn cancel_pending_touch_gesture(&mut self, item: DndItemId) {
        if self.pending_item == Some(item) && self.activator.cancel_pending_touch() {
            self.pending_item = None;
        }
    }

    /// Handles pointer movement. Strictly zero-allocation in steady state.
    pub fn pointer_move(
        &mut self,
        pointer_id: u32,
        point: DndPoint,
        now_ms: u64,
    ) -> Option<DndEvent> {
        self.last_event_ms = now_ms;
        match self.activator.on_pointer_move(pointer_id, point, now_ms) {
            ActivationDecision::Activated { point, grab_offset } => {
                let item = self.pending_item?;
                self.activate_drag(item, DragInputMode::Pointer, point, grab_offset, now_ms)
            }
            ActivationDecision::Moved { point, delta } => {
                self.update_active_pointer(point, delta, now_ms)
            }
            ActivationDecision::Cancelled { was_active } => {
                self.pending_item = None;
                if was_active {
                    self.cancel(now_ms)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Handles primary pointer release. Ignores foreign pointer IDs, recomputes collision at
    /// release coordinates, and scopes click suppression to the dragged item's node.
    pub fn pointer_up(
        &mut self,
        pointer_id: u32,
        point: DndPoint,
        now_ms: u64,
    ) -> Option<DndEvent> {
        self.last_event_ms = now_ms;
        if self.activator.pointer_id() != Some(pointer_id) {
            return None;
        }
        let drag_node = self.active.map_or(NodeId::NULL, |a| a.drag_node);
        match self.activator.on_pointer_up(pointer_id, point, now_ms) {
            ActivationDecision::Dropped { point } => {
                self.activator.arm_click_suppression(drag_node, now_ms);
                if let Some(prev_pt) = self.active.map(|a| a.pointer) {
                    let delta = point.sub(prev_pt);
                    let _ = self.update_active_pointer(point, delta, now_ms);
                }
                self.pending_item = None;
                self.commit_drop(now_ms)
            }
            _ => {
                self.pending_item = None;
                None
            }
        }
    }

    /// Handles pointer cancellation or capture loss. Ignores foreign pointer IDs.
    pub fn pointer_cancel(&mut self, pointer_id: u32, now_ms: u64) -> Option<DndEvent> {
        self.last_event_ms = now_ms;
        if self.activator.pointer_id() != Some(pointer_id) {
            return None;
        }
        match self.activator.on_pointer_cancel(pointer_id) {
            ActivationDecision::Cancelled { was_active } => {
                self.pending_item = None;
                if was_active {
                    self.cancel(now_ms)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Cancels any active drag, clearing pending pointer state, restoring original position, and
    /// starting drop settlement.
    pub fn cancel(&mut self, now_ms: u64) -> Option<DndEvent> {
        self.last_event_ms = now_ms;
        let still_down = self.activator.pointer_key();
        self.clear_pending_pointer();
        let active = self.active.take()?;
        self.cancelled = still_down.map(|pointer| (pointer, active.drag_node));
        self.hover_expand.reset();
        self.start_settlement(
            active,
            active.origin_container,
            active.origin_index,
            active.origin_rect,
            true,
            now_ms,
        );
        self.announce_cancel(active.item, active.origin_container, active.origin_index);
        Some(DndEvent::DragCancel {
            item: active.item,
            origin_container: active.origin_container,
            origin_index: active.origin_index,
        })
    }

    /// Tells that people have let go of a pointer. After a drag that they cancelled, that is no click on the item.
    pub fn let_go(&mut self, pointer: PointerKey, now_ms: u64) {
        if let Some((_, node)) = self.cancelled.take_if(|(cancelled, _)| *cancelled == pointer) {
            self.activator.arm_click_suppression(node, now_ms);
        }
    }

    pub(in crate::dnd) fn detect_with_active_detector(
        &self,
        pointer: DndPoint,
        active_rect: DndRect,
    ) -> Option<CollisionHit> {
        match self.custom_detector.as_deref() {
            Some(algo) => algo.detect(pointer, active_rect, &self.collision_cache),
            None => detect_collision(
                self.config.detector,
                pointer,
                active_rect,
                &self.collision_cache,
            ),
        }
    }

    pub(in crate::dnd) fn activate_drag(
        &mut self,
        item: DndItemId,
        mode: DragInputMode,
        point: DndPoint,
        mut grab_offset: DndPoint,
        now_ms: u64,
    ) -> Option<DndEvent> {
        self.catch_up();
        let entry = self.items.iter().find(|it| it.desc.id == item)?;
        if entry.desc.disabled {
            return None;
        }
        let drag_node = entry.desc.node_id;
        let origin_container = entry.desc.container;
        let origin_index = entry.desc.index;
        let (origin_rect, origin_laid_out) = (entry.desc.rect, entry.laid_out);
        let group = entry.desc.group;
        let mut live_size = (origin_rect.width, origin_rect.height);

        // Mid-flight re-grab keeps `origin_rect` at the true resting slot while preserving live
        // visual position, size, grab offset, and velocity continuity at `now_ms`.
        let mut init_tilt = 0.0;
        let mut init_vx = 0.0;
        let mut init_vy = 0.0;
        if let Some(s) = self.settlement.take() {
            let live = if s.item == item
                && s.kind == DropAnimationKind::SpringFlyBack
                && !self.config.reduced_motion
                && let Some((cur, _progress, [vx, vy])) = self.settlement_driver.sample()
            {
                init_vx = vx;
                init_vy = vy;
                cur
            } else if s.item == item {
                s.last_pose_rect
            } else {
                DndRect::ZERO
            };
            self.settlement_driver.clear();
            if s.item == item {
                if live.is_valid() {
                    live_size = (live.width, live.height);
                    if mode == DragInputMode::Pointer {
                        grab_offset = point.sub(DndPoint::new(live.x, live.y));
                    }
                }
                init_tilt = compute_tilt_deg(
                    init_vx,
                    self.config.max_tilt_deg,
                    self.config.reduced_motion,
                );
            }
        }

        // Seed velocity at the exact current `now_ms` without any future timestamp offset so
        // immediate reversals and moves after re-grab respond on the very next sample.
        let mut vx = VelocityTracker::with_velocity(VelocityTrackerConfig::DRAG, init_vx);
        let mut vy = VelocityTracker::with_velocity(VelocityTrackerConfig::DRAG, init_vy);
        vx.record_at(0.0, now_ms);
        vy.record_at(0.0, now_ms);

        let kbd_slot = self.enabled_rank_before(origin_container, item, origin_index);
        self.hover_expand.reset();
        self.active = Some(ActiveDrag {
            item,
            drag_node,
            origin_container,
            origin_index,
            origin_rect,
            origin_laid_out,
            live_size,
            group,
            mode,
            pointer: point,
            grab_offset,
            vx,
            vy,
            last_vel_x: init_vx,
            last_vel_y: init_vy,
            tilt_deg: init_tilt,
            target: None,
            kbd_container: origin_container,
            kbd_slot,
        });
        self.rebuild_caches();

        if mode == DragInputMode::Pointer {
            let active_rect = DndRect::new(
                point.x - grab_offset.x,
                point.y - grab_offset.y,
                live_size.0,
                live_size.1,
            );
            let hit = self.detect_with_active_detector(point, active_rect);
            let collapsible = hit.and_then(|h| self.collapsible_key_for_contained_hit(point, h));
            self.hover_expand.update(collapsible, now_ms);
            if let Some(a) = self.active.as_mut() {
                a.target = hit;
            }
        }

        self.announce_pickup(item, origin_container, origin_index);
        Some(DndEvent::DragStart {
            item,
            from_container: origin_container,
            from_index: origin_index,
            mode,
        })
    }

    pub(in crate::dnd) fn update_active_pointer(
        &mut self,
        point: DndPoint,
        delta: DndPoint,
        now_ms: u64,
    ) -> Option<DndEvent> {
        let (item, prev_target, active_rect) = {
            let active = self.active.as_mut()?;
            active.pointer = point;
            if delta.x.abs() > 1e-3 {
                active.vx.record_at(delta.x, now_ms);
            }
            if delta.y.abs() > 1e-3 {
                active.vy.record_at(delta.y, now_ms);
            }
            let vel_x = active.vx.velocity_at(now_ms);
            let vel_y = active.vy.velocity_at(now_ms);
            active.last_vel_x = vel_x;
            active.last_vel_y = vel_y;
            active.tilt_deg =
                compute_tilt_deg(vel_x, self.config.max_tilt_deg, self.config.reduced_motion);
            let rect = DndRect::new(
                point.x - active.grab_offset.x,
                point.y - active.grab_offset.y,
                active.live_size.0,
                active.live_size.1,
            );
            (active.item, active.target, rect)
        };

        let hit = self.detect_with_active_detector(point, active_rect);
        let collapsible_target = hit.and_then(|h| self.collapsible_key_for_contained_hit(point, h));
        self.hover_expand.update(collapsible_target, now_ms);

        let changed = !same_target(prev_target, hit);
        if let Some(a) = self.active.as_mut() {
            a.target = hit;
        }
        if changed {
            if let Some(h) = hit {
                self.announce_move(item, h);
            }
            Some(DndEvent::DragOver { item, hit })
        } else {
            None
        }
    }
}

#[inline]
fn compute_tilt_deg(vel_x: f32, max_tilt_deg: f32, reduced_motion: bool) -> f32 {
    if reduced_motion || !vel_x.is_finite() || !max_tilt_deg.is_finite() || max_tilt_deg <= 0.0 {
        return 0.0;
    }
    (vel_x / 900.0 * max_tilt_deg).clamp(-max_tilt_deg, max_tilt_deg)
}

#[inline]
pub(in crate::dnd) fn same_target(a: Option<CollisionHit>, b: Option<CollisionHit>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.container == y.container
                && x.item == y.item
                && x.index == y.index
                && x.position == y.position
        }
        _ => false,
    }
}
