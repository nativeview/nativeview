//! Top-down depth-ordered settled-width convergence passes for [`YogaLayoutEngine`] (root layout,
//! `measure_root`, and localized subtree relayouts).

use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_layout::{SizeConstraints, is_ancestor_of, sanitize_scale_factor};
use nativeview_store::{NodeId, NodeStore};

use crate::ffi::{
    NvYogaRect, YGNodeRef, nv_yg_config_set_point_scale_factor, nv_yg_node_apply_layout,
    nv_yg_node_apply_layout_ext, nv_yg_node_calculate_layout, nv_yg_node_get_layout_rect,
    nv_yg_node_measure_layout, nv_yg_node_set_fixed_size,
};
use crate::measure::ActiveYogaMeasureScope;
use crate::real::YogaLayoutEngine;
use crate::sizing::layout_parent_of;
use crate::width_sizing::{node_depth, shave_flex_wrap_ulp_deficit};

impl YogaLayoutEngine {
    /// Runs one Yoga root layout pass, followed by top-down settled-width convergence passes when
    /// any live node defers a percentage/`calc(%)` width or stretched/grown `aspect-ratio` under
    /// a fit-content container.
    pub(crate) fn run_yoga_layout_pass(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        viewport: Viewport,
        scale: f32,
        interaction: Option<&InteractionTracker>,
    ) {
        if self.deferred_width_count == 0 && self.post_width_resync_count == 0 {
            self.invoke_yoga_root_pass(store, root_yg, viewport, scale, interaction);
            return;
        }
        // Run Pass 1 unrounded (`pointScaleFactor = 0.0`) so fit-content host widths and
        // containing-block widths are exact floats before pixel-grid rounding (`P0-1`).
        self.invoke_yoga_root_pass(store, root_yg, viewport, 0.0, interaction);
        let ran_final = if self.deferred_width_count > 0 {
            self.converge_root_deferred_widths(store, interaction, scale, |eng, s| {
                eng.invoke_yoga_root_pass(store, root_yg, viewport, s, interaction);
            })
        } else {
            self.run_post_width_resync_pass(store, interaction, Some(scale), |eng, s| {
                eng.invoke_yoga_root_pass(store, root_yg, viewport, s, interaction);
            })
        };
        if !ran_final {
            self.invoke_yoga_root_pass(store, root_yg, viewport, scale, interaction);
        }
    }

    #[inline]
    fn with_measure_scope<R>(
        &self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
        f: impl FnOnce(crate::ffi::YGConfigRef) -> R,
    ) -> R {
        let _scope = ActiveYogaMeasureScope::enter(
            store,
            &self.paragraphs,
            &*self.text_measurer,
            &self.measure_hooks,
            &self.resolved_text,
            &self.resolved_rtl,
            &self.indef_row_leaves,
            &self.top_layer,
            &self.resp,
            interaction,
            self.active_root,
            self.root_width_is_fit_content,
            &self.measurer_panicked,
        );
        f(self.config)
    }

    #[inline]
    fn invoke_yoga_root_pass(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        viewport: Viewport,
        scale: f32,
        interaction: Option<&InteractionTracker>,
    ) {
        self.with_measure_scope(store, interaction, |cfg| {
            // SAFETY: `cfg` and `root_yg` are live owned Yoga handles; measure scope stays live.
            unsafe {
                nv_yg_config_set_point_scale_factor(cfg, scale);
                nv_yg_node_set_fixed_size(root_yg, viewport.width, viewport.height);
                nv_yg_node_calculate_layout(root_yg, viewport.width, viewport.height);
            }
        });
    }

    #[inline]
    fn invoke_yoga_measure_pass(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        constraints: SizeConstraints,
        ideal: bool,
        scale: f32,
    ) -> NvYogaRect {
        self.with_measure_scope(store, None, |cfg| {
            // SAFETY: `cfg` and `root_yg` are live owned Yoga handles; measure scope stays live.
            unsafe {
                nv_yg_config_set_point_scale_factor(cfg, scale);
                nv_yg_node_measure_layout(
                    root_yg,
                    constraints.min_w,
                    constraints.max_w,
                    constraints.min_h,
                    constraints.max_h,
                    u8::from(ideal),
                )
            }
        })
    }

