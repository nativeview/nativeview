//! Yoga node property/child synchronization, subtree seeding, and box-tree typography propagation
//! for [`YogaLayoutEngine`].

mod children;
mod delta;
mod placeholders;

use nativeview_engine::InteractionTracker;
use nativeview_layout::{MAX_TREE_DEPTH, ResolvedTextStyle, resolve_inherited_text};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::list_marker::{is_list_marker, resolve_inherited_list_style};
use nativeview_tables::tables::{BoxBorders, Direction, Display, Layout, ListStylePosition, Scroll, Visual};

use crate::ffi::{
    encode_display, NvYogaLayoutExt, NvYogaLayoutProps, nv_yg_config_set_point_scale_factor,
    nv_yg_node_apply_layout, nv_yg_node_apply_layout_ext, nv_yg_node_calculate_layout,
    nv_yg_node_get_layout_rect, nv_yg_node_mark_dirty, nv_yg_node_new_with_config,
    nv_yg_node_set_children,
};
use crate::measure::{ActiveYogaMeasureScope, YogaNodeEntry};
use crate::overlay_fit::outside_lengths;
use crate::overlay_sync::has_yoga_box_children;
use crate::real::YogaLayoutEngine;
use crate::sizing::{
    apply_indefinite_pct_height, clipped_container_needs_scroll_overflow,
    preserve_scroll_child_intrinsic_size, static_node_forms_containing_block,
};
use crate::width_sizing::apply_deferred_fit_content_width;

impl YogaLayoutEngine {
    pub(crate) fn ensure_node(&mut self, store: &NodeStore, id: NodeId, epoch: u32) -> bool {
        self.ensure_node_with_state(store, id, epoch, None, 0.0)
    }

    pub(crate) fn ensure_node_with_state(
        &mut self, store: &NodeStore, id: NodeId, epoch: u32,
        interaction: Option<&InteractionTracker>, fallback_w: f32,
    ) -> bool {
        if store.is_inline(id) { return false; }
        if let Some(entry) = self.nodes.get(&id) {
            if epoch != 0 && entry.synced_epoch == epoch { return true; }
        } else {
            // SAFETY: `self.config` is a live `YGConfigRef` owned by `self`.
            let yg_node = unsafe { nv_yg_node_new_with_config(self.config) };
            if yg_node.is_null() { self.layout_dirty = true; return false; }
            let mut entry = YogaNodeEntry::new(yg_node);
            if let Some(inter) = interaction {
                (entry.state_display, entry.state_insets) = self.resolve_state_props(store, id, inter, fallback_w);
            }
            self.nodes.insert(id, entry);
        }
        self.sync_node_props_with_interaction(store, id, epoch, interaction);
        true
    }

    /// Applies the Yoga props of `id`, and returns them.
    pub(crate) fn sync_node_props(
        &mut self, store: &NodeStore, id: NodeId, epoch: u32,
    ) -> Option<(NvYogaLayoutProps, NvYogaLayoutExt)> {
        self.sync_node_props_impl(store, id, epoch, (false, false), None, None)
    }

    pub(crate) fn sync_node_props_with_interaction(
        &mut self, store: &NodeStore, id: NodeId, epoch: u32, interaction: Option<&InteractionTracker>,
    ) {
        let _ = self.sync_node_props_impl(store, id, epoch, (false, false), None, interaction);
    }

    /// Re-applies Yoga layout props for a deferred stretched-row `%`-height descendant.
    pub(crate) fn sync_node_props_deferred(&mut self, store: &NodeStore, id: NodeId, allow_deferred: bool) {
        let _ = self.sync_node_props_impl(store, id, 0, (allow_deferred, false), None, None);
    }

    /// Re-applies Yoga layout props for a deferred fit-content `%`-width descendant.
    pub(crate) fn sync_node_props_deferred_width(
        &mut self, store: &NodeStore, id: NodeId, allow_deferred_w: bool, interaction: Option<&InteractionTracker>,
    ) {
        let _ = self.sync_node_props_impl(store, id, 0, (false, allow_deferred_w), None, interaction);
    }

