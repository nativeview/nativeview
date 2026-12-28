//! Generic [`CompositorFrameHook`] driving app-supplied `NV_IFACE_TICK_HOOKS`
//! ([`SharedTickHooks`]) on any compositor-backed renderer (`SkiaBackend`, `TuiBackend`).
//!
//! Paint/query methods (`apply_visual`, `resolve_transform`, `resolve_rect`, `resolve_clip_rect`,
//! `is_top_layer_promoted`, `promoted_rect`) read the cached [`ScenePublishOverrides`] directly
//! with zero locks, zero FFI calls, and zero heap allocations.

use nativeview_abi::{
    NodeId, NvLayoutRect, NvParamOverride, NvScrollContainer, NvScrollOffset, NV_BOX_KIND_BOX,
    NV_BOX_KIND_NONE, NV_LAYOUT_FLAG_SCROLL_ONLY,
};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::{
    diff_param_overrides, LayoutRect, NodePublishOverride, ScenePublishOverrides, SharedTickHooks,
    OVERRIDE_BACKGROUND, OVERRIDE_BORDER_COLOR, OVERRIDE_BORDER_RADIUS, OVERRIDE_CLIP_RECT,
    OVERRIDE_MIX_BLEND_MODE, OVERRIDE_OPACITY, OVERRIDE_RECT, OVERRIDE_RESOURCES,
    OVERRIDE_TEXT_COLOR, OVERRIDE_TRANSFORM_ANY_MASK,
};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::transform::Transform2D;

use crate::frame_hook::{CompositorFrameHook, TargetsOf};

const COMPOSITE_MASK: u32 = OVERRIDE_OPACITY | OVERRIDE_TRANSFORM_ANY_MASK;
const PAINT_MASK: u32 = OVERRIDE_BACKGROUND
    | OVERRIDE_BORDER_COLOR
    | OVERRIDE_BORDER_RADIUS
    | OVERRIDE_MIX_BLEND_MODE
    | OVERRIDE_TEXT_COLOR
    | OVERRIDE_CLIP_RECT
    | OVERRIDE_RESOURCES;

#[inline]
fn apply_override_visual(ov: &NodePublishOverride, style: &mut VisualSnapshot) {
    let m = ov.mask;
    if (m & OVERRIDE_BACKGROUND) != 0 {
        style.background = ov.background;
    }
    if (m & OVERRIDE_BORDER_COLOR) != 0 {
        style.border_color = ov.border_color;
    }
    if (m & OVERRIDE_BORDER_RADIUS) != 0 {
        style.border_radius = ov.border_radius.max(0.0);
    }
    if (m & OVERRIDE_OPACITY) != 0 {
        style.opacity = ov.opacity.clamp(0.0, 1.0);
    }
    if (m & OVERRIDE_MIX_BLEND_MODE) != 0 {
        style.mix_blend_mode = ov.mix_blend_mode;
    }
    if (m & OVERRIDE_TEXT_COLOR) != 0 {
        style.text_color = ov.text_color;
    }
}

use nativeview_abi::push_unique;

/// [`CompositorFrameHook`] bridging a [`SharedTickHooks`] registry (populated by a loaded
/// `cdylib`'s `NV_IFACE_TICK_HOOKS` interface) into `SkiaBackend` / `TuiBackend`.
pub struct AppTickHooksCompositorHook {
    shared: SharedTickHooks,
    overrides: ScenePublishOverrides,
    prev_overrides: ScenePublishOverrides,
    has_rect_overrides: bool,
    has_top_layer_promotions: bool,
    needs_full_sync: bool,
    epoch: u64,
    rect_dirty: Vec<NodeId>,
    param_dirty: Vec<NodeId>,
    param_dirty_scratch: Vec<NodeId>,
    layout_rects: Vec<NvLayoutRect>,
    box_kinds: Vec<u8>,
    scroll_offsets: Vec<NvScrollOffset>,
    scroll_containers: Vec<NvScrollContainer>,
    /// Empty store used solely to construct a zero-alloc `Transaction` for `FrameTickRegistry::tick_active`
    /// (C-ABI hooks never touch the transaction).
    dummy_store: NodeStore,
    #[cfg(not(target_arch = "wasm32"))]
    origin: std::time::Instant,
    #[cfg(target_arch = "wasm32")]
    elapsed: std::time::Duration,
}