    #[inline]
    fn invoke_yoga_subtree_pass(
        &mut self,
        store: &NodeStore,
        yg: YGNodeRef,
        width: f32,
        height: Option<f32>,
        scale: f32,
        interaction: Option<&InteractionTracker>,
    ) {
        self.with_measure_scope(store, interaction, |cfg| {
            // SAFETY: `cfg` and `yg` are live owned Yoga handles; measure scope stays live.
            unsafe {
                nv_yg_config_set_point_scale_factor(cfg, scale);
                nv_yg_node_calculate_layout(yg, width, height.unwrap_or(f32::NAN));
            }
        });
    }

    /// Re-syncs `%`-bearing horizontal `calc(...)` and `%`-width `aspect-ratio` nodes grouped by
    /// node depth against their laid-out containing-block widths (zero allocations via scratch,
    /// preserving any active deferred width/height state). Returns `true` when the final pass ran
    /// with `final_scale`.
    fn run_post_width_resync_pass(
        &mut self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
        final_scale: Option<f32>,
        mut run_pass: impl FnMut(&mut Self, f32),
    ) -> bool {
        let mut resync_nodes = core::mem::take(&mut self.ph_scratch.dw_post_resync);
        resync_nodes.clear();
        for (&cid, entry) in &self.nodes {
            if (entry.definite_pct_calc || entry.ar_pct_cb_dep || entry.ar_flex_resync)
                && !entry.is_display_none
                && store.is_live(cid)
            {
                resync_nodes.push((node_depth(store, cid), cid));
            }
        }
        let ran = self.apply_post_width_resync_levels(
            store, &mut resync_nodes, interaction, final_scale, &mut run_pass,
        );
        self.ph_scratch.dw_post_resync = resync_nodes;
        ran
    }

    fn apply_post_width_resync_levels(
        &mut self,
        store: &NodeStore,
        resync_nodes: &mut [(usize, NodeId)],
        interaction: Option<&InteractionTracker>,
        final_scale: Option<f32>,
        run_pass: &mut impl FnMut(&mut Self, f32),
    ) -> bool {
        if resync_nodes.is_empty() {
            return false;
        }
        resync_nodes.sort_unstable_by_key(|&(d, cid)| (d, cid.index()));
        let mut ran_final = false;
        let mut has_flex_resync = false;
        let prev_in = self.in_post_width_resync;
        self.in_post_width_resync = true;
        let mut ci = 0;
        while ci < resync_nodes.len() {
            let cd = resync_nodes[ci].0;
            let mut cj = ci;
            while cj < resync_nodes.len() && resync_nodes[cj].0 == cd {
                let cid = resync_nodes[cj].1;
                if self.nodes.get(&cid).is_some_and(|e| e.ar_flex_resync) {
                    has_flex_resync = true;
                }
                let _ = self.sync_node_props_with_deferred(store, cid, None, None, None, interaction);
                cj += 1;
            }
            let s = if cj == resync_nodes.len() && let Some(fs) = final_scale {
                ran_final = true;
                fs
            } else {
                0.0
            };
            run_pass(self, s);
            ci = cj;
        }
        self.in_post_width_resync = prev_in;
        if has_flex_resync {
            for &(_, cid) in resync_nodes.iter() {
                if self.nodes.get(&cid).is_some_and(|e| e.ar_flex_resync) {
                    let _ = self.sync_node_props_with_deferred(store, cid, None, None, None, interaction);
                }
            }
        }
        ran_final
    }

