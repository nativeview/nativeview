//! Taffy tree adapter (`LayoutView`) over disjoint borrows of `NodeStore` and `TaffyStoreLayout`.

use std::cell::RefCell;
use std::sync::Arc;

use nativeview_engine::InteractionTracker;
use nativeview_engine::ext::slot_registry::SlotRegistry;
use nativeview_store::{NodeId, NodeStore, NvTable};
use nativeview_tables::media::MediaEnv;
use nativeview_tables::tables::{
    ContainerType, Display as NvDisplay, Layout as NvLayout, ResolvedAnchorFallback,
};

use taffy::geometry::Size;
use taffy::style::{AvailableSpace, BoxSizing, CalcHandle};
use taffy::tree::{Cache, Layout, LayoutInput, LayoutOutput, RunMode};
use taffy::util::ResolveOrZero;
use taffy::{
    CacheTree, CoreStyle, LayoutContainingBlock, LayoutFlexboxContainer, LayoutGridContainer,
    LayoutPartialTree, TraversePartialTree, TraverseTree, compute_hidden_layout,
};

use crate::scene::EffectiveBox;
use crate::{
    LeafMeasureContext, LeafMeasureHook, ParagraphStore, ResolvedBoxEdges, ResolvedTextStyle,
    TextMeasurer, TopLayerIndex,
};

use super::UnroundedBox;
use super::boundary::BoundaryRecord;
use super::calc::CalcContext;
use super::container::{anchor::overlay::OverlayFit, scope::{ActiveContainer, ContainerRecord, GenSlots}};
use super::contents::BoxChildren;
use super::flex1d::FlexScratch;
use super::subgrid::SubgridScratch;
use super::node::NodeLists;
use super::responsive::{RespMemo, RespMemoSlot};
use super::responsive::sync::NodeStyleFlags;
use super::responsive::text::{MeasureParagraphs, ResponsiveTextEnv};
use super::style::{DEFAULT_LAYOUT_WORDS, LayoutSource, StyleView, StyleViewFlags};

/// Retained outer dimensions and pre-ellipsis logical origin per inline embedded widget slot.
#[derive(Debug, Clone, Copy)]
pub(in crate::taffy_store) struct PlaceholderBoxMeta {
    pub(in crate::taffy_store) outer_w: f32,
    pub(in crate::taffy_store) outer_h: f32,
    pub(in crate::taffy_store) logical_x: f32,
    pub(in crate::taffy_store) logical_y: f32,
}
impl Default for PlaceholderBoxMeta {
    #[inline]
    fn default() -> Self { Self { outer_w: 0.0, outer_h: 0.0, logical_x: f32::NAN, logical_y: f32::NAN } }
}

/// Retained per-depth scratch buffers for inline embedded widget paragraph layout.
#[derive(Default)]
pub(in crate::taffy_store) struct PlaceholderScratch {
    pub(in crate::taffy_store) ids: Vec<NodeId>,
    pub(in crate::taffy_store) metrics: Vec<(NodeId, f32, f32, f32, f32)>,
    pub(in crate::taffy_store) placements: Vec<crate::PlaceholderLayout>,
    pub(in crate::taffy_store) patched_runs: Vec<nativeview_abi::NvTextRun>,
}

