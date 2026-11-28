//! Zero-steady-state-allocation builder populating [`InspectorOverlayList`] from live
//! `SkiaBackend` layout, stacking plan, and heat-tracker state.

use core::fmt;

use nve_abi::{ColorRgba, NodeId};
use nve_backend_headless::HeadlessBackend;
use nve_engine::{LayoutRect, Viewport};
use nve_layout::{
    compute_layout_warnings, compute_stacking_reasons, resolve_fallback_box_edges, ScopeKind,
    StackingStyleSource, StoreLayoutEngine,
};
use nve_store::NodeStore;
use nve_tables::tables::{DebugId, Visual};

use crate::frame_hook::SkiaFrameHooks;
use crate::inspector::{
    InspectorFlags, InspectorHeatTracker, InspectorNodeSnapshot, InspectorOverlayList,
    InspectorRect, LayoutWarningFlags, DEFAULT_FLASH_TTL, INSPECTOR_BORDER_COLOR,
    INSPECTOR_CONTENT_COLOR, INSPECTOR_FLASH_COMPOSITE_RGB, INSPECTOR_FLASH_LAYOUT_RGB,
    INSPECTOR_FLASH_PAINT_RGB, INSPECTOR_MARGIN_COLOR, INSPECTOR_OUTLINE_COLOR,
    INSPECTOR_PADDING_COLOR,
};
use crate::retained::SceneDirtyKind;
use crate::retained::sync::SkiaStackingStyleSource;
use crate::SkiaBackend;

const MAX_STACKING_CHIPS: usize = 32;
const MAX_WARNING_BADGES: usize = 16;

fn push_ring_bands(
    overlays: &mut InspectorOverlayList,
    outer: LayoutRect,
    inner: LayoutRect,
    fill: ColorRgba,
) {
    let top_h = (inner.y - outer.y).max(0.0);
    let bot_y = (inner.y + inner.height).max(outer.y);
    let bot_h = (outer.y + outer.height - bot_y).max(0.0);
    let left_w = (inner.x - outer.x).max(0.0);
    let right_x = (inner.x + inner.width).max(outer.x);
    let right_w = (outer.x + outer.width - right_x).max(0.0);
    let mid_y = inner.y.max(outer.y);
    let mid_h = ((outer.y + outer.height).min(inner.y + inner.height) - mid_y).max(0.0);

    let push = |out: &mut InspectorOverlayList, rect: LayoutRect| {
        out.push_rect(InspectorRect {
            rect,
            fill,
            stroke: ColorRgba::TRANSPARENT,
            stroke_width: 0.0,
            radius: 0.0,
        });
    };
    if top_h > 0.0 {
        push(overlays, LayoutRect { x: outer.x, y: outer.y, width: outer.width, height: top_h });
    }
    if bot_h > 0.0 {
        push(overlays, LayoutRect { x: outer.x, y: bot_y, width: outer.width, height: bot_h });
    }
    if left_w > 0.0 && mid_h > 0.0 {
        push(overlays, LayoutRect { x: outer.x, y: mid_y, width: left_w, height: mid_h });
    }
    if right_w > 0.0 && mid_h > 0.0 {
        push(overlays, LayoutRect { x: right_x, y: mid_y, width: right_w, height: mid_h });
    }
}

struct CompactEdges([f32; 4]);

impl fmt::Display for CompactEdges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [t, r, b, l] = [
            self.0[0].round() as i32,
            self.0[1].round() as i32,
            self.0[2].round() as i32,
            self.0[3].round() as i32,
        ];
        if t == r && r == b && b == l {
            write!(f, "{t}")
        } else if t == b && l == r {
            write!(f, "{t}/{r}")
        } else {
            write!(f, "{t}/{r}/{b}/{l}")
        }
    }
}

#[inline]
pub(super) fn visual_rect_from_parts<L: StoreLayoutEngine>(
    layout_tree: &HeadlessBackend<L>,
    frame_hooks: &SkiaFrameHooks,
    store: &NodeStore,
    id: NodeId,
) -> Option<LayoutRect> {
    layout_tree
        .scene()
        .visual_rect_of_with_transform(store, id, |nid, base| {
            frame_hooks.resolve_transform(nid, base)
        })
}