    /// Applies full synced Yoga props (preserving folded padding/border/state insets) with
    /// temporary width/height overrides of the border box for localized subtree relayout.
    pub(crate) fn sync_node_props_with_size_override(
        &mut self, store: &NodeStore, id: NodeId, known_w: Option<f32>, known_h: Option<f32>, clear_min_max: bool,
    ) {
        self.sync_node_props_with_size_override_interaction(store, id, known_w, known_h, clear_min_max, None);
    }

    pub(crate) fn sync_node_props_with_size_override_interaction(
        &mut self, store: &NodeStore, id: NodeId, known_w: Option<f32>, known_h: Option<f32>,
        clear_min_max: bool, interaction: Option<&InteractionTracker>,
    ) {
        let _ = self.sync_node_props_impl(store, id, 0, (false, false), Some((known_w, known_h, clear_min_max)), interaction);
    }

    fn sync_node_props_impl(
        &mut self, store: &NodeStore, id: NodeId, epoch: u32, (allow_deferred, allow_deferred_w): (bool, bool),
        size_override: Option<(Option<f32>, Option<f32>, bool)>,
        interaction: Option<&InteractionTracker>,
    ) -> Option<(NvYogaLayoutProps, NvYogaLayoutExt)> {
        if store.is_inline(id) { return None; }
        let resolved_resp = self.resolve_node_responsive(store, id, interaction);
        let cq_basis = self.cq_basis_of(id);
        let media_env = self.resp.media_env;
        let has_base_pct = match resolved_resp.as_ref() {
            Some(r) => {
                let l = store.row_from_words::<Layout>(&r.layout_words);
                l.padding_left().is_percent() || l.padding_right().is_percent()
                    || l.padding_top().is_percent() || l.padding_bottom().is_percent()
            }
            None => store.try_row::<Layout>(id).is_some_and(|l| {
                l.padding_left().is_percent() || l.padding_right().is_percent()
                    || l.padding_top().is_percent() || l.padding_bottom().is_percent()
            }),
        };
        let cached_pct = self.nodes.get(&id).and_then(|e| e.resolved_pct_insets);
        let fallback_pct = (has_base_pct && cached_pct.is_none()).then(|| {
            let fb = self.last_pass.map_or(0.0, |(_, vw, _, _)| vw);
            let cb_w = self.containing_block_width_laid_out(store, id, fb, interaction);
            let env = crate::responsive::display_env_of(&self.resp, interaction);
            nativeview_layout::StyleCascade { responsive: &env, interaction, inert: None }
                .paragraph_content_insets(store, id, cb_w)
        });
        let eff_display_env = crate::responsive::display_env_of(&self.resp, interaction).display(store, id);
        let rtl = self.resolved_rtl.get(id.index()).copied().unwrap_or(false);
        let entry = self.nodes.get_mut(&id)?;
        if !has_base_pct { entry.resolved_pct_insets = None; }
        let mut eff_display = if let Some(ref r) = resolved_resp {
            if r.show_on_hidden { Display::None }
            else { eff_display_env }
        } else {
            entry.state_display.unwrap_or(eff_display_env)
        };
        if id == self.active_root && eff_display == Display::Contents { eff_display = Display::Flex; }
        let (hidden_node, is_contents) = (eff_display == Display::None, eff_display == Display::Contents);
        let hoisted_overlay = !self.dry_run && self.top_layer.is_hoisted(id);
        (entry.is_hoisted_overlay, entry.is_display_contents, entry.is_display_none) = (hoisted_overlay, is_contents, hidden_node);
        let (layout, visual, scroll) = (store.try_row::<Layout>(id), store.try_row::<Visual>(id), store.try_row::<Scroll>(id));
        let (mut props, mut ext, resp_borders) = if let Some(ref r) = resolved_resp {
            let (p, e, b) = crate::responsive::yoga_props_from_resolved(store, r, &media_env, cq_basis, rtl);
            (p, e, Some(b))
        } else {
            let mut p = layout.as_ref().map_or(
                NvYogaLayoutProps { flex_shrink: 1.0, ..Default::default() },
                NvYogaLayoutProps::from_store_layout,
            );
            let mut e = NvYogaLayoutExt::from_store(layout.as_ref(), visual.as_ref(), scroll.as_ref());
            if let Some(ref l) = layout && (self.resp.active() || !l.calc_exprs().is_none()) {
                crate::responsive::apply_env_lengths(
                    store, l, None, &media_env, cq_basis, &mut p, &mut e,
                );
            }
            (p, e, None)
        };
        let preserve = !hoisted_overlay && preserve_scroll_child_intrinsic_size(store, &self.top_layer, id);
        entry.shrink_preserved = preserve;
        if props.flex_shrink > 0.0 && preserve { props.flex_shrink = 0.0; }
        let (cleared, deferred_host) = apply_indefinite_pct_height(
            store, &self.top_layer, self.active_root, id, hoisted_overlay, allow_deferred, &mut props, &mut ext,
        );
        let (cleared_w, deferred_w_host) = apply_deferred_fit_content_width(
            store, &self.top_layer, self.active_root, id, hoisted_overlay, allow_deferred_w, &mut props, &mut ext,
        );
        if clipped_container_needs_scroll_overflow(
            store,
            &self.top_layer,
            self.active_root,
            id,
            layout.as_ref(),
            visual.as_ref(),
            scroll.as_ref(),
            &props,
            &ext,
        ) {
            ext.overflow = 2;
        }
        entry.pct_height_indefinite = cleared;
        if !allow_deferred && !allow_deferred_w && size_override.is_none() {
            match (entry.deferred_stretch_host.is_some(), deferred_host.is_some()) {
                (false, true) => self.deferred_stretch_count += 1,
                (true, false) => self.deferred_stretch_count = self.deferred_stretch_count.saturating_sub(1),
                _ => {}
            }
            entry.deferred_stretch_host = deferred_host;
            entry.pct_width_deferred = cleared_w;
            match (entry.deferred_width_host.is_some(), deferred_w_host.is_some()) {
                (false, true) => self.deferred_width_count += 1,
                (true, false) => self.deferred_width_count = self.deferred_width_count.saturating_sub(1),
                _ => {}
            }
            entry.deferred_width_host = deferred_w_host;
        }
        if let Some(ref r) = resolved_resp {
            let l = store.row_from_words::<Layout>(&r.layout_words);
            props.apply_padding_insets(
                &mut ext, l.padding_inline_logical(), rtl,
                l.padding_phys_left(), l.padding_phys_right(),
            );
        } else if let Some(ref l) = layout {
            props.apply_padding_insets(
                &mut ext, l.padding_inline_logical(), rtl,
                l.padding_phys_left(), l.padding_phys_right(),
            );
        }
        if let Some((il, it, ir, ib)) = entry.state_insets.or(entry.resolved_pct_insets).or(fallback_pct) {
            (props.pad_left, props.pad_top, props.pad_right, props.pad_bottom) = (il, it, ir, ib);
            (ext.has_pad_start, ext.has_pad_end, ext.pad_start, ext.pad_end) = (0, 0, 0.0, 0.0);
            ext.border_width = 0.0;
        } else if let Some([bt, br, bbot, bl]) = resp_borders {
            if bt == br && br == bbot && bbot == bl {
                ext.border_width = bt;
            } else {
                if ext.has_pad_start != 0 || ext.has_pad_end != 0 {
                    let (pl, pr) = if rtl { (ext.pad_end, ext.pad_start) } else { (ext.pad_start, ext.pad_end) };
                    (props.pad_left, props.pad_right) = (pl, pr);
                    (ext.has_pad_start, ext.has_pad_end, ext.pad_start, ext.pad_end) = (0, 0, 0.0, 0.0);
                }
                (props.pad_top, props.pad_right, props.pad_bottom, props.pad_left) =
                    (props.pad_top + bt, props.pad_right + br, props.pad_bottom + bbot, props.pad_left + bl);
                ext.border_width = 0.0;
            }
        } else if let Some(ref vis) = visual {
            let bb = (!vis.box_borders().is_none())
                .then(|| store.resource::<BoxBorders>(vis.box_borders()).map(|v| v.to_owned()))
                .flatten();
            let [bt, br, bbot, bl] = BoxBorders::resolve_layout_widths(
                vis.border_width(), vis.border_style(), bb.as_ref(), rtl,
            );
            if bt == br && br == bbot && bbot == bl {
                ext.border_width = bt;
            } else {
                if ext.has_pad_start != 0 || ext.has_pad_end != 0 {
                    let (pl, pr) = if rtl { (ext.pad_end, ext.pad_start) } else { (ext.pad_start, ext.pad_end) };
                    (props.pad_left, props.pad_right) = (pl, pr);
                    (ext.has_pad_start, ext.has_pad_end, ext.pad_start, ext.pad_end) = (0, 0, 0.0, 0.0);
                }
                (props.pad_top, props.pad_right, props.pad_bottom, props.pad_left) =
                    (props.pad_top + bt, props.pad_right + br, props.pad_bottom + bbot, props.pad_left + bl);
                ext.border_width = 0.0;
            }
        }
        let forms_cb = resolved_resp.as_ref().map_or_else(
            || static_node_forms_containing_block(store, id),
            |r| r.has_transform || store.try_row::<nativeview_tables::tables::Accessibility>(id)
                .is_some_and(|a| a.role() == Some(nativeview_tables::tables::AriaRole::ListItem)),
        );
        entry.forms_cb = forms_cb;
        ext.display = encode_display(eff_display);
        if !hidden_node && !is_contents {
            if hoisted_overlay {
                ext.position_mode = 1;
            } else if ext.position_mode == 0 && forms_cb {
                ext.position_mode = 4;
            }
        }
        if !hidden_node
            && is_list_marker(store, id)
            && resolve_inherited_list_style(store, id).position == ListStylePosition::Outside
        {
            // An outside `::marker` hangs before its item's inline-start edge, on the first line
            // (the same box `StyleCascade::effective_box` and the Taffy engine give it).
            ext.position_mode = 1;
            (ext.top_tag, ext.top_val, ext.bottom_tag) = (1, 0.0, 0);
            let rtl = self.resolved_rtl.get(id.index()).copied().unwrap_or(false);
            let (hang, free) = ((2, 100.0), (0, 0.0));
            ((ext.left_tag, ext.left_val), (ext.right_tag, ext.right_val)) =
                if rtl { (hang, free) } else { (free, hang) };
        }
        if let Some((kw, kh, clear_mm)) = size_override {
            let outside = outside_lengths(&props, &ext);
            if let Some(w) = kw {
                props.width_tag = 1;
                props.width_val = (w - outside.width).max(0.0);
                if clear_mm { (props.min_width_tag, props.max_width_tag) = (0, 0); }
            }
            if let Some(h) = kh {
                props.height_tag = 1;
                props.height_val = (h - outside.height).max(0.0);
                if clear_mm { (props.min_height_tag, props.max_height_tag) = (0, 0); }
            }
            if ext.direction == 0 && self.resolved_rtl.get(id.index()).copied().unwrap_or(false) {
                ext.direction = 2;
            }
        }
        // SAFETY: `entry.yg_node` is a valid Yoga node owned by `self.nodes`.
        unsafe {
            nv_yg_node_apply_layout(entry.yg_node, &props);
            nv_yg_node_apply_layout_ext(entry.yg_node, &ext);
        }

        let is_para = store.is_inline_context_root(id);
        let has_box_children = has_yoga_box_children(
            store, &self.top_layer, self.dry_run, self.active_root, &self.hoisted_overlays, id,
        );
        let has_leaf_hook = !is_para && !has_box_children && !self.measure_hooks.is_empty()
            && (store.node_tables(id).raw() & self.measure_hooks.registered_mask()) != 0;
        if is_para {
            if !entry.is_paragraph {
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nv_yg_node_set_children(entry.yg_node, std::ptr::null(), 0) };
                entry.is_paragraph = true;
            }
            if !entry.measure_attached {
                entry.attach_measure_hook(id);
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
            }
        } else if has_leaf_hook {
            entry.is_paragraph = false;
            if !entry.measure_attached { entry.attach_measure_hook(id); }
            // SAFETY: `entry.yg_node` is a live owned Yoga node whose leaf hook table may have changed.
            unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
        } else if entry.is_paragraph || entry.measure_hook.is_some() {
            entry.is_paragraph = false;
            entry.detach_and_free_measure_state();
        }
        if epoch != 0 { entry.synced_epoch = epoch; }
        Some((props, ext))
    }

    /// Propagates inherited `Typography` + `Direction` from `root` down the box tree (stopping at
    /// paragraph roots) into [`ParagraphStore`].
    pub(crate) fn propagate_typography(
        &mut self, store: &NodeStore, root: NodeId, interaction: Option<&InteractionTracker>,
    ) {
        if !self.typo_dirty { return; }
        self.typo_dirty = false;
        self.ensure_inherit_capacity(store.capacity());
        self.typo_stack.clear();
        self.typo_stack.push((root, false, ResolvedTextStyle::default(), 0));
        let resp_active = self.resp.active();

        while let Some((id, parent_rtl, parent_text, depth)) = self.typo_stack.pop() {
            if depth > MAX_TREE_DEPTH || !store.is_live(id) { continue; }
            let idx = id.index();
            let own_dir = if resp_active {
                crate::responsive::display_env_of(&self.resp, interaction).own_direction(store, id)
            } else {
                store.try_row::<Layout>(id).map_or(Direction::Inherit, |l| l.direction())
            };
            let rtl = match own_dir {
                Direction::Inherit => parent_rtl,
                Direction::Ltr => false,
                Direction::Rtl => true,
            };
            let resolved_text = if resp_active {
                let scopes = &self.resp.container_scopes;
                let records = &self.resp.container_records;
                let lookup = |n: NodeId| {
                    nativeview_layout::responsive::scope::committed_container_scope(scopes, n)
                };
                let resp_env = nativeview_layout::ResponsiveTextEnv::new(
                    &self.resp.media_env, &lookup, Some(records),
                );
                nativeview_layout::responsive::text::responsive_inherited_text(
                    store, id, parent_text, interaction, resp_env,
                )
            } else {
                resolve_inherited_text(store, id, parent_text)
            };
            if store.is_inline(id) {
                self.resolved_rtl[idx] = rtl;
                self.resolved_text[idx] = resolved_text;
                for &child in store.children(id).iter().rev() {
                    self.typo_stack.push((child, rtl, resolved_text, depth + 1));
                }
                continue;
            }
            let prev_rtl = self.resolved_rtl[idx];
            self.resolved_rtl[idx] = rtl;
            self.resolved_text[idx] = resolved_text;
            if prev_rtl != rtl
                && (store.try_row::<Layout>(id).is_some_and(|l| l.padding_phys_left() > 0.0 || l.padding_phys_right() > 0.0)
                    || store.try_row::<Visual>(id).is_some_and(|v| !v.box_borders().is_none()))
            {
                self.sync_node_props_with_interaction(store, id, 0, interaction);
                self.layout_dirty = true;
            }
            if store.is_inline_context_root(id) {
                let (layout_changed, _) = if resp_active {
                    let scopes = &self.resp.container_scopes;
                    let records = &self.resp.container_records;
                    let lookup = |n: NodeId| {
                        nativeview_layout::responsive::scope::committed_container_scope(scopes, n)
                    };
                    let resp_env = nativeview_layout::ResponsiveTextEnv::new(
                        &self.resp.media_env, &lookup, Some(records),
                    );
                    self.paragraphs.sync_inherited_paragraph(
                        store, id, parent_text, parent_rtl, interaction, Some(resp_env),
                    )
                } else {
                    self.paragraphs.sync_inherited_paragraph(
                        store, id, parent_text, parent_rtl, interaction, None,
                    )
                };
                if layout_changed { self.mark_paragraph_dirty(id); }
            }
            if depth < MAX_TREE_DEPTH {
                for &child in store.children(id).iter().rev() {
                    self.typo_stack.push((child, rtl, resolved_text, depth + 1));
                }
            }
        }
    }

    /// Iteratively seeds `root` and all live box descendants up to [`MAX_TREE_DEPTH`].
    pub(crate) fn sync_subtree_if_unseen_with_env(&mut self, store: &NodeStore, root: NodeId) {
        self.sync_subtree_if_unseen_with_state(store, root, None, 0.0);
    }

    pub(crate) fn sync_subtree_if_unseen_with_state(
        &mut self, store: &NodeStore, root: NodeId,
        interaction: Option<&InteractionTracker>, fallback_w: f32,
    ) {
        let epoch = self.next_sync_epoch();
        self.sync_stack.clear();
        self.sync_stack.push((root, 0, false));
        while let Some((id, depth, children_pushed)) = self.sync_stack.pop() {
            if depth > MAX_TREE_DEPTH || !store.is_live(id) || store.is_inline(id) { continue; }
            if children_pushed {
                self.sync_children_of(store, id, epoch, interaction);
                continue;
            }
            if !self.ensure_node_with_state(store, id, epoch, interaction, fallback_w) { continue; }
            if store.is_inline_context_root(id) {
                if depth < MAX_TREE_DEPTH {
                    let stack = &mut self.sync_stack;
                    store.for_each_box_child_rev(id, |c| stack.push((c, depth + 1, false)));
                }
                continue;
            }
            let children = store.children(id);
            if !children.is_empty() && depth < MAX_TREE_DEPTH {
                self.sync_stack.push((id, depth, true));
                for &child in children.iter().rev() {
                    if !store.is_inline(child) { self.sync_stack.push((child, depth + 1, false)); }
                }
            } else {
                self.sync_children_of(store, id, epoch, interaction);
            }
        }
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn resolve_state_props(
        &self, store: &NodeStore, id: NodeId, interaction: &InteractionTracker, fallback_w: f32,
    ) -> (Option<Display>, Option<(f32, f32, f32, f32)>) {
        let env = crate::responsive::display_env_of(&self.resp, Some(interaction));
        let display = nativeview_layout::state_rules_patch_box(store, id).then(|| env.display(store, id));
        let cascade = nativeview_layout::StyleCascade {
            responsive: &env, interaction: Some(interaction), inert: None,
        };
        let mut active_insets = false;
        cascade.visit(store, id, |_, pv| {
            active_insets |= pv.get_prop(Layout::PADDING_LEFT).is_some()
                || pv.get_prop(Layout::PADDING_RIGHT).is_some()
                || pv.get_prop(Layout::PADDING_TOP).is_some()
                || pv.get_prop(Layout::PADDING_BOTTOM).is_some()
                || pv.get_prop(Layout::PADDING_INLINE_LOGICAL).is_some()
                || pv.get_prop(Layout::PADDING_PHYS_LEFT).is_some()
                || pv.get_prop(Layout::PADDING_PHYS_RIGHT).is_some()
                || pv.get_prop(Visual::BORDER_WIDTH).is_some()
                || pv.get_prop(Visual::BORDER_STYLE).is_some()
                || pv.get_res_id(Visual::BOX_BORDERS).is_some();
        });
        let insets = active_insets.then(|| {
            let cb_w = self.containing_block_width_estimate(store, id, fallback_w, Some(interaction));
            cascade.paragraph_content_insets(store, id, cb_w)
        });
        (display, insets)
    }

    /// Re-resolves `id`'s pseudo-state `display`, `order`, and active padding/border insets so
    /// focus/hover rules update Yoga props while clearing `state_insets` to `None` when inactive.
    pub(crate) fn refresh_state_display(&mut self, store: &NodeStore, id: NodeId, interaction: &InteractionTracker) -> bool {
        if !store.is_live(id) || store.is_inline(id) { return false; }
        let order_patched = nativeview_tables::interaction::style_rules_of(store, id)
            .is_some_and(|r| r.iter().any(|rv| rv.predicate.has_state() && rv.patch.get_prop(Layout::ORDER).is_some()));
        let fallback_w = self.last_pass.map_or(0.0, |(_, vw, _, _)| vw);
        let (display, next_insets) = self.resolve_state_props(store, id, interaction, fallback_w);
        let (mut disp_changed, mut insets_changed, mut had_order) = (false, false, false);
        if let Some(entry) = self.nodes.get_mut(&id) {
            had_order = entry.had_state_order;
            entry.had_state_order = order_patched;
            if entry.state_display != display { entry.state_display = display; disp_changed = true; }
            if entry.state_insets != next_insets { entry.state_insets = next_insets; insets_changed = true; }
        }
        if disp_changed || insets_changed {
            self.sync_node_props_with_interaction(store, id, 0, Some(interaction));
            if insets_changed { self.mark_paragraph_dirty(id); }
            if disp_changed && !store.is_inline_context_root(id) && !store.children(id).is_empty() {
                self.sync_children_of(store, id, 0, Some(interaction));
            }
            self.layout_dirty = true;
        }
        if order_patched || had_order || disp_changed {
            let mut cur = store.parent(id);
            for _ in 0..MAX_TREE_DEPTH {
                let Some(p) = cur.filter(|&p| store.is_live(p)) else { break };
                if !self.nodes.get(&p).is_some_and(|e| e.is_display_contents) {
                    if !store.is_inline(p) && !store.is_inline_context_root(p) {
                        self.sync_children_of(store, p, 0, Some(interaction));
                        self.layout_dirty = true;
                    }
                    break;
                }
                cur = store.parent(p).filter(|&gp| gp != p);
            }
        }
        disp_changed || insets_changed
    }

    pub(crate) fn mark_paragraph_dirty(&mut self, pid: NodeId) {
        if let Some(entry) = self.nodes.get(&pid) && entry.measure_attached {
            self.layout_dirty = true;
            // SAFETY: `entry.yg_node` is a live owned Yoga node.
            unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
        }
    }

    pub(crate) fn prelayout_placeholder_widgets(&mut self, store: &NodeStore, root_avail_w: f32, scale: f32, use_laid_out_para_width: bool) -> bool {
        self.prelayout_placeholder_widgets_with_interaction(store, root_avail_w, scale, use_laid_out_para_width, None)
    }

    pub(crate) fn prelayout_placeholder_widgets_with_interaction(
        &mut self, store: &NodeStore, root_avail_w: f32, scale: f32, use_laid_out_para_width: bool, interaction: Option<&InteractionTracker>,
    ) -> bool {
        use nativeview_abi::{TextRunFlags, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS};
        let mut roots = core::mem::take(&mut self.ph_scratch.prelayout_roots);
        roots.clear();
        for s in self.paragraphs.spans() {
            if (s.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) == 0 { continue; }
            let (mut d, mut cur) = (0usize, store.parent(s.owner_node_id));
            while let Some(p) = cur { d += 1; if d >= MAX_TREE_DEPTH { break; } cur = store.parent(p).filter(|&gp| gp != p); }
            roots.push((d, s.owner_node_id));
        }
        if roots.is_empty() { self.ph_scratch.prelayout_roots = roots; return false; }
        roots.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        let (mut avail_chain, mut wids, mut sizes) = (
            core::mem::take(&mut self.ph_scratch.avail_chain),
            core::mem::take(&mut self.ph_scratch.wids),
            core::mem::take(&mut self.ph_scratch.sizes),
        );
        let mut any_changed = false;
        for &(_, pid) in &roots {
            let avail_w = if use_laid_out_para_width && let Some(p_yg) = self.nodes.get(&pid).map(|e| e.yg_node) {
                // SAFETY: `p_yg` is a live owned Yoga node already laid out in the initial pass.
                let pr = unsafe { nv_yg_node_get_layout_rect(p_yg) };
                if pr.width.is_finite() && pr.width > 0.0 {
                    let cb_w = self.containing_block_width_laid_out(store, pid, root_avail_w, interaction);
                    let (pl, _, pr_in, _) = paragraph_content_insets_yoga(&self.resp, store, pid, cb_w, interaction);
                    (pr.width - pl - pr_in).max(0.0)
                } else { paragraph_avail_width_yoga(&self.resp, store, pid, self.active_root, root_avail_w, interaction, &mut avail_chain) }
            } else { paragraph_avail_width_yoga(&self.resp, store, pid, self.active_root, root_avail_w, interaction, &mut avail_chain) };
            wids.clear();
            if let Some(v) = self.paragraphs.layout_paragraph_view(store, pid) {
                for r in nativeview_layout::paragraph_runs(&v) {
                    if r.run_flags.contains(TextRunFlags::PLACEHOLDER) { wids.push(r.node_id); }
                }
            }
            sizes.clear();
            {
                let _scope = ActiveYogaMeasureScope::enter(
                    store, &self.paragraphs, &*self.text_measurer,
                    &self.measure_hooks, &self.resolved_text, &self.measurer_panicked,
                );
                for &wid in &wids {
                    if !store.is_live(wid) { continue; }
                    let Some(&yg) = self.nodes.get(&wid).map(|e| &e.yg_node) else { continue };
                    // SAFETY: `self.config` and `yg` are live owned Yoga handles; `_scope` stays active.
                    let raw = unsafe {
                        nv_yg_config_set_point_scale_factor(self.config, scale);
                        nv_yg_node_calculate_layout(yg, avail_w, f32::NAN);
                        nv_yg_node_get_layout_rect(yg)
                    };
                    let (ml, mr, mt, mb) = widget_margins_yoga(store, wid, avail_w);
                    sizes.push((wid, (raw.width.max(0.0) + ml + mr).max(0.0), (raw.height.max(0.0) + mt + mb).max(0.0)));
                }
            }
            if self.paragraphs.update_placeholder_sizes(pid, &sizes) {
                self.mark_paragraph_dirty(pid);
                any_changed = true;
            }
        }
        (self.ph_scratch.prelayout_roots, self.ph_scratch.avail_chain, self.ph_scratch.wids, self.ph_scratch.sizes) = (roots, avail_chain, wids, sizes);
        any_changed
    }
}

