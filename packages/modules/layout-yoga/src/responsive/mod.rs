//! Shared `@media` and `@container` query state and Yoga prop conversion for
//! [`YogaLayoutEngine`], delegating all predicate matching, cascade sorting, named-container
//! resolution, and responsive typography to [`nativeview_layout::responsive`].

mod container;

use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_layout::responsive::scope::{
    ContainerRecord, ContainerScope, GenSlots, committed_container_scope,
};
use nativeview_layout::responsive::style::{
    MediaBreakpoints, ResolvedResponsiveStyle, node_may_be_container, resolve_responsive_style,
};
use nativeview_layout::responsive::is_node_show_on_hidden;
use nativeview_layout::{DisplayEnv, MAX_TREE_DEPTH};
use nativeview_store::{Length, NodeId, NodeStore, ResourceId};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::media::MediaEnv;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{
    BoxBorders, CalcEvalEnv, CalcExprView, CalcTable, Layout, Overflow, Responsive,
};

use crate::ffi::{NvYogaLayoutExt, NvYogaLayoutProps};
use crate::real::YogaLayoutEngine;

/// Maximum fixed-point `@container` passes per `compute_layout` call (supports up to 7 nested
/// query containers).
pub(crate) const MAX_CONTAINER_PASSES: usize = 8;

/// Responsive (`@media` + `@container`) state owned by [`YogaLayoutEngine`].
#[derive(Default)]
pub(crate) struct YogaResponsiveState {
    pub(crate) media_env: MediaEnv,
    pub(crate) media_breakpoints: MediaBreakpoints,
    pub(crate) media_signature: u64,
    pub(crate) media_signature_dirty: bool,
    pub(crate) responsive_epoch: u64,
    pub(crate) has_responsive_nodes: bool,
    pub(crate) has_container_nodes: bool,
    pub(crate) counts_dirty: bool,
    pub(crate) media_props_dirty: bool,
    pub(crate) container_records: GenSlots<ContainerRecord>,
    pub(crate) container_scopes: GenSlots<ContainerScope>,
    pub(crate) para_last_env_hash: GenSlots<u64>,
    pub(crate) container_walk_stack: Vec<(NodeId, ContainerScope, usize)>,
    pub(crate) dirty_scope_nodes: Vec<NodeId>,
    pub(crate) resync_nodes: Vec<NodeId>,
    pub(crate) resync_parents: Vec<NodeId>,
}

impl YogaResponsiveState {
    pub(crate) fn new() -> Self {
        Self {
            media_signature_dirty: true,
            counts_dirty: true,
            ..Self::default()
        }
    }

    #[inline]
    pub(crate) fn active(&self) -> bool {
        self.has_responsive_nodes || self.has_container_nodes
    }

    pub(crate) fn ensure_capacity(&mut self, cap: usize) {
        if self.has_container_nodes {
            self.container_records.ensure_len(cap);
            self.container_scopes.ensure_len(cap);
        }
        if self.active() {
            self.para_last_env_hash.ensure_len(cap);
        }
    }

    pub(crate) fn reset(&mut self) {
        self.media_breakpoints = MediaBreakpoints::default();
        self.media_signature = 0;
        self.media_signature_dirty = true;
        self.has_responsive_nodes = false;
        self.has_container_nodes = false;
        self.counts_dirty = true;
        self.media_props_dirty = false;
        self.container_records.release();
        self.container_scopes.release();
        self.para_last_env_hash.release();
        self.container_walk_stack.clear();
        self.dirty_scope_nodes.clear();
        self.resync_nodes.clear();
        self.resync_parents.clear();
    }