pub(super) fn snapshot_from_parts<L: StoreLayoutEngine>(
    layout_tree: &HeadlessBackend<L>,
    frame_hooks: &SkiaFrameHooks,
    viewport: Viewport,
    heat: &InspectorHeatTracker,
    store: &NodeStore,
    id: NodeId,
) -> Option<InspectorNodeSnapshot> {
    if !store.is_live(id) {
        return None;
    }
    let border_box = visual_rect_from_parts(layout_tree, frame_hooks, store, id)?;
    let edges = layout_tree
        .layout_engine()
        .box_edges_of(id)
        .unwrap_or_else(|| resolve_fallback_box_edges(store, id, border_box));
    let style_src = SkiaStackingStyleSource::new(layout_tree, frame_hooks);
    let is_top_layer = layout_tree.scene().resolved_overlay(id).is_some();
    let (is_real_sc, z_index, sc_reason) =
        compute_stacking_reasons(store, &style_src, id, is_top_layer);
    let clips = style_src.clips_overflow(store, id);
    let warnings = compute_layout_warnings(store, id, border_box, edges, viewport, clips);
    let nh = heat.heat_of(id).unwrap_or_default();
    Some(InspectorNodeSnapshot {
        node_id: id,
        border_box,
        edges,
        is_real_sc,
        z_index,
        sc_reason,
        warnings,
        paint_count: nh.paint_reemits,
        layout_count: nh.layout_commits,
        recompose_count: nh.dirty_commits,
        last_dirty_kind: nh.last_kind,
    })
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Populates the backend's reusable [`InspectorOverlayList`] for the current frame with **0
    /// steady-state heap allocations** after warm-up. Returns `None` immediately when disabled.
    pub fn build_inspector_overlays(
        &mut self,
        store: &NodeStore,
        last_frame_us: u64,
    ) -> Option<&InspectorOverlayList> {
        let insp = self.inspector.as_deref_mut()?;
        insp.last_frame_us = last_frame_us;
        let flags = insp.flags;
        let active_node = insp.active_node();
        let last_chunks = insp.last_commit_chunks;
        let heat = &insp.heat;
        let overlays = &mut insp.overlays;
        overlays.clear();

        let layout_tree = &self.layout_tree;
        let frame_hooks = &self.frame_hooks;
        let scene = &self.scene;
        let viewport = self.viewport;

        // 1. Active decaying paint-flash borders.
        if flags.contains(InspectorFlags::PAINT_FLASHES) {
            for &id in heat.active_flashes() {
                let Some(nh) = heat.heat_of(id) else { continue };
                if nh.ttl_frames == 0 {
                    continue;
                }
                let Some(rect) = visual_rect_from_parts(layout_tree, frame_hooks, store, id) else {
                    continue;
                };
                let (r, g, b) = match SceneDirtyKind::from_u8(nh.last_kind) {
                    SceneDirtyKind::CompositeOnly => INSPECTOR_FLASH_COMPOSITE_RGB,
                    SceneDirtyKind::PaintOnly => INSPECTOR_FLASH_PAINT_RGB,
                    SceneDirtyKind::LayoutOrTree => INSPECTOR_FLASH_LAYOUT_RGB,
                    SceneDirtyKind::None => continue,
                };
                let alpha = ((nh.ttl_frames as f32 / DEFAULT_FLASH_TTL as f32) * 235.0)
                    .round()
                    .clamp(24.0, 235.0) as u8;
                let stroke = ColorRgba::rgba(r, g, b, alpha);
                overlays.push_rect(InspectorRect {
                    rect,
                    fill: ColorRgba::rgba(r, g, b, alpha / 8),
                    stroke,
                    stroke_width: 2.0,
                    radius: 2.0,
                });
                if nh.dirty_commits > 1 {
                    overlays.push_label_fmt(
                        rect.x + 2.0,
                        rect.y + 2.0,
                        ColorRgba::rgba(15, 23, 42, alpha.max(160)),
                        stroke,
                        ColorRgba::rgb(248, 250, 252),
                        9.0,
                        false,
                        format_args!("x{}", nh.dirty_commits),
                    );
                }
            }
        }

        // 2. Stacking-context chips from `scene.stacking_plan().scopes`.
        if flags.contains(InspectorFlags::STACKING_BADGES) {
            let mut emitted = 0usize;
            for sc in &scene.stacking_plan().scopes {
                if emitted >= MAX_STACKING_CHIPS || sc.hidden || sc.node_id == NodeId::ROOT {
                    continue;
                }
                let is_interesting = sc.kind == ScopeKind::RealStackingContext
                    || sc.is_top_layer()
                    || sc.is_sticky()
                    || sc.has_scroll();
                if !is_interesting {
                    continue;
                }
                let Some(rect) = visual_rect_from_parts(layout_tree, frame_hooks, store, sc.node_id)
                else {
                    continue;
                };
                let (bg, border) = if sc.is_top_layer() {
                    (ColorRgba::rgba(126, 34, 206, 225), ColorRgba::rgba(216, 180, 254, 220))
                } else if sc.is_sticky() {
                    (ColorRgba::rgba(15, 118, 110, 220), ColorRgba::rgba(94, 234, 212, 220))
                } else if sc.has_scroll() && sc.kind != ScopeKind::RealStackingContext {
                    (ColorRgba::rgba(3, 105, 161, 220), ColorRgba::rgba(125, 211, 252, 220))
                } else {
                    (ColorRgba::rgba(55, 48, 163, 220), ColorRgba::rgba(165, 180, 252, 220))
                };
                let z = store.try_row::<Visual>(sc.node_id).and_then(|v| v.z_index());
                let x = (rect.x + rect.width - 2.0).clamp(6.0, (viewport.width - 4.0).max(6.0));
                let y = rect.y.clamp(4.0, (viewport.height - 18.0).max(4.0));
                if sc.is_top_layer() {
                    overlays.push_label_fmt(x, y, bg, border, ColorRgba::WHITE, 9.0, true, format_args!("TOP"));
                } else if sc.is_sticky() {
                    overlays.push_label_fmt(x, y, bg, border, ColorRgba::WHITE, 9.0, true, format_args!("STICKY"));
                } else if sc.has_scroll() && sc.kind != ScopeKind::RealStackingContext {
                    overlays.push_label_fmt(x, y, bg, border, ColorRgba::WHITE, 9.0, true, format_args!("SCROLL"));
                } else if let Some(zv) = z {
                    overlays.push_label_fmt(x, y, bg, border, ColorRgba::WHITE, 9.0, true, format_args!("SC z={zv}"));
                } else {
                    overlays.push_label_fmt(x, y, bg, border, ColorRgba::WHITE, 9.0, true, format_args!("SC"));
                }
                emitted += 1;
            }
        }

        // 3. Layout warnings on live chunks (bounded).
        if flags.contains(InspectorFlags::LAYOUT_WARNINGS) {
            let mut warned = 0usize;
            for chunk in &scene.chunks {
                if warned >= MAX_WARNING_BADGES || !chunk.is_live() || chunk.node_id == NodeId::ROOT {
                    continue;
                }
                let Some(snap) = snapshot_from_parts(
                    layout_tree,
                    frame_hooks,
                    viewport,
                    heat,
                    store,
                    chunk.node_id,
                ) else {
                    continue;
                };
                if snap.warnings.is_empty() {
                    continue;
                }
                let tag = if snap.warnings.contains(LayoutWarningFlags::ZERO_SIZE_COLLAPSE) {
                    "!0x0"
                } else if snap.warnings.contains(LayoutWarningFlags::OVERFLOW_CLIP) {
                    "!CLIP"
                } else {
                    "!OFF"
                };
                let warn_col = ColorRgba::rgba(244, 63, 94, 215);
                overlays.push_rect(InspectorRect {
                    rect: snap.border_box,
                    fill: ColorRgba::TRANSPARENT,
                    stroke: warn_col,
                    stroke_width: 1.5,
                    radius: 2.0,
                });
                overlays.push_label_fmt(
                    snap.border_box.x.clamp(4.0, (viewport.width - 44.0).max(4.0)),
                    snap.border_box.y.clamp(4.0, (viewport.height - 18.0).max(4.0)),
                    ColorRgba::rgba(136, 19, 55, 225),
                    warn_col,
                    ColorRgba::rgb(255, 228, 230),
                    9.0,
                    false,
                    format_args!("{tag}"),
                );
                warned += 1;
            }
        }

        // 4. Inspected node box-model bands & clamped callout tooltip.
        if flags.contains(InspectorFlags::BOX_MODEL)
            && let Some(active_id) = active_node
            && let Some(snap) =
                snapshot_from_parts(layout_tree, frame_hooks, viewport, heat, store, active_id)
        {
            let mb = snap.margin_box();
            let bb = snap.border_box;
            let pb = snap.padding_box();
            let cb = snap.content_box();

            push_ring_bands(overlays, mb, bb, INSPECTOR_MARGIN_COLOR);
            push_ring_bands(overlays, bb, pb, INSPECTOR_BORDER_COLOR);
            push_ring_bands(overlays, pb, cb, INSPECTOR_PADDING_COLOR);
            overlays.push_rect(InspectorRect {
                rect: cb,
                fill: INSPECTOR_CONTENT_COLOR,
                stroke: ColorRgba::TRANSPARENT,
                stroke_width: 0.0,
                radius: 0.0,
            });
            overlays.push_rect(InspectorRect {
                rect: bb,
                fill: ColorRgba::TRANSPARENT,
                stroke: INSPECTOR_OUTLINE_COLOR,
                stroke_width: 1.0,
                radius: 0.0,
            });

            let tip_y = if bb.y >= 26.0 {
                bb.y - 24.0
            } else {
                (bb.y + bb.height + 4.0).min((viewport.height - 24.0).max(4.0))
            };
            let tip_x = bb.x.clamp(6.0, (viewport.width - 120.0).max(6.0));
            let test_id = store
                .try_row::<DebugId>(active_id)
                .map(|d| d.test_id())
                .filter(|s| !s.is_empty());
            let w_i = bb.width.round() as i32;
            let h_i = bb.height.round() as i32;
            let m_fmt = CompactEdges(snap.edges.margin);
            let b_fmt = CompactEdges(snap.edges.border);
            let p_fmt = CompactEdges(snap.edges.padding);
            let kind_lbl = snap.dirty_kind().label();

            let tip_bg = ColorRgba::rgba(15, 23, 42, 238);
            let tip_fg = ColorRgba::rgb(241, 245, 249);
            match (test_id, snap.is_real_sc, snap.z_index) {
                (Some(tid), true, Some(z)) => overlays.push_label_fmt(
                    tip_x, tip_y, tip_bg, INSPECTOR_OUTLINE_COLOR, tip_fg, 10.0, false,
                    format_args!("node#{} [{tid}] {w_i}x{h_i} | m:{m_fmt} b:{b_fmt} p:{p_fmt} | SC(z={}) | p:{} | {kind_lbl}", active_id.index(), z.0, snap.paint_count),
                ),
                (Some(tid), true, None) => overlays.push_label_fmt(
                    tip_x, tip_y, tip_bg, INSPECTOR_OUTLINE_COLOR, tip_fg, 10.0, false,
                    format_args!("node#{} [{tid}] {w_i}x{h_i} | m:{m_fmt} b:{b_fmt} p:{p_fmt} | SC | p:{} | {kind_lbl}", active_id.index(), snap.paint_count),
                ),
                (Some(tid), false, _) => overlays.push_label_fmt(
                    tip_x, tip_y, tip_bg, INSPECTOR_OUTLINE_COLOR, tip_fg, 10.0, false,
                    format_args!("node#{} [{tid}] {w_i}x{h_i} | m:{m_fmt} b:{b_fmt} p:{p_fmt} | p:{} | {kind_lbl}", active_id.index(), snap.paint_count),
                ),
                (None, true, Some(z)) => overlays.push_label_fmt(
                    tip_x, tip_y, tip_bg, INSPECTOR_OUTLINE_COLOR, tip_fg, 10.0, false,
                    format_args!("node#{} {w_i}x{h_i} | m:{m_fmt} b:{b_fmt} p:{p_fmt} | SC(z={}) | p:{} | {kind_lbl}", active_id.index(), z.0, snap.paint_count),
                ),
                (None, true, None) => overlays.push_label_fmt(
                    tip_x, tip_y, tip_bg, INSPECTOR_OUTLINE_COLOR, tip_fg, 10.0, false,
                    format_args!("node#{} {w_i}x{h_i} | m:{m_fmt} b:{b_fmt} p:{p_fmt} | SC | p:{} | {kind_lbl}", active_id.index(), snap.paint_count),
                ),
                (None, false, _) => overlays.push_label_fmt(
                    tip_x, tip_y, tip_bg, INSPECTOR_OUTLINE_COLOR, tip_fg, 10.0, false,
                    format_args!("node#{} {w_i}x{h_i} | m:{m_fmt} b:{b_fmt} p:{p_fmt} | p:{} | {kind_lbl}", active_id.index(), snap.paint_count),
                ),
            }
        }

        // 5. Corner Inspector HUD pill (top-right).
        let live_nodes = scene.chunks.iter().filter(|c| c.is_live()).count();
        let ms = last_frame_us as f32 / 1000.0;
        let last_kind = heat.last_commit_kind().label();
        let pick_tag = if flags.contains(InspectorFlags::PICKER_MODE) {
            " | PICK"
        } else {
            ""
        };
        overlays.push_label_fmt(
            (viewport.width - 10.0).max(10.0),
            10.0,
            ColorRgba::rgba(15, 23, 42, 232),
            INSPECTOR_OUTLINE_COLOR,
            ColorRgba::rgb(226, 232, 240),
            10.5,
            true,
            format_args!(
                "INSPECT | {live_nodes} nodes | {ms:.1}ms | Last: {last_kind} ({last_chunks} chunks){pick_tag} | F12"
            ),
        );

        Some(&insp.overlays)
    }
}