pub(super) struct LayoutView<'s> {
    pub(super) store: &'s NodeStore,
    pub(super) root_index: u32,
    pub(super) root_fills_viewport: bool,
    pub(super) dry_run: bool,
    pub(super) viewport: (f32, f32),
    pub(super) media_env: MediaEnv,
    pub(super) media_signature: u64,
    pub(super) responsive_node_count: u32,
    pub(super) container_node_count: u32,
    pub(super) has_anchor_fallbacks: bool,
    pub(super) resolved_rtl: &'s [bool],
    pub(super) resolved_text: &'s [ResolvedTextStyle],
    pub(super) subtree_has_responsive: &'s [u8],
    pub(super) has_responsive_typo: &'s [bool],
    pub(super) style_flags: &'s [NodeStyleFlags],
    pub(super) paragraphs: &'s ParagraphStore,
    pub(super) caches: &'s mut [Cache],
    pub(super) cached_env_hash: &'s mut [u64],
    pub(super) container_records: &'s mut GenSlots<ContainerRecord>,
    pub(super) anchor_fallbacks: Option<&'s GenSlots<ResolvedAnchorFallback>>,
    pub(super) boundary_records: Option<&'s mut GenSlots<BoundaryRecord>>,
    pub(super) overlay_fits: Option<&'s mut Vec<OverlayFit>>,
    /// The overlay that is computed with its final size, whatever its style says of it.
    pub(super) sized_overlay: Option<taffy::NodeId>,
    pub(super) active_container: ActiveContainer,
    pub(super) measure_paragraphs: RefCell<&'s mut MeasureParagraphs>,
    pub(super) resp_memo_slot: &'s [RespMemoSlot],
    pub(super) resp_memo: &'s [RefCell<RespMemo>],
    pub(super) resp_pass_gen: u64,
    pub(super) cache_gen: Option<(&'s mut [u64], u64)>,
    pub(super) boxes: &'s mut [UnroundedBox],
    pub(super) placeholder_meta: Option<&'s mut [PlaceholderBoxMeta]>,
    pub(super) placeholder_scratch: Option<&'s mut Vec<PlaceholderScratch>>,
    pub(super) box_edges: Option<&'s mut [ResolvedBoxEdges]>,
    pub(super) hoisted: Option<&'s mut NodeLists>,
    pub(super) box_children: &'s BoxChildren,
    pub(super) top_layer: &'s TopLayerIndex,
    /// Live pseudo-state for the cascade's `StateRules` tier (`None` in dry runs).
    pub(super) interaction: Option<&'s InteractionTracker>,
    pub(super) measurer: &'s dyn TextMeasurer,
    pub(super) measure_hooks: &'s SlotRegistry<Arc<dyn LeafMeasureHook>>,
    pub(super) flex_scratch: &'s mut FlexScratch,
    pub(super) subgrid_scratch: &'s mut SubgridScratch,
    pub(super) calc_ctx: &'s CalcContext<'s>,
    #[cfg(test)]
    pub(super) force_taffy_flexbox: bool,
    #[cfg(test)]
    pub(super) flex1d_hits: &'s mut u64,
}

#[inline(always)]
fn rect_edges(r: taffy::geometry::Rect<f32>) -> [f32; 4] {
    [r.top, r.right, r.bottom, r.left]
}

#[inline(always)]
pub(super) fn ix(n: taffy::NodeId) -> usize {
    u64::from(n) as usize
}

#[inline(always)]
pub(super) fn tid_from_nv(id: NodeId) -> taffy::NodeId {
    taffy::NodeId::from(id.index() as u64)
}

impl<'s> LayoutView<'s> {
    #[inline(always)]
    pub(super) fn id_of(&self, n: taffy::NodeId) -> NodeId {
        self.store.id_at(ix(n)).unwrap_or(NodeId::NULL)
    }

