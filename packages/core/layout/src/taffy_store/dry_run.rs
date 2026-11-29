//! Isolated dry-run scratch (`DryRunScratch`) for [`super::TaffyStoreLayout::measure_root`].
//!
//! Keeps dry-run Taffy caches, root-level result memoization, and fallback inheritance buffers
//! completely disjoint from committed layout state so `measure_root` never mutates committed
//! caches, boxes, rects, hoisted lists, `inherit_dirty`, or `layout_dirty`.

use std::cell::RefCell;

use nve_store::{NodeId, NodeStore};
use nve_tables::container::ContainerEnv;
use nve_tables::media::MediaEnv;
use nve_tables::tables::{Direction as NveDirection, Layout as NveLayout, Responsive};
use taffy::tree::Cache;

use crate::{
    ParagraphStore, ResolvedTextStyle, SizeConstraints, SurfaceMeasure, TextMeasurer,
    TopLayerIndex, resolve_inherited_text,
};

use super::contents::{BoxChildren, is_effective_display_contents_media};
use super::layout_view::LayoutView;
use super::responsive::{ContainerStack, media_signature, node_may_be_container};
use super::responsive_text::{node_has_own_responsive_typo, paragraph_has_inline_responsive_typo};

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
    pub(super) subtree_has_responsive: &'a [bool],
    pub(super) has_responsive_typo: &'a [bool],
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

#[inline]
pub(super) fn valid_size_constraints(c: SizeConstraints) -> bool {
    c.min_w.is_finite()
        && c.min_w >= 0.0
        && c.min_h.is_finite()
        && c.min_h >= 0.0
        && !c.max_w.is_nan()
        && c.max_w >= c.min_w
        && !c.max_h.is_nan()
        && c.max_h >= c.min_h
}

#[derive(Default)]
pub(super) struct DryRunScratch {
    caches: Vec<Cache>,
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
    container_env_by_node: Vec<(u8, ContainerEnv)>,
    container_padding_border: Vec<(f32, f32)>,
    subtree_has_responsive: Vec<bool>,
    has_responsive_typo: Vec<bool>,
    resp_order: Vec<NodeId>,
    responsive_node_count: u32,
    container_node_count: u32,
    measure_paragraphs: ParagraphStore,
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
        self.container_env_by_node.clear();
        self.container_padding_border.clear();
        self.subtree_has_responsive.clear();
        self.has_responsive_typo.clear();
        self.resp_order.clear();
        self.responsive_node_count = 0;
        self.container_node_count = 0;
        self.measure_paragraphs.reset();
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
            self.caches.resize_with(cap, Cache::new);
            self.cache_gen.resize(cap, 0);
        }
    }

    fn populate_inheritance(&mut self, store: &NodeStore, root: NodeId, media_env: &MediaEnv) {
        let cap = store.capacity();
        if self.resolved_rtl.len() < cap {
            self.resolved_rtl.resize(cap, false);
            self.resolved_text.resize(cap, ResolvedTextStyle::default());
        }
        self.paragraphs.reset();
        self.box_children.ensure_len(cap);
        self.top_layer.invalidate();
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
            if store.has::<Responsive>(id) {
                self.responsive_node_count += 1;
            }
            if node_may_be_container(store, id) {
                self.container_node_count += 1;
            }
            self.resp_order.push(id);
            let rtl = if let Some(l) = store.try_row::<NveLayout>(id) {
                match l.direction() {
                    NveDirection::Inherit => parent_rtl,
                    NveDirection::Ltr => false,
                    NveDirection::Rtl => true,
                }
            } else {
                parent_rtl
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
            if id != root && is_effective_display_contents_media(store, id, Some(media_env)) {
                self.box_children.release(idx);
            } else {
                // Hoisted top-layer roots never join a dry-run box list, so floating
                // dialogs/popovers never inflate intrinsic surface sizing.
                self.box_children
                    .rebuild(store, &self.top_layer, id, &[], Some(media_env));
            }
            for &child in store.children(id).iter().rev() {
                self.inherit_stack.push((child, rtl, text));
            }
        }
        if self.responsive_node_count > 0 {
            if self.subtree_has_responsive.len() < cap {
                self.subtree_has_responsive.resize(cap, false);
                self.has_responsive_typo.resize(cap, false);
            }
            self.subtree_has_responsive[..cap].fill(false);
            self.has_responsive_typo[..cap].fill(false);
            for &id in &self.resp_order {
                let idx = id.index();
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
                let mut any = store.has::<Responsive>(id) || self.has_responsive_typo[idx];
                if !any && !store.is_inline_context_root(id) {
                    for &c in store.children(id) {
                        if self
                            .subtree_has_responsive
                            .get(c.index())
                            .copied()
                            .unwrap_or(false)
                        {
                            any = true;
                            break;
                        }
                    }
                }
                self.subtree_has_responsive[idx] = any;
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
    ) -> SurfaceMeasure {
        let empty = SurfaceMeasure {
            width: 0.0,
            height: 0.0,
            first_baseline: f32::NAN,
            last_baseline: f32::NAN,
        };
        if !store.is_live(root) || !valid_size_constraints(constraints) {
            return empty;
        }
        let rev = (store.instance_id(), store.frame());
        if self.store_rev != Some(rev) {
            self.invalidate();
            self.store_rev = Some(rev);
        }
        let signature = match committed_inherit {
            Some(c) => c.media_signature,
            None => media_signature(store, &media_env),
        };
        let key = DryMeasureKey::new(root, constraints, ideal, signature);
        if let Some((_, hit)) = self.root_results.iter().flatten().find(|(k, _)| *k == key) {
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
        });
        if inherit.responsive_node_count > 0 && self.cached_env_hash.len() < cap {
            self.cached_env_hash.resize(cap, 0);
        }
        if inherit.container_node_count > 0 && self.container_env_by_node.len() < cap {
            self.container_env_by_node
                .resize(cap, (0, ContainerEnv::NONE));
            self.container_padding_border.resize(cap, (0.0, 0.0));
        }
        let mut view = LayoutView {
            store,
            root_index: root.index() as u32,
            root_fills_viewport: false,
            dry_run: true,
            viewport: (0.0, 0.0),
            media_env,
            media_signature: inherit.media_signature,
            responsive_node_count: inherit.responsive_node_count,
            container_node_count: inherit.container_node_count,
            resolved_rtl: inherit.resolved_rtl,
            resolved_text: inherit.resolved_text,
            subtree_has_responsive: inherit.subtree_has_responsive,
            has_responsive_typo: inherit.has_responsive_typo,
            paragraphs: inherit.paragraphs,
            caches: &mut self.caches,
            cached_env_hash: &mut self.cached_env_hash,
            container_env_by_node: &mut self.container_env_by_node,
            container_padding_border: &mut self.container_padding_border,
            container_stack: ContainerStack::default(),
            in_oof_layout: false,
            measure_paragraphs: RefCell::new(&mut self.measure_paragraphs),
            resp_memo_slot: &[],
            resp_memo: RefCell::new(&mut []),
            cache_gen: Some((&mut self.cache_gen, pass_gen)),
            boxes: &mut [],
            box_edges: None,
            hoisted: None,
            box_children: inherit.box_children,
            top_layer: inherit.top_layer,
            measurer,
        };
        let measured = view.measure_root_dry_run(root, constraints, ideal);
        if let Some((_, final_gen)) = view.cache_gen {
            self.pass_gen = final_gen;
        }
        self.root_results[self.root_next_slot] = Some((key, measured));
        self.root_next_slot = (self.root_next_slot + 1) % DRY_ROOT_CACHE_SLOTS;
        measured
    }
}