    /// Resolves deferred nested `calc(%)` and `%`-width `aspect-ratio` children grouped by node
    /// depth, running `run_pass` after each depth so inner children always read their wrapper's
    /// freshly settled width (`P2a`, `P2b`, `P1-3` `N1`/`N2`).
    fn resolve_nested_calc_levels(
        &mut self,
        store: &NodeStore,
        calc_deferred: &mut [(usize, NodeId)],
        interaction: Option<&InteractionTracker>,
        final_scale: Option<f32>,
        run_pass: &mut impl FnMut(&mut Self, f32),
    ) -> bool {
        if calc_deferred.is_empty() {
            return false;
        }
        calc_deferred.sort_unstable_by_key(|&(d, cid)| (d, cid.index()));
        let mut ran_final = false;
        let mut ci = 0;
        while ci < calc_deferred.len() {
            let cd = calc_deferred[ci].0;
            let mut cj = ci;
            while cj < calc_deferred.len() && calc_deferred[cj].0 == cd {
                let cid = calc_deferred[cj].1;
                let _ = self.sync_node_props_with_deferred(
                    store, cid, None, Some(true), None, interaction,
                );
                cj += 1;
            }
            let s = if cj == calc_deferred.len() && let Some(fs) = final_scale {
                ran_final = true;
                fs
            } else {
                0.0
            };
            run_pass(self, s);
            ci = cj;
        }
        ran_final
    }

    /// Runs top-down depth-ordered convergence over sorted `(depth, host, cid)` entries in
    /// `pending`, invoking `run_pass` with `0.0` on intermediate passes and `final_scale` (when
    /// provided) on the very last pass, guarding `flex-wrap != NoWrap` hosts against f32 ULP loss
    /// (`P0-1`), and deferring nested `calc(%)` / `%`-width `aspect-ratio` descendants (`P1-3`).
    #[allow(clippy::too_many_arguments)]
    fn converge_deferred_width_levels(
        &mut self,
        store: &NodeStore,
        pending: &[(usize, NodeId, NodeId)],
        level_hosts: &mut Vec<(NodeId, f32)>,
        touched_hosts: &mut Vec<NodeId>,
        calc_deferred: &mut Vec<(usize, NodeId)>,
        interaction: Option<&InteractionTracker>,
        final_scale: Option<f32>,
        mut run_pass: impl FnMut(&mut Self, f32),
    ) -> bool {
        let mut ran_final = false;
        let mut i = 0;
        while i < pending.len() {
            let depth = pending[i].0;
            let mut j = i;
            level_hosts.clear();
            while j < pending.len() && pending[j].0 == depth {
                let host = pending[j].1;
                if !level_hosts.iter().any(|&(h, _)| h == host)
                    && let Some(he) = self.nodes.get(&host)
                {
                    // SAFETY: `he.yg_node` is a live owned Yoga node laid out in the prior pass.
                    let rect = unsafe { nv_yg_node_get_layout_rect(he.yg_node) };
                    if rect.width.is_finite() && rect.width >= 0.0 {
                        level_hosts.push((host, rect.width));
                    }
                }
                j += 1;
            }
            for &(host, settled_w) in level_hosts.iter() {
                if let Some((mut props, mut ext)) = self.sync_node_props_with_deferred(
                    store,
                    host,
                    None,
                    None,
                    Some((Some(settled_w), None, true)),
                    interaction,
                ) && shave_flex_wrap_ulp_deficit(
                    self, store, host, settled_w, &mut props, &mut ext, interaction,
                ) && let Some(he) = self.nodes.get(&host)
                {
                    // SAFETY: `he.yg_node` is a live owned Yoga node.
                    unsafe {
                        nv_yg_node_apply_layout(he.yg_node, &props);
                        nv_yg_node_apply_layout_ext(he.yg_node, &ext);
                    }
                }
                touched_hosts.push(host);
            }
            calc_deferred.clear();
            for &(_, host, cid) in &pending[i..j] {
                let defer_nested = self
                    .nodes
                    .get(&cid)
                    .is_some_and(|e| e.has_pct_calc_width || e.has_pct_ar_width)
                    && {
                        let ctx = self.layout_ctx(store, interaction);
                        layout_parent_of(&ctx, cid) != Some(host)
                    };
                if defer_nested {
                    calc_deferred.push((node_depth(store, cid), cid));
                } else {
                    let _ = self.sync_node_props_with_deferred(
                        store, cid, None, Some(true), None, interaction,
                    );
                }
            }
            let is_last_level = j == pending.len();
            let s = if is_last_level && calc_deferred.is_empty() && let Some(fs) = final_scale {
                ran_final = true;
                fs
            } else {
                0.0
            };
            run_pass(self, s);
            if self.resolve_nested_calc_levels(
                store,
                calc_deferred,
                interaction,
                if is_last_level { final_scale } else { None },
                &mut run_pass,
            ) {
                ran_final = true;
            }
            i = j;
        }
        ran_final
    }