    #[inline(always)]
    pub(super) fn style(&self, n: taffy::NodeId) -> StyleView<'s> {
        let i = ix(n);
        let id = self.id_of(n);
        let node_flags = self
            .style_flags
            .get(i)
            .copied()
            .unwrap_or(NodeStyleFlags::empty());
        let responsive = if self.responsive_node_count > 0
            && node_flags.contains(NodeStyleFlags::LAYOUT_RULES)
        {
            self.resolved_responsive(id)
        } else {
            None
        };
        let is_root = i as u32 == self.root_index;
        let (source, mut effective, has_tf) = match responsive {
            Some(r) => {
                let layout = Some(self.store.row_from_words::<NvLayout>(&r.layout_words));
                let base = EffectiveBox::from_layout(self.store, id, layout, r.show_on_hidden);
                let tf = r.has_transform;
                (LayoutSource::Responsive(r), base, tf)
            }
            None => {
                let raw = self.store.words(id, NvLayout::slot()).and_then(|w| w.first_chunk::<{ nativeview_tables::tables::LAYOUT_WORDS }>());
                let layout = raw.map(|w| self.store.row_from_words::<NvLayout>(w));
                let base = EffectiveBox::from_layout(self.store, id, layout, false);
                let tf = super::transform_cb::has_store_transform(self.store, id);
                (LayoutSource::Direct(raw.unwrap_or(DEFAULT_LAYOUT_WORDS)), base, tf)
            }
        };
        if effective.display == NvDisplay::None {
            effective.container_type = ContainerType::Normal;
        }
        let mut flags = StyleViewFlags::empty();
        flags.set(StyleViewFlags::IS_ROOT, is_root);
        flags.set(StyleViewFlags::HOISTED, !is_root && self.top_layer.is_hoisted(id));
        flags.set(StyleViewFlags::ROOT_FILLS_VIEWPORT, self.root_fills_viewport);
        flags.set(StyleViewFlags::IS_SIZED, self.sized_overlay == Some(n));
        flags.set(StyleViewFlags::RTL, self.resolved_rtl[i]);
        flags.set(StyleViewFlags::HAS_TRANSFORM, has_tf);
        flags.set(StyleViewFlags::LIST_ITEM, node_flags.contains(NodeStyleFlags::LIST_ITEM));
        flags.set(StyleViewFlags::LIST_MARKER, node_flags.contains(NodeStyleFlags::LIST_MARKER));
        StyleView {
            store: self.store,
            source,
            calc_ctx: self.calc_ctx,
            cq_basis: self.cq_basis_of(id, is_root),
            id,
            effective,
            flags,
        }
    }

    pub(super) fn compute_child(&mut self, n: taffy::NodeId, inputs: LayoutInput) -> LayoutOutput {
        if (self.container_node_count > 0 || self.has_anchor_fallbacks) && self.is_out_of_flow_candidate(self.id_of(n)) {
            return self.compute_out_of_flow_child(n, inputs);
        }
        self.compute_child_layout_inner(n, inputs)
    }

    #[inline]
    pub(super) fn bump_dry_cache_gen(&mut self) {
        if let Some((gens, cur)) = self.cache_gen.as_mut() {
            *cur = cur.wrapping_add(1);
            if *cur == 0 {
                gens.fill(0);
                *cur = 1;
            }
        }
    }

    #[inline(always)]
    pub(super) fn box_children(&self, parent: taffy::NodeId) -> &[NodeId] {
        if self.dry_run {
            self.box_children.get_in_flow(self.store, self.id_of(parent))
        } else {
            self.box_children.get(self.store, self.id_of(parent))
        }
    }

    #[inline]
    fn resolved_aspect_ratio(&self, n: taffy::NodeId, id: NodeId) -> Option<f32> {
        let i = ix(n);
        let is_responsive = self.responsive_node_count > 0
            && self
                .style_flags
                .get(i)
                .is_some_and(|f| f.contains(NodeStyleFlags::LAYOUT_RULES));
        if !is_responsive {
            return self
                .store
                .try_row::<NvLayout>(id)
                .and_then(|l| l.aspect_ratio())
                .filter(|&r| r.is_finite() && r > 0.0);
        }
        self.style(n).aspect_ratio()
    }

    #[inline]
    fn measure_leaf_hook(
        &self,
        n: taffy::NodeId,
        id: NodeId,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
        parent_width: Option<f32>,
    ) -> Option<Size<f32>> {
        if self.measure_hooks.is_empty() {
            return None;
        }
        let mask = self.store.node_tables(id).raw();
        if (mask & self.measure_hooks.registered_mask()) == 0 {
            return None;
        }
        let default_text = ResolvedTextStyle::default();
        let resolved_text = self.resolved_text.get(id.index()).unwrap_or(&default_text);
        let aspect_ratio = self.resolved_aspect_ratio(n, id);
        let ctx = LeafMeasureContext {
            store: self.store,
            node: id,
            known_dimensions: known_content_size(known, available).into(),
            available_space: crate::Size::new(available.width.into(), available.height.into()),
            text_measurer: self.measurer,
            resolved_text,
            aspect_ratio,
        };
        let size = self
            .measure_hooks
            .find_map_in_mask(mask, |hook| hook.measure(&ctx))?;
        let clamp = |v: f32| if v.is_finite() && v >= 0.0 { v } else { 0.0 };
        let (mut width, mut height) = (clamp(size.width), clamp(size.height));
        if let Some(ratio) = aspect_ratio {
            if known.width.is_some() != known.height.is_some() {
                if let Some(ratio_size) = self.aspect_ratio_content_size(n, known, parent_width) {
                    return Some(ratio_size);
                }
            } else if known.width.is_none() && known.height.is_none() {
                if width > 0.0 && height == 0.0 {
                    let h = width / ratio;
                    if h.is_finite() {
                        height = h;
                    }
                } else if height > 0.0 && width == 0.0 {
                    let w = height * ratio;
                    if w.is_finite() {
                        width = w;
                    }
                }
            }
        }
        Some(Size { width, height })
    }

    #[inline]
    fn measure_non_text_or_empty_leaf(
        &self,
        n: taffy::NodeId,
        id: NodeId,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
        parent_width: Option<f32>,
    ) -> Size<f32> {
        if let Some(size) = self.measure_leaf_hook(n, id, known, available, parent_width) {
            return size;
        }
        self.aspect_ratio_content_size(n, known, parent_width)
            .unwrap_or(Size::ZERO)
    }

    pub(super) fn measure_with_baseline(
        &self,
        n: taffy::NodeId,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
        parent_width: Option<f32>,
    ) -> (Size<f32>, Option<f32>) {
        let id = self.id_of(n);
        let Some(para_view) = self.paragraphs.layout_paragraph_view(self.store, id) else {
            return (self.measure_non_text_or_empty_leaf(n, id, known, available, parent_width), None);
        };
        let is_resp = self.responsive_node_count > 0
            && self.has_responsive_typo.get(ix(n)).copied().unwrap_or(false);
        // Compile under the live env BEFORE checking emptiness: an inline span hidden in the
        // previous pass may become visible under this pass's `@media`/`@container` env (or vice
        // versa). Guard stays alive across `measure_paragraph` so `active_view` pointers stay valid.
        let scratch_guard = is_resp.then(|| {
            let mut scratch = self.measure_paragraphs.borrow_mut();
            if scratch.needs_compile(id, self.responsive_cache_key(id)) {
                scratch.store.invalidate_marker_memo();
                let parent = self.store.parent(id);
                let lookup = |nid: NodeId| self.scope_seen_by(nid);
                scratch.store.recompile_paragraph(
                    self.store,
                    id,
                    parent
                        .and_then(|p| self.resolved_text.get(p.index()).copied())
                        .unwrap_or_default(),
                    parent.is_some_and(|p| {
                        self.resolved_rtl.get(p.index()).copied().unwrap_or(false)
                    }),
                    self.interaction,
                    Some(ResponsiveTextEnv {
                        media: &self.media_env,
                        container_scope_of: &lookup,
                        container_records: Some(self.container_records),
                    }),
                );
            }
            scratch
        });
        let active_view = scratch_guard
            .as_deref()
            .and_then(|s| s.store.paragraph_view(self.store, id))
            .unwrap_or(para_view);
        if active_view.text.len == 0 || active_view.run_count == 0 {
            drop(scratch_guard);
            return (self.measure_non_text_or_empty_leaf(n, id, known, available, parent_width), None);
        }
        // `aspect-ratio` is a floor for text too (Taffy drops it here, see below): the ratio's
        // transferred size wins until wrapped text needs more. A width transferred from a known
        // height also bounds the line length, so text wraps inside the ratio box.
        let clamp_non_neg = |v: f32| if v.is_finite() && v >= 0.0 { v } else { 0.0 };
        let ratio = self.aspect_ratio_content_size(n, known, parent_width);
        let max_width = known_content_size(known, available)
            .width
            .map(clamp_non_neg)
            .or(ratio.map(|r| r.width))
            .or(match available.width {
                AvailableSpace::Definite(w) => Some(clamp_non_neg(w)),
                AvailableSpace::MinContent => Some(0.0),
                AvailableSpace::MaxContent => None,
            });
        let layout_hash = scratch_guard
            .as_deref()
            .and_then(|s| s.store.layout_hash(id))
            .or_else(|| self.paragraphs.layout_hash(id));
        let (mw, mh, fb) = self.measurer.measure_paragraph_with_baseline(&active_view, max_width, layout_hash);
        drop(scratch_guard);
        let (safe_w, safe_h, floor) = (clamp_non_neg(mw), clamp_non_neg(mh), ratio.unwrap_or(Size::ZERO));
        (Size { width: known.width.map_or(safe_w.max(floor.width), clamp_non_neg), height: known.height.map_or(safe_h.max(floor.height), clamp_non_neg) }, fb)
    }

    /// Taffy 0.17 drops `aspect_ratio` when sizing a leaf under `SizingMode::ContentSize` (flex
    /// item hypothetical cross size from `flex-basis` / `flex-grow`, DioxusLabs/taffy#804), so an
    /// empty leaf collapses to 0. Transfer the single known axis through the ratio and report the
    /// content box Taffy adds padding + border back onto.
    ///
    /// `known` is a border-box size. Like Taffy's own `InherentSize` path (`compute/leaf.rs`:
    /// ratio applied to the style size, then the `box-sizing` adjustment added), the ratio relates
    /// the `box-sizing` box: border-box transfers first and subtracts padding + border after;
    /// content-box subtracts first and transfers the content size.
    ///
    /// `None` when nothing transfers (no ratio, not exactly one known axis, or a transfer that
    /// overflows `f32`), as opposed to a transferred content size clamped to 0 by padding +
    /// border.
    fn aspect_ratio_content_size(
        &self,
        n: taffy::NodeId,
        known: Size<Option<f32>>,
        parent_width: Option<f32>,
    ) -> Option<Size<f32>> {
        // Aspect-ratio transfer applies only when exactly one axis is known.
        if known.width.is_some() == known.height.is_some() {
            return None;
        }
        let i = ix(n);
        let is_responsive = self.responsive_node_count > 0
            && self
                .style_flags
                .get(i)
                .is_some_and(|f| f.contains(NodeStyleFlags::LAYOUT_RULES));
        if !is_responsive {
            let id = self.id_of(n);
            let has_ratio = self
                .store
                .try_row::<NvLayout>(id)
                .and_then(|l| l.aspect_ratio())
                .is_some_and(|r| r.is_finite() && r > 0.0);
            if !has_ratio {
                return None;
            }
        }
        let style = self.style(n);
        let ratio = style.aspect_ratio()?;
        let finite = |v: f32| if v.is_finite() && v >= 0.0 { v } else { 0.0 };
        let calc = |val, basis| self.resolve_calc_value(val, basis);
        let pb = (style.padding().resolve_or_zero(parent_width, calc)
            + style.border().resolve_or_zero(parent_width, calc))
        .sum_axes();
        let (width, height) = match (style.box_sizing(), known.width, known.height) {
            (BoxSizing::BorderBox, Some(w), None) => {
                let w = finite(w);
                (w - pb.width, w / ratio - pb.height)
            }
            (BoxSizing::BorderBox, None, Some(h)) => {
                let h = finite(h);
                (h * ratio - pb.width, h - pb.height)
            }
            (BoxSizing::ContentBox, Some(w), None) => {
                let cw = (finite(w) - pb.width).max(0.0);
                (cw, cw / ratio)
            }
            (BoxSizing::ContentBox, None, Some(h)) => {
                let ch = (finite(h) - pb.height).max(0.0);
                (ch * ratio, ch)
            }
            _ => return None,
        };
        // An extreme ratio overflows the transfer (`w / 1e-38`): no usable size, not a 0 one.
        // Finite negatives (padding + border above the transferred size) clamp to an empty box.
        (width.is_finite() && height.is_finite()).then(|| Size {
            width: width.max(0.0),
            height: height.max(0.0),
        })
    }
}

