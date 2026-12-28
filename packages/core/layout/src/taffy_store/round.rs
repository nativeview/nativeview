//! The post-layout commit walk: fused cumulative rounding, absolute origin accumulation, and the
//! committed `@container` env of every box (honoring containing-block hoisting for
//! `position: absolute | fixed`, whose `@container` env still follows the flat-tree ancestor).

use nativeview_engine::{InteractionTracker, LayoutRect};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    ContainerType, Display as NvDisplay, Layout as NvLayout, Responsive,
};

use crate::ResolvedBoxEdges;
use crate::pixel_grid::round_to_pixel_grid;
use crate::scene::{EffectiveBox, NoResponsivePatches, StyleCascade};

use super::concentric::ConcentricParent;
use super::container::scope::{
    ContainerRecord, ContainerScope, PaddingBorder, container_name_key_of, scope_with_anchors,
};
use super::responsive::PassPatches;
use super::responsive::sync::NodeStyleFlags;
use super::transform_cb::has_effective_transform;
use super::{TaffyStoreLayout, UnroundedBox, gen_tag};

#[inline(always)]
fn round_edge_box(px: f32, py: f32, b: UnroundedBox, scale: f32) -> (LayoutRect, f32, f32) {
    let (cx, cy) = (px + b.x, py + b.y);
    let (rx, ry) = (round_to_pixel_grid(cx, scale), round_to_pixel_grid(cy, scale));
    let w = round_to_pixel_grid(cx + b.w, scale) - rx;
    let h = round_to_pixel_grid(cy + b.h, scale) - ry;
    (LayoutRect { x: rx, y: ry, width: w, height: h }, cx, cy)
}

#[inline(always)]
fn same_rect_bits(a: LayoutRect, b: LayoutRect) -> bool {
    a.x.to_bits() == b.x.to_bits()
        && a.y.to_bits() == b.y.to_bits()
        && a.width.to_bits() == b.width.to_bits()
        && a.height.to_bits() == b.height.to_bits()
}

/// One pending node of the commit walk.
#[derive(Debug, Clone, Copy)]
pub(super) struct RoundFrame {
    id: NodeId,
    /// Absolute origin of the parent box (unrounded).
    px: f32,
    py: f32,
    ancestor_hidden: bool,
    /// Container scope inherited from the in-flow parent.
    scope: ContainerScope,
    /// Hoisted to a containing block: resolve the env from the flat-tree ancestor instead.
    hoisted: bool,
    /// Nearest enclosing rounded ancestor (or display corners at the root) for concentric radii.
    concentric_parent: ConcentricParent,
}

impl TaffyStoreLayout {
    #[inline]
    pub(super) fn box_of_for_concentric(
        &self,
        store: &NodeStore,
        id: NodeId,
        scope: ContainerScope,
        interaction: Option<&InteractionTracker>,
    ) -> EffectiveBox {
        self.box_of(store, id, scope, interaction)
    }
    /// `id`'s [`EffectiveBox`] under its in-pass `@container` env `cenv` (the shared
    /// [`StyleCascade`], live pseudo-state included), fast-pathing plain nodes that have neither
    /// `Responsive` rows nor box-patching `StateRules`.
    #[inline]
    fn box_of(
        &self,
        store: &NodeStore,
        id: NodeId,
        scope: ContainerScope,
        interaction: Option<&InteractionTracker>,
    ) -> EffectiveBox {
        let flags = self
            .style_flags
            .get(id.index())
            .copied()
            .unwrap_or(NodeStyleFlags::empty());
        let needs_resp =
            self.responsive_node_count > 0 && flags.contains(NodeStyleFlags::RESPONSIVE);
        let needs_state =
            interaction.is_some() && flags.contains(NodeStyleFlags::HAS_STATE_BOX);
        let needs_layout_rules = flags.contains(NodeStyleFlags::LAYOUT_RULES);
        if !needs_resp && !needs_state && !needs_layout_rules {
            let mut effective =
                EffectiveBox::from_layout(store, id, store.try_row::<NvLayout>(id), false);
            if effective.display == NvDisplay::None {
                effective.container_type = ContainerType::Normal;
            }
            return effective;
        }
        let pass = PassPatches { media: &self.media_env, container_scope: scope, container_records: Some(&self.container_records) };
        let responsive: &dyn crate::scene::ResponsivePatches = if needs_resp || needs_layout_rules { &pass } else { &NoResponsivePatches };
        StyleCascade { responsive, interaction, inert: None }.effective_box(store, id)
    }

