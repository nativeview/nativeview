//! Core overlay scrollbar thumb drag and track-jump handling (shared by every self-drawing host
//! that paints overlay scrollbar thumbs via [`crate::scrollbar_thumbs`]: Skia, Windows D2D, etc.).
//!
//! Runs inside the core pointer stage (`PointerProbe::new` / `LaidOutScene::apply_pointer`) with
//! zero heap allocations in steady state, working identically for mouse, touch, and pen samples.

use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
    NV_POINTER_ID_ALL,
};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_store::NodeStore;

use super::{PointerOutcomeFlags, PointerProbe, PointerResolution};
use crate::scene::{
    effective_scrollbar_content, scrollbar_thumb_drag_offset_rtl, scrollbar_thumbs_rtl,
    LaidOutScene,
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

    /// Returns `true` if built-in overlay scrollbar thumb dragging is enabled on this scene.
    #[inline]
    pub fn overlay_scrollbars(&self) -> bool {
        self.overlay_scrollbars
    }

    /// Returns `true` while the user is actively dragging an overlay scrollbar thumb.
    #[inline]
    pub fn is_scrollbar_dragging(&self) -> bool {
        self.scrollbar_drag.is_some()
    }

    /// Walks from `painted` upward within the same top-layer scope looking for an overflowing
    /// scroll container (`shows_scrollbars`) whose vertical or horizontal overlay scrollbar strip
    /// contains `(x, y)`, resolving live animated transforms and layout rect overrides.
    pub(super) fn probe_scrollbar_hit_with_overrides(
        &self,
        store: &NodeStore,
        painted: Option<NodeId>,
        x: f32,
        y: f32,
        resolve_transform: impl Fn(NodeId, Option<nativeview_tables::transform::Transform2D>) -> Option<nativeview_tables::transform::Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<nativeview_engine::LayoutRect>) -> Option<nativeview_engine::LayoutRect>,
    ) -> Option<ScrollbarHit> {
        if !self.overlay_scrollbars || self.scrollbar_drag.is_some() {
            return None;
        }
        let mut cur = painted?;
        if self.is_inert_under_modal(store, cur) {
            return None;
        }
        for _ in 0..MAX_TREE_DEPTH {
            if self.style_cascade().shows_scrollbars(store, cur)
                && let Some((rect, lx, ly)) = self.surface_point_to_local_box_with_overrides(
                    store,
                    cur,
                    x,
                    y,
                    &resolve_transform,
                    &resolve_rect,
                )
                && lx >= rect.x
                && lx <= rect.x + rect.width
                && ly >= rect.y
                && ly <= rect.y + rect.height
                && let Some(raw_content) = self.scroll_content_size(store, cur)
            {
                let axes = self.scroll_axes_allow(store, cur);
                let is_rtl = self.style_cascade().is_rtl(store, cur);
                let content = effective_scrollbar_content(rect, raw_content, axes);
                let scroll = self.scroll_offset(cur);
                let overscroll = self.scroll_overscroll(cur);
                let (v, h) = scrollbar_thumbs_rtl(rect, scroll, content, overscroll, is_rtl);
                for (vertical, maybe_thumb) in [(true, v), (false, h)] {
                    let Some(th) = maybe_thumb else {
                        continue;
                    };
                    // Strip spans from half a thumb thickness inside the thumb to the container edge.
                    let (cross, strip_start, strip_end) = if vertical {
                        if is_rtl {
                            (lx, rect.x, th.x + th.width + 0.5 * th.width)
                        } else {
                            (lx, th.x - 0.5 * th.width, rect.x + rect.width)
                        }
                    } else {
                        (ly, th.y - 0.5 * th.height, rect.y + rect.height)
                    };
                    if cross < strip_start || cross > strip_end {
                        continue;
                    }
                    let (along, thumb_start, thumb_len, start) = if vertical {
                        (ly, th.y, th.height, scroll.1)
                    } else {
                        (lx, th.x, th.width, scroll.0)
                    };
                    let track_jump = if along < thumb_start || along > thumb_start + thumb_len {
                        Some(scrollbar_thumb_drag_offset_rtl(
                            rect,
                            content,
                            vertical,
                            start,
                            along - (thumb_start + 0.5 * thumb_len),
                            is_rtl,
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
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_scrollbar_sample(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        p: &PointerProbe,
        resolve_transform: impl Fn(NodeId, Option<nativeview_tables::transform::Transform2D>) -> Option<nativeview_tables::transform::Transform2D>,
        resolve_rect: impl Fn(NodeId, Option<nativeview_engine::LayoutRect>) -> Option<nativeview_engine::LayoutRect>,
        out: &mut EventBatchBuf,
        r: &mut PointerResolution,
    ) -> bool {
        if p.phase == InteractionEvent::PointerCancel && p.key.id == NV_POINTER_ID_ALL {
            self.scrollbar_drag = None;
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
                    // Uncaptured mouse released outside the window: end drag and fall through to
                    // normal hover/move handling.
                    if d.key.kind == PointerType::Mouse && (ev.pointer_buttons() & 1) == 0 {
                        self.scrollbar_drag = None;
                        return false;
                    }
                    if !store.is_connected(d.node)
                        || !self.style_cascade().shows_scrollbars(store, d.node)
                    {
                        self.scrollbar_drag = None;
                        return true;
                    }
                    let (Some((rect, lx, ly)), Some(raw_content)) = (
                        self.surface_point_to_local_box_with_overrides(
                            store,
                            d.node,
                            p.x,
                            p.y,
                            &resolve_transform,
                            &resolve_rect,
                        ),
                        self.scroll_content_size(store, d.node),
                    ) else {
                        self.scrollbar_drag = None;
                        return true;
                    };
                    let axes = self.scroll_axes_allow(store, d.node);
                    let is_rtl = self.style_cascade().is_rtl(store, d.node);
                    let content = effective_scrollbar_content(rect, raw_content, axes);
                    let along = if d.vertical { ly } else { lx };
                    let target = scrollbar_thumb_drag_offset_rtl(
                        rect,
                        content,
                        d.vertical,
                        d.start,
                        along - d.press,
                        is_rtl,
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
                    if p.key.kind.hovers() {
                        let _ = self.interaction.pointer_move_with(p.key, p.hit, |id| store.parent(id));
                        self.sync_tracker(store, r);
                    }
                    r.outcome = PointerOutcomeFlags::CONSUMED;
                    return true;
                }
                InteractionEvent::PointerCancel => {
                    self.scrollbar_drag = None;
                    if p.key.kind.hovers() {
                        let _ = self.interaction.pointer_move_with(p.key, None, |id| store.parent(id));
                        self.sync_tracker(store, r);
                    }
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
            if p.key.kind.hovers() {
                let _ = self.interaction.pointer_move_with(p.key, None, |id| store.parent(id));
                self.sync_tracker(store, r);
            }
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