#[inline]
fn yoga_len_px(len: nativeview_store::Length, basis: f32) -> f32 {
    if len.is_points() && len.value().is_finite() { len.value() }
    else if len.is_percent() && len.value().is_finite() && basis.is_finite() { len.value() * 0.01 * basis }
    else { 0.0 }
}

pub(crate) fn widget_margins_yoga(store: &NodeStore, wid: NodeId, basis: f32) -> (f32, f32, f32, f32) {
    store.try_row::<Layout>(wid).map_or((0.0, 0.0, 0.0, 0.0), |l| {
        (yoga_len_px(l.margin_left(), basis), yoga_len_px(l.margin_right(), basis),
         yoga_len_px(l.margin_top(), basis), yoga_len_px(l.margin_bottom(), basis))
    })
}

pub(crate) fn paragraph_content_insets_yoga(
    resp: &crate::responsive::YogaResponsiveState,
    store: &NodeStore,
    pid: NodeId,
    basis: f32,
    interaction: Option<&InteractionTracker>,
) -> (f32, f32, f32, f32) {
    let env = crate::responsive::display_env_of(resp, interaction);
    nativeview_layout::StyleCascade { responsive: &env, interaction, inert: None }
        .paragraph_content_insets(store, pid, basis)
}

fn paragraph_avail_width_yoga(
    resp: &crate::responsive::YogaResponsiveState,
    store: &NodeStore,
    pid: NodeId,
    root: NodeId,
    root_w: f32,
    interaction: Option<&InteractionTracker>,
    chain: &mut Vec<NodeId>,
) -> f32 {
    chain.clear();
    let mut cur = Some(pid);
    for _ in 0..=MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        chain.push(n);
        if n == root { break; }
        cur = store.parent(n).filter(|&p| p != n);
    }
    let mut w = root_w;
    for &n in chain.iter().rev() {
        let cb_w = w;
        if let Some(l) = store.try_row::<Layout>(n) {
            let (lw, mw) = (yoga_len_px(l.width(), cb_w), yoga_len_px(l.max_width(), cb_w));
            if lw > 0.0 { w = if w.is_finite() { w.min(lw) } else { lw }; }
            if mw > 0.0 { w = if w.is_finite() { w.min(mw) } else { mw }; }
        }
        let (pl, _, pr, _) = paragraph_content_insets_yoga(resp, store, n, cb_w, interaction);
        if w.is_finite() { w = (w - pl - pr).max(0.0); }
    }
    w
}
