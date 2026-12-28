//! Placement and hit-testing of context-menu overlays — touch-lifted preview and companion
//! accessories — using real Taffy subtree layout, transform/clip/shape-aware reverse CSS 2.1
//! Appendix E hit-testing (delegating live backend queries to `LaidOutScene::hit_test_subtree_with_overrides`),
//! and rounded-corner preview hit-testing.

use std::sync::Arc;

use nativeview_abi::InteractionEvent;
use nativeview_backend_skia::retained::property_tree::{CLIP_PATH_NONE, TRANSFORM_SLOT_NONE};
use nativeview_backend_skia::{
    CompositorScene, SkiaBackend, SubtreeScratch, box_shape_contains_point,
    snapshot_subtree_from_store_into,
};
use nativeview_context_menu::policy::{CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX, menu_viewport_margin};
use nativeview_context_menu::{
    AccessoryPlacementInput, DEFAULT_ACCESSORY_SIZE, DEFAULT_ACCESSORY_STACK_GAP,
    DEFAULT_PREVIEW_SIZE, DEFAULT_STACK_GAP, MenuAccessory, MenuStackInput, PreviewConfig,
    PreviewSize, StackRect, compute_menu_stack,
};
use nativeview_layout::{LayoutRect, ScopeIdx, StackingPlan, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_store::{NodeId, NodeStore, Rgba};
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{Interaction, PointerEvents, Visual};
use nativeview_tables::transform::Transform2D;

/// Authoritative subtree layout source shared between standalone `&NodeStore` and live `SkiaBackend`.
pub(crate) enum SubtreeSource<'a, L: StoreLayoutEngine = TaffyStoreLayout> {
    Store(&'a NodeStore),
    Backend(&'a SkiaBackend<L>, &'a NodeStore),
}

impl<'a, L: StoreLayoutEngine> Copy for SubtreeSource<'a, L> {}
impl<'a, L: StoreLayoutEngine> Clone for SubtreeSource<'a, L> {
    fn clone(&self) -> Self { *self }
}

impl<'a, L: StoreLayoutEngine> SubtreeSource<'a, L> {
    #[inline]
    pub(crate) fn store(self) -> &'a NodeStore {
        match self { Self::Store(s) | Self::Backend(_, s) => s }
    }

    pub(crate) fn layout_into(
        self, root: NodeId, bounds: (f32, f32), fill_bounds: bool, opaque_root: bool, scratch: &mut SubtreeScratch,
    ) -> Option<LayoutRect> {
        match self {
            Self::Store(s) => snapshot_subtree_from_store_into(s, root, bounds, fill_bounds, opaque_root, 1.0, false, scratch),
            Self::Backend(b, s) => b.snapshot_subtree_into(s, root, bounds, fill_bounds, opaque_root, scratch),
        }
    }
}

/// Laid-out clickable child target inside an interactive [`PlacedAccessory`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedChildHit {
    /// Live scene node ID inside the accessory subtree.
    pub node_id: NodeId,
    /// Left coordinate in surface logical px.
    pub x: f32,
    /// Top coordinate in surface logical px.
    pub y: f32,
    /// Width in logical px.
    pub width: f32,
    /// Height in logical px.
    pub height: f32,
}

#[inline]
fn rect_contains(x: f32, y: f32, w: f32, h: f32, px: f32, py: f32) -> bool {
    px >= x && px <= x + w && py >= y && py <= y + h
}

impl PlacedChildHit {
    /// Returns `true` when `(px, py)` lies inside this child hit rect.
    #[inline]
    #[must_use]
    pub fn contains(self, px: f32, py: f32) -> bool {
        rect_contains(self.x, self.y, self.width, self.height, px, py)
    }
}

/// Three-state outcome of hit-testing an interactive accessory overlay: eligible press target,
/// blocked hit (disabled root/child or opaque foreground shield), or miss outside bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccessoryHit {
    Target(NodeId),
    Blocked,
    Miss,
}

#[derive(Debug, Clone, PartialEq)]
struct HitTransformStep {
    rect: LayoutRect,
    transform: Option<Transform2D>,
    clips: bool,
    radius: f32,
    clip_path: Option<BoxShape>,
    border_shape: Option<BoxShape>,
}

