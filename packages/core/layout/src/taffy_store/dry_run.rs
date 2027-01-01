//! Isolated dry-run scratch (`DryRunScratch`) for [`super::TaffyStoreLayout::measure_root`].
//!
//! Keeps dry-run Taffy caches, root-level result memoization, and fallback inheritance buffers
//! completely disjoint from committed layout state so `measure_root` never mutates committed
//! caches, boxes, rects, hoisted lists, `inherit_dirty`, or `layout_dirty`.

use std::cell::RefCell;
use std::sync::Arc;

use nativeview_engine::ext::slot_registry::SlotRegistry;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::media::MediaEnv;
use nativeview_tables::tables::{Direction as NvDirection, Responsive};
use taffy::LayoutPartialTree;
use taffy::geometry::{Line, Size};
use taffy::style::AvailableSpace;
use taffy::tree::{LayoutInput, RequestedAxis, RunMode, SizingMode};

use crate::{
    LeafMeasureHook, ParagraphStore, ResolvedTextStyle, SizeConstraints, SurfaceMeasure,
    TextMeasurer, TopLayerIndex, resolve_inherited_text,
};

use super::calc::{CalcContext, CalcScratch};
use super::container::scope::{ActiveContainer, ContainerRecord, GenSlots};
use super::contents::BoxChildren;
use super::flex1d::FlexScratch;
use super::subgrid::SubgridScratch;
use super::view::{LayoutView, tid_from_nv};
use super::responsive::{MediaBreakpoints, RespMemo, RespMemoSlot, SyncOnlyMut};
use super::responsive::sync::{NodeStyleFlags, SUBTREE_CQ_UNIT, SUBTREE_RESPONSIVE, SUBTREE_VP_UNIT};
use super::responsive::text::{
    MeasureParagraphs, node_has_own_responsive_typo, paragraph_has_inline_responsive_typo,
};

const DRY_ROOT_CACHE_SLOTS: usize = 16;

/// Borrowed resolved-inheritance state a dry run lays out against: the committed engine's when
/// it is current, else the dry run's own.
#[derive(Clone, Copy)]
pub(super) struct InheritView<'a> {
    pub(super) resolved_rtl: &'a [bool],
    pub(super) resolved_text: &'a [ResolvedTextStyle],
    pub(super) paragraphs: &'a ParagraphStore,
    pub(super) box_children: &'a BoxChildren,
    pub(super) top_layer: &'a TopLayerIndex,
    pub(super) responsive_node_count: u32,
    pub(super) container_node_count: u32,
    pub(super) media_signature: u64,
    pub(super) subtree_has_responsive: &'a [u8],
    pub(super) has_responsive_typo: &'a [bool],
    pub(super) style_flags: &'a [NodeStyleFlags],
    pub(super) resp_memo_slot: &'a [RespMemoSlot],
    pub(super) resp_memo_len: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DryMeasureKey {
    root: NodeId,
    ideal: bool,
    min_w: u32,
    min_h: u32,
    max_w: u32,
    max_h: u32,
    media_hash: u64,
}

impl DryMeasureKey {
    #[inline]
    fn new(root: NodeId, c: SizeConstraints, ideal: bool, media_hash: u64) -> Self {
        Self {
            root,
            ideal,
            min_w: if ideal { 0 } else { c.min_w.to_bits() },
            min_h: if ideal { 0 } else { c.min_h.to_bits() },
            max_w: if ideal { 0 } else { c.max_w.to_bits() },
            max_h: if ideal { 0 } else { c.max_h.to_bits() },
            media_hash,
        }
    }
}

