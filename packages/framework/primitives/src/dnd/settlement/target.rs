//! Drop commit, destination slot resolution, and spring/fade settlement startup for
//! [`DragDropEngine`].

use super::super::collision::CollisionHit;
use super::super::engine::{ActiveDrag, DragDropEngine, DropSettlement};
use super::super::geometry::{DndAxis, DndContainerId, DndItemId, DndPoint, DndRect, DropPosition};
use super::super::registry::{cross_axis_fitted_size, rect_after_slot};
use super::super::types::{DndEvent, DragInputMode, DropAnimationKind, resolve_insertion_index};

impl DragDropEngine {
    pub(in crate::dnd) fn start_settlement(
        &mut self,
        active: ActiveDrag,
        dest_container: DndContainerId,
        dest_index: usize,
        dest_rect: DndRect,
        cancelled: bool,
        now_ms: u64,
    ) {
        // Anchor the frame clock to the actual release timestamp so a long idle period before
        // drop never causes the first post-drop tick to clamp `dt_ms` to 100ms.
        self.last_tick_ms = Some(now_ms);
        let is_into_label = !cancelled && self.is_label(dest_container);
        // What goes into a name is not to be seen there, so it has nowhere to fly.
        let kind = if (self.config.reduced_motion || is_into_label)
            && self.config.drop_animation == DropAnimationKind::SpringFlyBack
        {
            DropAnimationKind::Fade
        } else {
            self.config.drop_animation
        };
        if kind == DropAnimationKind::None {
            self.settlement_driver.clear();
            self.settlement = None;
            return;
        }
        let from_rect = DndRect::new(
            active.pointer.x - active.grab_offset.x,
            active.pointer.y - active.grab_offset.y,
            active.live_size.0.max(1.0),
            active.live_size.1.max(1.0),
        );
        let to_rect = if dest_rect.is_valid() {
            dest_rect
        } else {
            from_rect
        };
        let apply_release_vel = active.mode == DragInputMode::Pointer;
        if kind == DropAnimationKind::SpringFlyBack && !self.config.reduced_motion {
            self.settlement_driver.start(
                from_rect,
                to_rect,
                self.config.drop_spring,
                (active.last_vel_x, active.last_vel_y),
                apply_release_vel,
                self.config.reduced_motion,
            );
        } else {
            self.settlement_driver.clear();
        }
        self.settlement = Some(DropSettlement {
            item: active.item,
            kind,
            origin_container: active.origin_container,
            origin_index: active.origin_index,
            dest_container,
            dest_index,
            to_rect,
            to_laid_out: self.lay_out_in(dest_container, to_rect),
            is_into_label,
            grab_offset: active.grab_offset,
            from_rect,
            release_vel: (active.last_vel_x, active.last_vel_y),
            apply_release_vel,
            awaiting_measured_rect: !cancelled,
            awaiting_frames: 0,
            release_ms: now_ms,
            last_pose_rect: from_rect,
            start_scale: if self.config.reduced_motion {
                1.0
            } else {
                self.config.lift_scale
            },
            start_tilt_deg: active.tilt_deg,
            elapsed_ms: 0.0,
            fade_duration_ms: self.config.fade_duration_ms as f32,
            cancelled,
        });
    }

    pub(in crate::dnd) fn commit_drop(&mut self, now_ms: u64) -> Option<DndEvent> {
        let active = self.active.take()?;
        self.hover_expand.reset();

        let (to_container, to_index, position, target_item, dest_rect) = match active.target {
            Some(hit) => {
                let same = hit.container == active.origin_container;
                let count = self.container_item_count(hit.container);
                let (idx, pos) = if hit.item.is_none() {
                    if same && active.origin_rect.contains(active.pointer) {
                        (active.origin_index, DropPosition::Before)
                    } else if count == 0 {
                        (0, DropPosition::On)
                    } else {
                        let gap_idx = self.resolve_container_gap_index(
                            hit.container,
                            active.item,
                            active.pointer,
                            same,
                            active.origin_index,
                            count,
                        );
                        (gap_idx, DropPosition::On)
                    }
                } else {
                    (
                        resolve_insertion_index(
                            same,
                            active.origin_index,
                            hit.index,
                            hit.position,
                            count,
                        ),
                        hit.position,
                    )
                };
                let dest = self.resolve_settlement_rect(&active, hit, same, idx);
                (hit.container, idx, pos, hit.item, dest)
            }
            None => (
                active.origin_container,
                active.origin_index,
                DropPosition::Before,
                None,
                active.origin_rect,
            ),
        };

        self.start_settlement(active, to_container, to_index, dest_rect, false, now_ms);
        self.announce_drop(active.item, to_container, to_index);
        Some(DndEvent::DragEnd {
            item: active.item,
            from_container: active.origin_container,
            from_index: active.origin_index,
            to_container,
            to_index,
            position,
            target_item,
        })
    }

