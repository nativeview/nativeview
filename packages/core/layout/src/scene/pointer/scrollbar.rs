//! Core overlay scrollbar thumb drag and track-jump handling (shared by every self-drawing host
//! that paints overlay scrollbar thumbs via [`crate::scrollbar_thumbs`]: Skia, Windows D2D, etc.).
//!
//! Runs inside the core pointer stage (`PointerProbe::new` / `LaidOutScene::apply_pointer`) with
//! zero heap allocations in steady state, working identically for mouse, touch, and pen samples.

use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
    NV_POINTER_ID_ALL,
};
use nativeview_engine::tracker::PointerKey;
use nativeview_store::NodeStore;

use super::{PointerOutcomeFlags, PointerProbe, PointerResolution};
use crate::scene::{
    scrollbar_thumb_drag_offset, scrollbar_thumbs, shows_scrollbars, LaidOutScene,
};
use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

/// An active overlay scrollbar thumb drag owned by one pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScrollbarDrag {
    pub(crate) key: PointerKey,
    pub(crate) node: NodeId,
    pub(crate) vertical: bool,
    /// Pointer coordinate along the dragged axis at press time.
    pub(crate) press: f32,
    /// Scroll offset along the dragged axis after any initial track jump.
    pub(crate) start: f32,
}