#[derive(Debug, Clone, PartialEq)]
struct HitNodeEntry {
    outcome: AccessoryHit,
    rect: LayoutRect,
    chain: Vec<HitTransformStep>,
}

/// `Send + Sync` transform-, rounded-clip-, `clip-path`-, and `HookOverrides`-aware hit snapshot
/// compiled from a captured [`CompositorScene`] for standalone (store-less) queries.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AccessoryHitSnapshot {
    root_disabled: bool,
    root_pe_none: bool,
    root_step: Option<HitTransformStep>,
    entries: Vec<HitNodeEntry>,
}

fn step_contains_shapes(step: &HitTransformStep, px: f32, py: f32) -> bool {
    if let Some(cp) = step.clip_path.as_ref()
        && !box_shape_contains_point(cp, px - step.rect.x, py - step.rect.y, step.rect.width, step.rect.height)
    {
        return false;
    }
    if let Some(bs) = step.border_shape.as_ref()
        && !box_shape_contains_point(bs, px - step.rect.x, py - step.rect.y, step.rect.width, step.rect.height)
    {
        return false;
    }
    true
}

impl AccessoryHitSnapshot {
    fn test(&self, root_id: NodeId, lx: f32, ly: f32) -> AccessoryHit {
        if let Some(root) = self.root_step.as_ref() {
            let (mut rx, mut ry) = (lx, ly);
            if let Some(tf) = root.transform {
                let Some((ux, uy)) = tf.inverse_map_surface_point(
                    rx, ry, root.rect.x, root.rect.y, root.rect.width, root.rect.height,
                ) else { return AccessoryHit::Miss };
                (rx, ry) = (ux, uy);
            }
            if rx < root.rect.x || rx > root.rect.x + root.rect.width
                || ry < root.rect.y || ry > root.rect.y + root.rect.height
                || !step_contains_shapes(root, rx, ry)
            {
                return AccessoryHit::Miss;
            }
        }
        if self.root_disabled {
            return AccessoryHit::Blocked;
        }
        'entry: for entry in &self.entries {
            let (mut px, mut py) = (lx, ly);
            let last = entry.chain.len().saturating_sub(1);
            for (idx, step) in entry.chain.iter().enumerate() {
                if let Some(tf) = step.transform {
                    let Some((ux, uy)) = tf.inverse_map_surface_point(
                        px, py, step.rect.x, step.rect.y, step.rect.width, step.rect.height,
                    ) else { continue 'entry };
                    (px, py) = (ux, uy);
                }
                // CSS `clip-path` and `border-shape` clip descendants even when `overflow: visible`.
                if !step_contains_shapes(step, px, py) {
                    continue 'entry;
                }
                let is_self = idx == last;
                if step.clips && !is_self
                    && !point_in_rounded_rect(px, py, step.rect.x, step.rect.y, step.rect.width, step.rect.height, step.radius)
                { continue 'entry }
            }
            if px >= entry.rect.x && px <= entry.rect.x + entry.rect.width
                && py >= entry.rect.y && py <= entry.rect.y + entry.rect.height
            {
                return entry.outcome;
            }
        }
        if self.root_pe_none { AccessoryHit::Miss } else { AccessoryHit::Target(root_id) }
    }
}

/// Point-in-rounded-rect hit test (exact circle check at all four corners).
pub(crate) fn point_in_rounded_rect(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, radius: f32) -> bool {
    if px < x || px > x + w || py < y || py > y + h { return false; }
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    if r <= 0.0 { return true; }
    let cx = if px < x + r { x + r } else if px > x + w - r { x + w - r } else { return true };
    let cy = if py < y + r { y + r } else if py > y + h - r { y + h - r } else { return true };
    let (dx, dy) = (px - cx, py - cy);
    dx * dx + dy * dy <= r * r
}

/// Viewport-clamped placement of a lifted preview surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedPreview {
    /// Scene node rendered as the lifted preview.
    pub node_id: NodeId,
    /// Left coordinate in surface logical px.
    pub x: f32,
    /// Top coordinate in surface logical px.
    pub y: f32,
    /// Width in logical px.
    pub width: f32,
    /// Height in logical px.
    pub height: f32,
    /// Corner radius in logical px.
    pub border_radius: f32,
    /// Optional platter background color override from [`nativeview_context_menu::PreviewConfig`].
    pub background_color: Option<Rgba>,
    /// `true` when lifting the trigger node itself without a custom preview platter.
    pub lifts_trigger: bool,
    /// `true` strictly for engine-owned off-screen custom preview slots (`custom_node_id`),
    /// never for `target_node_id` or lifted triggers whose authored opacity must be preserved.
    pub(crate) force_opaque_root: bool,
    /// Authoritative visibility of the preview subtree (`false` when `display: none` or missing,
    /// suppressing `PreviewCommit` hits even before `prepare_with_backend` runs).
    pub(crate) visible: bool,
}

