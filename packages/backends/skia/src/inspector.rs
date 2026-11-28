//! Live Visual Layout & Recomposition Overlay Inspector for [`SkiaBackend`].
//!
//! Renders strictly in a post-scene backend debug pass (never via `NodeStore` `Overlay` nodes),
//! so inspecting or flashing nodes causes zero `ChangeSet` mutations and zero observer effect.
//! When disabled (`SkiaBackend::inspector` is `None`), overhead is 8 B and `< 1 ns` (single
//! predicted-not-taken branch, 0 heap allocations). When enabled, [`InspectorOverlayList`] reuses
//! flat scratch buffers (`rects`, `labels`, `text_buf`) for **0 steady-state heap allocations**.

#[path = "inspector_build.rs"]
mod build;

use core::fmt::{self, Write as _};

use nve_abi::{ColorRgba, EventBatchBuf, NodeId};
use nve_engine::LayoutRect;
use nve_layout::StoreLayoutEngine;
use nve_store::{ChangeSet, NodeStore};

pub use nve_layout::{
    InspectorFlags, InspectorHeatTracker, InspectorNodeSnapshot, LayoutWarningFlags, NodeHeat,
    ResolvedBoxEdges, StackingReasonFlags, ZOrder, DEFAULT_FLASH_TTL, MAX_FLASH_RECTS,
};

use crate::retained::{CompositorScene, SceneDirtyKind};
use crate::table_system::SkiaTableRegistry;
use crate::SkiaBackend;

/// Warm amber fill for the margin band of an inspected node's box model.
pub const INSPECTOR_MARGIN_COLOR: ColorRgba = ColorRgba::rgba(249, 115, 22, 90);
/// Yellow fill for the border band of an inspected node's box model.
pub const INSPECTOR_BORDER_COLOR: ColorRgba = ColorRgba::rgba(250, 204, 21, 110);
/// Emerald fill for the padding band of an inspected node's box model.
pub const INSPECTOR_PADDING_COLOR: ColorRgba = ColorRgba::rgba(34, 197, 94, 95);
/// Sky blue fill for the content box of an inspected node's box model.
pub const INSPECTOR_CONTENT_COLOR: ColorRgba = ColorRgba::rgba(56, 189, 248, 100);
/// Crisp accent outline drawn around the inspected node's border box.
pub const INSPECTOR_OUTLINE_COLOR: ColorRgba = ColorRgba::rgba(56, 189, 248, 220);

/// Paint-flash border RGB for `CompositeOnly` updates (sky blue).
pub const INSPECTOR_FLASH_COMPOSITE_RGB: (u8, u8, u8) = (56, 189, 248);
/// Paint-flash border RGB for `PaintOnly` updates (amber).
pub const INSPECTOR_FLASH_PAINT_RGB: (u8, u8, u8) = (245, 158, 11);
/// Paint-flash border RGB for `LayoutOrTree` updates (red).
pub const INSPECTOR_FLASH_LAYOUT_RGB: (u8, u8, u8) = (239, 68, 68);

/// One filled and/or stroked overlay rectangle in logical viewport points (`Copy` POD).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InspectorRect {
    pub rect: LayoutRect,
    pub fill: ColorRgba,
    pub stroke: ColorRgba,
    pub stroke_width: f32,
    pub radius: f32,
}

/// One compact pill label referencing a UTF-8 slice inside [`InspectorOverlayList::text_buf`]
/// (`Copy` POD — zero per-label `String` allocations).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InspectorLabel {
    pub x: f32,
    pub y: f32,
    pub bg: ColorRgba,
    pub border: ColorRgba,
    pub fg: ColorRgba,
    pub font_size: f32,
    pub text_start: u32,
    pub text_len: u32,
    /// When `true`, `x` is the right edge anchor (used for top-right HUD pill).
    pub anchor_right: bool,
}

/// Unified post-scene overlay command list shared by Skia Software and GPU Skia renderers.
///
/// Retains `Vec` and `String` capacity across frames so steady-state builds perform **0 allocs**.
#[derive(Debug, Clone, Default)]
pub struct InspectorOverlayList {
    pub rects: Vec<InspectorRect>,
    pub labels: Vec<InspectorLabel>,
    pub text_buf: String,
}