    fn resolve_container_gap_index(
        &self,
        container: DndContainerId,
        active_item: DndItemId,
        pointer: DndPoint,
        same: bool,
        origin_index: usize,
        count: usize,
    ) -> usize {
        let (axis, rtl) = self
            .containers
            .iter()
            .find(|c| c.desc.id == container)
            .map_or((DndAxis::Vertical, false), |c| (c.desc.axis, c.desc.rtl));
        let mut insert_before: Option<usize> = None;
        for it in &self.items {
            if it.desc.container != container
                || it.desc.id == active_item
                || !it.desc.rect.is_valid()
            {
                continue;
            }
            let r = it.desc.rect;
            let c = r.center();
            let before = match axis {
                DndAxis::Vertical => pointer.y < c.y,
                DndAxis::Horizontal => {
                    if rtl {
                        pointer.x > c.x
                    } else {
                        pointer.x < c.x
                    }
                }
                DndAxis::Grid => {
                    let row_tol = r.height * 0.5;
                    if pointer.y < c.y - row_tol {
                        true
                    } else if (pointer.y - c.y).abs() <= row_tol {
                        if rtl {
                            pointer.x > c.x
                        } else {
                            pointer.x < c.x
                        }
                    } else {
                        false
                    }
                }
            };
            if before {
                insert_before =
                    Some(insert_before.map_or(it.desc.index, |cur| cur.min(it.desc.index)));
            }
        }
        let raw = insert_before.unwrap_or(count);
        if same {
            let adjusted = if origin_index < raw {
                raw.saturating_sub(1)
            } else {
                raw
            };
            adjusted.min(count.saturating_sub(1))
        } else {
            raw.min(count)
        }
    }

    fn resolve_settlement_rect(
        &self,
        active: &ActiveDrag,
        hit: CollisionHit,
        same: bool,
        to_index: usize,
    ) -> DndRect {
        if same && to_index == active.origin_index {
            return active.origin_rect;
        }
        let (axis, rtl, container_rect) = self
            .containers
            .iter()
            .find(|c| c.desc.id == hit.container)
            .map_or((DndAxis::Vertical, false, DndRect::ZERO), |c| {
                (c.desc.axis, c.desc.rtl, c.desc.rect)
            });

        let active_w = active.live_size.0.max(1.0);
        let active_h = active.live_size.1.max(1.0);

        // Same-container moves: account for the vacated source slot so downward moves land at
        // the exact post-reorder trailing edge (even with heterogeneous item heights/widths).
        if same
            && let Some(slot_rect) = self
                .items
                .iter()
                .find(|it| {
                    it.desc.container == hit.container
                        && it.desc.index == to_index
                        && it.desc.rect.is_valid()
                })
                .map(|it| it.desc.rect)
        {
            return match axis {
                DndAxis::Vertical => {
                    if to_index > active.origin_index {
                        DndRect::new(
                            slot_rect.x,
                            slot_rect.bottom() - active_h,
                            slot_rect.width.max(1.0),
                            active_h,
                        )
                    } else {
                        DndRect::new(slot_rect.x, slot_rect.y, slot_rect.width.max(1.0), active_h)
                    }
                }
                DndAxis::Horizontal => {
                    let x = if to_index > active.origin_index {
                        if rtl {
                            slot_rect.x
                        } else {
                            slot_rect.right() - active_w
                        }
                    } else if rtl {
                        slot_rect.right() - active_w
                    } else {
                        slot_rect.x
                    };
                    DndRect::new(x, slot_rect.y, active_w, slot_rect.height.max(1.0))
                }
                DndAxis::Grid => slot_rect,
            };
        }

        let dst_m = self.container_metrics(hit.container);
        let org_m = self.container_metrics(active.origin_container);
        let main_gap = dst_m
            .main_gap
            .or(dst_m.row_gap)
            .or(org_m.main_gap)
            .or(org_m.row_gap)
            .unwrap_or(0.0);
        let row_gap = dst_m.row_gap.or(org_m.row_gap).unwrap_or(main_gap);
        let pad_start = dst_m.pad_start.or(org_m.pad_start).unwrap_or(0.0);
        let pad_top = dst_m.pad_top.or(org_m.pad_top).unwrap_or(0.0);

        // Cross-container container-gap placement (`hit.item.is_none()`): place at the resolved
        // gap slot (or after the last item with measured gap/wrap, or inside container padding).
        if hit.item.is_none() {
            if let Some(next_rect) = self
                .items
                .iter()
                .find(|it| {
                    it.desc.container == hit.container
                        && it.desc.id != active.item
                        && it.desc.index == to_index
                        && it.desc.rect.is_valid()
                })
                .map(|it| it.desc.rect)
            {
                let (w, h) = cross_axis_fitted_size(active_w, active_h, next_rect, axis);
                return DndRect::new(next_rect.x, next_rect.y, w, h);
            }
            if let Some(last_rect) = self
                .items
                .iter()
                .filter(|it| {
                    it.desc.container == hit.container
                        && it.desc.id != active.item
                        && it.desc.rect.is_valid()
                })
                .max_by_key(|it| it.desc.index)
                .map(|it| it.desc.rect)
            {
                let (w, h) = cross_axis_fitted_size(active_w, active_h, last_rect, axis);
                return rect_after_slot(
                    last_rect,
                    w,
                    h,
                    axis,
                    rtl,
                    container_rect,
                    main_gap,
                    row_gap,
                    pad_start,
                );
            }
            let base = if container_rect.is_valid() {
                container_rect
            } else if hit.rect.is_valid() {
                hit.rect
            } else {
                return active.origin_rect;
            };
            let x = if rtl && axis != DndAxis::Vertical {
                base.right() - pad_start - active_w
            } else {
                base.x + pad_start
            };
            return DndRect::new(x, base.y + pad_top, active_w, active_h);
        }

        if !hit.rect.is_valid() {
            return active.origin_rect;
        }
        let (w, h) = cross_axis_fitted_size(active_w, active_h, hit.rect, axis);
        match hit.position {
            DropPosition::After => rect_after_slot(
                hit.rect,
                w,
                h,
                axis,
                rtl,
                container_rect,
                main_gap,
                row_gap,
                pad_start,
            ),
            DropPosition::Before | DropPosition::On => DndRect::new(hit.rect.x, hit.rect.y, w, h),
        }
    }
}
