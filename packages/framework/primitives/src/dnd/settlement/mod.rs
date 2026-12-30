//! Frame-clock ticking, nested auto-scroll collision retargeting, overlay pose evaluation, and
//! velocity-preserving spring fly-back / fade drop settlement for [`DragDropEngine`].

mod target;

use nativeview_engine::ext::frame::TickDemand;
use nativeview_store::NodeId;

use super::activation::ActivationDecision;
use super::auto_scroll::{
    ScrollStep, compute_nested_auto_scroll_with_remainder, has_auto_scroll_demand,
};
use super::engine::{DragDropEngine, same_target};
use super::geometry::{DndItemId, DndPoint, DndRect};
use super::types::{
    DndEvent, DndTickOutcome, DragInputMode, DragOverlayPose, DropAnimationKind,
};

/// Bounded post-drop wait budget while holding a zero-displacement settlement alive for a
/// delayed destination layout pass before expiring cleanly.
const POST_DROP_LAYOUT_WAIT_FRAMES: u8 = 2;
const POST_DROP_LAYOUT_WAIT_MS: f32 = 50.0;

impl DragDropEngine {
    /// Returns the current floating overlay pose (during drag or drop settlement).
    pub fn overlay_pose(&self) -> DragOverlayPose {
        if let Some(active) = self.active {
            let rect = DndRect::new(
                active.pointer.x - active.grab_offset.x,
                active.pointer.y - active.grab_offset.y,
                active.live_size.0,
                active.live_size.1,
            );
            let scale = if self.config.reduced_motion {
                1.0
            } else {
                self.config.lift_scale
            };
            let tilt_deg = if self.config.reduced_motion || active.mode == DragInputMode::Keyboard {
                0.0
            } else {
                active.tilt_deg
            };
            return DragOverlayPose {
                visible: true,
                item: active.item,
                rect,
                grab_offset: active.grab_offset,
                scale,
                tilt_deg,
                opacity: 1.0,
                is_dropping: false,
                cancelled: false,
                is_aside: active.target.is_some_and(|hit| self.is_label(hit.container)),
            };
        }
        if let Some(s) = self.settlement {
            return match s.kind {
                DropAnimationKind::SpringFlyBack if !self.config.reduced_motion => {
                    let (rect, progress) = match self.settlement_driver.sample() {
                        Some((cur, p, _)) => (cur, p),
                        None => (
                            s.last_pose_rect,
                            if s.awaiting_measured_rect { 0.0 } else { 1.0 },
                        ),
                    };
                    DragOverlayPose {
                        visible: true,
                        item: s.item,
                        rect,
                        grab_offset: DndPoint::ZERO,
                        scale: s.start_scale + (1.0 - s.start_scale) * progress,
                        tilt_deg: s.start_tilt_deg * (1.0 - progress),
                        opacity: 1.0,
                        is_dropping: true,
                        cancelled: s.cancelled,
                        is_aside: false,
                    }
                }
                DropAnimationKind::Fade | DropAnimationKind::SpringFlyBack => {
                    let t = if s.fade_duration_ms > 0.0 {
                        (s.elapsed_ms / s.fade_duration_ms).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    DragOverlayPose {
                        visible: t < 1.0,
                        item: s.item,
                        rect: s.last_pose_rect,
                        grab_offset: s.grab_offset,
                        scale: 1.0,
                        tilt_deg: 0.0,
                        opacity: 1.0 - t,
                        is_dropping: true,
                        cancelled: s.cancelled,
                        is_aside: s.is_into_label,
                    }
                }
                DropAnimationKind::None => DragOverlayPose::default(),
            };
        }
        DragOverlayPose::default()
    }

    /// Says under which id an item that people have just dropped goes on, so that it flies to where that one is.
    pub fn lands_as(&mut self, item: DndItemId) {
        let Some(settlement) = self.settlement.as_mut().filter(|settlement| !settlement.cancelled) else {
            return;
        };
        settlement.item = item;
        // If it is not there yet, it says where it is when it is laid out.
        let place = self.items.iter().find(|it| it.desc.id == item && it.laid_out.is_valid());
        if let Some((container, laid_out)) = place.map(|it| (it.desc.container, it.laid_out)) {
            let _over = self.update_item_rect_from(item, Some(container), NodeId::NULL, laid_out, self.last_event_ms);
        }
    }

    /// Advances frame-driven sub-machines (touch long-press, hover-hold auto-expand, nested edge
    /// auto-scroll with live item retargeting, and drop settlement spring/fade). Strictly 0-alloc.
    pub fn tick(&mut self, now_ms: u64, scroll_out: &mut [ScrollStep]) -> DndTickOutcome {
        let mut outcome = DndTickOutcome::default();
        self.last_event_ms = now_ms;
        let prev_ms = self.last_tick_ms.replace(now_ms);
        let dt_ms = prev_ms.map_or(16.0, |p| now_ms.saturating_sub(p).min(100) as f32);
        let dt_s = (dt_ms * 0.001).clamp(0.0, 0.1);

        // Guard touch long-press activation so a stale timer can never hijack an active keyboard drag.
        if self.active.is_none() {
            match self.activator.tick(now_ms) {
                ActivationDecision::Activated { point, grab_offset } => {
                    if let Some(item) = self.pending_item
                        && let Some(ev) = self.activate_drag(
                            item,
                            DragInputMode::Pointer,
                            point,
                            grab_offset,
                            now_ms,
                        )
                    {
                        outcome.activated = true;
                        outcome.drag_start = Some(ev);
                        outcome.overlay_changed = true;
                    }
                }
                ActivationDecision::Cancelled { .. } => {
                    self.pending_item = None;
                }
                _ => {}
            }
        }

        if let Some(active) = self.active {
            if let Some(expand_key) = self.hover_expand.tick(now_ms) {
                outcome.hover_expand = Some(expand_key);
            }
            if active.mode == DragInputMode::Pointer && self.config.auto_scroll.enabled {
                let count = compute_nested_auto_scroll_with_remainder(
                    active.pointer,
                    &self.scroll_cache,
                    &mut self.scroll_remainders,
                    self.config.auto_scroll,
                    dt_s,
                    scroll_out,
                );
                // Persist per-container fractional remainders in O(1) per scrollport.
                for (&c_idx, &rem) in self
                    .scroll_container_indices
                    .iter()
                    .zip(self.scroll_remainders.iter())
                {
                    if let Some(entry) = self.containers.get_mut(c_idx) {
                        entry.scroll_rem = rem;
                    }
                }
                for step in &scroll_out[..count] {
                    self.apply_local_scroll_step(step);
                }
                outcome.scroll_count = count;
                if count > 0 {
                    outcome.drag_over = self.retarget_under_stationary_pointer(now_ms);
                }
            }
        }

        if let Some(mut s) = self.settlement {
            if s.awaiting_measured_rect {
                s.awaiting_frames = s.awaiting_frames.saturating_add(1);
            }
            let raw_settled = match s.kind {
                DropAnimationKind::SpringFlyBack if !self.config.reduced_motion => {
                    let (maybe_rect, flight_done) = self.settlement_driver.step(dt_s);
                    if let Some(r) = maybe_rect {
                        s.last_pose_rect = r;
                    }
                    flight_done
                }
                DropAnimationKind::Fade | DropAnimationKind::SpringFlyBack => {
                    s.elapsed_ms += dt_ms;
                    s.elapsed_ms >= s.fade_duration_ms
                }
                DropAnimationKind::None => true,
            };
            let elapsed_since_release = now_ms.saturating_sub(s.release_ms) as f32;
            let settled = if s.awaiting_measured_rect {
                if s.awaiting_frames < POST_DROP_LAYOUT_WAIT_FRAMES
                    && elapsed_since_release < POST_DROP_LAYOUT_WAIT_MS
                {
                    false
                } else {
                    s.awaiting_measured_rect = false;
                    raw_settled
                }
            } else {
                raw_settled
            };
            outcome.overlay_changed = true;
            if settled {
                self.settlement_driver.clear();
                self.settlement = None;
                outcome.drop_settled = true;
            } else {
                self.settlement = Some(s);
            }
        }

        outcome
    }

    /// Computes the minimal [`TickDemand`] needed by the host frame clock (`Idle` once clamped
    /// at scroll boundaries or when no timed/animated work remains).
    pub fn next_tick_demand(&self, now_ms: u64) -> TickDemand {
        if self.settlement.is_some() {
            return TickDemand::NextFrame;
        }
        if let Some(active) = self.active {
            if active.mode == DragInputMode::Pointer
                && self.config.auto_scroll.enabled
                && self.has_unclamped_scroll_demand(active.pointer)
            {
                return TickDemand::NextFrame;
            }
            if let Some(deadline) = self.hover_expand.next_deadline_ms() {
                return demand_until(now_ms, deadline);
            }
            return TickDemand::Idle;
        }
        if let Some(deadline) = self.activator.next_deadline_ms() {
            return demand_until(now_ms, deadline);
        }
        TickDemand::Idle
    }

    fn has_unclamped_scroll_demand(&self, pointer: DndPoint) -> bool {
        has_auto_scroll_demand(pointer, &self.scroll_cache, self.config.auto_scroll)
    }

    fn apply_local_scroll_step(&mut self, step: &ScrollStep) {
        if let Some(entry) = self
            .containers
            .iter_mut()
            .find(|c| c.desc.id == step.container_id)
            && let Some(sc) = entry.desc.scroll.as_mut()
        {
            sc.scroll_x = step.next_scroll_x;
            sc.scroll_y = step.next_scroll_y;
        }
        self.place_all();
    }

    pub(super) fn retarget_under_stationary_pointer(&mut self, now_ms: u64) -> Option<DndEvent> {
        let active = self.active?;
        if active.mode != DragInputMode::Pointer {
            return None;
        }
        let active_rect = DndRect::new(
            active.pointer.x - active.grab_offset.x,
            active.pointer.y - active.grab_offset.y,
            active.live_size.0,
            active.live_size.1,
        );
        let hit = self.detect_with_active_detector(active.pointer, active_rect);
        let collapsible =
            hit.and_then(|h| self.collapsible_key_for_contained_hit(active.pointer, h));
        self.hover_expand.update(collapsible, now_ms);
        let changed = !same_target(active.target, hit);
        if let Some(a) = self.active.as_mut() {
            a.target = hit;
        }
        if changed {
            if let Some(h) = hit {
                self.announce_move(active.item, h);
            }
            Some(DndEvent::DragOver {
                item: active.item,
                hit,
            })
        } else {
            None
        }
    }
}

#[inline]
fn demand_until(now_ms: u64, deadline_ms: u64) -> TickDemand {
    if deadline_ms <= now_ms {
        TickDemand::NextFrame
    } else {
        let delta = deadline_ms.saturating_sub(now_ms).min(u32::MAX as u64) as u32;
        TickDemand::AfterMs(delta).normalize()
    }
}