    fn collect_pending_deferred_widths(
        &self,
        store: &NodeStore,
        pending: &mut Vec<(usize, NodeId, NodeId)>,
    ) {
        pending.clear();
        for (&cid, entry) in &self.nodes {
            if entry.is_display_none || !store.is_live(cid) {
                continue;
            }
            let Some(host) = entry.deferred_width_host else {
                continue;
            };
            if !store.is_live(host) || self.nodes.get(&host).is_none_or(|e| e.is_display_none) {
                continue;
            }
            pending.push((node_depth(store, host), host, cid));
        }
    }

    /// Top-down depth-ordered convergence for fit-content hosts shared by full root layout and
    /// `measure_root`: locks each depth level's settled hosts, restores that level's deferred
    /// children, runs `run_pass`, applies post-width resyncs, restores deferred props, and
    /// returns `true` when the final pass ran with `scale`. Reuses `ph_scratch` (0 allocs).
    fn converge_root_deferred_widths(
        &mut self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
        scale: f32,
        mut run_pass: impl FnMut(&mut Self, f32),
    ) -> bool {
        let mut pending = core::mem::take(&mut self.ph_scratch.dw_pending);
        let mut level_hosts = core::mem::take(&mut self.ph_scratch.dw_hosts);
        let mut touched_hosts = core::mem::take(&mut self.ph_scratch.dw_touched_hosts);
        let mut calc_deferred = core::mem::take(&mut self.ph_scratch.dw_calc_deferred);
        touched_hosts.clear();
        self.collect_pending_deferred_widths(store, &mut pending);
        let mut ran_final = false;
        if !pending.is_empty() {
            pending.sort_unstable_by_key(|&(d, h, c)| (d, h.index(), c.index()));
            let has_post = self.post_width_resync_count > 0;
            ran_final = self.converge_deferred_width_levels(
                store,
                &pending,
                &mut level_hosts,
                &mut touched_hosts,
                &mut calc_deferred,
                interaction,
                (!has_post).then_some(scale),
                &mut run_pass,
            );
            if has_post {
                ran_final = self.run_post_width_resync_pass(
                    store, interaction, Some(scale), &mut run_pass,
                );
            }
            if !ran_final {
                run_pass(self, scale);
                ran_final = true;
            }
            for &(_, _, cid) in &pending {
                let _ = self.sync_node_props_with_deferred(
                    store, cid, None, Some(false), None, interaction,
                );
            }
            for &host in &touched_hosts {
                let _ =
                    self.sync_node_props_with_deferred(store, host, None, None, None, interaction);
            }
        } else if self.post_width_resync_count > 0 {
            ran_final = self.run_post_width_resync_pass(
                store, interaction, Some(scale), &mut run_pass,
            );
        }
        self.ph_scratch.dw_pending = pending;
        self.ph_scratch.dw_hosts = level_hosts;
        self.ph_scratch.dw_touched_hosts = touched_hosts;
        self.ph_scratch.dw_calc_deferred = calc_deferred;
        ran_final
    }