type ChildIter<'a> =
    core::iter::Map<core::iter::Copied<core::slice::Iter<'a, NodeId>>, fn(NodeId) -> taffy::NodeId>;

impl TraversePartialTree for LayoutView<'_> {
    type ChildIter<'a>
        = ChildIter<'a>
    where
        Self: 'a;

    #[inline]
    fn child_ids(&self, parent: taffy::NodeId) -> Self::ChildIter<'_> {
        self.box_children(parent)
            .iter()
            .copied()
            .map(tid_from_nv as fn(NodeId) -> taffy::NodeId)
    }

    #[inline]
    fn child_count(&self, parent: taffy::NodeId) -> usize {
        self.box_children(parent).len()
    }

    #[inline]
    fn get_child_id(&self, parent: taffy::NodeId, child_index: usize) -> taffy::NodeId {
        tid_from_nv(self.box_children(parent)[child_index])
    }
}

impl TraverseTree for LayoutView<'_> {}

impl CacheTree for LayoutView<'_> {
    #[inline]
    fn cache_get(&self, n: taffy::NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        let i = ix(n);
        if let Some((gens, cur)) = self.cache_gen.as_ref()
            && gens[i] != *cur
        {
            return None;
        }
        if self.responsive_node_count > 0
            && self.subtree_has_responsive.get(i).copied().unwrap_or(0) != 0
        {
            let h = self.responsive_cache_key(self.id_of(n));
            if self.cached_env_hash.get(i).copied().unwrap_or(0) != h {
                return None;
            }
        }
        self.caches[i].get(input)
    }

    #[inline]
    fn cache_store(&mut self, n: taffy::NodeId, input: &LayoutInput, output: LayoutOutput) {
        let i = ix(n);
        if let Some((gens, cur)) = self.cache_gen.as_mut()
            && gens[i] != *cur
        {
            self.caches[i].clear();
            gens[i] = *cur;
        }
        if self.responsive_node_count > 0
            && self.subtree_has_responsive.get(i).copied().unwrap_or(0) != 0
        {
            let h = self.responsive_cache_key(self.id_of(n));
            if let Some(slot) = self.cached_env_hash.get_mut(i)
                && *slot != h
            {
                self.caches[i].clear();
                *slot = h;
            }
        }
        self.caches[i].store(input, output);
    }

    #[inline]
    fn cache_clear(&mut self, n: taffy::NodeId) {
        let i = ix(n);
        if let Some((gens, _)) = self.cache_gen.as_mut() {
            gens[i] = 0;
        } else {
            self.caches[i].clear();
        }
        if let Some(slot) = self.cached_env_hash.get_mut(i) {
            *slot = 0;
        }
    }
}

