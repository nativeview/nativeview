//! Top-layer post-scene [`PaintLayer`] for [`crate::ContextMenuSkiaSystem`].
//!
//! Snapshots the active [`ContextMenuPopupState`] plus real laid-out [`CompositorScene`] subtrees
//! into lock-free `Send + Sync` scenes while keeping mutable Taffy [`SubtreeScratch`] buffers
//! inside a `Mutex`, guaranteeing zero steady-state allocations (even across hover highlight
//! changes and overflowing labels) and full invalidation across interaction, font, plugin,
//! `MediaEnv`, and frame-hook epochs.

use std::cell::RefCell;
use std::sync::Mutex;

use nativeview_backend_skia::{
    CompositorScene, LayerPaintCtx, PaintLayer, SkiaBackend, SkiaCanvasRenderer,
    SubtreeCacheFingerprint, SubtreeScratch, snapshot_subtree_from_store_into, to_skia_color,
};
use nativeview_context_menu::policy::menu_backdrop_color;
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{ColorSchemeHint, Visual};
use skia_safe::{Canvas, Paint, PaintStyle, RRect, Rect};

use crate::paint_panel::draw_shadow;
use crate::{ContextMenuPopupState, ContextMenuSkiaSystem, PlacedAccessory, PlacedPreview};

#[derive(Debug, Clone, Copy, PartialEq)]
struct PrepareCacheKey {
    layout_gen: u64,
    store_id: u64,
    store_epoch: u64,
    backend_fp: Option<SubtreeCacheFingerprint>,
    is_dark: bool,
}

#[derive(Debug, Default)]
struct PrepareScratch {
    preview: SubtreeScratch,
    accessories: Vec<SubtreeScratch>,
}

thread_local! {
    /// Thread-local retained fallback renderer for standalone `PaintLayer::paint` calls (keeps
    /// `ContextMenuPaintLayer: Send + Sync` soundly while avoiding per-frame renderer allocation).
    static FALLBACK_RENDERER: RefCell<Option<SkiaCanvasRenderer>> = const { RefCell::new(None) };
}

pub(crate) fn menu_structure_fingerprint_changed(
    prev: Option<SubtreeCacheFingerprint>,
    next: Option<SubtreeCacheFingerprint>,
) -> bool {
    match (prev, next) {
        (Some(p), Some(n)) => {
            p.font_epoch != n.font_epoch
                || p.media_env != n.media_env
                || p.viewport_bits != n.viewport_bits
                || p.scale_bits != n.scale_bits
                || p.responsive_epoch != n.responsive_epoch
        }
        (None, None) => false,
        _ => true,
    }
}

pub(crate) fn layout_fingerprint_changed(
    prev: Option<SubtreeCacheFingerprint>,
    next: Option<SubtreeCacheFingerprint>,
) -> bool {
    match (prev, next) {
        (Some(p), Some(n)) => {
            menu_structure_fingerprint_changed(Some(p), Some(n))
                || p.interaction_layout_epoch != n.interaction_layout_epoch
                || p.plugin_epoch_hash != n.plugin_epoch_hash
                || p.frame_hooks_epoch != n.frame_hooks_epoch
                || n.has_unkeyed_frame_hooks
        }
        (None, None) => false,
        _ => true,
    }
}

#[derive(Debug)]
struct CachedPreviewScene {
    placed: PlacedPreview,
    /// `true` whenever the active popup configures a preview surface (survives transient
    /// `:active { display: none }` so releasing the rule restores painting cleanly).
    configured: bool,
    /// `true` when the most recent snapshot produced visible geometry.
    visible: bool,
    scene: CompositorScene,
}

#[derive(Debug)]
struct CachedAccessoryScene {
    placed: PlacedAccessory,
    /// `true` when the most recent snapshot produced visible geometry.
    visible: bool,
    scene: CompositorScene,
}

fn resolve_is_dark(store: &NodeStore, node: NodeId, default_is_dark: bool) -> bool {
    let mut cur = node;
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
        if let Some(vis) = store.try_row::<Visual>(cur) {
            match vis.color_scheme() {
                ColorSchemeHint::Dark => return true,
                ColorSchemeHint::Light => return false,
                _ => {}
            }
        }
        let Some(parent) = store.parent(cur) else { break };
        if parent == cur { break }
        cur = parent;
    }
    default_is_dark
}

