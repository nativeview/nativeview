//! The post-layout commit walk: fused cumulative rounding, absolute origin accumulation, and the
//! committed `@container` env of every box (honoring containing-block hoisting for
//! `position: absolute | fixed`, whose `@container` env still follows the flat-tree ancestor).

use nativeview_engine::{InteractionTracker, LayoutRect};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    ContainerType, Display as NvDisplay, Layout as NvLayout, Responsive,
};

use crate::ResolvedBoxEdges;
use crate::scene::{EffectiveBox, NoResponsivePatches, StyleCascade};

use super::container::scope::{
    ContainerRecord, ContainerScope, PaddingBorder, container_name_key_of, scope_with_anchors,
};
use super::responsive::PassPatches;
use super::responsive::sync::NodeStyleFlags;
use super::transform_cb::has_effective_transform;
use super::{TaffyStoreLayout, UnroundedBox, gen_tag};

#[inline(always)]
fn same_rect_bits(a: LayoutRect, b: LayoutRect) -> bool {
    a.x.to_bits() == b.x.to_bits()
        && a.y.to_bits() == b.y.to_bits()
        && a.width.to_bits() == b.width.to_bits()
        && a.height.to_bits() == b.height.to_bits()
}

/// Sanitizes a viewport display scale factor (`viewport.scale_factor`) for physical pixel-grid
/// rounding.
///
/// Rejects `NaN`, infinities, non-positive values, subnormals, and degenerate tiny scales
/// (`< 1e-3`) by falling back to `1.0`.
#[inline(always)]
#[must_use]
pub fn sanitize_scale_factor(scale: f32) -> f32 {
    if scale.is_normal() && scale >= 1e-3 {
        scale
    } else {
        1.0
    }
}

/// Rounds a logical coordinate to the physical pixel grid at `scale` (DPR).
///
/// Preserves Rust `f32::round` / `f64::round` half-away-from-zero semantics at both `1.0x` and
/// `Nx` DPR. Arithmetic widens to `f64` to avoid intermediate `value * scale` overflow near
/// `f32::MAX` and preserve precision across non-power-of-two DPRs (e.g. `1.5x`, `3.0x`), falling
/// back to `value.round()` if the rounded result is non-finite.
#[inline(always)]
#[must_use]
pub fn round_to_pixel_grid(value: f32, scale: f32) -> f32 {
    let scale = sanitize_scale_factor(scale);
    if scale == 1.0 {
        value.round()
    } else {
        let s = f64::from(scale);
        let out = ((f64::from(value) * s).round() / s) as f32;
        if out.is_finite() { out } else { value.round() }
    }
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
}