impl LayoutPartialTree for LayoutView<'_> {
    type CoreContainerStyle<'a>
        = StyleView<'a>
    where
        Self: 'a;
    type CustomIdent = String;

    #[inline]
    fn get_core_container_style(&self, n: taffy::NodeId) -> Self::CoreContainerStyle<'_> {
        self.style(n)
    }

    #[inline(always)]
    fn resolve_calc_value(&self, val: CalcHandle, basis: f32) -> f32 {
        self.calc_ctx.resolve_handle(self.store, val, basis)
    }

    #[inline]
    fn set_unrounded_layout(&mut self, n: taffy::NodeId, layout: &Layout) {
        if self.dry_run {
            return;
        }
        let i = ix(n);
        let size = self.fitted_overlay_size(n).unwrap_or(layout.size);
        self.boxes[i] = UnroundedBox { x: layout.location.x, y: layout.location.y, w: size.width, h: size.height };
        if let Some(edges) = self.box_edges.as_deref_mut() {
            let ov = layout.scrollable_overflow_rect.rect();
            edges[i] = ResolvedBoxEdges {
                margin: rect_edges(layout.margin),
                border: rect_edges(layout.border),
                padding: rect_edges(layout.padding),
                content_w: (ov.right - ov.left).max(0.0),
                content_h: (ov.bottom - ov.top).max(0.0),
            };
        }
    }

    fn compute_child_layout(&mut self, n: taffy::NodeId, inputs: LayoutInput) -> LayoutOutput {
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            self.clear_hoisted_children(n);
            return compute_hidden_layout(self, n);
        }
        if self.is_hoisted_overlay(n) { self.compute_overlay(n, inputs) } else { self.compute_child(n, inputs) }
    }
}