impl PlacedPreview {
    /// Returns `true` when `(px, py)` lies inside this preview platter (honoring `border_radius`
    /// corner clipping on custom platters).
    #[inline]
    #[must_use]
    pub fn contains(self, px: f32, py: f32) -> bool {
        let radius = if self.lifts_trigger { 0.0 } else { self.border_radius };
        point_in_rounded_rect(px, py, self.x, self.y, self.width, self.height, radius)
    }

    /// Bounding [`StackRect`].
    #[inline]
    #[must_use]
    pub const fn rect(self) -> StackRect { StackRect::new(self.x, self.y, self.width, self.height) }
}

/// Viewport-clamped placement of one [`nativeview_context_menu::MenuAccessory`] overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedAccessory {
    /// Live scene node rendered inside this accessory overlay.
    pub node_id: NodeId,
    /// Left coordinate in surface logical px.
    pub x: f32,
    /// Top coordinate in surface logical px.
    pub y: f32,
    /// Width in logical px.
    pub width: f32,
    /// Height in logical px.
    pub height: f32,
    /// Whether this accessory accepts pointer hits (`false` = pointer-events transparent).
    pub interactive: bool,
    /// Real Taffy-laid-out interactive child rects inside this accessory (document order).
    pub child_hits: Vec<PlacedChildHit>,
    pub(crate) scale_x: f32,
    pub(crate) hit_snapshot: Option<Arc<AccessoryHitSnapshot>>,
}

impl PlacedAccessory {
    /// Returns `true` when `(px, py)` lies inside this accessory rect.
    #[inline]
    #[must_use]
    pub fn contains(&self, px: f32, py: f32) -> bool {
        rect_contains(self.x, self.y, self.width, self.height, px, py)
    }

    /// Bounding [`StackRect`].
    #[inline]
    #[must_use]
    pub const fn rect(&self) -> StackRect { StackRect::new(self.x, self.y, self.width, self.height) }

    #[inline]
    pub(crate) fn hit_outcome(&self, px: f32, py: f32) -> AccessoryHit {
        if !self.interactive || !self.contains(px, py) { return AccessoryHit::Miss; }
        let lx = (px - self.x) / if self.scale_x > 0.0 { self.scale_x } else { 1.0 };
        let ly = py - self.y;
        if let Some(snap) = self.hit_snapshot.as_ref() {
            return snap.test(self.node_id, lx, ly);
        }
        if let Some(child) = self.child_hits.iter().find(|c| c.contains(px, py)) {
            return AccessoryHit::Target(child.node_id);
        }
        AccessoryHit::Target(self.node_id)
    }

    /// Resolves the eligible press target [`NodeId`] at `(px, py)` inside this accessory,
    /// returning `None` for misses, disabled roots/children, and blocked shields.
    #[inline]
    #[must_use]
    pub fn hit_target(&self, px: f32, py: f32) -> Option<NodeId> {
        match self.hit_outcome(px, py) {
            AccessoryHit::Target(id) => Some(id),
            AccessoryHit::Blocked | AccessoryHit::Miss => None,
        }
    }
}