/// Post-scene top-layer [`PaintLayer`] rendering the active [`ContextMenuSkiaSystem`] popup,
/// touch-lifted `Preview` subtree, companion `MenuAccessory` subtrees, and cascading submenu panel.
#[derive(Debug, Default)]
pub struct ContextMenuPaintLayer {
    popup: Option<ContextMenuPopupState>,
    is_dark: bool,
    cache_key: Option<PrepareCacheKey>,
    highlight_gen: u64,
    preview: Option<CachedPreviewScene>,
    accessories: Vec<CachedAccessoryScene>,
    accessory_count: usize,
    /// Mutable Taffy/compositor scratch guarded by a mutex so `ContextMenuPaintLayer: Send + Sync`
    /// while `paint()` / `paint_with_ctx()` read the lock-free `CompositorScene` snapshots above.
    scratch: Mutex<PrepareScratch>,
}

const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ContextMenuPaintLayer>();
};

impl ContextMenuPaintLayer {
    /// Creates an empty [`ContextMenuPaintLayer`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Captures the active popup snapshot from `system` and `store` using standalone Taffy subtree
    /// layout (for headless/unit callers without a live [`SkiaBackend`]).
    pub fn prepare(
        &mut self,
        system: &ContextMenuSkiaSystem,
        store: &NodeStore,
        default_is_dark: bool,
    ) {
        self.prepare_inner(
            system,
            store,
            default_is_dark,
            None,
            |nid, bounds, opaque, is_dark, scratch| {
                snapshot_subtree_from_store_into(store, nid, bounds, true, opaque, 1.0, is_dark, scratch)
                    .is_some()
            },
            |nid, bounds, opaque, is_dark, scratch| {
                snapshot_subtree_from_store_into(store, nid, bounds, true, opaque, 1.0, is_dark, scratch)
                    .is_some()
            },
        );
    }

    /// Captures the active popup snapshot from `system`, `backend`, and `store`, resolving live
    /// `:hover` / `:active` state rules, `CompositorFrameHook` overrides, `LeafMeasureHook`s,
    /// fonts, `MediaEnv`, and registered `SkiaTableSystem` plugins inside `Preview` and
    /// `MenuAccessory` subtrees. Allocates nothing in steady state (including across hover
    /// highlight changes).
    pub fn prepare_with_backend<L: StoreLayoutEngine>(
        &mut self,
        system: &ContextMenuSkiaSystem,
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        default_is_dark: bool,
    ) {
        let fp = backend.subtree_cache_fingerprint();
        if let Some(prev) = self.cache_key.as_ref() {
            let store_changed = prev.store_id != store.instance_id() || prev.store_epoch != store.commit_epoch();
            if menu_structure_fingerprint_changed(prev.backend_fp, Some(fp)) {
                system.refresh_layout_in_backend(backend, store);
            } else if store_changed || layout_fingerprint_changed(prev.backend_fp, Some(fp)) {
                system.refresh_extras_in_backend(backend, store);
            }
        }
        self.prepare_inner(
            system,
            store,
            default_is_dark,
            Some(fp),
            |nid, bounds, opaque, _is_dark, scratch| {
                backend
                    .snapshot_subtree_into(store, nid, bounds, true, opaque, scratch)
                    .is_some()
            },
            |nid, _bounds, opaque, _is_dark, scratch| {
                backend
                    .resync_subtree_paint_into(store, nid, opaque, scratch)
                    .is_some()
            },
        );
    }