impl LayoutContainingBlock for LayoutView<'_> {
    type OofItemStyle<'a>
        = StyleView<'a>
    where
        Self: 'a;

    #[inline]
    fn get_oof_item_style(&self, n: taffy::NodeId) -> Self::OofItemStyle<'_> {
        self.style(n)
    }

    #[inline]
    fn clear_hoisted_children(&mut self, n: taffy::NodeId) {
        if let Some(hoisted) = self.hoisted.as_deref_mut() {
            hoisted.clear(ix(n));
        }
    }

    #[inline]
    fn add_hoisted_children(&mut self, n: taffy::NodeId, hoisted: &[taffy::NodeId]) {
        if hoisted.is_empty() {
            return;
        }
        if let Some(lists) = self.hoisted.as_deref_mut() {
            let store = self.store;
            lists.extend(ix(n), hoisted.iter().filter_map(|&c| store.id_at(ix(c))));
        }
    }
}

impl LayoutFlexboxContainer for LayoutView<'_> {
    type FlexboxContainerStyle<'a> = StyleView<'a> where Self: 'a;
    type FlexboxItemStyle<'a> = StyleView<'a> where Self: 'a;
    #[inline] fn get_flexbox_container_style(&self, n: taffy::NodeId) -> Self::FlexboxContainerStyle<'_> { self.style(n) }
    #[inline] fn get_flexbox_child_style(&self, n: taffy::NodeId) -> Self::FlexboxItemStyle<'_> { self.style(n) }
}

impl LayoutGridContainer for LayoutView<'_> {
    type GridContainerStyle<'a> = StyleView<'a> where Self: 'a;
    type GridItemStyle<'a> = StyleView<'a> where Self: 'a;
    #[inline] fn get_grid_container_style(&self, n: taffy::NodeId) -> Self::GridContainerStyle<'_> { self.style(n) }
    #[inline] fn get_grid_child_style(&self, n: taffy::NodeId) -> Self::GridItemStyle<'_> { self.style(n) }
}

/// The content-box part of `known`, which Taffy hands over as border-box sizes. On a known axis
/// `available` is that size without padding and border (`compute_leaf_layout`).
fn known_content_size(known: Size<Option<f32>>, available: Size<AvailableSpace>) -> Size<Option<f32>> {
    let axis = |known: Option<f32>, available: AvailableSpace| match (known, available) {
        (Some(_), AvailableSpace::Definite(content)) => Some(content.max(0.0)),
        _ => known,
    };
    Size {
        width: axis(known.width, available.width),
        height: axis(known.height, available.height),
    }
}