impl AppTickHooksCompositorHook {
    /// Creates a new compositor hook backed by `shared`.
    pub fn new(shared: SharedTickHooks) -> Self {
        Self {
            shared,
            overrides: ScenePublishOverrides::default(),
            prev_overrides: ScenePublishOverrides::default(),
            has_rect_overrides: false,
            has_top_layer_promotions: false,
            needs_full_sync: false,
            epoch: 1,
            rect_dirty: Vec::new(),
            param_dirty: Vec::new(),
            param_dirty_scratch: Vec::new(),
            layout_rects: Vec::new(),
            box_kinds: Vec::new(),
            scroll_offsets: Vec::new(),
            scroll_containers: Vec::new(),
            dummy_store: NodeStore::new(),
            #[cfg(not(target_arch = "wasm32"))]
            origin: std::time::Instant::now(),
            #[cfg(target_arch = "wasm32")]
            elapsed: std::time::Duration::ZERO,
        }
    }

    #[inline]
    fn now_ms(&self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        let elapsed = self.origin.elapsed();
        #[cfg(target_arch = "wasm32")]
        let elapsed = self.elapsed;
        elapsed.as_millis() as u64
    }

    fn update_cached_flags(&mut self) {
        self.has_rect_overrides = self.overrides.has_rect_overrides();
        self.has_top_layer_promotions = self.overrides.has_top_layer_promotions();
    }

    fn record_mask_dirty(
        &mut self,
        node: NodeId,
        mask: u32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        if (mask & COMPOSITE_MASK) != 0 {
            push_unique(composite_dirty, node);
        }
        if (mask & PAINT_MASK) != 0 {
            push_unique(paint_dirty, node);
        }
        if (mask & OVERRIDE_RECT) != 0 {
            push_unique(&mut self.rect_dirty, node);
        }
    }

    /// Refreshes `self.overrides` from `reg` and diffs against `self.prev_overrides`, appending
    /// changed/settled nodes to `composite_dirty`, `paint_dirty`, and `self.rect_dirty`.
    fn refresh_overrides_diffing(
        &mut self,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        let should_collect = self.shared.with_registry(|reg| {
            let dirty = reg.take_publish_dirty();
            let has = reg.has_publish_overrides();
            if dirty
                || has
                || !self.overrides.entries.is_empty()
                || !self.overrides.param_overrides.is_empty()
            {
                std::mem::swap(&mut self.prev_overrides, &mut self.overrides);
                reg.collect_publish_overrides(&mut self.overrides);
                true
            } else {
                false
            }
        });
        if !should_collect {
            return false;
        }
        self.overrides.finalize_param_overrides();

        let prev_top_layer = self.has_top_layer_promotions;
        self.update_cached_flags();

        let mut changed = false;

        // 1. Check every new entry against previous entries.
        let new_len = self.overrides.entries.len();
        for i in 0..new_len {
            let ov = self.overrides.entries[i];
            let prev = self.prev_overrides.entries.iter().find(|p| p.node == ov.node).copied();
            match prev {
                Some(p) if p == ov => {}
                Some(p) => {
                    changed = true;
                    let union_mask = p.mask | ov.mask;
                    self.record_mask_dirty(ov.node, union_mask, composite_dirty, paint_dirty);
                    if p.has_top_layer_promote() != ov.has_top_layer_promote() {
                        self.needs_full_sync = true;
                    }
                }
                None => {
                    changed = true;
                    self.record_mask_dirty(ov.node, ov.mask, composite_dirty, paint_dirty);
                    if ov.has_top_layer_promote() {
                        self.needs_full_sync = true;
                    }
                }
            }
        }

        // 2. Check previous entries removed in the new snapshot.
        let prev_len = self.prev_overrides.entries.len();
        for i in 0..prev_len {
            let p = self.prev_overrides.entries[i];
            if !self.overrides.entries.iter().any(|ov| ov.node == p.node) {
                changed = true;
                self.record_mask_dirty(p.node, p.mask, composite_dirty, paint_dirty);
                if p.has_top_layer_promote() {
                    self.needs_full_sync = true;
                }
            }
        }

        // 3. Honor explicit settled lists.
        for &node in &self.overrides.settled_transform {
            changed = true;
            push_unique(composite_dirty, node);
        }
        for &node in &self.overrides.settled_visual {
            changed = true;
            push_unique(paint_dirty, node);
        }
        for &node in &self.overrides.settled_typography {
            changed = true;
            push_unique(paint_dirty, node);
        }
        for i in 0..self.overrides.settled_rect.len() {
            changed = true;
            let node = self.overrides.settled_rect[i];
            push_unique(&mut self.rect_dirty, node);
        }

        // 4. Diff finalized param overrides + settled_params into `self.param_dirty`.
        diff_param_overrides(
            &self.prev_overrides.param_overrides,
            &self.overrides.param_overrides,
            &self.overrides.settled_params,
            &mut self.param_dirty_scratch,
        );
        for i in 0..self.param_dirty_scratch.len() {
            changed = true;
            let node = self.param_dirty_scratch[i];
            push_unique(&mut self.param_dirty, node);
        }

        if prev_top_layer != self.has_top_layer_promotions {
            self.needs_full_sync = true;
        }
        if changed {
            self.epoch = self.epoch.wrapping_add(1).max(1);
        }
        changed
    }