#[derive(Default)]
pub(super) struct DryRunScratch {
    caches: Vec<super::view::CacheSlot>,
    cache_gen: Vec<u64>,
    pass_gen: u64,
    store_rev: Option<(u64, u64)>,
    root_results: [Option<(DryMeasureKey, SurfaceMeasure)>; DRY_ROOT_CACHE_SLOTS],
    root_next_slot: usize,
    resolved_rtl: Vec<bool>,
    resolved_text: Vec<ResolvedTextStyle>,
    paragraphs: ParagraphStore,
    box_children: BoxChildren,
    top_layer: TopLayerIndex,
    inherit_stack: Vec<(NodeId, bool, ResolvedTextStyle)>,
    cached_env_hash: Vec<u64>,
    container_records: GenSlots<ContainerRecord>,
    media_breakpoints: MediaBreakpoints,
    subtree_has_responsive: Vec<u8>,
    has_responsive_typo: Vec<bool>,
    style_flags: Vec<NodeStyleFlags>,
    resp_order: Vec<NodeId>,
    responsive_node_count: u32,
    container_node_count: u32,
    measure_paragraphs: MeasureParagraphs,
    resp_memo_slot: Vec<RespMemoSlot>,
    resp_memo: SyncOnlyMut<Vec<RefCell<RespMemo>>>,
    resp_memo_len: usize,
    resp_pass_gen: u64,
    flex_scratch: FlexScratch,
    subgrid_scratch: SubgridScratch,
    calc_scratch: SyncOnlyMut<RefCell<CalcScratch>>,
}

impl DryRunScratch {
    pub(super) fn invalidate(&mut self) {
        self.root_results = [None; DRY_ROOT_CACHE_SLOTS];
        self.root_next_slot = 0;
    }

    pub(super) fn reset(&mut self) {
        self.invalidate();
        self.caches.clear();
        self.cache_gen.clear();
        self.pass_gen = 0;
        self.store_rev = None;
        self.resolved_rtl.clear();
        self.resolved_text.clear();
        self.paragraphs.reset();
        self.box_children.reset();
        self.top_layer.clear();
        self.inherit_stack.clear();
        self.cached_env_hash.clear();
        self.container_records.release();
        self.subtree_has_responsive.clear();
        self.has_responsive_typo.clear();
        self.style_flags.clear();
        self.resp_order.clear();
        self.responsive_node_count = 0;
        self.container_node_count = 0;
        self.measure_paragraphs.reset();
        self.resp_memo_slot.clear();
        self.resp_memo.get_mut().clear();
        self.resp_memo_len = 0;
        self.resp_pass_gen = 0;
        self.flex_scratch.reset();
        self.subgrid_scratch.reset();
        self.calc_scratch.get_mut().get_mut().reset();
    }

    #[inline]
    fn next_pass_gen(&mut self) -> u64 {
        self.pass_gen = self.pass_gen.wrapping_add(1);
        if self.pass_gen == 0 {
            self.cache_gen.fill(0);
            self.pass_gen = 1;
        }
        self.pass_gen
    }

    fn ensure_caches(&mut self, cap: usize) {
        if self.caches.len() < cap {
            self.caches.resize_with(cap, super::view::CacheSlot::new);
            self.cache_gen.resize(cap, 0);
        }
    }