    /// Recomputes `has_responsive_nodes` and `has_container_nodes`. Returns `true` when the last
    /// query container was removed or demoted (`has_container_nodes` flipped `true -> false`),
    /// signaling callers to invalidate typography and layout so dependents revert cleanly.
    pub(crate) fn rebuild_counts(&mut self, store: &NodeStore) -> bool {
        self.counts_dirty = false;
        let had_containers = self.has_container_nodes;
        let mut any_resp = false;
        let mut any_cont = false;
        for i in 0..store.capacity() {
            let Some(id) = store.id_at(i) else { continue };
            if !any_resp && node_is_responsive(store, id) {
                any_resp = true;
            }
            if !any_cont && node_may_be_container(store, id) {
                any_cont = true;
            }
            if any_resp && any_cont {
                break;
            }
        }
        let containers_cleared = had_containers && !any_cont;
        if containers_cleared {
            self.container_records.release();
            self.container_scopes.release();
            self.para_last_env_hash.release();
            self.responsive_epoch = self.responsive_epoch.wrapping_add(1).max(1);
        }
        if any_resp != self.has_responsive_nodes || any_cont != self.has_container_nodes {
            self.has_responsive_nodes = any_resp;
            self.has_container_nodes = any_cont;
            self.media_signature_dirty = true;
            self.media_props_dirty = any_resp || any_cont;
        }
        if self.has_responsive_nodes {
            self.media_breakpoints.rebuild(store);
        }
        self.ensure_capacity(store.capacity());
        containers_cleared
    }
}

/// Constructs a [`DisplayEnv`] from disjoint `&YogaResponsiveState` so callers can simultaneously
/// mutate sibling fields (`top_layer`, `nodes`, `child_scratch`) without borrow conflicts.
#[inline]
pub(crate) fn display_env_of<'a>(
    resp: &'a YogaResponsiveState,
    interaction: Option<&'a InteractionTracker>,
) -> DisplayEnv<'a> {
    if resp.active() {
        DisplayEnv::with_responsive(
            Some(&resp.media_env),
            Some(&resp.container_scopes),
            Some(&resp.container_records),
            interaction,
        )
    } else {
        DisplayEnv::with_interaction(interaction)
    }
}

#[inline]
fn calc_table_has_env_units(store: &NodeStore, rid: ResourceId, container_only: bool) -> bool {
    !rid.is_none()
        && store.resource::<CalcTable>(rid).is_some_and(|tbl| {
            tbl.has_container_unit() || (!container_only && tbl.has_viewport_or_env_unit())
        })
}

#[inline]
pub(super) fn node_is_responsive(store: &NodeStore, id: NodeId) -> bool {
    if let Some(r) = store.try_row::<Responsive>(id) {
        if r.show_on().is_some() {
            return true;
        }
        if let Some(rules) = style_rules_of(store, id) {
            if rules
                .summary_mask()
                .intersects(RuleSummaryMask::HAS_MEDIA | RuleSummaryMask::HAS_CONTAINER)
            {
                return true;
            }
            if rules.iter().any(|rv| {
                rv.patch
                    .get_res_id(Layout::CALC_EXPRS)
                    .is_some_and(|rid| calc_table_has_env_units(store, rid, false))
            }) {
                return true;
            }
        }
    }
    if let Some(l) = store.try_row::<Layout>(id) {
        if calc_table_has_env_units(store, l.calc_exprs(), false) {
            return true;
        }
        let lens = [
            l.width(),
            l.height(),
            l.min_width(),
            l.min_height(),
            l.max_width(),
            l.max_height(),
            l.flex_basis(),
            l.padding_top(),
            l.padding_right(),
            l.padding_bottom(),
            l.padding_left(),
            l.margin_top(),
            l.margin_right(),
            l.margin_bottom(),
            l.margin_left(),
            l.inset_top(),
            l.inset_right(),
            l.inset_bottom(),
            l.inset_left(),
            l.row_gap(),
            l.column_gap(),
        ];
        if lens
            .iter()
            .any(|len| len.is_viewport_relative() || len.is_container_relative())
        {
            return true;
        }
    }
    false
}

#[inline]
fn calc_eval_env(media: &MediaEnv, cq: (f32, f32)) -> CalcEvalEnv {
    let finite_pos = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
    let vw = finite_pos(media.width_pt);
    let vh = finite_pos(media.height_pt);
    let fallback_h = |v: f32| if v.is_finite() && v > 0.0 { v } else { vh };
    CalcEvalEnv {
        vw,
        vh,
        dvh: fallback_h(media.dvh_px),
        svh: fallback_h(media.svh_px),
        lvh: fallback_h(media.lvh_px),
        cq_w: finite_pos(cq.0),
        cq_h: finite_pos(cq.1),
        safe_top: finite_pos(media.safe_top_px),
        safe_right: finite_pos(media.safe_right_px),
        safe_bottom: finite_pos(media.safe_bottom_px),
        safe_left: finite_pos(media.safe_left_px),
        kb_bottom: finite_pos(media.kb_bottom_px),
    }
}