    fn prepare_inner(
        &mut self,
        system: &ContextMenuSkiaSystem,
        store: &NodeStore,
        default_is_dark: bool,
        backend_fp: Option<SubtreeCacheFingerprint>,
        mut snapshot_into: impl FnMut(NodeId, (f32, f32), bool, bool, &mut SubtreeScratch) -> bool,
        mut resync_paint_into: impl FnMut(NodeId, (f32, f32), bool, bool, &mut SubtreeScratch) -> bool,
    ) {
        let unkeyed_hooks = backend_fp.is_some_and(|fp| fp.has_unkeyed_frame_hooks);
        #[allow(clippy::large_enum_variant)]
        enum PrepareAction {
            Closed,
            Unchanged,
            HighlightOnly { active_row: Option<usize>, cascade_active: Option<usize>, highlight_gen: u64 },
            /// Only interaction/plugin epochs changed (e.g. `:active` scrub transitions across
            /// accessories): update active indices and re-snapshot subtrees in place with zero
            /// popup cloning or hit-vector reallocation!
            SubtreeRepaintOnly {
                key: PrepareCacheKey,
                active_row: Option<usize>,
                cascade_active: Option<usize>,
                highlight_gen: u64,
            },
            Rebuild { key: PrepareCacheKey, highlight_gen: u64, popup: ContextMenuPopupState },
        }

        let action = system.with_active_popup_gens(|popup, layout_gen, highlight_gen| {
            let Some(popup) = popup else {
                return PrepareAction::Closed;
            };
            let is_dark = resolve_is_dark(store, popup.node(), default_is_dark);
            let key = PrepareCacheKey {
                layout_gen,
                store_id: store.instance_id(),
                store_epoch: store.commit_epoch(),
                backend_fp,
                is_dark,
            };
            if !unkeyed_hooks && self.cache_key == Some(key) {
                if self.highlight_gen == highlight_gen {
                    return PrepareAction::Unchanged;
                }
                return PrepareAction::HighlightOnly {
                    active_row: popup.active_row,
                    cascade_active: popup.cascade.as_ref().and_then(|c| c.active_row),
                    highlight_gen,
                };
            }
            if let Some(prev) = self.cache_key
                && prev.layout_gen == key.layout_gen
                && prev.store_id == key.store_id
                && prev.store_epoch == key.store_epoch
                && prev.is_dark == key.is_dark
                && !layout_fingerprint_changed(prev.backend_fp, key.backend_fp)
                && self.popup.is_some()
            {
                return PrepareAction::SubtreeRepaintOnly {
                    key,
                    active_row: popup.active_row,
                    cascade_active: popup.cascade.as_ref().and_then(|c| c.active_row),
                    highlight_gen,
                };
            }
            PrepareAction::Rebuild { key, highlight_gen, popup: popup.clone() }
        });

        match action {
            PrepareAction::Closed => {
                self.popup = None;
                self.cache_key = None;
                self.accessory_count = 0;
                if let Some(pv) = self.preview.as_mut() {
                    pv.configured = false;
                    pv.visible = false;
                }
            }
            PrepareAction::Unchanged => (),
            PrepareAction::HighlightOnly { active_row, cascade_active, highlight_gen } => {
                self.highlight_gen = highlight_gen;
                if let Some(p) = self.popup.as_mut() {
                    p.active_row = active_row;
                    if let Some(cas) = p.cascade.as_mut() {
                        cas.active_row = cascade_active;
                    }
                }
            }
            PrepareAction::SubtreeRepaintOnly { key, active_row, cascade_active, highlight_gen } => {
                self.cache_key = Some(key);
                self.highlight_gen = highlight_gen;
                if let Some(p) = self.popup.as_mut() {
                    p.active_row = active_row;
                    if let Some(cas) = p.cascade.as_mut() {
                        cas.active_row = cascade_active;
                    }
                }
                let mut scratch_pool = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(pv) = self.preview.as_mut().filter(|p| p.configured) {
                    scratch_pool.preview.swap_scene(&mut pv.scene);
                    pv.visible = resync_paint_into(
                        pv.placed.node_id,
                        (pv.placed.width, pv.placed.height),
                        pv.placed.force_opaque_root,
                        key.is_dark,
                        &mut scratch_pool.preview,
                    );
                    scratch_pool.preview.swap_scene(&mut pv.scene);
                    system.set_preview_visible(pv.visible);
                }
                for (i, slot) in self.accessories[..self.accessory_count].iter_mut().enumerate() {
                    let acc_scratch = &mut scratch_pool.accessories[i];
                    acc_scratch.swap_scene(&mut slot.scene);
                    slot.visible = resync_paint_into(
                        slot.placed.node_id,
                        (slot.placed.width, slot.placed.height),
                        false,
                        key.is_dark,
                        acc_scratch,
                    );
                    acc_scratch.swap_scene(&mut slot.scene);
                }
            }
            PrepareAction::Rebuild { key, highlight_gen, popup } => {
                self.is_dark = key.is_dark;
                self.cache_key = Some(key);
                self.highlight_gen = highlight_gen;

                let mut scratch_pool = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(placed) = popup.preview {
                    let pv = self.preview.get_or_insert_with(|| CachedPreviewScene {
                        placed,
                        configured: false,
                        visible: false,
                        scene: CompositorScene::new(),
                    });
                    pv.placed = placed;
                    pv.configured = true;
                    scratch_pool.preview.swap_scene(&mut pv.scene);
                    pv.visible = snapshot_into(
                        placed.node_id,
                        (placed.width, placed.height),
                        placed.force_opaque_root,
                        key.is_dark,
                        &mut scratch_pool.preview,
                    );
                    scratch_pool.preview.swap_scene(&mut pv.scene);
                    system.set_preview_visible(pv.visible);
                } else if let Some(pv) = self.preview.as_mut() {
                    pv.configured = false;
                    pv.visible = false;
                    system.set_preview_visible(false);
                }

                for (idx, placed) in popup.accessories.iter().enumerate() {
                    if idx == self.accessories.len() {
                        self.accessories.push(CachedAccessoryScene {
                            placed: placed.clone(),
                            visible: false,
                            scene: CompositorScene::new(),
                        });
                    }
                    if idx == scratch_pool.accessories.len() {
                        scratch_pool.accessories.push(SubtreeScratch::new());
                    }
                    let slot = &mut self.accessories[idx];
                    slot.placed.clone_from(placed);
                    let acc_scratch = &mut scratch_pool.accessories[idx];
                    acc_scratch.swap_scene(&mut slot.scene);
                    slot.visible = snapshot_into(
                        placed.node_id,
                        (placed.width, placed.height),
                        false,
                        key.is_dark,
                        acc_scratch,
                    );
                    acc_scratch.swap_scene(&mut slot.scene);
                }
                self.accessory_count = popup.accessories.len();
                self.popup = Some(popup);
            }
        }
    }