/// Result of hit-testing a surface point `(x, y)` against an open context menu stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextMenuHit {
    /// Pointer hit row `index` in the primary menu panel.
    MenuRow(usize),
    /// Pointer hit row `index` in the open cascading submenu panel.
    CascadeRow {
        /// Identifier of the open cascading submenu.
        submenu_id: u32,
        /// Row index inside the cascading submenu panel.
        row_index: usize,
    },
    /// Pointer hit the lifted preview card (`node_id`).
    Preview(NodeId),
    /// Pointer hit an interactive [`PlacedAccessory`], routed to `target_node` inside its subtree.
    Accessory {
        /// Root node ID of the hit accessory overlay.
        accessory_node: NodeId,
        /// Specific interactive node inside the accessory subtree receiving the press.
        target_node: NodeId,
    },
}

pub(crate) fn measure_live_subtree_size<L: StoreLayoutEngine>(
    source: SubtreeSource<'_, L>, node: NodeId, max_bounds: (f32, f32), opaque_root: bool, scratch: &mut SubtreeScratch,
) -> Option<(f32, f32)> {
    let r = source.layout_into(node, max_bounds, false, opaque_root, scratch)?;
    (r.width.is_finite() && r.height.is_finite()).then_some((r.width, r.height))
}

fn pointer_events_none(store: &NodeStore, mut cur: NodeId) -> bool {
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
        if let Some(pe) = store.try_row::<Interaction>(cur).and_then(|i| i.pointer_events()) {
            return pe == PointerEvents::None;
        }
        let Some(p) = store.parent(cur).filter(|&p| p != cur) else { break };
        cur = p;
    }
    false
}

fn is_subtree_disabled(store: &NodeStore, acc_node: NodeId, mut cur: NodeId) -> bool {
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
        if !store.is_live(cur) || store.try_row::<Interaction>(cur).is_some_and(|i| i.disabled()) {
            return true;
        }
        if cur == acc_node { return false; }
        let Some(p) = store.parent(cur).filter(|&p| p != cur) else { break };
        cur = p;
    }
    false
}

pub(crate) fn resolve_accessory_hit_node(store: &NodeStore, acc_node: NodeId, hit_box: NodeId) -> AccessoryHit {
    if is_subtree_disabled(store, acc_node, hit_box) { return AccessoryHit::Blocked; }
    let mut cur = hit_box;
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
        if cur == acc_node { break; }
        if store.try_row::<Interaction>(cur).is_some_and(|i| i.listeners().contains(InteractionEvent::Press)) {
            return AccessoryHit::Target(cur);
        }
        let Some(p) = store.parent(cur).filter(|&p| p != cur) else { break };
        cur = p;
    }
    if hit_box == acc_node {
        if pointer_events_none(store, acc_node) { AccessoryHit::Blocked } else { AccessoryHit::Target(acc_node) }
    } else if store.try_row::<Visual>(hit_box).is_some_and(|v| v.background().a() > 0) || pointer_events_none(store, acc_node) {
        AccessoryHit::Blocked
    } else {
        AccessoryHit::Target(acc_node)
    }
}

/// Live zero-allocation hit-test of `(px, py)` against `acc` using an already-synced retained
/// `scratch` (`LaidOutScene::hit_test_subtree_with_overrides` + live `HookOverrides`).
/// Returns `AccessoryHit::Miss` when the walker rejects points outside the root's `clip-path` /
/// transformed box rather than falsely falling back to `Target(acc.node_id)`.
pub(crate) fn hit_accessory_in_scratch<L: StoreLayoutEngine>(
    backend: &SkiaBackend<L>, store: &NodeStore, acc: &PlacedAccessory, px: f32, py: f32, scratch: &SubtreeScratch,
) -> AccessoryHit {
    if !acc.interactive || !acc.contains(px, py) { return AccessoryHit::Miss; }
    if is_subtree_disabled(store, acc.node_id, acc.node_id) { return AccessoryHit::Blocked; }
    let Some(hit_box) = backend.hit_test_subtree_in_scratch(store, acc.node_id, px - acc.x, py - acc.y, scratch, |_| true) else {
        return AccessoryHit::Miss;
    };
    resolve_accessory_hit_node(store, acc.node_id, hit_box)
}