#[inline]
fn lookup_calc_expr<'a>(
    store: &'a NodeStore,
    l: &nativeview_tables::tables::LayoutRef<'_>,
    resolved: Option<&ResolvedResponsiveStyle>,
    slot: u16,
) -> Option<CalcExprView<'a>> {
    if let Some(r) = resolved {
        let idx = usize::from(slot);
        if idx < r.calc_slot_res.len() {
            let rid = r.calc_slot_res[idx];
            return (!rid.is_none())
                .then(|| store.resource::<CalcTable>(rid).and_then(|t| t.get(slot)))
                .flatten();
        }
        for &rid in r.calc_extra_layers[..usize::from(r.calc_extra_count)].iter().rev() {
            if let Some(expr) = store.resource::<CalcTable>(rid).and_then(|t| t.get(slot)) {
                return Some(expr);
            }
        }
        return None;
    }
    let rid = l.calc_exprs();
    (!rid.is_none())
        .then(|| store.resource::<CalcTable>(rid).and_then(|t| t.get(slot)))
        .flatten()
}

#[inline]
fn resolve_len_env(
    store: &NodeStore,
    l: &nativeview_tables::tables::LayoutRef<'_>,
    resolved: Option<&ResolvedResponsiveStyle>,
    len: Length,
    media: &MediaEnv,
    cq: (f32, f32),
) -> (u8, f32) {
    if len.is_points() {
        (1, len.value())
    } else if len.is_percent() {
        (2, len.value())
    } else if len.is_viewport_relative() {
        let px = len
            .resolve_viewport(
                media.width_pt,
                media.height_pt,
                media.resolved_dvh_px(),
                media.resolved_svh_px(),
                media.resolved_lvh_px(),
            )
            .unwrap_or(0.0);
        if px.is_finite() { (1, px) } else { (0, 0.0) }
    } else if len.is_container_relative() {
        let px = len.resolve_with_container(0.0, cq.0, cq.1).unwrap_or(0.0);
        if px.is_finite() { (1, px) } else { (0, 0.0) }
    } else if let Some(slot) = len.calc_slot()
        && let Some(expr) = lookup_calc_expr(store, l, resolved, slot)
        && !expr.uses_percent()
    {
        let env = calc_eval_env(media, cq);
        let px = expr.eval(0.0, &env);
        if px.is_finite() { (1, px) } else { (0, 0.0) }
    } else {
        (0, 0.0)
    }
}

#[inline]
fn resolve_len_px_env(
    store: &NodeStore,
    l: &nativeview_tables::tables::LayoutRef<'_>,
    resolved: Option<&ResolvedResponsiveStyle>,
    len: Length,
    media: &MediaEnv,
    cq: (f32, f32),
) -> f32 {
    let (tag, val) = resolve_len_env(store, l, resolved, len, media, cq);
    if tag == 1 { val } else { 0.0 }
}