    pub(super) fn commit_round_pass(&mut self, store: &NodeStore, root: NodeId, interaction: Option<&InteractionTracker>) -> bool {
        self.changed_rects.clear();
        self.all_rects_changed = false;
        self.concentric.begin_pass(store.capacity(), !self.top_layer_rerun);
        let (vw, vh) = self.last_viewport.map_or((0.0, 0.0), |(_, w, h)| (w, h));
        let root_concentric = self.concentric.root_parent(vw, vh);
        let prev_valid_gen = self.rect_valid_gen;
        self.layout_gen = self.layout_gen.wrapping_add(1).max(1);
        self.rect_valid_gen = self.layout_gen;
        let envs_changed = self.commit_round_walk(
            store, root,
            RoundFrame { id: root, px: 0.0, py: 0.0, ancestor_hidden: false, scope: ContainerScope::default(), hoisted: false, concentric_parent: root_concentric },
            root_concentric, prev_valid_gen, self.rect_valid_gen, interaction,
        );
        self.concentric.dirty = false;
        self.concentric.has_resolved = self.concentric.node_count > 0;
        envs_changed
    }

    /// Rounds one relayout containment boundary subtree starting at `boundary` without bumping
    /// `rect_valid_gen`, appending exact rect deltas into `self.changed_rects`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn commit_round_boundary(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        boundary: NodeId,
        parent_origin: (f32, f32),
        enclosing_scope: ContainerScope,
        enclosing_concentric: ConcentricParent,
        hoisted: bool,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        let valid_gen = self.rect_valid_gen;
        let (vw, vh) = self.last_viewport.map_or((0.0, 0.0), |(_, w, h)| (w, h));
        let root_concentric = self.concentric.root_parent(vw, vh);
        self.commit_round_walk(
            store,
            root,
            RoundFrame {
                id: boundary,
                px: parent_origin.0,
                py: parent_origin.1,
                ancestor_hidden: false,
                scope: enclosing_scope,
                hoisted,
                concentric_parent: enclosing_concentric,
            },
            root_concentric,
            valid_gen,
            valid_gen,
            interaction,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_round_walk(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        start: RoundFrame,
        root_concentric: ConcentricParent,
        prev_valid_gen: u64,
        cur_valid_gen: u64,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        let scale = self.last_scale_factor;
        let mut envs_changed = false;
        let any_cont = self.container_node_count > 0;
        let track_scopes = any_cont || self.has_anchor_fallbacks;
        self.round_stack.clear();
        self.round_stack.push(start);
        while let Some(f) = self.round_stack.pop() {
            let id = f.id;
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            let scope = if f.hoisted && track_scopes {
                scope_with_anchors(
                    store,
                    &self.container_records,
                    self.has_anchor_fallbacks.then_some(&self.anchor_fallbacks),
                    id,
                )
            } else {
                f.scope
            };
            if track_scopes {
                envs_changed |= self.resolved_container_scope.get(id) != Some(scope);
                self.resolved_container_scope.set(id, scope);
            }
            let effective = self.box_of(store, id, scope, interaction);
            if (self.responsive_node_count > 0 && store.has::<Responsive>(id))
                || self.style_flags.get(idx).is_some_and(|f| {
                    f.contains(super::responsive::sync::NodeStyleFlags::HAS_STATE_TRANSFORM)
                })
            {
                let pass = PassPatches {
                    media: &self.media_env,
                    container_scope: scope,
                    container_records: Some(&self.container_records),
                };
                self.was_transformed[idx] =
                    has_effective_transform(store, id, &pass, interaction);
            }
            let is_contents = id != root && effective.is_contents();
            let is_hidden_self = effective.is_none();
            let ct = if any_cont {
                effective.container_type
            } else {
                ContainerType::Normal
            };

            // `display: contents` generates no box: a zero rect at the parent origin, which its
            // children (laid out by Taffy as the parent's) inherit unchanged.
            let b = if is_contents {
                if self.capture_box_edges && idx < self.box_edges.len() {
                    self.box_edges[idx] = ResolvedBoxEdges::default();
                }
                UnroundedBox::default()
            } else {
                self.boxes[idx]
            };
            let hidden = f.ancestor_hidden || is_hidden_self;
            let finite_box = b.x.is_finite() && b.y.is_finite() && b.w.is_finite() && b.h.is_finite();
            let (new_rect, cx, cy) = if hidden || !finite_box {
                (LayoutRect::default(), f.px, f.py)
            } else {
                round_edge_box(f.px, f.py, b, scale)
            };
            if idx < self.unrounded_origins.len() {
                self.unrounded_origins[idx] = (cx, cy);
                self.was_hidden[idx] = is_hidden_self;
                self.committed_hidden[idx] = hidden;
            }
            let tag = gen_tag(id);
            let was_valid = prev_valid_gen != 0
                && self.rect_gen[idx] == prev_valid_gen
                && self.node_gens[idx] == tag;
            if !was_valid || !same_rect_bits(self.rects[idx], new_rect) {
                self.changed_rects.push(id);
            }
            self.rects[idx] = new_rect;
            self.rect_gen[idx] = cur_valid_gen;
            self.node_gens[idx] = tag;

            let child_concentric = self.resolve_node_concentric(
                store,
                id,
                scope,
                interaction,
                f.concentric_parent,
                cx,
                cy,
                b.w,
                b.h,
                is_contents,
                hidden,
            );
            // A box-generating container's committed env is its final content box: final
            // border box minus the padding + border its layout recorded.
            let mut child_scope = if !any_cont {
                scope
            } else if !hidden && !is_contents && ct != ContainerType::Normal {
                let padding_border = self
                    .container_records
                    .get(id)
                    .map_or(PaddingBorder::default(), |r| r.padding_border);
                let name_key = container_name_key_of(store, id);
                let cw = (b.w - padding_border.x).max(0.0);
                let ch = if ct == ContainerType::Size {
                    (b.h - padding_border.y).max(0.0)
                } else {
                    0.0
                };
                let inner = scope.nested(id, ct, b.w, b.h, padding_border, name_key);
                self.container_records.set(
                    id,
                    ContainerRecord {
                        inner,
                        padding_border,
                        self_type: ct,
                        self_size: (cw, ch),
                        name_key,
                        parent_container: scope.nearest,
                    },
                );
                inner
            } else {
                self.container_records.clear_slot(idx);
                scope
            };
            if self.boundary_candidate_count > 0 {
                if !hidden && !is_contents && id != root {
                    if let Some(mut rec) = self.boundary_records.get(id) {
                        rec.parent_origin = (f.px, f.py);
                        rec.enclosing_concentric = f.concentric_parent;
                        rec.hoisted = f.hoisted;
                        rec.round_valid = rec.layout_valid && rec.layout.definite_size;
                        self.boundary_records.set(id, rec);
                    }
                } else {
                    self.boundary_records.clear_slot(idx);
                }
            }
            if self.has_anchor_fallbacks
                && !hidden
                && !is_contents
                && let Some(fb) = self.anchor_fallbacks.get(id)
            {
                child_scope = child_scope.with_anchored_fallback(Some(fb));
            }

            if !hidden {
                for &child in self.hoisted.get(idx).iter().rev() {
                    if store.is_live(child) {
                        let hoisted_concentric = if id == root && self.concentric.is_active()
                            && (self.top_layer.is_hoisted(child)
                                || self.is_hoisted_fixed(store, child, child_scope, track_scopes, interaction))
                        { root_concentric } else { child_concentric };
                        self.round_stack.push(RoundFrame {
                            id: child, px: cx, py: cy, ancestor_hidden: false,
                            scope: child_scope, hoisted: true, concentric_parent: hoisted_concentric,
                        });
                    }
                }
                if id == root && !self.top_layer.hoisted().is_empty() {
                    let root_hoisted = self.hoisted.get(idx);
                    for &ov in self.top_layer.hoisted().iter().rev() {
                        if store.is_live(ov) && !root_hoisted.contains(&ov) {
                            self.round_stack.push(RoundFrame {
                                id: ov, px: cx, py: cy, ancestor_hidden: true,
                                scope: child_scope, hoisted: true, concentric_parent: root_concentric,
                            });
                        }
                    }
                }
            }
            if !store.is_inline_context_root(id) {
                for &child in store.children(id).iter().rev() {
                    let may_oof = self.style_flags.get(child.index())
                        .is_some_and(|fl| fl.contains(NodeStyleFlags::OUT_OF_FLOW));
                    if self.top_layer.is_hoisted(child)
                        || (!hidden && may_oof && self.box_of(store, child, child_scope, interaction).is_out_of_flow())
                    { continue; }
                    self.round_stack.push(RoundFrame {
                        id: child,
                        px: cx,
                        py: cy,
                        ancestor_hidden: hidden,
                        scope: child_scope,
                        hoisted: false,
                        concentric_parent: child_concentric,
                    });
                }
            } else if store.has_box_child(id) {
                // Inline embedded widget boxes (`Display::InlineBlock | InlineFlex` inside this
                // paragraph root) carry their own unrounded `(x, y, w, h)` placed relative to `id`.
                // Widgets unplaced (`x` NaN, e.g. `max_lines`) or truncated by `text-overflow` are hidden.
                // `for_each_box_child_rev` walks children in reverse DOM order, matching a single
                // O(N + M) reverse cursor over `visible_runs` (zero allocs, no O(N^2) scan).
                let visible_runs = self.paragraphs.paragraph_runs_slice(id);
                let mut v_cursor = visible_runs.len();
                store.for_each_box_child_rev(id, |child| {
                    if self.top_layer.is_hoisted(child) || store.is_out_of_flow(child) {
                        return;
                    }
                    let not_placed = self.boxes.get(child.index()).is_none_or(|b| !b.x.is_finite());
                    let mut found = false;
                    while v_cursor > 0 {
                        let r = &visible_runs[v_cursor - 1];
                        if !r.run_flags.contains(nativeview_abi::TextRunFlags::PLACEHOLDER) {
                            v_cursor -= 1;
                            continue;
                        }
                        if r.node_id == child {
                            v_cursor -= 1;
                            found = true;
                        }
                        break;
                    }
                    let clipped = !found;
                    self.round_stack.push(RoundFrame {
                        id: child,
                        px: cx,
                        py: cy,
                        ancestor_hidden: hidden || not_placed || clipped,
                        scope: child_scope,
                        hoisted: false,
                        concentric_parent: child_concentric,
                    });
                });
            }
        }
        envs_changed
    }

    /// Computes final painted widget `boxes[wi]` from retained pre-shift `placeholder_meta[wi]`
    /// logical origins plus painted vs full-layout placement delta (zero double-subtraction).
    pub(in crate::taffy_store) fn sync_ellipsis_placeholder_shift_for(&mut self, store: &NodeStore, pid: NodeId, content_w: f32) {
        let (Some(layout_v), Some(painted_v)) = (self.paragraphs.layout_paragraph_view(store, pid), self.paragraphs.paragraph_view(store, pid)) else { return };
        if layout_v.runs == painted_v.runs && layout_v.run_count == painted_v.run_count {
            store.for_each_box_child_rev(pid, |child| {
                let wi = child.index();
                if wi < self.placeholder_meta.len() && wi < self.boxes.len() {
                    let m = self.placeholder_meta[wi];
                    if m.logical_x.is_finite() && m.logical_y.is_finite() {
                        self.boxes[wi].x = m.logical_x;
                        self.boxes[wi].y = m.logical_y;
                    }
                }
            });
            return;
        }
        let mut layout_places = core::mem::take(&mut self.reconcile_layout_places);
        let mut painted_places = core::mem::take(&mut self.reconcile_painted_places);
        let _ = self.measurer.layout_paragraph_placeholders(&layout_v, Some(content_w), &mut layout_places);
        let _ = self.measurer.layout_paragraph_placeholders(&painted_v, Some(content_w), &mut painted_places);
        layout_places.sort_unstable_by_key(|p| p.node_id);
        for pl in &painted_places {
            let wi = pl.node_id.index();
            if wi >= self.boxes.len() || wi >= self.placeholder_meta.len() { continue; }
            let m = self.placeholder_meta[wi];
            if !m.logical_x.is_finite() || !m.logical_y.is_finite() { continue; }
            let Ok(k) = layout_places.binary_search_by_key(&pl.node_id, |p| p.node_id) else { continue };
            self.boxes[wi].x = m.logical_x + (pl.x - layout_places[k].x);
            self.boxes[wi].y = m.logical_y + (pl.y - layout_places[k].y);
        }
        self.reconcile_layout_places = layout_places;
        self.reconcile_painted_places = painted_places;
    }

    /// Reconciles committed rects of inline widget subtrees against final `text-overflow` runs
    /// top-down with zero per-pass allocations, skipping hoisted/OOF overlays and outer cuts.
    pub(in crate::taffy_store) fn reconcile_clipped_placeholders(&mut self, store: &NodeStore) {
        use nativeview_abi::{TextRunFlags, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS};
        let scale = self.last_scale_factor;
        let mut spans = core::mem::take(&mut self.reconcile_spans);
        spans.clear();
        for (si, span) in self.paragraphs.spans().iter().enumerate() {
            if (span.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) == 0 { continue; }
            let (mut depth, mut cur) = (0u16, store.parent(span.owner_node_id));
            while let Some(p) = cur {
                depth = depth.saturating_add(1);
                if depth as usize >= crate::MAX_TREE_DEPTH { break; }
                cur = store.parent(p).filter(|&gp| gp != p);
            }
            spans.push((depth, si as u32));
        }
        if spans.is_empty() { self.reconcile_spans = spans; return; }
        spans.sort_unstable_by_key(|&(d, _)| d);
        let mut subtree_stack = core::mem::take(&mut self.reconcile_stack);
        let mut child_vis = core::mem::take(&mut self.reconcile_vis);
        for &(_, si) in &spans {
            let pid = self.paragraphs.spans()[si as usize].owner_node_id;
            let pi = pid.index();
            if pi >= self.rects.len() || !store.is_live(pid) { continue; }
            let para_hidden = self.committed_hidden.get(pi).copied().unwrap_or(false);
            if !para_hidden && pi < self.boxes.len() {
                let cw = self.paragraphs.last_overflow_content_width(pid).unwrap_or_else(|| {
                    let bw = self.boxes[pi].w;
                    let vp_w = self.last_viewport.map_or(bw, |(_, vw, _)| vw);
                    let cascade = StyleCascade { responsive: &*self, interaction: None, inert: None };
                    let cb_w = cascade.containing_block_content_width(store, pid, vp_w, |n| {
                        self.boxes.get(n.index()).map(|nb| nb.w)
                    });
                    let (l, _, r, _) = cascade.paragraph_content_insets(store, pid, cb_w);
                    (bw - l - r).max(0.0)
                });
                self.sync_ellipsis_placeholder_shift_for(store, pid, cw);
            }
            let (pox, poy) = self.unrounded_origins.get(pi).copied().unwrap_or((self.rects[pi].x, self.rects[pi].y));
            let visible = self.paragraphs.paragraph_runs_slice(pid);
            let mut v_cursor = visible.len();
            child_vis.clear();
            store.for_each_box_child_rev(pid, |child| {
                if self.top_layer.is_hoisted(child) || store.is_out_of_flow(child) { return; }
                let mut is_vis = false;
                while v_cursor > 0 {
                    let r = &visible[v_cursor - 1];
                    if !r.run_flags.contains(TextRunFlags::PLACEHOLDER) { v_cursor -= 1; continue; }
                    if r.node_id == child { v_cursor -= 1; is_vis = true; }
                    break;
                }
                let placed = self.boxes.get(child.index()).is_some_and(|b| b.x.is_finite() && b.y.is_finite());
                child_vis.push((child, !para_hidden && is_vis && placed));
            });
            for &(child, vis) in &child_vis {
                subtree_stack.clear();
                subtree_stack.push((child, pox, poy, !vis));
                while let Some((nid, ox, oy, parent_hide)) = subtree_stack.pop() {
                    let ci = nid.index();
                    if ci >= self.rects.len() || !store.is_live(nid) { continue; }
                    let is_contents = self.was_contents.get(ci).copied().unwrap_or(false);
                    let hide = parent_hide || self.was_hidden.get(ci).copied().unwrap_or(false);
                    if ci < self.committed_hidden.len() { self.committed_hidden[ci] = hide; }
                    let b = if is_contents { UnroundedBox::default() } else { self.boxes[ci] };
                    let finite = b.x.is_finite() && b.y.is_finite() && b.w.is_finite() && b.h.is_finite();
                    let (next_rect, cx, cy) = if hide || !finite { (LayoutRect::default(), ox, oy) } else { round_edge_box(ox, oy, b, scale) };
                    if ci < self.unrounded_origins.len() { self.unrounded_origins[ci] = (cx, cy); }
                    if !same_rect_bits(self.rects[ci], next_rect) {
                        self.rects[ci] = next_rect;
                        if !self.all_rects_changed { self.changed_rects.push(nid); }
                    }
                    for &gc in store.children(nid).iter().rev() {
                        if !store.is_inline(gc) && !self.top_layer.is_hoisted(gc) && !store.is_out_of_flow(gc) {
                            subtree_stack.push((gc, cx, cy, hide));
                        }
                    }
                }
            }
        }
        self.reconcile_spans = spans;
        self.reconcile_stack = subtree_stack;
        self.reconcile_vis = child_vis;
    }
}

#[cfg(test)]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        AnchorFlags, AnchorPlacement, Layout as NvLayout, Position, Responsive,
        register_core_tables,
    };

    use super::TaffyStoreLayout;

    #[test]
    fn pixel_grid_rounding_tracks_viewport_scale_factor_and_clean_frames() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let box_id = {
            let mut tx = store.tx();
            let b = tx.create();
            // 150 / (16/9) = 84.375 logical px -> 84.0 at 1x DPR, 84.5 at 2x DPR.
            tx.edit::<NvLayout>(b)
                .width(Length::points(150.0))
                .aspect_ratio(Some(16.0 / 9.0));
            tx.set_children(NodeId::ROOT, &[b]);
            tx.commit_into(&mut changes);
            b
        };

        let mut engine = TaffyStoreLayout::new();
        engine.sync_changes(&store, &changes);

        let vp_1x = Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 };
        assert!(engine.compute_layout(&store, NodeId::ROOT, vp_1x));
        assert_eq!(engine.layout_of(box_id).map(|r| r.height), Some(84.0));
        assert!(!engine.compute_layout(&store, NodeId::ROOT, vp_1x));

        let vp_2x = Viewport { scale_factor: 2.0, ..vp_1x };
        assert!(engine.compute_layout(&store, NodeId::ROOT, vp_2x));
        assert_eq!(engine.layout_of(box_id).map(|r| r.height), Some(84.5));
        assert!(!engine.compute_layout(&store, NodeId::ROOT, vp_2x));

        // Non-positive, non-finite, subnormal, and tiny (< 1e-3) scales fall back safely to 1.0.
        for bad_scale in [0.0, -2.0, f32::NAN, f32::INFINITY, 1e-38, f32::from_bits(1)] {
            let vp_bad = Viewport { scale_factor: bad_scale, ..vp_1x };
            let _ = engine.compute_layout(&store, NodeId::ROOT, vp_bad);
            assert_eq!(engine.last_scale_factor, 1.0, "bad scale {bad_scale:?}");
            assert_eq!(engine.layout_of(box_id).map(|r| r.height), Some(84.0));
        }

        // `reset()` must restore `last_scale_factor` to `1.0`.
        assert!(engine.compute_layout(&store, NodeId::ROOT, vp_2x));
        assert_eq!(engine.last_scale_factor, 2.0);
        engine.reset();
        assert_eq!(engine.last_scale_factor, 1.0);
        assert!(engine.last_viewport.is_none());
    }

    #[test]
    fn in_tree_anchor_snaps_to_dpr_pixel_grid_without_half_point_gap() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (target, popover) = {
            let mut tx = store.tx();
            tx.edit::<Responsive>(NodeId::ROOT)
                .anchor_flags(AnchorFlags::SCOPE_ALL);

            let target = tx.create();
            // 150 / (16/9) = 84.375 -> 84.5 at 2x DPR, 84.0 at 1x DPR.
            tx.edit::<NvLayout>(target)
                .width(Length::points(150.0))
                .aspect_ratio(Some(16.0 / 9.0));
            tx.edit::<Responsive>(target).anchor_name("trigger");

            let popover = tx.create();
            tx.edit::<NvLayout>(popover)
                .position(Position::Absolute)
                .width(Length::points(100.0))
                .height(Length::points(32.0));
            tx.edit::<Responsive>(popover)
                .anchor_target("trigger")
                .anchor_placement(AnchorPlacement::BottomStart);

            tx.set_children(NodeId::ROOT, &[target, popover]);
            tx.commit_into(&mut changes);
            (target, popover)
        };

        let mut engine = TaffyStoreLayout::new();
        engine.sync_changes(&store, &changes);

        let vp_2x = Viewport { width: 400.0, height: 300.0, scale_factor: 2.0 };
        assert!(engine.compute_layout(&store, NodeId::ROOT, vp_2x));
        let r_target = engine.layout_of(target).expect("target rect");
        let r_popover = engine.layout_of(popover).expect("popover rect");
        assert_eq!(r_target.height, 84.5);
        assert_eq!(
            r_popover.y, 84.5,
            "2x DPR anchored popover must sit flush at y=84.5 (not 85.0)"
        );

        let vp_1x = Viewport { scale_factor: 1.0, ..vp_2x };
        assert!(engine.compute_layout(&store, NodeId::ROOT, vp_1x));
        assert_eq!(engine.layout_of(target).map(|r| r.height), Some(84.0));
        assert_eq!(engine.layout_of(popover).map(|r| r.y), Some(84.0));
    }
}