impl InspectorOverlayList {
    pub fn with_default_capacity() -> Self {
        Self {
            rects: Vec::with_capacity(MAX_FLASH_RECTS + 32),
            labels: Vec::with_capacity(MAX_FLASH_RECTS + 40),
            text_buf: String::with_capacity(4096),
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        self.rects.clear();
        self.labels.clear();
        self.text_buf.clear();
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty() && self.labels.is_empty()
    }

    #[inline]
    pub fn label_text(&self, label: &InspectorLabel) -> &str {
        let start = label.text_start as usize;
        let end = start + label.text_len as usize;
        self.text_buf.get(start..end).unwrap_or("")
    }

    #[inline]
    pub fn push_rect(&mut self, rect: InspectorRect) {
        if rect.rect.width > 0.0 && rect.rect.height > 0.0 {
            self.rects.push(rect);
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn push_label_fmt(
        &mut self,
        x: f32,
        y: f32,
        bg: ColorRgba,
        border: ColorRgba,
        fg: ColorRgba,
        font_size: f32,
        anchor_right: bool,
        args: fmt::Arguments<'_>,
    ) {
        let start = self.text_buf.len();
        let _ = self.text_buf.write_fmt(args);
        let len = self.text_buf.len().saturating_sub(start);
        if len == 0 {
            return;
        }
        self.labels.push(InspectorLabel {
            x,
            y,
            bg,
            border,
            fg,
            font_size,
            text_start: start as u32,
            text_len: len as u32,
            anchor_right,
        });
    }
}

/// Optional post-scene debug overlays passed as one value to Skia software & GPU presenters.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameDebugOverlays<'a> {
    pub hud_banner: Option<&'a str>,
    pub inspector: Option<&'a InspectorOverlayList>,
}

impl<'a> FrameDebugOverlays<'a> {
    #[inline]
    pub const fn new(
        hud_banner: Option<&'a str>,
        inspector: Option<&'a InspectorOverlayList>,
    ) -> Self {
        Self {
            hud_banner,
            inspector,
        }
    }

    #[inline]
    pub const fn hud(hud_banner: Option<&'a str>) -> Self {
        Self {
            hud_banner,
            inspector: None,
        }
    }

    #[inline]
    pub const fn inspector(inspector: Option<&'a InspectorOverlayList>) -> Self {
        Self {
            hud_banner: None,
            inspector,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.hud_banner.is_none_or(str::is_empty)
            && self.inspector.is_none_or(InspectorOverlayList::is_empty)
    }
}

/// Heap-boxed inspector state owned lazily by [`SkiaBackend`] (`Option<Box<InspectorState>>`).
#[derive(Debug, Clone)]
pub struct InspectorState {
    pub flags: InspectorFlags,
    pub heat: InspectorHeatTracker,
    pub hovered_node: Option<NodeId>,
    pub pinned_node: Option<NodeId>,
    pub last_frame_us: u64,
    pub last_commit_chunks: u32,
    pub overlays: InspectorOverlayList,
}

impl InspectorState {
    pub fn new(flags: InspectorFlags) -> Self {
        Self {
            flags,
            heat: InspectorHeatTracker::new(),
            hovered_node: None,
            pinned_node: None,
            last_frame_us: 0,
            last_commit_chunks: 0,
            overlays: InspectorOverlayList::with_default_capacity(),
        }
    }

    #[inline]
    pub fn active_node(&self) -> Option<NodeId> {
        self.pinned_node.or(self.hovered_node)
    }

    pub(crate) fn record_commit_head(&mut self, store: &NodeStore, changes: &ChangeSet) {
        self.heat
            .begin_commit(store.capacity(), SceneDirtyKind::None);
        for &id in &changes.removed {
            self.heat.record_removed(id);
        }
    }

    pub(crate) fn record_commit_tail(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        dirty_kind: SceneDirtyKind,
        chunks_delta: u32,
    ) {
        self.heat.set_last_commit_kind(dirty_kind);
        self.last_commit_chunks = chunks_delta;
        if dirty_kind != SceneDirtyKind::None {
            for &id in &changes.created {
                if store.is_live(id) {
                    self.heat.record_dirty(id, SceneDirtyKind::LayoutOrTree);
                }
            }
            for &id in &changes.touched {
                if store.is_live(id) {
                    self.heat.record_dirty(id, dirty_kind);
                }
            }
        }
        if let Some(id) = self.hovered_node
            && !store.is_live(id)
        {
            self.hovered_node = None;
        }
        if let Some(id) = self.pinned_node
            && !store.is_live(id)
        {
            self.pinned_node = None;
        }
    }

    pub(crate) fn reset(&mut self) {
        self.heat.clear();
        self.hovered_node = None;
        self.pinned_node = None;
        self.overlays.clear();
    }
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Returns the active [`InspectorFlags`] (`InspectorFlags::NONE` when disabled).
    #[inline]
    pub fn inspector_flags(&self) -> InspectorFlags {
        self.inspector
            .as_deref()
            .map_or(InspectorFlags::NONE, |i| i.flags)
    }

    /// Enables, reconfigures, or disables the live Visual Layout Inspector.
    ///
    /// Passing `InspectorFlags::NONE` drops the `Box<InspectorState>` and clears + shrinks
    /// `TaffyStoreLayout::box_edges` back to `capacity() == 0` (0 B).
    pub fn set_inspector_flags(&mut self, flags: InspectorFlags) {
        if flags.is_empty() {
            self.inspector = None;
            self.layout_tree.layout_engine_mut().set_capture_box_edges(false);
            return;
        }
        match self.inspector.as_deref_mut() {
            Some(insp) => insp.flags = flags,
            None => self.inspector = Some(Box::new(InspectorState::new(flags))),
        }
        let want_edges = flags.contains(InspectorFlags::BOX_MODEL)
            || flags.contains(InspectorFlags::LAYOUT_WARNINGS);
        self.layout_tree
            .layout_engine_mut()
            .set_capture_box_edges(want_edges);
    }

    /// Like [`Self::set_inspector_flags`], immediately running a layout pass against `store` when
    /// opt-in `box_edges` capture just activated so exact Taffy `margin: auto` / `%` edges are
    /// ready on the very next frame without waiting for an app mutation.
    pub fn set_inspector_flags_with_store(&mut self, store: &NodeStore, flags: InspectorFlags) {
        let was_capturing = self.layout_tree.layout_engine().capture_box_edges();
        self.set_inspector_flags(flags);
        let now_capturing = self.layout_tree.layout_engine().capture_box_edges();
        if !was_capturing && now_capturing && store.is_live(NodeId::ROOT) {
            self.layout_tree
                .layout_engine_mut()
                .compute_layout(store, NodeId::ROOT, self.viewport);
        }
    }

    #[inline]
    pub fn inspector_state(&self) -> Option<&InspectorState> {
        self.inspector.as_deref()
    }

    #[inline]
    pub fn inspector_overlays(&self) -> Option<&InspectorOverlayList> {
        self.inspector.as_deref().map(|i| &i.overlays)
    }

    /// Disjoint borrows of `(scene, inspector_overlays, table_registry, table_events)` for
    /// software and GPU Skia presenters.
    #[inline]
    pub fn scene_and_inspector_parts_mut(
        &mut self,
    ) -> (
        &CompositorScene,
        Option<&InspectorOverlayList>,
        &SkiaTableRegistry,
        &mut EventBatchBuf,
    ) {
        (
            &self.scene,
            self.inspector.as_deref().map(|i| &i.overlays),
            &self.table_registry,
            &mut self.table_events,
        )
    }

    /// Updates the hovered inspected node by hit-testing any visible node at logical `(x, y)`.
    pub fn inspector_hover_at(&mut self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        let hit = self.hit_test(store, x, y);
        if let Some(insp) = self.inspector.as_deref_mut() {
            insp.hovered_node = hit;
        }
        hit
    }

    /// Pins the deepest visible node at logical `(x, y)` for persistent box-model inspection.
    pub fn inspector_pin_at(&mut self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        let hit = self.hit_test(store, x, y);
        if let Some(insp) = self.inspector.as_deref_mut() {
            insp.pinned_node = hit;
            insp.hovered_node = hit;
        }
        hit
    }

    /// Explicitly sets the inspected node (pins `id`, or clears pin + hover when `None`).
    pub fn inspector_set_inspected_node(&mut self, id: Option<NodeId>) {
        if let Some(insp) = self.inspector.as_deref_mut() {
            insp.pinned_node = id;
            insp.hovered_node = id;
        }
    }

    /// Clears the pinned inspected node while keeping the inspector active.
    pub fn inspector_clear_pin(&mut self) {
        if let Some(insp) = self.inspector.as_deref_mut() {
            insp.pinned_node = None;
        }
    }

    /// Advances paint-flash TTL decay by 1 frame; returns `true` while flashes remain active.
    #[inline]
    pub fn inspector_advance_frame(&mut self) -> bool {
        self.inspector
            .as_deref_mut()
            .is_some_and(|i| i.heat.decay_frame())
    }

    /// Builds a stack-allocated [`InspectorNodeSnapshot`] for `id` (0 heap allocations).
    pub fn inspector_node_snapshot(
        &self,
        store: &NodeStore,
        id: NodeId,
    ) -> Option<InspectorNodeSnapshot> {
        let empty = InspectorHeatTracker::default();
        let heat = self.inspector.as_deref().map_or(&empty, |i| &i.heat);
        build::snapshot_from_parts(
            &self.layout_tree,
            &self.frame_hooks,
            self.viewport,
            heat,
            store,
            id,
        )
    }
}