fn collect_transform_chain(scene: &CompositorScene, id: NodeId) -> Option<(LayoutRect, Vec<HitTransformStep>)> {
    let (chunks, props) = (scene.chunks(), scene.props());
    let mut cidx = scene.live_chunk_idx(id)?;
    let t0 = props.transforms[cidx.index()];
    let self_rect = LayoutRect { x: t0.base_x, y: t0.base_y, width: t0.width, height: t0.height };
    let mut chain = Vec::new();
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
        let (tf, cl) = (props.transforms[cidx.index()], props.clips[cidx.index()]);
        let transform = (tf.transform_idx != TRANSFORM_SLOT_NONE).then(|| props.transform_slots[tf.transform_idx as usize]);
        let (clip_path, border_shape) = if cl.clip_path_idx != CLIP_PATH_NONE {
            let s = &props.clip_slots[cl.clip_path_idx as usize];
            ((!s.clip_path.is_none()).then(|| s.clip_path.clone()), (!s.border_shape.is_none()).then(|| s.border_shape.clone()))
        } else { (None, None) };
        chain.push(HitTransformStep {
            rect: LayoutRect { x: tf.base_x, y: tf.base_y, width: tf.width, height: tf.height },
            transform, clips: cl.clips_children, radius: cl.radius, clip_path, border_shape,
        });
        let parent = chunks[cidx.index()].parent_chunk;
        if parent.is_none() || parent == cidx { break; }
        cidx = parent;
    }
    chain.reverse();
    Some((self_rect, chain))
}

pub(crate) fn build_accessory_hits(
    store: &NodeStore, acc_node: NodeId, rect: StackRect, scene: &CompositorScene,
) -> (Vec<PlacedChildHit>, Option<Arc<AccessoryHitSnapshot>>) {
    let plan = scene.stacking_plan();
    let Some(root_scope) = plan.root else { return (Vec::new(), None) };
    let mut paint_order: Vec<NodeId> = Vec::new();
    fn visit_scope(plan: &StackingPlan, scope_idx: ScopeIdx, out: &mut Vec<NodeId>) {
        let sc = plan.scopes[scope_idx.index()];
        out.push(sc.node_id);
        let start = sc.items_start as usize;
        for item in &plan.ordered_items[start..start + sc.items_len.as_usize()] {
            if item.child_scope.is_some() { visit_scope(plan, item.child_scope, out); }
            else if !item.hidden { out.push(item.node_id); }
        }
    }
    visit_scope(plan, root_scope, &mut paint_order);

    let root_disabled = is_subtree_disabled(store, acc_node, acc_node);
    let root_pe_none = pointer_events_none(store, acc_node);
    let root_step = collect_transform_chain(scene, acc_node).and_then(|(_, mut ch)| ch.pop());
    let (mut entries, mut child_hits, mut seen) = (Vec::new(), Vec::new(), Vec::new());
    for &nid in paint_order.iter().rev() {
        if nid == acc_node || pointer_events_none(store, nid) { continue; }
        let Some((self_rect, chain)) = collect_transform_chain(scene, nid) else { continue };
        if self_rect.width <= 0.0 || self_rect.height <= 0.0 { continue; }
        let outcome = resolve_accessory_hit_node(store, acc_node, nid);
        match outcome {
            AccessoryHit::Target(tid) if tid != acc_node => {
                entries.push(HitNodeEntry { outcome, rect: self_rect, chain });
                if !seen.contains(&tid) {
                    seen.push(tid);
                    if let Some(tr) = scene.node_rect(tid) && tr.width > 0.0 && tr.height > 0.0 {
                        child_hits.push(PlacedChildHit { node_id: tid, x: rect.x + tr.x, y: rect.y + tr.y, width: tr.width, height: tr.height });
                    }
                }
            }
            AccessoryHit::Blocked => entries.push(HitNodeEntry { outcome: AccessoryHit::Blocked, rect: self_rect, chain }),
            _ => {}
        }
    }
    child_hits.reverse();
    (child_hits, Some(Arc::new(AccessoryHitSnapshot { root_disabled, root_pe_none, root_step, entries })))
}