    /// Returns `true` when an active popup snapshot is ready to paint.
    #[inline]
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.popup.is_some()
    }

    fn paint_backdrop(&self, popup: &ContextMenuPopupState, canvas: &Canvas, scale: f32) {
        if !popup.is_touch() {
            return;
        }
        let saved = canvas.save();
        if (scale - 1.0).abs() > f32::EPSILON {
            canvas.scale((scale, scale));
        }
        let mut sp = Paint::default();
        sp.set_style(PaintStyle::Fill)
            .set_color(to_skia_color(menu_backdrop_color(self.is_dark)));
        canvas.draw_rect(Rect::from_xywh(0.0, 0.0, popup.view_w, popup.view_h), &sp);
        canvas.restore_to_count(saved);
    }

    fn paint_preview_chrome(&self, placed: PlacedPreview, canvas: &Canvas, scale: f32) -> Option<RRect> {
        let rect = Rect::from_xywh(placed.x, placed.y, placed.width, placed.height);
        let rrect = RRect::new_rect_xy(rect, placed.border_radius, placed.border_radius);
        let saved = canvas.save();
        if (scale - 1.0).abs() > f32::EPSILON {
            canvas.scale((scale, scale));
        }
        if !placed.lifts_trigger {
            draw_shadow(canvas, rrect, self.is_dark);
        }
        if let Some(bg) = placed.background_color {
            let mut paint = Paint::default();
            paint.set_anti_alias(true).set_style(PaintStyle::Fill).set_color(to_skia_color(bg));
            canvas.draw_rrect(rrect, &paint);
        }
        canvas.restore_to_count(saved);
        (!placed.lifts_trigger).then_some(rrect)
    }

}

impl PaintLayer for ContextMenuPaintLayer {
    fn paint(&self, canvas: &Canvas, scale_factor: f32) {
        let Some(popup) = self.popup.as_ref() else {
            return;
        };
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 { scale_factor } else { 1.0 };
        self.paint_backdrop(popup, canvas, scale);
        FALLBACK_RENDERER.with(|cell| {
            let mut slot = cell.borrow_mut();
            let renderer = slot.get_or_insert_with(SkiaCanvasRenderer::new);
            if let Some(pv) = self.preview.as_ref().filter(|p| p.configured && p.visible) {
                let clip = self.paint_preview_chrome(pv.placed, canvas, scale);
                renderer.paint_scene_at(&pv.scene, canvas, scale, (pv.placed.x, pv.placed.y), clip, None);
            }
            for acc in self.accessories[..self.accessory_count].iter().filter(|a| a.visible) {
                renderer.paint_scene_at(&acc.scene, canvas, scale, (acc.placed.x, acc.placed.y), None, None);
            }
            let saved = canvas.save();
            if (scale - 1.0).abs() > f32::EPSILON {
                canvas.scale((scale, scale));
            }
            renderer.with_plugin_target(canvas, popup.view_w, popup.view_h, Rgba::BLACK, self.is_dark, |target| {
                ContextMenuSkiaSystem::paint_panels_only(popup, target);
            });
            canvas.restore_to_count(saved);
        });
    }

    fn paint_with_ctx(&self, ctx: &mut LayerPaintCtx<'_>) {
        let Some(popup) = self.popup.as_ref() else {
            return;
        };
        let scale = ctx.scale_factor();
        self.paint_backdrop(popup, ctx.sk_target(), scale);
        if let Some(pv) = self.preview.as_ref().filter(|p| p.configured && p.visible) {
            let clip = self.paint_preview_chrome(pv.placed, ctx.sk_target(), scale);
            ctx.paint_scene_at(&pv.scene, (pv.placed.x, pv.placed.y), clip);
        }
        for acc in self.accessories[..self.accessory_count].iter().filter(|a| a.visible) {
            ctx.paint_scene_at(&acc.scene, (acc.placed.x, acc.placed.y), None);
        }
        ctx.with_plugin_target(popup.view_w, popup.view_h, Rgba::BLACK, self.is_dark, |target| {
            ContextMenuSkiaSystem::paint_panels_only(popup, target);
        });
    }
}