    /// Runs `measure_root` on `root_yg`, converging any deferred fit-content hosts (including
    /// `root` itself under loose/ideal constraints) before returning the converged rect.
    /// Intermediate `scale == 0.0` passes omit non-tight `min_w`/`min_h` so loose floor clamps do
    /// not interfere before final convergence (`P2-1`).
    pub(crate) fn run_measure_with_deferred_widths(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        constraints: SizeConstraints,
        ideal: bool,
        scale: f32,
    ) -> NvYogaRect {
        if self.deferred_width_count == 0 && self.post_width_resync_count == 0 {
            return self.invoke_yoga_measure_pass(store, root_yg, constraints, ideal, scale);
        }
        let tight_h = constraints.max_h.is_finite() && (constraints.max_h - constraints.min_h).abs() <= 1e-6;
        // Keep `min_w` active on intermediate passes so settled-width `calc(%)`/`aspect-ratio`
        // children see the floored root width; only drop loose `min_h` floor until final pass.
        let pass_constraints = |s: f32| {
            if s == 0.0 {
                SizeConstraints {
                    min_w: constraints.min_w,
                    max_w: constraints.max_w,
                    min_h: if tight_h { constraints.min_h } else { 0.0 },
                    max_h: constraints.max_h,
                }
            } else {
                constraints
            }
        };
        let _ = self.invoke_yoga_measure_pass(store, root_yg, pass_constraints(0.0), ideal, 0.0);
        let ran_final = if self.deferred_width_count > 0 {
            self.converge_root_deferred_widths(store, None, scale, |eng, s| {
                let _ = eng.invoke_yoga_measure_pass(store, root_yg, pass_constraints(s), ideal, s);
            })
        } else {
            self.run_post_width_resync_pass(store, None, Some(scale), |eng, s| {
                let _ = eng.invoke_yoga_measure_pass(store, root_yg, pass_constraints(s), ideal, s);
            })
        };
        if !ran_final {
            let _ = self.invoke_yoga_measure_pass(store, root_yg, constraints, ideal, scale);
        }
        // SAFETY: `root_yg` is a live owned Yoga node laid out in the pass above.
        unsafe { nv_yg_node_get_layout_rect(root_yg) }
    }