    fn populate_inheritance(&mut self, store: &NodeStore, root: NodeId, media_env: &MediaEnv) {
        let cap = store.capacity();
        if self.resolved_rtl.len() < cap {
            self.resolved_rtl.resize(cap, false);
            self.resolved_text.resize(cap, ResolvedTextStyle::default());
            self.style_flags.resize(cap, NodeStyleFlags::empty());
        }
        self.style_flags[..cap].fill(NodeStyleFlags::empty());
        self.paragraphs.reset();
        self.box_children.ensure_len(cap);
        self.top_layer.invalidate();
        // Dry runs resolve `@media` (no committed `@container` env, no pseudo-state).
        let env = crate::DisplayEnv {
            media: Some(media_env),
            ..Default::default()
        };
        let _ = self.top_layer.refresh(store, root, &env);
        self.responsive_node_count = 0;
        self.container_node_count = 0;
        self.resp_order.clear();
        self.inherit_stack.clear();
        self.inherit_stack
            .push((root, false, ResolvedTextStyle::default()));
        while let Some((id, parent_rtl, parent_text)) = self.inherit_stack.pop() {
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            let flags = NodeStyleFlags::of(store, id);
            self.style_flags[idx] = flags;
            self.responsive_node_count += u32::from(
                flags.contains(NodeStyleFlags::RESPONSIVE)
                    || flags.contains(NodeStyleFlags::LAYOUT_RULES)
                    || flags.contains(NodeStyleFlags::HAS_CQ_UNIT)
                    || flags.contains(NodeStyleFlags::HAS_VP_UNIT),
            );
            self.container_node_count += u32::from(flags.contains(NodeStyleFlags::CONTAINER));
            self.resp_order.push(id);
            let rtl = match env.own_direction(store, id) {
                NvDirection::Inherit => parent_rtl,
                NvDirection::Ltr => false,
                NvDirection::Rtl => true,
            };
            let text = resolve_inherited_text(store, id, parent_text);
            self.resolved_rtl[idx] = rtl;
            self.resolved_text[idx] = text;
            if store.is_inline_context_root(id) {
                if paragraph_has_inline_responsive_typo(store, id) && !store.has::<Responsive>(id) {
                    self.responsive_node_count += 1;
                }
                let _ = self.paragraphs.sync_inherited_paragraph(
                    store,
                    id,
                    parent_text,
                    parent_rtl,
                    None,
                    None,
                );
                self.box_children.release(idx);
                continue;
            }
            if id != root && env.is_display_contents(store, id) {
                self.box_children.release(idx);
            } else {
                // Hoisted top-layer roots never join a dry-run box list, so floating
                // dialogs/popovers never inflate intrinsic surface sizing.
                self.box_children
                    .rebuild(store, &self.top_layer, id, &[], &env);
            }
            for &child in store.children(id).iter().rev() {
                self.inherit_stack.push((child, rtl, text));
            }
        }
        self.resp_memo_len = 0;
        if self.responsive_node_count > 0 {
            if self.subtree_has_responsive.len() < cap {
                self.subtree_has_responsive.resize(cap, 0);
                self.has_responsive_typo.resize(cap, false);
            }
            if self.resp_memo_slot.len() < cap {
                self.resp_memo_slot.resize(cap, RespMemoSlot::NONE);
            }
            self.resp_memo_slot[..cap].fill(RespMemoSlot::NONE);
            self.subtree_has_responsive[..cap].fill(0);
            self.has_responsive_typo[..cap].fill(false);
            for &id in &self.resp_order {
                let idx = id.index();
                if self.style_flags[idx].contains(NodeStyleFlags::LAYOUT_RULES) {
                    let slot = self.resp_memo_len;
                    self.resp_memo_len += 1;
                    self.resp_memo_slot[idx] = RespMemoSlot::new(slot);
                }
                let parent_typo = store.parent(id).is_some_and(|p| {
                    self.has_responsive_typo
                        .get(p.index())
                        .copied()
                        .unwrap_or(false)
                });
                let own_typo = if store.is_inline_context_root(id) {
                    paragraph_has_inline_responsive_typo(store, id)
                } else {
                    node_has_own_responsive_typo(store, id)
                };
                if parent_typo || own_typo {
                    self.has_responsive_typo[idx] = true;
                }
            }
            for &id in self.resp_order.iter().rev() {
                let idx = id.index();
                let mut bits = if store.has::<Responsive>(id) || self.has_responsive_typo[idx] {
                    SUBTREE_RESPONSIVE
                } else {
                    0
                };
                if self.style_flags[idx].contains(NodeStyleFlags::HAS_CQ_UNIT) {
                    bits |= SUBTREE_RESPONSIVE | SUBTREE_CQ_UNIT;
                }
                if self.style_flags[idx].contains(NodeStyleFlags::HAS_VP_UNIT) {
                    bits |= SUBTREE_RESPONSIVE | SUBTREE_VP_UNIT;
                }
                if !store.is_inline_context_root(id) {
                    for &c in store.children(id) {
                        bits |= self
                            .subtree_has_responsive
                            .get(c.index())
                            .copied()
                            .unwrap_or(0);
                        if bits == (SUBTREE_RESPONSIVE | SUBTREE_CQ_UNIT | SUBTREE_VP_UNIT) {
                            break;
                        }
                    }
                }
                self.subtree_has_responsive[idx] = bits;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn measure_root(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        constraints: SizeConstraints,
        ideal: bool,
        media_env: MediaEnv,
        committed_inherit: Option<InheritView<'_>>,
        measurer: &dyn TextMeasurer,
        measure_hooks: &SlotRegistry<Arc<dyn LeafMeasureHook>>,
        #[cfg(test)] force_taffy_flexbox: bool,
        #[cfg(test)] flex1d_hits: &mut u64,
    ) -> SurfaceMeasure {
        let empty = SurfaceMeasure {
            width: 0.0,
            height: 0.0,
            first_baseline: f32::NAN,
            last_baseline: f32::NAN,
        };
        if !store.is_live(root) || !constraints.is_finite_valid() {
            return empty;
        }
        let rev = (store.instance_id(), store.frame());
        if self.store_rev != Some(rev) {
            self.invalidate();
            self.store_rev = Some(rev);
            // Once per store revision and before any signature reads it: rules only change with
            // the store.
            self.media_breakpoints.rebuild(store);
        }
        let signature = match committed_inherit {
            Some(c) => c.media_signature,
            None => self.media_breakpoints.signature(&media_env),
        };
        let key_with = |subtree_bits: u8| {
            let mut hash = signature;
            if (subtree_bits & (SUBTREE_CQ_UNIT | SUBTREE_VP_UNIT)) != 0 {
                let vw = u64::from(media_env.width_pt.to_bits());
                let vh = u64::from(media_env.height_pt.to_bits());
                hash = super::responsive::mix64(hash, vw | (vh << 32));
                if (subtree_bits & SUBTREE_VP_UNIT) != 0 {
                    let dvh = u64::from(media_env.resolved_dvh_px().to_bits());
                    let svh = u64::from(media_env.resolved_svh_px().to_bits());
                    let lvh = u64::from(media_env.resolved_lvh_px().to_bits());
                    let kb = u64::from(media_env.kb_bottom_px.to_bits());
                    let st = u64::from(media_env.safe_top_px.to_bits());
                    let sr = u64::from(media_env.safe_right_px.to_bits());
                    let sb = u64::from(media_env.safe_bottom_px.to_bits());
                    let sl = u64::from(media_env.safe_left_px.to_bits());
                    hash = super::responsive::mix64(hash, dvh | (svh << 32));
                    hash = super::responsive::mix64(hash, lvh | (kb << 32));
                    hash = super::responsive::mix64(hash, st | (sr << 32));
                    hash = super::responsive::mix64(hash, sb | (sl << 32));
                }
            }
            DryMeasureKey::new(root, constraints, ideal, hash)
        };
        let pre_bits = committed_inherit.map_or_else(
            || self.subtree_has_responsive.get(root.index()).copied().unwrap_or(0),
            |c| c.subtree_has_responsive.get(root.index()).copied().unwrap_or(0),
        );
        let pre_key = key_with(pre_bits);
        if let Some((_, hit)) = self.root_results.iter().flatten().find(|(k, _)| *k == pre_key) {
            return *hit;
        }

        let cap = store.capacity();
        self.ensure_caches(cap);
        if committed_inherit.is_none() {
            self.populate_inheritance(store, root, &media_env);
        }
        let pass_gen = self.next_pass_gen();
        let inherit = committed_inherit.unwrap_or(InheritView {
            resolved_rtl: &self.resolved_rtl,
            resolved_text: &self.resolved_text,
            paragraphs: &self.paragraphs,
            box_children: &self.box_children,
            top_layer: &self.top_layer,
            responsive_node_count: self.responsive_node_count,
            container_node_count: self.container_node_count,
            media_signature: signature,
            subtree_has_responsive: &self.subtree_has_responsive,
            has_responsive_typo: &self.has_responsive_typo,
            style_flags: &self.style_flags,
            resp_memo_slot: &self.resp_memo_slot,
            resp_memo_len: self.resp_memo_len,
        });
        if inherit.responsive_node_count > 0 && self.cached_env_hash.len() < cap {
            self.cached_env_hash.resize(cap, 0);
        }
        if inherit.container_node_count > 0 {
            self.container_records.ensure_len(cap);
        }
        if inherit.responsive_node_count > 0 {
            self.measure_paragraphs.begin_pass(cap);
        }
        let memo_len = inherit.resp_memo_len;
        let resp_memo = self.resp_memo.get_mut();
        if resp_memo.len() < memo_len {
            resp_memo.resize_with(memo_len, || RefCell::new((0, None)));
        }
        self.resp_pass_gen = self.resp_pass_gen.wrapping_add(1);
        if self.resp_pass_gen == 0 {
            for entry in &mut resp_memo[..memo_len] {
                entry.get_mut().0 = 0;
            }
            self.resp_pass_gen = 1;
        }
        self.flex_scratch.clear();
        self.subgrid_scratch.clear();
        let calc_scratch = self.calc_scratch.get_mut();
        calc_scratch.get_mut().clear();
        let calc_ctx = CalcContext::new(
            (media_env.width_pt, media_env.height_pt),
            &media_env,
            calc_scratch,
        );
        let mut view = LayoutView {
            store,
            root_index: root.index() as u32,
            root_fills_viewport: false,
            dry_run: true,
            viewport: (media_env.width_pt, media_env.height_pt),
            media_env,
            media_signature: inherit.media_signature,
            responsive_node_count: inherit.responsive_node_count,
            container_node_count: inherit.container_node_count,
            has_anchor_fallbacks: false,
            resolved_rtl: inherit.resolved_rtl,
            resolved_text: inherit.resolved_text,
            subtree_has_responsive: inherit.subtree_has_responsive,
            has_responsive_typo: inherit.has_responsive_typo,
            style_flags: inherit.style_flags,
            paragraphs: inherit.paragraphs,
            caches: &mut self.caches,
            cached_env_hash: &mut self.cached_env_hash,
            container_records: &mut self.container_records,
            anchor_fallbacks: None,
            boundary_records: None,
            overlay_fits: None,
            sized_overlay: None,
            parent_cross_indefinite: taffy::geometry::Size { width: false, height: false },
            flex_item_ctx: (
                taffy::geometry::Size {
                    width: constraints.max_w.is_finite().then_some(constraints.max_w),
                    height: constraints.max_h.is_finite().then_some(constraints.max_h),
                },
                0,
            ),
            container_basis: taffy::geometry::Size::NONE,
            active_container: ActiveContainer::ROOT,
            measure_paragraphs: RefCell::new(&mut self.measure_paragraphs),
            resp_memo_slot: inherit.resp_memo_slot,
            resp_memo: &resp_memo[..memo_len],
            resp_pass_gen: self.resp_pass_gen,
            cache_gen: Some((&mut self.cache_gen, pass_gen)),
            boxes: &mut [],
            placeholder_meta: None,
            placeholder_scratch: None,
            box_edges: None,
            hoisted: None,
            box_children: inherit.box_children,
            top_layer: inherit.top_layer,
            interaction: None,
            measurer,
            measure_hooks,
            flex_scratch: &mut self.flex_scratch,
            subgrid_scratch: &mut self.subgrid_scratch,
            calc_ctx: &calc_ctx,
            #[cfg(test)]
            force_taffy_flexbox,
            #[cfg(test)]
            flex1d_hits,
        };
        let measured = measure_root_dry_run(&mut view, root, constraints, ideal);
        let post_bits = inherit
            .subtree_has_responsive
            .get(root.index())
            .copied()
            .unwrap_or(0);
        let key = key_with(post_bits);
        if let Some((_, final_gen)) = view.cache_gen {
            self.pass_gen = final_gen;
        }
        self.root_results[self.root_next_slot] = Some((key, measured));
        self.root_next_slot = (self.root_next_slot + 1) % DRY_ROOT_CACHE_SLOTS;
        measured
    }
}

/// Pure dry-run measurement pass over `root` using `RunMode::PerformLayout` (so CSS flex/grid
/// baselines are computed) while leaving committed boxes, rects, caches, and hoisted lists
/// untouched. Re-measures at the clamped width/height whenever `0 < min < max` or an explicit
/// root size exceeds `max` so wrapped height and baselines reflect the clamped axis.
fn measure_root_dry_run(
    view: &mut LayoutView<'_>,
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

    let mut out = view.compute_child_layout(
        tid_from_nv(root),
        make_input(known_dimensions, available_space, parent_size),
    );
    if !ideal {
        let raw_w = finite_non_neg(out.size.width);
        let clamped_w = clamp(raw_w, min_w, max_w);
        let need_w =
            known_dimensions.width.is_none() && (clamped_w - raw_w).abs() > f32::EPSILON;
        let (cur_kw, cur_aw, cur_pw) = if need_w {
            view.bump_dry_cache_gen();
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
            out = view.compute_child_layout(tid_from_nv(root), make_input(kd, avail, ps));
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
            view.bump_dry_cache_gen();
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
            out = view.compute_child_layout(tid_from_nv(root), make_input(kd, avail, ps));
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
