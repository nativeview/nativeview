//! Top-down depth-ordered settled-width convergence passes for [`YogaLayoutEngine`] (root layout,
//! `measure_root`, and localized subtree relayouts).

use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_layout::{SizeConstraints, is_ancestor_of, sanitize_scale_factor};
use nativeview_store::{NodeId, NodeStore};

use crate::ffi::{
    NvYogaRect, YGNodeRef, nv_yg_config_set_point_scale_factor, nv_yg_node_calculate_layout,
    nv_yg_node_get_layout_rect, nv_yg_node_measure_layout, nv_yg_node_set_fixed_size,
};
use crate::measure::ActiveYogaMeasureScope;
use crate::real::YogaLayoutEngine;
use crate::sizing::layout_parent_of;
use crate::width_sizing::node_depth;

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
        self.invoke_yoga_root_pass(store, root_yg, viewport, scale, interaction);
        if self.deferred_width_count > 0 {
            self.run_deferred_width_pass(store, root_yg, viewport, scale, interaction);
        } else if self.post_width_resync_count > 0 {
            self.run_post_width_resync_pass(store, interaction, |eng| {
                eng.invoke_yoga_root_pass(store, root_yg, viewport, scale, interaction);
            });
        }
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
        // SAFETY: `self.config` and `root_yg` are live owned Yoga handles; `_scope` stays live.
        unsafe {
            nv_yg_config_set_point_scale_factor(self.config, scale);
            nv_yg_node_set_fixed_size(root_yg, viewport.width, viewport.height);
            nv_yg_node_calculate_layout(root_yg, viewport.width, viewport.height);
        }
    }

    #[inline]
    fn invoke_yoga_measure_pass(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> NvYogaRect {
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
            None,
            self.active_root,
            self.root_width_is_fit_content,
            &self.measurer_panicked,
        );
        // SAFETY: `root_yg` and all descendants live inside `self` for the duration of this call;
        // `_scope` holds shared borrows until after `nv_yg_node_measure_layout` returns.
        unsafe {
            nv_yg_node_measure_layout(
                root_yg,
                constraints.min_w,
                constraints.max_w,
                constraints.min_h,
                constraints.max_h,
                u8::from(ideal),
            )
        }
    }

    #[inline]
    fn invoke_yoga_subtree_pass(
        &mut self,
        store: &NodeStore,
        yg: YGNodeRef,
        width: f32,
        height: Option<f32>,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) {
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
        let scale = sanitize_scale_factor(viewport.scale_factor);
        // SAFETY: `self.config` and `yg` are live owned Yoga handles; `_scope` stays live.
        unsafe {
            nv_yg_config_set_point_scale_factor(self.config, scale);
            nv_yg_node_calculate_layout(yg, width, height.unwrap_or(f32::NAN));
        }
    }

    /// Re-syncs `%`-bearing horizontal `calc(...)` and `%`-width `aspect-ratio` nodes grouped by
    /// node depth against their laid-out containing-block widths (zero allocations via scratch,
    /// preserving any active deferred width/height state).
    fn run_post_width_resync_pass(
        &mut self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
        mut run_pass: impl FnMut(&mut Self),
    ) {
        let mut resync_nodes = core::mem::take(&mut self.ph_scratch.dw_post_resync);
        resync_nodes.clear();
        for (&cid, entry) in &self.nodes {
            if (entry.definite_pct_calc || entry.ar_pct_cb_dep)
                && !entry.is_display_none
                && store.is_live(cid)
            {
                resync_nodes.push((node_depth(store, cid), cid));
            }
        }
        self.apply_post_width_resync_levels(store, &mut resync_nodes, interaction, &mut run_pass);
        self.ph_scratch.dw_post_resync = resync_nodes;
    }

    fn apply_post_width_resync_levels(
        &mut self,
        store: &NodeStore,
        resync_nodes: &mut [(usize, NodeId)],
        interaction: Option<&InteractionTracker>,
        run_pass: &mut impl FnMut(&mut Self),
    ) {
        if resync_nodes.is_empty() {
            return;
        }
        resync_nodes.sort_unstable_by_key(|&(d, cid)| (d, cid.index()));
        let mut ci = 0;
        while ci < resync_nodes.len() {
            let cd = resync_nodes[ci].0;
            let mut cj = ci;
            while cj < resync_nodes.len() && resync_nodes[cj].0 == cd {
                let cid = resync_nodes[cj].1;
                let _ = self.sync_node_props_with_deferred(store, cid, None, None, None, interaction);
                cj += 1;
            }
            run_pass(self);
            ci = cj;
        }
    }

    /// Resolves deferred nested `calc(%)` children grouped by node depth, running `run_pass`
    /// after each depth so inner `calc(%)` children always read their `%`-width wrapper's freshly
    /// settled width (`P2a`, `P2b`).
    fn resolve_nested_calc_levels(
        &mut self,
        store: &NodeStore,
        calc_deferred: &mut [(usize, NodeId)],
        interaction: Option<&InteractionTracker>,
        run_pass: &mut impl FnMut(&mut Self),
    ) {
        if calc_deferred.is_empty() {
            return;
        }
        calc_deferred.sort_unstable_by_key(|&(d, cid)| (d, cid.index()));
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
            run_pass(self);
            ci = cj;
        }
    }

    /// Runs top-down depth-ordered convergence over sorted `(depth, host, cid)` entries in
    /// `pending`, invoking `run_pass` once per distinct depth level (plus nested `calc(%)`
    /// child-depth passes when a `calc(%)` child sits inside a `%`-width wrapper), appending
    /// every locked host into `touched_hosts`.
    #[allow(clippy::too_many_arguments)]
    fn converge_deferred_width_levels(
        &mut self,
        store: &NodeStore,
        pending: &[(usize, NodeId, NodeId)],
        level_hosts: &mut Vec<(NodeId, f32)>,
        touched_hosts: &mut Vec<NodeId>,
        calc_deferred: &mut Vec<(usize, NodeId)>,
        interaction: Option<&InteractionTracker>,
        mut run_pass: impl FnMut(&mut Self),
    ) {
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
                let _ = self.sync_node_props_with_deferred(
                    store,
                    host,
                    None,
                    None,
                    Some((Some(settled_w), None, true)),
                    interaction,
                );
                touched_hosts.push(host);
            }
            calc_deferred.clear();
            for &(_, host, cid) in &pending[i..j] {
                let defer_calc = self.nodes.get(&cid).is_some_and(|e| e.has_pct_calc_width) && {
                    let ctx = self.layout_ctx(store, interaction);
                    layout_parent_of(&ctx, cid) != Some(host)
                };
                if defer_calc {
                    calc_deferred.push((node_depth(store, cid), cid));
                } else {
                    let _ = self.sync_node_props_with_deferred(
                        store, cid, None, Some(true), None, interaction,
                    );
                }
            }
            run_pass(self);
            self.resolve_nested_calc_levels(store, calc_deferred, interaction, &mut run_pass);
            i = j;
        }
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

    /// Top-down depth-ordered convergence for fit-content hosts: each depth level locks its
    /// settled hosts (preserving any deferred props restored at outer levels), restores only that
    /// level's direct deferred children, and runs one Yoga root pass. Reuses `ph_scratch` for
    /// zero steady-state heap allocations.
    fn run_deferred_width_pass(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        viewport: Viewport,
        scale: f32,
        interaction: Option<&InteractionTracker>,
    ) {
        let mut pending = core::mem::take(&mut self.ph_scratch.dw_pending);
        let mut level_hosts = core::mem::take(&mut self.ph_scratch.dw_hosts);
        let mut touched_hosts = core::mem::take(&mut self.ph_scratch.dw_touched_hosts);
        let mut calc_deferred = core::mem::take(&mut self.ph_scratch.dw_calc_deferred);
        touched_hosts.clear();
        self.collect_pending_deferred_widths(store, &mut pending);
        if !pending.is_empty() {
            pending.sort_unstable_by_key(|&(d, h, c)| (d, h.index(), c.index()));
            self.converge_deferred_width_levels(
                store,
                &pending,
                &mut level_hosts,
                &mut touched_hosts,
                &mut calc_deferred,
                interaction,
                |eng| eng.invoke_yoga_root_pass(store, root_yg, viewport, scale, interaction),
            );
            if self.post_width_resync_count > 0 {
                self.run_post_width_resync_pass(store, interaction, |eng| {
                    eng.invoke_yoga_root_pass(store, root_yg, viewport, scale, interaction);
                });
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
        }
        self.ph_scratch.dw_pending = pending;
        self.ph_scratch.dw_hosts = level_hosts;
        self.ph_scratch.dw_touched_hosts = touched_hosts;
        self.ph_scratch.dw_calc_deferred = calc_deferred;
    }

    /// Runs `measure_root` on `root_yg`, converging any deferred fit-content hosts (including
    /// `root` itself under loose/ideal constraints) before returning the converged rect.
    pub(crate) fn run_measure_with_deferred_widths(
        &mut self,
        store: &NodeStore,
        root_yg: YGNodeRef,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> NvYogaRect {
        let mut raw = self.invoke_yoga_measure_pass(store, root_yg, constraints, ideal);
        if self.deferred_width_count == 0 {
            if self.post_width_resync_count > 0 {
                self.run_post_width_resync_pass(store, None, |eng| {
                    let _ = eng.invoke_yoga_measure_pass(store, root_yg, constraints, ideal);
                });
                // SAFETY: `root_yg` is a live owned Yoga node laid out in the pass above.
                raw = unsafe { nv_yg_node_get_layout_rect(root_yg) };
            }
            return raw;
        }
        let mut pending = core::mem::take(&mut self.ph_scratch.dw_pending);
        let mut level_hosts = core::mem::take(&mut self.ph_scratch.dw_hosts);
        let mut touched_hosts = core::mem::take(&mut self.ph_scratch.dw_touched_hosts);
        let mut calc_deferred = core::mem::take(&mut self.ph_scratch.dw_calc_deferred);
        touched_hosts.clear();
        self.collect_pending_deferred_widths(store, &mut pending);
        if !pending.is_empty() {
            pending.sort_unstable_by_key(|&(d, h, c)| (d, h.index(), c.index()));
            self.converge_deferred_width_levels(
                store,
                &pending,
                &mut level_hosts,
                &mut touched_hosts,
                &mut calc_deferred,
                None,
                |eng| {
                    let _ = eng.invoke_yoga_measure_pass(store, root_yg, constraints, ideal);
                },
            );
            if self.post_width_resync_count > 0 {
                self.run_post_width_resync_pass(store, None, |eng| {
                    let _ = eng.invoke_yoga_measure_pass(store, root_yg, constraints, ideal);
                });
            }
            // SAFETY: `root_yg` is a live owned Yoga node laid out in the converged pass above.
            raw = unsafe { nv_yg_node_get_layout_rect(root_yg) };
            for &(_, _, cid) in &pending {
                let _ = self.sync_node_props_with_deferred(store, cid, None, Some(false), None, None);
            }
            for &host in &touched_hosts {
                let _ = self.sync_node_props_with_deferred(store, host, None, None, None, None);
            }
        } else if self.post_width_resync_count > 0 {
            self.run_post_width_resync_pass(store, None, |eng| {
                let _ = eng.invoke_yoga_measure_pass(store, root_yg, constraints, ideal);
            });
            // SAFETY: `root_yg` is a live owned Yoga node laid out in the pass above.
            raw = unsafe { nv_yg_node_get_layout_rect(root_yg) };
        }
        self.ph_scratch.dw_pending = pending;
        self.ph_scratch.dw_hosts = level_hosts;
        self.ph_scratch.dw_touched_hosts = touched_hosts;
        self.ph_scratch.dw_calc_deferred = calc_deferred;
        raw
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
                if let Some(host) = entry.deferred_width_host
                    && store.is_live(host)
                    && self.nodes.get(&host).is_some_and(|e| !e.is_display_none)
                {
                    if host != id && is_ancestor_of(store, id, host) {
                        nested_pending.push((node_depth(store, host), host, cid));
                    } else {
                        direct_children.push(cid);
                    }
                } else if entry.definite_pct_calc || entry.ar_pct_cb_dep {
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
            let defer_calc = self.nodes.get(&cid).is_some_and(|e| e.has_pct_calc_width) && {
                let ctx = self.layout_ctx(store, interaction);
                layout_parent_of(&ctx, cid) != Some(id)
            };
            if defer_calc {
                calc_deferred.push((node_depth(store, cid), cid));
            } else {
                let _ = self.sync_node_props_with_deferred(
                    store, cid, None, Some(true), None, interaction,
                );
            }
        }
        self.invoke_yoga_subtree_pass(store, yg, width, height, viewport, interaction);
        self.resolve_nested_calc_levels(store, &mut calc_deferred, interaction, &mut |eng| {
            eng.invoke_yoga_subtree_pass(store, yg, width, height, viewport, interaction);
        });

        if !nested_pending.is_empty() {
            nested_pending.sort_unstable_by_key(|&(d, h, c)| (d, h.index(), c.index()));
            self.converge_deferred_width_levels(
                store,
                &nested_pending,
                &mut level_hosts,
                &mut touched_hosts,
                &mut calc_deferred,
                interaction,
                |eng| eng.invoke_yoga_subtree_pass(store, yg, width, height, viewport, interaction),
            );
        }
        if !post_resync.is_empty() {
            self.apply_post_width_resync_levels(store, &mut post_resync, interaction, &mut |eng| {
                eng.invoke_yoga_subtree_pass(store, yg, width, height, viewport, interaction);
            });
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