/// Resolves `len` (points, `%` against `basis`, viewport/container units, or `calc(...)` with
/// optional `%` against `basis`) to pixels (`None` when auto or `%`-dependent without `basis`).
#[inline]
pub(crate) fn resolve_len_against_basis(
    store: &NodeStore,
    l: &nativeview_tables::tables::LayoutRef<'_>,
    resolved: Option<&ResolvedResponsiveStyle>,
    len: Length,
    media: &MediaEnv,
    cq: (f32, f32),
    basis: Option<f32>,
) -> Option<f32> {
    if len.is_points() {
        len.value().is_finite().then_some(len.value())
    } else if len.is_percent() {
        basis.filter(|b| b.is_finite() && *b >= 0.0).map(|b| b * len.value() / 100.0).filter(|v| v.is_finite())
    } else if len.is_viewport_relative() {
        len.resolve_viewport(media.width_pt, media.height_pt, media.resolved_dvh_px(), media.resolved_svh_px(), media.resolved_lvh_px())
            .filter(|v| v.is_finite())
    } else if len.is_container_relative() {
        len.resolve_with_container(0.0, cq.0, cq.1).filter(|v| v.is_finite())
    } else if let Some(slot) = len.calc_slot() && let Some(expr) = lookup_calc_expr(store, l, resolved, slot) {
        let env = calc_eval_env(media, cq);
        let px = if expr.uses_percent() { expr.eval(basis.filter(|b| b.is_finite() && *b >= 0.0)?, &env) } else { expr.eval(0.0, &env) };
        px.is_finite().then_some(px)
    } else {
        None
    }
}

/// Returns `true` when `len` references a `CalcExpr` whose formula depends on `%`.
#[inline]
pub(crate) fn calc_len_uses_percent(
    store: &NodeStore,
    l: &nativeview_tables::tables::LayoutRef<'_>,
    resolved: Option<&ResolvedResponsiveStyle>,
    len: Length,
) -> bool {
    len.calc_slot()
        .and_then(|slot| lookup_calc_expr(store, l, resolved, slot))
        .is_some_and(|expr| expr.uses_percent())
}

/// Resolves percentage-bearing horizontal `calc(...)` lengths (`width`, `min_width`, `max_width`,
/// and `flex_basis` in a flex row) against `cb_width` into pixel lengths on `props`/`ext`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_pct_calc_horizontal(
    store: &NodeStore,
    l: &nativeview_tables::tables::LayoutRef<'_>,
    resolved: Option<&ResolvedResponsiveStyle>,
    media: &MediaEnv,
    cq: (f32, f32),
    cb_width: f32,
    is_row_child: bool,
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
) {
    if !cb_width.is_finite() || cb_width < 0.0 {
        return;
    }
    let env = calc_eval_env(media, cq);
    let eval = |len: Length| -> Option<f32> {
        let slot = len.calc_slot()?;
        let expr = lookup_calc_expr(store, l, resolved, slot)?;
        if !expr.uses_percent() {
            return None;
        }
        let px = expr.eval(cb_width, &env);
        px.is_finite().then(|| px.max(0.0))
    };
    if let Some(px) = eval(l.width()) { (props.width_tag, props.width_val) = (1, px); }
    if let Some(px) = eval(l.min_width()) { (props.min_width_tag, props.min_width_val) = (1, px); }
    if let Some(px) = eval(l.max_width()) { (props.max_width_tag, props.max_width_val) = (1, px); }
    if is_row_child && let Some(px) = eval(l.flex_basis()) {
        (ext.flex_basis_tag, ext.flex_basis_val) = (1, px);
    }
}

/// Applies responsive/viewport/container/calc length resolution onto `props` and `ext` using `l`.
pub(crate) fn apply_env_lengths(
    store: &NodeStore,
    l: &nativeview_tables::tables::LayoutRef<'_>,
    resolved: Option<&ResolvedResponsiveStyle>,
    media: &MediaEnv,
    cq: (f32, f32),
    props: &mut NvYogaLayoutProps,
    ext: &mut NvYogaLayoutExt,
) {
    let dim = |len| resolve_len_env(store, l, resolved, len, media, cq);
    let px = |len| resolve_len_px_env(store, l, resolved, len, media, cq);
    (props.width_tag, props.width_val) = dim(l.width());
    (props.height_tag, props.height_val) = dim(l.height());
    (props.min_width_tag, props.min_width_val) = dim(l.min_width());
    (props.min_height_tag, props.min_height_val) = dim(l.min_height());
    (props.max_width_tag, props.max_width_val) = dim(l.max_width());
    (props.max_height_tag, props.max_height_val) = dim(l.max_height());
    (ext.flex_basis_tag, ext.flex_basis_val) = dim(l.flex_basis());
    (ext.top_tag, ext.top_val) = dim(l.inset_top());
    (ext.right_tag, ext.right_val) = dim(l.inset_right());
    (ext.bottom_tag, ext.bottom_val) = dim(l.inset_bottom());
    (ext.left_tag, ext.left_val) = dim(l.inset_left());
    props.row_gap = px(l.row_gap());
    props.column_gap = px(l.column_gap());
    props.pad_top = px(l.padding_top());
    props.pad_bottom = px(l.padding_bottom());
    props.margin_top = px(l.margin_top());
    props.margin_bottom = px(l.margin_bottom());
    if l.padding_inline_logical() {
        ext.pad_start = px(l.padding_left());
        ext.pad_end = px(l.padding_right());
    } else {
        props.pad_left = px(l.padding_left());
        props.pad_right = px(l.padding_right());
    }
    if l.margin_inline_logical() {
        ext.mar_start = px(l.margin_left());
        ext.mar_end = px(l.margin_right());
    } else {
        props.margin_left = px(l.margin_left());
        props.margin_right = px(l.margin_right());
    }
}