/// Read-only probe result for a primary `PointerDown` landing on an overlay scrollbar thumb/track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScrollbarHit {
    pub(crate) node: NodeId,
    pub(crate) vertical: bool,
    pub(crate) press: f32,
    pub(crate) start: f32,
    /// Set when the press landed on the bar track outside the thumb (jump to center thumb there).
    pub(crate) track_jump: Option<f32>,
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Enables or disables core pointer-stage overlay scrollbar thumb drag & track-jump handling.
    ///
    /// Self-drawing hosts that paint overlay thumbs (`SkiaBackend`, Windows D2D via
    /// `NV_RUNTIME_FLAG_OVERLAY_SCROLLBARS`) enable this; native-widget hosts with OS scrollbars
    /// leave it off so edge strips never steal clicks.
    #[inline]
    pub fn set_overlay_scrollbars(&mut self, enabled: bool) {
        self.overlay_scrollbars = enabled;
        if !enabled {
            self.scrollbar_drag = None;
        }
    }

    #[inline]
    pub fn overlay_scrollbars(&self) -> bool {
        self.overlay_scrollbars
    }

    #[inline]
    pub fn is_scrollbar_dragging(&self) -> bool {
        self.scrollbar_drag.is_some()
    }

    /// Walks from `painted` upward within the same top-layer scope looking for an overflowing
    /// scroll container (`shows_scrollbars`) whose vertical or horizontal overlay scrollbar strip
    /// contains `(x, y)`.
    pub(super) fn probe_scrollbar_hit(
        &self,
        store: &NodeStore,
        painted: Option<NodeId>,
        x: f32,
        y: f32,
    ) -> Option<ScrollbarHit> {
        if !self.overlay_scrollbars || self.scrollbar_drag.is_some() {
            return None;
        }
        let mut cur = painted?;
        for _ in 0..MAX_TREE_DEPTH {
            if shows_scrollbars(store, cur)
                && let Some(rect) = self.visual_rect_of(store, cur)
                && x >= rect.x
                && x <= rect.x + rect.width
                && y >= rect.y
                && y <= rect.y + rect.height
                && let Some(content) = self.scroll_content_size(store, cur)
            {
                let scroll = self.scroll_offset(cur);
                let overscroll = self.scroll_overscroll(cur);
                let (v, h) = scrollbar_thumbs(rect, scroll, content, overscroll);
                for (vertical, maybe_thumb) in [(true, v), (false, h)] {
                    let Some(th) = maybe_thumb else {
                        continue;
                    };
                    // Strip spans from half a thumb thickness inside the thumb to the container edge.
                    let (cross, strip_start, strip_end) = if vertical {
                        (x, th.x - 0.5 * th.width, rect.x + rect.width)
                    } else {
                        (y, th.y - 0.5 * th.height, rect.y + rect.height)
                    };
                    if cross < strip_start || cross > strip_end {
                        continue;
                    }
                    let (along, thumb_start, thumb_len, start) = if vertical {
                        (y, th.y, th.height, scroll.1)
                    } else {
                        (x, th.x, th.width, scroll.0)
                    };
                    let track_jump = if along < thumb_start || along > thumb_start + thumb_len {
                        Some(scrollbar_thumb_drag_offset(
                            rect,
                            content,
                            vertical,
                            start,
                            along - (thumb_start + 0.5 * thumb_len),
                        ))
                    } else {
                        None
                    };
                    return Some(ScrollbarHit {
                        node: cur,
                        vertical,
                        press: along,
                        start,
                        track_jump,
                    });
                }
            }
            if self.resolved_overlay(cur).is_some() {
                break;
            }
            let Some(parent) = store.parent(cur) else {
                break;
            };
            cur = parent;
        }
        None
    }

    /// Drives an active or newly starting overlay scrollbar thumb drag for raw sample `ev`.
    /// Returns `true` when the scrollbar drag consumed the sample (bypassing normal pointer
    /// dispatch, `:active`, `Press`, and gesture arenas).
    pub(super) fn apply_scrollbar_sample(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        p: &PointerProbe,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) -> bool {
        if p.phase == InteractionEvent::PointerCancel && p.key.id == NV_POINTER_ID_ALL {
            if let Some(d) = self.scrollbar_drag
                && d.key.kind == p.key.kind
            {
                self.scrollbar_drag = None;
            }
            return false;
        }

        if let Some(d) = self.scrollbar_drag
            && d.key == p.key
        {
            match p.phase {
                InteractionEvent::PointerDown => {
                    // Lost release: drop stale drag and let the new press proceed cleanly.
                    self.scrollbar_drag = None;
                }
                InteractionEvent::PointerMove => {
                    if !store.is_connected(d.node) || !shows_scrollbars(store, d.node) {
                        self.scrollbar_drag = None;
                        return true;
                    }
                    let (Some(rect), Some(content)) = (
                        self.visual_rect_of(store, d.node),
                        self.scroll_content_size(store, d.node),
                    ) else {
                        self.scrollbar_drag = None;
                        return true;
                    };
                    let along = if d.vertical { p.y } else { p.x };
                    let target = scrollbar_thumb_drag_offset(
                        rect,
                        content,
                        d.vertical,
                        d.start,
                        along - d.press,
                    );
                    self.apply_scrollbar_axis_offset(
                        store,
                        d.node,
                        d.vertical,
                        target,
                        ev.surface(),
                        p.timestamp,
                        out,
                        r,
                    );
                    r.outcome = PointerOutcomeFlags::CONSUMED;
                    return true;
                }
                InteractionEvent::PointerUp if p.button == 0 => {
                    self.scrollbar_drag = None;
                    r.outcome = PointerOutcomeFlags::CONSUMED;
                    return true;
                }
                InteractionEvent::PointerCancel => {
                    self.scrollbar_drag = None;
                    r.outcome = PointerOutcomeFlags::CONSUMED;
                    return true;
                }
                InteractionEvent::PointerLeave => {
                    // Cursor left window while OS capture holds the drag: keep drag alive.
                    r.outcome = PointerOutcomeFlags::CONSUMED;
                    return true;
                }
                _ => {
                    r.outcome = PointerOutcomeFlags::CONSUMED;
                    return true;
                }
            }
        }

        if p.phase == InteractionEvent::PointerDown
            && p.button == 0
            && let Some(hit) = p.scrollbar_hit
        {
            let mut start = hit.start;
            if let Some(target) = hit.track_jump {
                start = self.apply_scrollbar_axis_offset(
                    store,
                    hit.node,
                    hit.vertical,
                    target,
                    ev.surface(),
                    p.timestamp,
                    out,
                    r,
                );
            }
            self.scrollbar_drag = Some(ScrollbarDrag {
                key: p.key,
                node: hit.node,
                vertical: hit.vertical,
                press: hit.press,
                start,
            });
            r.outcome = PointerOutcomeFlags::CONSUMED;
            return true;
        }

        false
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_scrollbar_axis_offset(
        &mut self,
        store: &NodeStore,
        node: NodeId,
        vertical: bool,
        target: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) -> f32 {
        let (cur_x, cur_y) = self.scroll_offset(node);
        let (nx, ny) = if vertical { (cur_x, target) } else { (target, cur_y) };
        let (cx, cy, changed) = self.set_scroll_offset_clamped(store, node, nx, ny);
        self.scroll.chain_changed_scratch.clear();
        self.scroll.chain_clamped_scratch.clear();
        if changed {
            self.scroll.chain_changed_scratch.push(node);
            self.scroll.chain_clamped_scratch.push(node);
            self.push_scroll_events(store, surface, timestamp, &[node], out);
            r.scrolled = true;
        }
        if vertical { cy } else { cx }
    }
}
