//! Taffy tree adapter (`LayoutView`) over disjoint borrows of `NodeStore` and `TaffyStoreLayout`.

use std::cell::RefCell;

use nve_engine::InteractionTracker;
use nve_store::{NodeId, NodeStore};
use nve_tables::media::MediaEnv;
use nve_tables::tables::Responsive;

use taffy::geometry::{Line, Size};
use taffy::style::{AvailableSpace, BoxSizing};
use taffy::tree::{Cache, Layout, LayoutInput, LayoutOutput, RequestedAxis, RunMode, SizingMode};
use taffy::util::ResolveOrZero;
use taffy::{
    CacheTree, CoreStyle, LayoutContainingBlock, LayoutFlexboxContainer, LayoutGridContainer,
    LayoutPartialTree, TraversePartialTree, TraverseTree, compute_hidden_layout,
};

use crate::scene::{EffectiveBox, NoResponsivePatches, StyleCascade};
use crate::{
    ParagraphStore, ResolvedBoxEdges, ResolvedTextStyle, SizeConstraints, SurfaceMeasure,
    TextMeasurer, TopLayerIndex,
};

use super::UnroundedBox;
use super::contents::BoxChildren;
use super::node_lists::NodeLists;
use super::container_scope::{ActiveContainer, ContainerRecord, GenSlots};
use super::responsive::{RespMemo, RespMemoSlot};
use super::responsive_sync::NodeStyleFlags;
use super::responsive_text::{MeasureParagraphs, ResponsiveTextEnv};
use super::style_view::StyleView;

pub(super) struct LayoutView<'s> {
    pub(super) store: &'s NodeStore,
    pub(super) root_index: u32,
    pub(super) root_fills_viewport: bool,
    pub(super) dry_run: bool,
    pub(super) viewport: (f32, f32),
    pub(super) media_env: MediaEnv,
    /// [`super::responsive::MediaBreakpoints::signature`] of `media_env` (`0` without responsive nodes).
    pub(super) media_signature: u64,
    pub(super) responsive_node_count: u32,
    pub(super) container_node_count: u32,
    pub(super) resolved_rtl: &'s [bool],
    pub(super) resolved_text: &'s [ResolvedTextStyle],
    pub(super) subtree_has_responsive: &'s [bool],
    pub(super) has_responsive_typo: &'s [bool],
    /// Per node: [`NodeStyleFlags`] (out-of-flow candidacy for `@container` scope lookup).
    pub(super) style_flags: &'s [NodeStyleFlags],
    pub(super) paragraphs: &'s ParagraphStore,
    pub(super) caches: &'s mut [Cache],
    pub(super) cached_env_hash: &'s mut [u64],
    pub(super) container_records: &'s mut GenSlots<ContainerRecord>,
    /// The innermost container whose children are being laid out (saved/restored on the call
    /// stack as containers are entered).
    pub(super) active_container: ActiveContainer,
    pub(super) measure_paragraphs: RefCell<&'s mut MeasureParagraphs>,
    /// Dense memo slot per node (`u32::MAX` = none) into `resp_memo`.
    pub(super) resp_memo_slot: &'s [RespMemoSlot],
    /// Per responsive node: `(env key, resolved overlay)` of this pass (Taffy reads a node's
    /// style many times per pass; resolving the overlay once per env keeps that O(1)).
    pub(super) resp_memo: RefCell<&'s mut [RespMemo]>,
    pub(super) cache_gen: Option<(&'s mut [u64], u64)>,
    pub(super) boxes: &'s mut [UnroundedBox],
    pub(super) box_edges: Option<&'s mut [ResolvedBoxEdges]>,
    pub(super) hoisted: Option<&'s mut NodeLists>,
    pub(super) box_children: &'s BoxChildren,
    pub(super) top_layer: &'s TopLayerIndex,
    /// Live pseudo-state for the cascade's `StateRules` tier (`None` in dry runs).
    pub(super) interaction: Option<&'s InteractionTracker>,
    pub(super) measurer: &'s dyn TextMeasurer,
}

#[inline(always)]
pub(super) fn ix(n: taffy::NodeId) -> usize {
    u64::from(n) as usize
}