/// Builds `(NvYogaLayoutProps, NvYogaLayoutExt, [border_t, r, b, l])` from a resolved overlay.
pub(crate) fn yoga_props_from_resolved(
    store: &NodeStore,
    resolved: &ResolvedResponsiveStyle,
    media: &MediaEnv,
    cq: (f32, f32),
    rtl: bool,
) -> (NvYogaLayoutProps, NvYogaLayoutExt, [f32; 4]) {
    let l = store.row_from_words::<Layout>(&resolved.layout_words);
    let mut props = NvYogaLayoutProps::from_store_layout(&l);
    let mut ext = NvYogaLayoutExt::from_store(Some(&l), None, None);
    let (ox, oy) = match resolved.scroll_axes {
        Some(axes) => axes.to_overflow(),
        None => (resolved.overflow_x, resolved.overflow_y),
    };
    let map_ov = |o: Overflow| match o {
        Overflow::Visible => 0u8,
        Overflow::Hidden | Overflow::Clip => 1u8,
        Overflow::Scroll | Overflow::Auto => 2u8,
    };
    ext.overflow = map_ov(ox).max(map_ov(oy));
    apply_env_lengths(store, &l, Some(resolved), media, cq, &mut props, &mut ext);
    let borders = BoxBorders::resolve_layout_widths(
        resolved.border_width,
        resolved.border_style,
        resolved.box_borders.as_ref(),
        rtl,
    );
    (props, ext, borders)
}

impl YogaLayoutEngine {
    /// Committed container-query length basis `(cq_w, cq_h)` for `id`, falling back to viewport.
    #[inline]
    pub(crate) fn cq_basis_of(&self, id: NodeId) -> (f32, f32) {
        let vw = self.resp.media_env.width_pt;
        let vh = self.resp.media_env.height_pt;
        if !self.resp.has_container_nodes {
            return (vw, vh);
        }
        let env = committed_container_scope(&self.resp.container_scopes, id).env;
        (
            env.inline_pt.unwrap_or(vw),
            env.size_pt.map_or(vh, |(_, h)| h),
        )
    }