    fn set_reduce_animations_inner(
        &mut self,
        reduced: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        let now_ms = self.now_ms();
        self.shared.with_registry(|reg| {
            reg.set_reduced_motion(reduced, now_ms);
        });
        if !self.shared.has_hooks() {
            return false;
        }
        self.refresh_overrides_diffing(composite_dirty, paint_dirty)
    }
}

impl CompositorFrameHook for AppTickHooksCompositorHook {
    fn register_tables(&self) {}

    fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet, _targets: TargetsOf<'_>) {
        if !self.shared.has_hooks() {
            if !self.overrides.entries.is_empty() || !self.overrides.param_overrides.is_empty() {
                for i in 0..self.overrides.param_overrides.len() {
                    let node = self.overrides.param_overrides[i].node_id;
                    push_unique(&mut self.param_dirty, node);
                }
                self.overrides.clear();
                self.prev_overrides.clear();
                self.update_cached_flags();
                self.epoch = self.epoch.wrapping_add(1).max(1);
            }
            return;
        }
        let now_ms = self.now_ms();
        let collected = self.shared.with_registry(|reg| {
            reg.refresh_active_with_store(store, changes, now_ms);
            let dirty = reg.take_publish_dirty();
            let has = reg.has_publish_overrides();
            if dirty
                || has
                || !self.overrides.entries.is_empty()
                || !self.overrides.param_overrides.is_empty()
            {
                std::mem::swap(&mut self.prev_overrides, &mut self.overrides);
                reg.collect_publish_overrides(&mut self.overrides);
                true
            } else {
                false
            }
        });
        if collected {
            self.overrides.finalize_param_overrides();
            diff_param_overrides(
                &self.prev_overrides.param_overrides,
                &self.overrides.param_overrides,
                &self.overrides.settled_params,
                &mut self.param_dirty_scratch,
            );
            for i in 0..self.param_dirty_scratch.len() {
                let node = self.param_dirty_scratch[i];
                push_unique(&mut self.param_dirty, node);
            }
            let prev_top_layer = self.has_top_layer_promotions;
            self.update_cached_flags();
            if prev_top_layer != self.has_top_layer_promotions {
                self.needs_full_sync = true;
            }
            if self.overrides.entries != self.prev_overrides.entries
                || !self.param_dirty_scratch.is_empty()
            {
                self.epoch = self.epoch.wrapping_add(1).max(1);
            }
        }
    }

    fn sync_nodes(&mut self, _store: &NodeStore, _dirty: &[NodeId], _targets: TargetsOf<'_>) {}

    fn advance(&mut self, dt_s: f32) -> bool {
        let mut comp = Vec::new();
        let mut paint = Vec::new();
        self.advance_collecting(dt_s, &mut comp, &mut paint)
    }

    fn advance_collecting(
        &mut self,
        dt_s: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        if !self.shared.has_hooks() {
            return false;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let step = std::time::Duration::try_from_secs_f32(dt_s.max(0.0)).unwrap_or_default();
            self.elapsed = self.elapsed.saturating_add(step);
        }
        let now_ms = self.now_ms();
        {
            let mut tx = self.dummy_store.tx();
            self.shared.with_registry(|reg| {
                let _ = reg.tick_active(&mut tx, dt_s, now_ms);
            });
        }
        self.refresh_overrides_diffing(composite_dirty, paint_dirty)
    }

    fn needs_next_frame(&self) -> bool {
        self.shared.has_due(self.now_ms())
    }

    fn set_reduce_animations(&mut self, reduced: bool) -> bool {
        let mut comp = Vec::new();
        let mut paint = Vec::new();
        self.set_reduce_animations_inner(reduced, &mut comp, &mut paint)
    }

    fn set_reduce_animations_collecting(
        &mut self,
        _store: &NodeStore,
        reduced: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) -> bool {
        self.set_reduce_animations_inner(reduced, composite_dirty, paint_dirty)
    }

    #[inline]
    fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        if self.overrides.entries.is_empty() {
            return;
        }
        for ov in &self.overrides.entries {
            if ov.node == node && (ov.has_visual() || ov.has_text_color()) {
                apply_override_visual(ov, style);
            }
        }
    }

    #[inline]
    fn overrides_text_color(&self, node: NodeId) -> bool {
        if self.overrides.entries.is_empty() {
            return false;
        }
        self.overrides
            .entries
            .iter()
            .any(|ov| ov.node == node && ov.has_text_color())
    }

    #[inline]
    fn resolve_transform(&self, node: NodeId, target: Option<Transform2D>) -> Option<Transform2D> {
        self.overrides.resolve_transform(node, target)
    }

    fn after_layout(
        &mut self,
        store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        scroll_only: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        if !self.shared.has_hooks() {
            return;
        }
        let rows = store.node_rows();
        self.layout_rects.clear();
        self.box_kinds.clear();
        self.scroll_offsets.clear();
        self.scroll_containers.clear();
        let zero = NvLayoutRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        for (idx, row) in rows.iter().enumerate() {
            if row.is_live() {
                let id = NodeId::new(idx as u32, row.generation);
                if let Some(r) = layout_of(id) {
                    self.layout_rects.push(NvLayoutRect {
                        x: r.x,
                        y: r.y,
                        width: r.width,
                        height: r.height,
                    });
                    self.box_kinds.push(NV_BOX_KIND_BOX);
                } else {
                    self.layout_rects.push(zero);
                    self.box_kinds.push(NV_BOX_KIND_NONE);
                }
                if let Some((container, (sx, sy))) = scroll_of(id) {
                    self.scroll_containers.push(container);
                    self.scroll_offsets.push(NvScrollOffset {
                        node_id: id.raw(),
                        x: sx,
                        y: sy,
                    });
                }
            } else {
                self.layout_rects.push(zero);
                self.box_kinds.push(NV_BOX_KIND_NONE);
            }
        }
        self.scroll_offsets.sort_unstable_by_key(|o| o.node_id);
        self.scroll_containers.sort_unstable_by_key(|c| c.node_id);
        let flags = if scroll_only {
            NV_LAYOUT_FLAG_SCROLL_ONLY
        } else {
            0
        };
        let now_ms = self.now_ms();
        self.shared.with_registry(|reg| {
            reg.notify_layout(store, &self.layout_rects, &self.box_kinds, flags, now_ms);
            if !self.scroll_offsets.is_empty() {
                reg.notify_scroll(
                    store,
                    &self.scroll_offsets,
                    &self.scroll_containers,
                    now_ms,
                );
            }
        });
        let _ = self.refresh_overrides_diffing(composite_dirty, paint_dirty);
    }

    fn on_scroll(
        &mut self,
        store: &NodeStore,
        scroll_id: NodeId,
        scroll_x: f32,
        scroll_y: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        if !self.shared.has_hooks() {
            return;
        }
        let raw_id = scroll_id.raw();
        match self
            .scroll_offsets
            .binary_search_by_key(&raw_id, |o| o.node_id)
        {
            Ok(idx) => {
                self.scroll_offsets[idx].x = scroll_x;
                self.scroll_offsets[idx].y = scroll_y;
            }
            Err(idx) => {
                self.scroll_offsets.insert(
                    idx,
                    NvScrollOffset {
                        node_id: raw_id,
                        x: scroll_x,
                        y: scroll_y,
                    },
                );
            }
        }
        let now_ms = self.now_ms();
        self.shared.with_registry(|reg| {
            reg.notify_scroll(
                store,
                &self.scroll_offsets,
                &self.scroll_containers,
                now_ms,
            );
        });
        let _ = self.refresh_overrides_diffing(composite_dirty, paint_dirty);
    }

    #[inline]
    fn has_rect_overrides(&self) -> bool {
        self.has_rect_overrides
    }

    #[inline]
    fn resolve_rect(&self, node: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        if !self.has_rect_overrides {
            return base;
        }
        self.overrides.resolve_rect(node, base)
    }

    fn take_rect_dirty(&mut self, out: &mut Vec<NodeId>) {
        out.append(&mut self.rect_dirty);
    }

    #[inline]
    fn param_overrides(&self, node: NodeId) -> &[NvParamOverride] {
        self.overrides.param_overrides_of(node)
    }

    #[inline]
    fn has_param_overrides(&self) -> bool {
        !self.overrides.param_overrides.is_empty()
    }

    fn collect_all_param_overrides(&self, out: &mut Vec<NvParamOverride>) {
        out.extend_from_slice(&self.overrides.param_overrides);
    }

    fn take_param_dirty(&mut self, out: &mut Vec<NodeId>) {
        out.append(&mut self.param_dirty);
    }

    #[inline]
    fn has_top_layer_promotions(&self) -> bool {
        self.has_top_layer_promotions
    }

    fn take_needs_full_sync(&mut self) -> bool {
        std::mem::take(&mut self.needs_full_sync)
    }

    #[inline]
    fn is_top_layer_promoted(&self, node: NodeId) -> bool {
        self.has_top_layer_promotions && self.overrides.resolve_top_layer_promoted(node)
    }

    #[inline]
    fn promoted_rect(&self, node: NodeId) -> Option<LayoutRect> {
        if !self.has_top_layer_promotions {
            return None;
        }
        self.overrides
            .entries
            .iter()
            .rev()
            .find_map(|ov| {
                (ov.node == node && ov.has_top_layer_promote())
                    .then(|| ov.rect_override())
                    .flatten()
            })
    }

    #[inline]
    fn resolve_clip_rect(&self, node: NodeId) -> Option<(LayoutRect, f32)> {
        if self.overrides.entries.is_empty() {
            return None;
        }
        self.overrides.resolve_clip_rect(node)
    }

    #[inline]
    fn overrides_epoch(&self) -> Option<u64> {
        Some(self.epoch)
    }

    fn reset(&mut self) {
        self.overrides.clear();
        self.prev_overrides.clear();
        self.rect_dirty.clear();
        self.param_dirty.clear();
        self.param_dirty_scratch.clear();
        self.scroll_offsets.clear();
        self.scroll_containers.clear();
        self.has_rect_overrides = false;
        self.has_top_layer_promotions = false;
        self.needs_full_sync = false;
        self.epoch = self.epoch.wrapping_add(1).max(1);
        if self.shared.has_hooks() {
            self.shared.with_registry(|reg| reg.on_scene_reset());
        }
    }
}