    /// Runs a localized Yoga subtree layout on `id` at `(width, height)`, restoring deferred-width
    /// descendants whose host is `id` or an ancestor of `id` before Pass 1 and converging nested
    /// fit-content hosts strictly inside `id`'s subtree top-down by depth (preserving
    /// `active_deferred_h` and `interaction`, zero steady-state allocations).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn calculate_subtree_with_deferred_widths(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        yg: YGNodeRef,
        width: f32,
        height: Option<f32>,
        clear_min_max: bool,
        restore_post_resync: bool,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> (f32, f32) {
        let mut stack = core::mem::take(&mut self.ph_scratch.dw_subtree_stack);
        let mut direct_children = core::mem::take(&mut self.ph_scratch.dw_direct_children);
        let mut nested_pending = core::mem::take(&mut self.ph_scratch.dw_pending);
        let mut level_hosts = core::mem::take(&mut self.ph_scratch.dw_hosts);
        let mut touched_hosts = core::mem::take(&mut self.ph_scratch.dw_touched_hosts);
        let mut calc_deferred = core::mem::take(&mut self.ph_scratch.dw_calc_deferred);
        let mut post_resync = core::mem::take(&mut self.ph_scratch.dw_post_resync);
        stack.clear();
        direct_children.clear();
        nested_pending.clear();
        touched_hosts.clear();
        calc_deferred.clear();
        post_resync.clear();

        if self.deferred_width_count > 0 || self.post_width_resync_count > 0 {
            for &c in store.children(id) {
                stack.push(c);
            }
            while let Some(cid) = stack.pop() {
                if !store.is_live(cid) || store.is_inline(cid) || self.top_layer.is_hoisted(cid) {
                    continue;
                }
                let Some(entry) = self.nodes.get(&cid) else {
                    continue;
                };
                if entry.is_display_none {
                    continue;
                }
                let mut has_deferred_w = false;
                if let Some(host) = entry.deferred_width_host
                    && store.is_live(host)
                    && self.nodes.get(&host).is_some_and(|e| !e.is_display_none)
                {
                    has_deferred_w = true;
                    if host != id && is_ancestor_of(store, id, host) {
                        nested_pending.push((node_depth(store, host), host, cid));
                    } else {
                        direct_children.push(cid);
                    }
                }
                if entry.ar_flex_resync
                    || (!has_deferred_w && (entry.definite_pct_calc || entry.ar_pct_cb_dep))
                {
                    post_resync.push((node_depth(store, cid), cid));
                }
                if !store.is_inline_context_root(cid) {
                    for &gc in store.children(cid) {
                        stack.push(gc);
                    }
                }
            }
        }

        let prev_calc_override = self.calc_override_width.replace((id, width));
        let _ = self.sync_node_props_with_deferred(
            store, id, None, None, Some((Some(width), height, clear_min_max)), interaction,
        );
        for &cid in &direct_children {
            let defer_nested = self
                .nodes
                .get(&cid)
                .is_some_and(|e| e.has_pct_calc_width || e.has_pct_ar_width)
                && {
                    let ctx = self.layout_ctx(store, interaction);
                    layout_parent_of(&ctx, cid) != Some(id)
                };
            if defer_nested {
                calc_deferred.push((node_depth(store, cid), cid));
            } else {
                let _ = self.sync_node_props_with_deferred(
                    store, cid, None, Some(true), None, interaction,
                );
            }
        }
        let scale = sanitize_scale_factor(viewport.scale_factor);
        let has_followups = !calc_deferred.is_empty() || !nested_pending.is_empty() || !post_resync.is_empty();
        let mut ran_final = !has_followups;
        self.invoke_yoga_subtree_pass(
            store, yg, width, height, if has_followups { 0.0 } else { scale }, interaction,
        );
        if !calc_deferred.is_empty() {
            let is_last = nested_pending.is_empty() && post_resync.is_empty();
            if self.resolve_nested_calc_levels(
                store, &mut calc_deferred, interaction, is_last.then_some(scale),
                &mut |eng, s| eng.invoke_yoga_subtree_pass(store, yg, width, height, s, interaction),
            ) {
                ran_final = true;
            }
        }
        if !nested_pending.is_empty() {
            nested_pending.sort_unstable_by_key(|&(d, h, c)| (d, h.index(), c.index()));
            let is_last = post_resync.is_empty();
            if self.converge_deferred_width_levels(
                store,
                &nested_pending,
                &mut level_hosts,
                &mut touched_hosts,
                &mut calc_deferred,
                interaction,
                is_last.then_some(scale),
                |eng, s| eng.invoke_yoga_subtree_pass(store, yg, width, height, s, interaction),
            ) {
                ran_final = true;
            }
        }
        if !post_resync.is_empty()
            && self.apply_post_width_resync_levels(
                store, &mut post_resync, interaction, Some(scale),
                &mut |eng, s| eng.invoke_yoga_subtree_pass(store, yg, width, height, s, interaction),
            )
        {
            ran_final = true;
        }
        if !ran_final {
            self.invoke_yoga_subtree_pass(store, yg, width, height, scale, interaction);
        }

        // SAFETY: `yg` is a live owned Yoga node after `calculate_layout`.
        let raw = unsafe { nv_yg_node_get_layout_rect(yg) };
        self.calc_override_width = prev_calc_override;

        for &(_, _, cid) in &nested_pending {
            let _ = self.sync_node_props_with_deferred(
                store, cid, None, Some(false), None, interaction,
            );
        }
        for &cid in &direct_children {
            let _ = self.sync_node_props_with_deferred(
                store, cid, None, Some(false), None, interaction,
            );
        }
        for &host in &touched_hosts {
            let _ = self.sync_node_props_with_deferred(store, host, None, None, None, interaction);
        }
        if restore_post_resync && !post_resync.is_empty() {
            let prev_pref = self.prefer_committed_rects;
            self.prefer_committed_rects = true;
            for &(_, cid) in &post_resync {
                let _ = self.sync_node_props_with_deferred(store, cid, None, None, None, interaction);
            }
            self.prefer_committed_rects = prev_pref;
        }

        self.ph_scratch.dw_subtree_stack = stack;
        self.ph_scratch.dw_direct_children = direct_children;
        self.ph_scratch.dw_pending = nested_pending;
        self.ph_scratch.dw_hosts = level_hosts;
        self.ph_scratch.dw_touched_hosts = touched_hosts;
        self.ph_scratch.dw_calc_deferred = calc_deferred;
        self.ph_scratch.dw_post_resync = post_resync;
        (raw.width, raw.height)
    }
}