    /// Resolves `id`'s responsive or state-rule overlay under committed `@media` + `@container` +
    /// `interaction`, skipping nodes with no `Responsive` row when no `@media`/`@container` rules
    /// are active.
    #[inline]
    pub(crate) fn resolve_node_responsive(
        &self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> Option<ResolvedResponsiveStyle> {
        if !self.resp.active() && !store.has::<Responsive>(id) {
            return None;
        }
        let scope = committed_container_scope(&self.resp.container_scopes, id);
        resolve_responsive_style(
            store,
            id,
            &self.resp.media_env,
            scope,
            Some(&self.resp.container_records),
            interaction,
        )
    }

    /// Updates `media_env` from `viewport`, refreshes responsive counters & breakpoints when
    /// dirty, and marks affected Yoga nodes/paragraphs dirty when the `@media` signature changes.
    pub(crate) fn prepare_responsive_pass(&mut self, store: &NodeStore, viewport: Viewport) {
        if self.resp.counts_dirty && self.resp.rebuild_counts(store) {
            self.typo_dirty = true;
            self.layout_dirty = true;
            self.top_layer.invalidate();
        }
        let vp_changed = self.resp.media_env.width_pt.to_bits() != viewport.width.to_bits()
            || self.resp.media_env.height_pt.to_bits() != viewport.height.to_bits();
        if vp_changed {
            self.resp.media_env.width_pt = viewport.width;
            self.resp.media_env.height_pt = viewport.height;
            self.resp.media_signature_dirty = true;
            if self.resp.active() {
                self.resp.media_props_dirty = true;
                self.typo_dirty = true;
                self.layout_dirty = true;
                self.top_layer.invalidate();
            }
        }
        if self.resp.active() && self.resp.media_signature_dirty {
            let next_sig = self.resp.media_breakpoints.signature(&self.resp.media_env);
            if next_sig != self.resp.media_signature {
                self.resp.media_signature = next_sig;
                self.resp.responsive_epoch = self.resp.responsive_epoch.wrapping_add(1).max(1);
                self.resp.media_props_dirty = true;
                self.typo_dirty = true;
                self.layout_dirty = true;
                self.top_layer.invalidate();
            }
            self.resp.media_signature_dirty = false;
        }
    }

    /// Re-syncs Yoga props and parent child lists for nodes whose `@media` / viewport rules may
    /// have changed since the previous pass.
    pub(crate) fn resync_media_responsive_nodes(
        &mut self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
    ) {
        if !self.resp.media_props_dirty || !self.resp.active() {
            return;
        }
        self.resp.media_props_dirty = false;
        let mut nodes = core::mem::take(&mut self.resp.resync_nodes);
        let mut parents = core::mem::take(&mut self.resp.resync_parents);
        nodes.clear();
        parents.clear();
        for &id in self.nodes.keys() {
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let parent_divide = store
                .parent(id)
                .filter(|&p| p != id)
                .and_then(|p| style_rules_of(store, p))
                .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_CHILD_DIVIDE));
            if node_is_responsive(store, id) || parent_divide {
                nodes.push(id);
            }
        }
        for &id in &nodes {
            let prev_disp = self
                .nodes
                .get(&id)
                .map(|e| (e.is_display_none, e.is_display_contents));
            self.sync_node_props_with_interaction(store, id, 0, interaction);
            let next_disp = self
                .nodes
                .get(&id)
                .map(|e| (e.is_display_none, e.is_display_contents));
            if !store.is_inline_context_root(id) && !store.children(id).is_empty() {
                self.resync_children_if_shrink_changed(store, id, 0, interaction);
            }
            let order_or_disp = prev_disp != next_disp
                || style_rules_of(store, id)
                    .is_some_and(|r| r.iter().any(|rv| rv.patch.get_prop(Layout::ORDER).is_some()));
            if order_or_disp {
                if !store.is_inline_context_root(id)
                    && !store.children(id).is_empty()
                    && !parents.contains(&id)
                {
                    parents.push(id);
                }
                self.collect_enclosing_box_parent(store, id, &mut parents);
            }
        }
        for &p in &parents {
            self.sync_children_of(store, p, 0, interaction);
        }
        self.resp.resync_nodes = nodes;
        self.resp.resync_parents = parents;
    }

    pub(super) fn collect_enclosing_box_parent(
        &self,
        store: &NodeStore,
        id: NodeId,
        parents: &mut Vec<NodeId>,
    ) {
        let mut cur = store.parent(id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(p) = cur.filter(|&p| store.is_live(p)) else {
                break;
            };
            if !self.nodes.get(&p).is_some_and(|e| e.is_display_contents) {
                if !store.is_inline(p)
                    && !store.is_inline_context_root(p)
                    && !parents.contains(&p)
                {
                    parents.push(p);
                }
                break;
            }
            cur = store.parent(p).filter(|&gp| gp != p);
        }
    }

    #[inline]
    pub(crate) fn is_node_show_on_hidden_yoga(&self, store: &NodeStore, id: NodeId) -> bool {
        is_node_show_on_hidden(store, id, &self.resp.media_env)
    }
}