#[inline(always)]
fn tid_from_nve(id: NodeId) -> taffy::NodeId {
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
        let responsive = if self.responsive_node_count > 0 && self.store.has::<Responsive>(id) {
            self.resolved_responsive(id)
        } else {
            None
        };
        let is_root = i as u32 == self.root_index;
        // The shared cascade: this pass's memoized `@media` / `@container` resolution as the
        // base, then the state tier.
        let layout = match &responsive {
            Some(r) => Some(self.store.row_from_words::<nve_tables::tables::Layout>(&r.layout_words)),
            None => self.store.try_row::<nve_tables::tables::Layout>(id),
        };
        let show_on_hidden = responsive.as_ref().is_some_and(|r| r.show_on_hidden);
        let base = EffectiveBox::from_layout(self.store, id, layout, show_on_hidden);
        let effective = StyleCascade {
            responsive: &NoResponsivePatches,
            interaction: self.interaction,
            inert: None,
        }
        .apply_state(self.store, id, base);
        StyleView {
            store: self.store,
            id,
            is_root,
            hoisted: !is_root && self.top_layer.is_hoisted(id),
            root_fills_viewport: self.root_fills_viewport,
            viewport: self.viewport,
            rtl: self.resolved_rtl[i],
            responsive,
            effective,
        }
    }

    #[inline]
    fn bump_dry_cache_gen(&mut self) {
        if let Some((gens, cur)) = self.cache_gen.as_mut() {
            *cur = cur.wrapping_add(1);
            if *cur == 0 {
                gens.fill(0);
                *cur = 1;
            }
        }
    }

    /// Pure dry-run measurement pass over `root` using `RunMode::PerformLayout` (so CSS flex/grid
    /// baselines are computed) while leaving committed boxes, rects, caches, and hoisted lists
    /// untouched. Re-measures at the clamped width/height whenever `0 < min < max` or an explicit
    /// root size exceeds `max` so wrapped height and baselines reflect the clamped axis.
    pub(super) fn measure_root_dry_run(
        &mut self,
        root: NodeId,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> SurfaceMeasure {
        let min_w = constraints.min_w;
        let min_h = constraints.min_h;
        let max_w = constraints.max_w.is_finite().then_some(constraints.max_w);
        let max_h = constraints.max_h.is_finite().then_some(constraints.max_h);

        let (known_dimensions, available_space, parent_size) = if ideal {
            (
                Size::NONE,
                Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::MaxContent,
                },
                Size::NONE,
            )
        } else {
            let axis = |min_v: f32, max_v: Option<f32>| match max_v {
                Some(m) if (m - min_v).abs() <= f32::EPSILON => {
                    (Some(m), AvailableSpace::Definite(m), Some(m))
                }
                Some(m) => (None, AvailableSpace::Definite(m), Some(m)),
                None => (None, AvailableSpace::MaxContent, None),
            };
            let (kw, aw, pw) = axis(min_w, max_w);
            let (kh, ah, ph) = axis(min_h, max_h);
            (
                Size {
                    width: kw,
                    height: kh,
                },
                Size {
                    width: aw,
                    height: ah,
                },
                Size {
                    width: pw,
                    height: ph,
                },
            )
        };

        let make_input = |kd: Size<Option<f32>>,
                          avail: Size<AvailableSpace>,
                          ps: Size<Option<f32>>| LayoutInput {
            run_mode: RunMode::PerformLayout,
            sizing_mode: SizingMode::InherentSize,
            axis: RequestedAxis::Both,
            known_dimensions: kd,
            known_dimensions_are_definite: Size {
                width: kd.width.is_some(),
                height: kd.height.is_some(),
            },
            parent_size: ps,
            available_space: avail,
            vertical_margins_are_collapsible: Line::FALSE,
        };
        let finite_non_neg = |v: f32| if v.is_finite() && v >= 0.0 { v } else { 0.0 };
        let clamp = |v: f32, min_v: f32, max_v: Option<f32>| {
            let f = finite_non_neg(v);
            if ideal {
                f
            } else {
                max_v.map_or(f, |m| f.min(m)).max(min_v)
            }
        };

        let mut out = self.compute_child_layout(
            tid_from_nve(root),
            make_input(known_dimensions, available_space, parent_size),
        );
        if !ideal {
            let raw_w = finite_non_neg(out.size.width);
            let clamped_w = clamp(raw_w, min_w, max_w);
            let need_w =
                known_dimensions.width.is_none() && (clamped_w - raw_w).abs() > f32::EPSILON;
            let (cur_kw, cur_aw, cur_pw) = if need_w {
                self.bump_dry_cache_gen();
                let kd = Size {
                    width: Some(clamped_w),
                    height: known_dimensions.height,
                };
                let avail = Size {
                    width: AvailableSpace::Definite(clamped_w),
                    height: available_space.height,
                };
                let ps = Size {
                    width: Some(clamped_w),
                    height: parent_size.height,
                };
                out = self.compute_child_layout(tid_from_nve(root), make_input(kd, avail, ps));
                (
                    Some(clamped_w),
                    AvailableSpace::Definite(clamped_w),
                    Some(clamped_w),
                )
            } else {
                (
                    known_dimensions.width,
                    available_space.width,
                    parent_size.width,
                )
            };
            let raw_h = finite_non_neg(out.size.height);
            let clamped_h = clamp(raw_h, min_h, max_h);
            let need_h =
                known_dimensions.height.is_none() && (clamped_h - raw_h).abs() > f32::EPSILON;
            if need_h {
                self.bump_dry_cache_gen();
                let kd = Size {
                    width: cur_kw,
                    height: Some(clamped_h),
                };
                let avail = Size {
                    width: cur_aw,
                    height: AvailableSpace::Definite(clamped_h),
                };
                let ps = Size {
                    width: cur_pw,
                    height: Some(clamped_h),
                };
                out = self.compute_child_layout(tid_from_nve(root), make_input(kd, avail, ps));
            }
        }

        SurfaceMeasure {
            width: clamp(out.size.width, min_w, max_w),
            height: clamp(out.size.height, min_h, max_h),
            first_baseline: out
                .baselines
                .first
                .filter(|v| v.is_finite())
                .unwrap_or(f32::NAN),
            last_baseline: out
                .baselines
                .last
                .filter(|v| v.is_finite())
                .unwrap_or(f32::NAN),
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

    pub(super) fn measure(
        &self,
        n: taffy::NodeId,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
        parent_width: Option<f32>,
    ) -> Size<f32> {
        let id = self.id_of(n);
        let Some(para_view) = self.paragraphs.paragraph_view(self.store, id) else {
            return self
                .aspect_ratio_content_size(n, known, parent_width)
                .unwrap_or(Size::ZERO);
        };
        if para_view.text.len == 0 || para_view.run_count == 0 {
            // An empty paragraph sizes like any other empty leaf (e.g. an `aspect-ratio` box).
            return self
                .aspect_ratio_content_size(n, known, parent_width)
                .unwrap_or(Size::ZERO);
        }
        // `aspect-ratio` is a floor for text too (Taffy drops it here, see below): the ratio's
        // transferred size wins until wrapped text needs more. A width transferred from a known
        // height also bounds the line length, so text wraps inside the ratio box.
        let ratio = self.aspect_ratio_content_size(n, known, parent_width);
        let max_width = known
            .width
            // Without a known width a transfer comes from the known height; it bounds the lines
            // even when padding leaves it 0 wide.
            .or(ratio.map(|r| r.width))
            .or(match available.width {
                AvailableSpace::Definite(w) => Some(w),
                AvailableSpace::MinContent => Some(0.0),
                AvailableSpace::MaxContent => None,
            });
        let idx = ix(n);
        let (mw, mh) = if self.responsive_node_count > 0
            && self.has_responsive_typo.get(idx).copied().unwrap_or(false)
        {
            // Compile the paragraph under the live env into scratch: the committed runs carry
            // the env of the last committed pass, which this (possibly speculative) pass may not.
            let mut scratch = self.measure_paragraphs.borrow_mut();
            // The chain hash covers every enclosing container, so it keys ancestors' envs too.
            if scratch.needs_compile(id, self.responsive_cache_key(id)) {
                let parent = self.store.parent(id);
                let lookup = |nid: NodeId| self.env_seen_by(nid);
                scratch.store.recompile_paragraph(
                    self.store,
                    id,
                    parent
                        .and_then(|p| self.resolved_text.get(p.index()).copied())
                        .unwrap_or_default(),
                    parent.is_some_and(|p| {
                        self.resolved_rtl.get(p.index()).copied().unwrap_or(false)
                    }),
                    None,
                    Some(ResponsiveTextEnv {
                        media: &self.media_env,
                        container_env_of: &lookup,
                    }),
                );
            }
            match scratch.store.paragraph_view(self.store, id) {
                Some(view) => self.measurer.measure_paragraph(&view, max_width),
                None => self.measurer.measure_paragraph(&para_view, max_width),
            }
        } else {
            self.measurer.measure_paragraph(&para_view, max_width)
        };
        let safe_w = if mw.is_finite() && mw >= 0.0 { mw } else { 0.0 };
        let safe_h = if mh.is_finite() && mh >= 0.0 { mh } else { 0.0 };
        let floor = ratio.unwrap_or(Size::ZERO);
        Size {
            width: known.width.unwrap_or(safe_w.max(floor.width)),
            height: known.height.unwrap_or(safe_h.max(floor.height)),
        }
    }

    /// Taffy 0.16 drops `aspect_ratio` when sizing a leaf under `SizingMode::ContentSize` (flex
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
        let style = self.style(n);
        let ratio = style.aspect_ratio()?;
        let finite = |v: f32| if v.is_finite() && v >= 0.0 { v } else { 0.0 };
        let no_calc = |_, _| 0.0;
        let pb = (style.padding().resolve_or_zero(parent_width, no_calc)
            + style.border().resolve_or_zero(parent_width, no_calc))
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
            .map(tid_from_nve as fn(NodeId) -> taffy::NodeId)
    }

    #[inline]
    fn child_count(&self, parent: taffy::NodeId) -> usize {
        self.box_children(parent).len()
    }

    #[inline]
    fn get_child_id(&self, parent: taffy::NodeId, child_index: usize) -> taffy::NodeId {
        tid_from_nve(self.box_children(parent)[child_index])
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
            && self.subtree_has_responsive.get(i).copied().unwrap_or(false)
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
            && self.subtree_has_responsive.get(i).copied().unwrap_or(false)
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

    #[inline]
    fn set_unrounded_layout(&mut self, n: taffy::NodeId, layout: &Layout) {
        if self.dry_run {
            return;
        }
        let i = ix(n);
        self.boxes[i] = UnroundedBox {
            x: layout.location.x,
            y: layout.location.y,
            w: layout.size.width,
            h: layout.size.height,
        };
        if let Some(edges) = self.box_edges.as_deref_mut() {
            let ov = layout.scrollable_overflow_rect.rect();
            edges[i] = ResolvedBoxEdges {
                margin: [
                    layout.margin.top,
                    layout.margin.right,
                    layout.margin.bottom,
                    layout.margin.left,
                ],
                border: [
                    layout.border.top,
                    layout.border.right,
                    layout.border.bottom,
                    layout.border.left,
                ],
                padding: [
                    layout.padding.top,
                    layout.padding.right,
                    layout.padding.bottom,
                    layout.padding.left,
                ],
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
        if self.container_node_count > 0 && self.is_out_of_flow_candidate(self.id_of(n)) {
            return self.compute_out_of_flow_child(n, inputs);
        }
        self.compute_child_layout_inner(n, inputs)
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
    type FlexboxContainerStyle<'a>
        = StyleView<'a>
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = StyleView<'a>
    where
        Self: 'a;

    #[inline]
    fn get_flexbox_container_style(&self, n: taffy::NodeId) -> Self::FlexboxContainerStyle<'_> {
        self.style(n)
    }

    #[inline]
    fn get_flexbox_child_style(&self, n: taffy::NodeId) -> Self::FlexboxItemStyle<'_> {
        self.style(n)
    }
}

impl LayoutGridContainer for LayoutView<'_> {
    type GridContainerStyle<'a>
        = StyleView<'a>
    where
        Self: 'a;
    type GridItemStyle<'a>
        = StyleView<'a>
    where
        Self: 'a;

    #[inline]
    fn get_grid_container_style(&self, n: taffy::NodeId) -> Self::GridContainerStyle<'_> {
        self.style(n)
    }

    #[inline]
    fn get_grid_child_style(&self, n: taffy::NodeId) -> Self::GridItemStyle<'_> {
        self.style(n)
    }
}