impl TaffyStoreLayout {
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
            interaction.is_some() && flags.contains(NodeStyleFlags::HAS_STATE_BOX_PATCH);
        if !needs_resp && !needs_state {
            let mut effective =
                EffectiveBox::from_layout(store, id, store.try_row::<NvLayout>(id), false);
            if effective.display == NvDisplay::None {
                effective.container_type = ContainerType::Normal;
            }
            return effective;
        }
        let pass = PassPatches {
            media: &self.media_env,
            container_scope: scope,
            container_records: Some(&self.container_records),
        };
        let responsive: &dyn crate::scene::ResponsivePatches = if needs_resp {
            &pass
        } else {
            &NoResponsivePatches
        };
        StyleCascade {
            responsive,
            interaction: needs_state.then_some(interaction).flatten(),
            inert: None,
        }
        .effective_box(store, id)
    }

    /// Rounds every box of `root`'s tree into `rects`, records exact `changed_rects`, and commits
    /// each box's `@container` env and relayout-boundary origin. Returns whether any committed
    /// `@container` env changed.
    pub(super) fn commit_round_pass(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        self.changed_rects.clear();
        self.all_rects_changed = false;
        let prev_valid_gen = self.rect_valid_gen;
        self.layout_gen = self.layout_gen.wrapping_add(1).max(1);
        self.rect_valid_gen = self.layout_gen;
        let cur_valid_gen = self.rect_valid_gen;
        self.commit_round_walk(
            store,
            root,
            RoundFrame {
                id: root,
                px: 0.0,
                py: 0.0,
                ancestor_hidden: false,
                scope: ContainerScope::default(),
                hoisted: false,
            },
            prev_valid_gen,
            cur_valid_gen,
            interaction,
        )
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
        hoisted: bool,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        let valid_gen = self.rect_valid_gen;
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
            },
            valid_gen,
            valid_gen,
            interaction,
        )
    }

    fn commit_round_walk(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        start: RoundFrame,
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
            let cx = f.px + b.x;
            let cy = f.py + b.y;
            let rx = round_to_pixel_grid(cx, scale);
            let ry = round_to_pixel_grid(cy, scale);
            let new_rect = LayoutRect {
                x: rx,
                y: ry,
                width: round_to_pixel_grid(cx + b.w, scale) - rx,
                height: round_to_pixel_grid(cy + b.h, scale) - ry,
            };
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

            let hidden = f.ancestor_hidden || is_hidden_self;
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
                if self.size_container_count > 0 && ct == ContainerType::Size && id != root {
                    if let Some(mut rec) = self.boundary_records.get(id) {
                        rec.parent_origin = (f.px, f.py);
                        rec.hoisted = f.hoisted;
                        rec.round_valid = rec.layout_valid && rec.layout.definite_size;
                        self.boundary_records.set(id, rec);
                    }
                } else if self.size_container_count > 0 {
                    self.boundary_records.clear_slot(idx);
                }
                inner
            } else {
                self.container_records.clear_slot(idx);
                self.boundary_records.clear_slot(idx);
                scope
            };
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
                        self.round_stack.push(RoundFrame {
                            id: child,
                            px: cx,
                            py: cy,
                            ancestor_hidden: false,
                            scope: child_scope,
                            hoisted: true,
                        });
                    }
                }
                // A top-layer root that became `display: none` during this pass (e.g. via an
                // `@container` rule on the overlay itself) is omitted from Taffy's `hoisted[root]`
                // yet still skipped in its DOM parent until `refresh_top_layer_after_pass` runs.
                // Visit it here so its `resolved_container_env` updates and un-hoisting converges.
                if id == root && !self.top_layer.hoisted().is_empty() {
                    let root_hoisted = self.hoisted.get(idx);
                    for &ov in self.top_layer.hoisted().iter().rev() {
                        if store.is_live(ov) && !root_hoisted.contains(&ov) {
                            self.round_stack.push(RoundFrame {
                                id: ov,
                                px: cx,
                                py: cy,
                                ancestor_hidden: true,
                                scope: child_scope,
                                hoisted: true,
                            });
                        }
                    }
                }
            }
            if !store.is_inline_context_root(id) {
                for &child in store.children(id).iter().rev() {
                    // Open overlays hoisted to the root are reached through the root's hoisted
                    // list (their origin is the viewport, not this parent). Guard the OOF check
                    // behind `NodeStyleFlags::OUT_OF_FLOW` so ~98% in-flow children skip `box_of`.
                    let may_oof = self
                        .style_flags
                        .get(child.index())
                        .is_some_and(|fl| fl.contains(NodeStyleFlags::OUT_OF_FLOW));
                    if self.top_layer.is_hoisted(child)
                        || (!hidden
                            && may_oof
                            && self
                                .box_of(store, child, child_scope, interaction)
                                .is_out_of_flow())
                    {
                        continue;
                    }
                    self.round_stack.push(RoundFrame {
                        id: child,
                        px: cx,
                        py: cy,
                        ancestor_hidden: hidden,
                        scope: child_scope,
                        hoisted: false,
                    });
                }
            }
        }
        envs_changed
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

    use super::{TaffyStoreLayout, round_to_pixel_grid, sanitize_scale_factor};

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
    fn round_to_pixel_grid_handles_overflow_extremes_negatives_and_non_pow2_dprs() {
        // Large finite values must not overflow intermediate `value * scale` to infinity.
        for val in [f32::MAX, -f32::MAX, 1e38, -1e38] {
            for scale in [1.0, 1.5, 2.0, 3.0, 1e38] {
                let r = round_to_pixel_grid(val, scale);
                assert!(r.is_finite(), "non-finite for val={val} scale={scale}: {r}");
            }
        }

        // Subnormal and tiny (< 1e-3) scales sanitize to 1.0.
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e-38, f32::from_bits(1)] {
            assert_eq!(sanitize_scale_factor(bad), 1.0);
            assert_eq!(round_to_pixel_grid(84.375, bad), 84.0);
            assert_eq!(round_to_pixel_grid(-84.375, bad), -84.0);
        }

        // Half-away-from-zero semantics on positive and negative coordinates.
        assert_eq!(round_to_pixel_grid(0.5, 1.0), 1.0);
        assert_eq!(round_to_pixel_grid(-0.5, 1.0), -1.0);
        assert_eq!(round_to_pixel_grid(0.25, 2.0), 0.5);
        assert_eq!(round_to_pixel_grid(-0.25, 2.0), -0.5);
        assert_eq!(round_to_pixel_grid(-84.375, 2.0), -84.5);

        // Non-power-of-two DPRs (`1.5x`, `3.0x`) round in `f64` precision.
        let r_15_pos = round_to_pixel_grid(84.375, 1.5);
        assert!((r_15_pos - (127.0_f64 / 1.5) as f32).abs() < 1e-5);
        let r_15_neg = round_to_pixel_grid(-84.375, 1.5);
        assert!((r_15_neg + (127.0_f64 / 1.5) as f32).abs() < 1e-5);
        let r_3_pos = round_to_pixel_grid(84.375, 3.0);
        assert!((r_3_pos - (253.0_f64 / 3.0) as f32).abs() < 1e-5);
        let r_3_neg = round_to_pixel_grid(-0.2, 3.0);
        assert!((r_3_neg + (1.0_f64 / 3.0) as f32).abs() < 1e-5);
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
