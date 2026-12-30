//! Per-container gap/padding metrics and slot-fitting geometry helpers for [`DragDropEngine`].

use super::super::auto_scroll::ScrollContainerState;
use super::super::engine::{ContainerLayoutMetrics, DragDropEngine};
use super::super::geometry::{DndAxis, DndContainerId, DndRect};

impl DragDropEngine {
    #[inline]
    pub(super) fn advance_event_ms(&mut self, now_ms: u64) -> u64 {
        let effective = if now_ms > 0 {
            now_ms.max(self.last_event_ms)
        } else {
            self.last_event_ms
        };
        self.last_event_ms = effective;
        effective
    }

    pub(super) fn refresh_container_inset_from_first(&mut self, container: DndContainerId) {
        if let Some(c) = self.containers.iter_mut().find(|c| c.desc.id == container)
            && c.laid_out.is_valid()
            && let Some(first_rect) = c.metrics.slot0_rect
        {
            c.metrics.pad_top = Some((first_rect.y - c.laid_out.y).max(0.0));
            c.metrics.pad_start = Some(if c.desc.rtl && c.desc.axis != DndAxis::Vertical {
                (c.laid_out.right() - first_rect.right()).max(0.0)
            } else {
                (first_rect.x - c.laid_out.x).max(0.0)
            });
        }
    }

    /// Updates per-container `ContainerLayoutMetrics` directly from cached slot-0 / slot-1 /
    /// next-row rects without scanning `self.items` (`O(C)` container lookup, `O(1)` metric
    /// update per item layout). `rect` is where the layout put the item.
    pub(super) fn update_container_metrics_for_item(
        &mut self,
        container: DndContainerId,
        index: usize,
        rect: DndRect,
    ) {
        let Some(c) = self.containers.iter_mut().find(|c| c.desc.id == container) else {
            return;
        };
        let axis = c.desc.axis;
        let rtl = c.desc.rtl;
        if index == 0 {
            c.metrics.slot0_rect = Some(rect);
            if c.laid_out.is_valid() {
                c.metrics.pad_top = Some((rect.y - c.laid_out.y).max(0.0));
                c.metrics.pad_start = Some(if rtl && axis != DndAxis::Vertical {
                    (c.laid_out.right() - rect.right()).max(0.0)
                } else {
                    (rect.x - c.laid_out.x).max(0.0)
                });
            }
        } else if index == 1 {
            c.metrics.slot1_rect = Some(rect);
        }

        if let (Some(r0), Some(r1)) = (c.metrics.slot0_rect, c.metrics.slot1_rect) {
            match axis {
                DndAxis::Vertical => {
                    let g = r1.y - r0.bottom();
                    if g >= 0.0 {
                        c.metrics.main_gap = Some(g);
                    }
                }
                DndAxis::Horizontal => {
                    let g = if rtl {
                        r0.x - r1.right()
                    } else {
                        r1.x - r0.right()
                    };
                    if g >= 0.0 {
                        c.metrics.main_gap = Some(g);
                    }
                }
                DndAxis::Grid => {
                    if (r1.y - r0.y).abs() <= r0.height * 0.5 {
                        let g = if rtl {
                            r0.x - r1.right()
                        } else {
                            r1.x - r0.right()
                        };
                        if g >= 0.0 {
                            c.metrics.main_gap = Some(g);
                        }
                    } else {
                        let g = r1.y - r0.bottom();
                        if g >= 0.0 {
                            c.metrics.row_gap = Some(g);
                        }
                    }
                }
            }
        }
        if axis == DndAxis::Grid
            && index > 0
            && let Some(r0) = c.metrics.slot0_rect
            && rect.y >= r0.bottom() - 0.5
        {
            let g = (rect.y - r0.bottom()).max(0.0);
            c.metrics.row_gap = Some(c.metrics.row_gap.map_or(g, |cur| cur.min(g)));
        }
    }

    /// Returns cached container layout metrics (`O(C)` scan over registered containers).
    pub(in crate::dnd) fn container_metrics(
        &self,
        container: DndContainerId,
    ) -> ContainerLayoutMetrics {
        self.containers
            .iter()
            .find(|c| c.desc.id == container)
            .map_or(ContainerLayoutMetrics::default(), |c| c.metrics)
    }
}

/// Keeps the dragged item's own main-axis size while adapting its cross-axis extent to the
/// destination lane's measured slot (e.g. matching destination column width in vertical lists).
#[inline]
pub(in crate::dnd) fn cross_axis_fitted_size(
    active_w: f32,
    active_h: f32,
    slot: DndRect,
    axis: DndAxis,
) -> (f32, f32) {
    match axis {
        DndAxis::Vertical => (slot.width.max(1.0), active_h),
        DndAxis::Horizontal => (active_w, slot.height.max(1.0)),
        DndAxis::Grid => (active_w, active_h),
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(in crate::dnd) fn rect_after_slot(
    slot: DndRect,
    w: f32,
    h: f32,
    axis: DndAxis,
    rtl: bool,
    container_rect: DndRect,
    main_gap: f32,
    row_gap: f32,
    pad_start: f32,
) -> DndRect {
    match axis {
        DndAxis::Vertical => DndRect::new(slot.x, slot.bottom() + main_gap, w, h),
        DndAxis::Horizontal => {
            let x = if rtl {
                slot.x - main_gap - w
            } else {
                slot.right() + main_gap
            };
            DndRect::new(x, slot.y, w, h)
        }
        DndAxis::Grid => {
            let next_x = if rtl {
                slot.x - main_gap - w
            } else {
                slot.right() + main_gap
            };
            let wraps = container_rect.is_valid()
                && if rtl {
                    next_x < container_rect.x + pad_start - 1.0
                } else {
                    next_x + w > container_rect.right() - pad_start + 1.0
                };
            if wraps {
                let wrap_x = if rtl {
                    container_rect.right() - pad_start - w
                } else {
                    container_rect.x + pad_start
                };
                DndRect::new(wrap_x, slot.bottom() + row_gap, w, h)
            } else {
                DndRect::new(next_x, slot.y, w, h)
            }
        }
    }
}

#[inline]
pub(super) fn apply_scroll_fields(
    scroll: &mut ScrollContainerState,
    scroll_x: f32,
    scroll_y: f32,
    content_width: f32,
    content_height: f32,
) {
    if scroll_x.is_finite() {
        scroll.scroll_x = scroll_x;
    }
    if scroll_y.is_finite() {
        scroll.scroll_y = scroll_y;
    }
    if content_width.is_finite() && content_width > 0.0 {
        scroll.content_width = content_width;
    }
    if content_height.is_finite() && content_height > 0.0 {
        scroll.content_height = content_height;
    }
}