/// Store-less submenu relayout fallback (only used when neither `&SkiaBackend` nor `&NodeStore`
/// is supplied — live backend/store paths always re-run full Taffy layout via `place_stack_extras`
/// so fixed + flex child geometry stays exact). Translates cached hit rects and only applies
/// uniform horizontal scaling when a stretched container's width changed without a live store.
fn translate_accessory_hits(
    old: &PlacedAccessory, new_rect: StackRect,
) -> (Vec<PlacedChildHit>, f32, Option<Arc<AccessoryHitSnapshot>>) {
    let ratio = if old.width > 0.5 && (new_rect.w - old.width).abs() > 0.5 { new_rect.w / old.width } else { 1.0 };
    let dy = new_rect.y - old.y;
    let hits = old.child_hits.iter().map(|c| PlacedChildHit {
        node_id: c.node_id, x: new_rect.x + (c.x - old.x) * ratio, y: c.y + dy, width: c.width * ratio, height: c.height,
    }).collect();
    (hits, old.scale_x * ratio, old.hit_snapshot.clone())
}

/// Resolves `(node_id, config, lifts_trigger, force_opaque_root)` for touch-only preview lifting.
/// `force_opaque_root` is `true` strictly for engine-owned hidden `custom_node_id` slots.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_lifted_preview<L: StoreLayoutEngine>(
    source: Option<SubtreeSource<'_, L>>, trigger: NodeId, trigger_rect: Option<StackRect>,
    spec_preview: Option<PreviewConfig>, touch: bool, was_implicit_lift: bool,
    viewport: (f32, f32), scratch: &mut SubtreeScratch,
) -> Option<(NodeId, PreviewConfig, bool, bool)> {
    if !touch { return None; }
    let pv = spec_preview.unwrap_or_default();
    if let Some(nid) = pv.custom_node_id { return Some((nid, pv, false, true)); }
    if let Some(nid) = pv.target_node_id { return Some((nid, pv, false, false)); }
    let has_trigger_box = trigger_rect.is_some_and(|r| r.w > 0.5 && r.h > 0.5)
        || was_implicit_lift
        || source.is_some_and(|src| measure_live_subtree_size(src, trigger, viewport, false, scratch).is_some_and(|(w, h)| w > 0.5 && h > 0.5));
    (spec_preview.is_some() || has_trigger_box).then_some((trigger, pv, true, false))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn place_stack_extras<L: StoreLayoutEngine>(
    source: Option<SubtreeSource<'_, L>>, lifted_preview: Option<(NodeId, PreviewConfig, bool, bool)>,
    accessories_spec: &[MenuAccessory], prev_preview: Option<PlacedPreview>, prev_accs: &[PlacedAccessory],
    anchor: (f32, f32), trigger_rect: Option<StackRect>, menu_size: (f32, f32),
    viewport: (f32, f32), is_rtl: bool, touch: bool, scratch: &mut SubtreeScratch,
) -> (f32, f32, Option<PlacedPreview>, Vec<PlacedAccessory>) {
    let margin = menu_viewport_margin();
    let max_bounds = ((viewport.0 - 2.0 * margin).max(1.0), (viewport.1 - 2.0 * margin).max(1.0));

    let preview_info = lifted_preview.map(|(pv_nid, pv, lifts_trigger, force_opaque)| {
        let fallback = prev_preview.filter(|p| p.node_id == pv_nid).map(|p| (p.width, p.height))
            .or_else(|| lifts_trigger.then_some(trigger_rect).flatten().map(|r| (r.w, r.h)))
            .unwrap_or(DEFAULT_PREVIEW_SIZE);
        let live_measured = source.and_then(|s| {
            measure_live_subtree_size(s, pv_nid, max_bounds, if lifts_trigger { false } else { force_opaque }, scratch)
        });
        let visible = if source.is_some() {
            live_measured.is_some()
        } else {
            prev_preview.filter(|p| p.node_id == pv_nid).is_some_and(|p| p.visible)
        };
        let measured = if lifts_trigger {
            trigger_rect.filter(|r| r.w > 0.5 && r.h > 0.5).map(|r| (r.w, r.h))
                .or_else(|| live_measured.filter(|&(w, h)| w > 0.5 && h > 0.5))
                .unwrap_or(fallback)
        } else {
            live_measured.filter(|&(w, h)| w > 0.5 && h > 0.5).unwrap_or(fallback)
        };
        let w = if pv.width.is_finite() && pv.width > 0.0 { pv.width }
            else if pv.size_mode == PreviewSize::Stretch {
                let avail = (viewport.0 - 2.0 * margin).max(0.0);
                if avail > 0.0 { menu_size.0.max(measured.0).min(avail) } else { menu_size.0.max(measured.0) }
            } else { measured.0 };
        let h = if pv.height.is_finite() && pv.height > 0.0 { pv.height } else { measured.1 };
        ((w, h), visible)
    });
    let preview_size = preview_info.map(|(sz, _)| sz);
    let preview_visible = preview_info.is_some_and(|(_, vis)| vis);

    let acc_inputs: Vec<AccessoryPlacementInput> = accessories_spec.iter().enumerate().map(|(idx, acc)| {
        let prev_sz = prev_accs.iter().find(|p| p.node_id == acc.node_id).map_or(DEFAULT_ACCESSORY_SIZE, |p| (p.width, p.height));
        let size = source.and_then(|s| measure_live_subtree_size(s, acc.node_id, max_bounds, false, scratch)).filter(|&(w, h)| w > 0.5 && h > 0.5).unwrap_or(prev_sz);
        AccessoryPlacementInput { key: idx, location: acc.location, edge: acc.edge, alignment: acc.alignment, offset_x: acc.offset_x, offset_y: acc.offset_y, size }
    }).collect();

    let use_trigger_rect = touch.then_some(trigger_rect).flatten();
    let stack = compute_menu_stack(&MenuStackInput {
        anchor_point: if use_trigger_rect.is_some() { None } else { Some(anchor) },
        trigger_rect: use_trigger_rect, viewport: Some(viewport), viewport_margin: margin,
        stack_gap: DEFAULT_STACK_GAP, accessory_stack_gap: DEFAULT_ACCESSORY_STACK_GAP,
        menu_size, preview_size, accessories: &acc_inputs, is_rtl,
    });

    let preview = lifted_preview.zip(stack.preview).map(|((pv_nid, pv, lifts_trigger, force_opaque_root), r)| PlacedPreview {
        node_id: pv_nid, x: r.x, y: r.y, width: r.w, height: r.h,
        border_radius: if pv.border_radius.is_finite() && pv.border_radius >= 0.0 { pv.border_radius } else { f32::from(CONTEXT_MENU_PREVIEW_DEFAULT_RADIUS_PX) },
        background_color: pv.background_color.map(Rgba), lifts_trigger, force_opaque_root, visible: preview_visible,
    });

    let accessories = accessories_spec.iter().enumerate().filter_map(|(idx, acc)| {
        let (_, r) = stack.accessories.iter().find(|(k, _)| *k == idx)?;
        let (child_hits, scale_x, hit_snapshot) = if !acc.interactive { (Vec::new(), 1.0, None) }
            else if let Some(src) = source {
                if src.layout_into(acc.node_id, (r.w, r.h), true, false, scratch).is_some() {
                    let (hits, snap) = build_accessory_hits(src.store(), acc.node_id, *r, scratch.scene());
                    (hits, 1.0, snap)
                } else { (Vec::new(), 1.0, None) }
            } else if let Some(old) = prev_accs.iter().find(|p| p.node_id == acc.node_id) {
                translate_accessory_hits(old, *r)
            } else { (Vec::new(), 1.0, None) };
        Some(PlacedAccessory { node_id: acc.node_id, x: r.x, y: r.y, width: r.w, height: r.h, interactive: acc.interactive, child_hits, scale_x, hit_snapshot })
    }).collect();
    (stack.menu.x, stack.menu.y, preview, accessories)
}
