//! The sizes of hoisted overlays within their [`OverlayLimits`].
//!
//! The limits apply where the layout root lays an overlay out: after Taffy has measured the size that its own style and
//! contents give it, and before its contents are laid out. So a pass lays them out once, at the size that counts. When only
//! the limits change, the same call is made again for this overlay alone.

use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_store::{NodeId, NodeStore};
use taffy::geometry::Size;
use taffy::style::{BoxSizing, LengthPercentageAuto};
use taffy::tree::{LayoutInput, LayoutOutput, RunMode};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};
use taffy::{CoreStyle, LayoutPartialTree};

use crate::TopLayerIndex;
use crate::overlay::{self, FittedOverlay, OverlayLimits, OwnSize};
use super::super::super::TaffyStoreLayout;
use super::super::super::view::{LayoutView, ix, tid_from_nv};
use super::super::scope::ContainerScope;

/// One hoisted overlay as the last pass, or [`TaffyStoreLayout::fit_overlay`] after it, has laid it out.
#[derive(Debug, Clone, Copy)]
pub(in crate::taffy_store) struct OverlayFit {
    id: NodeId,
    limits: OverlayLimits,
    /// The call of the layout root that lays it out at its own size.
    own: LayoutInput,
    /// Its size within the limits.
    size: Size<f32>,
}

impl OverlayFit {
    #[inline]
    pub(in crate::taffy_store) fn is_hoisted(&self, top_layer: &TopLayerIndex) -> bool {
        top_layer.is_hoisted(self.id)
    }
}

impl LayoutView<'_> {
    /// Measures the hoisted overlay `n` as the layout root asks for it, or lays it out at the size that it has within its
    /// limits.
    pub(in crate::taffy_store) fn compute_overlay(&mut self, n: taffy::NodeId, inputs: LayoutInput) -> LayoutOutput {
        let id = self.id_of(n);
        let Some(fits) = self.overlay_fits.as_deref_mut().filter(|_| inputs.run_mode == RunMode::PerformLayout) else {
            return self.compute_child(n, inputs);
        };
        let at = fits.iter().position(|fit| fit.id == id).unwrap_or_else(|| {
            fits.push(OverlayFit { id, limits: OverlayLimits::NONE, own: inputs, size: Size::ZERO });
            fits.len() - 1
        });
        let limits = fits[at].limits;
        let size = self.overlay_size(n, &inputs, &limits);
        if let Some(fits) = self.overlay_fits.as_deref_mut() {
            fits[at] = OverlayFit { id, limits, own: inputs, size };
        }
        let mut within = inputs;
        within.known_dimensions = size.map(Some);
        within.known_dimensions_are_definite.height |= limits.height.is_some();
        self.compute_sized(n, within)
    }

    /// Computes `n` with a size that already respects its `min` and `max` size, or has to be another one. So its contents do
    /// not see them.
    fn compute_sized(&mut self, n: taffy::NodeId, inputs: LayoutInput) -> LayoutOutput {
        let before = self.sized_overlay.replace(n);
        let output = self.compute_child(n, inputs);
        self.sized_overlay = before;
        output
    }

    /// The size of `n` within its limits, for a hoisted overlay that this pass has laid out.
    #[inline]
    pub(in crate::taffy_store) fn fitted_overlay_size(&self, n: taffy::NodeId) -> Option<Size<f32>> {
        if !self.is_hoisted_overlay(n) {
            return None;
        }
        let id = self.id_of(n);
        self.overlay_fits.as_deref()?.iter().find(|fit| fit.id == id).map(|fit| fit.size)
    }

    #[inline]
    pub(in crate::taffy_store) fn is_hoisted_overlay(&self, n: taffy::NodeId) -> bool {
        !self.top_layer.hoisted().is_empty()
            && ix(n) as u32 != self.root_index
            && self.top_layer.is_hoisted(self.id_of(n))
    }

    /// The size that the overlay `n` has within `limits`. `own` is the call that lays it out at its own size.
    fn overlay_size(&mut self, n: taffy::NodeId, own: &LayoutInput, limits: &OverlayLimits) -> Size<f32> {
        let size = own.known_dimensions.map(Option::unwrap_or_default);
        if *limits == OverlayLimits::NONE {
            return size;
        }
        let style = self.style(n);
        let calc = |value, basis| self.resolve_calc_value(value, basis);
        let around = own.parent_size;
        let insets = (style.padding().resolve_or_zero(around.width, calc)
            + style.border().resolve_or_zero(around.width, calc))
        .sum_axes();
        // What the lengths of the style leave out.
        let outside = if style.box_sizing() == BoxSizing::ContentBox { insets } else { Size::ZERO };
        let ratio = style.aspect_ratio();
        let resolve = |limit: Size<LengthPercentageAuto>| {
            limit.maybe_resolve(around, calc).maybe_apply_aspect_ratio(ratio).maybe_add(outside)
        };
        let (min, max) = (resolve(style.min_size()), resolve(style.max_size()));
        let has_height = own.known_dimensions_are_definite.height
            && (ratio.is_none() || style.size().height.maybe_resolve(around.height, calc).is_some());
        drop(style);

        let to_overlay = |size: Size<f32>| overlay::Size::new(size.width, size.height);
        let own_size = OwnSize {
            size: to_overlay(size),
            min: to_overlay(min.map(Option::unwrap_or_default)),
            max: to_overlay(max.map(|side| side.unwrap_or(f32::INFINITY))),
            insets: to_overlay(insets),
        };
        let fitted = limits.fit(&own_size, |width| match ratio {
            _ if has_height => size.height,
            Some(ratio) => (width - outside.width).max(0.0) / ratio + outside.height,
            None => {
                let mut at_width = *own;
                at_width.run_mode = RunMode::ComputeSize;
                at_width.known_dimensions = Size { width: Some(width), height: None };
                self.compute_sized(n, at_width).size.height
            }
        });
        Size { width: fitted.width, height: fitted.height }
    }
}

impl TaffyStoreLayout {
    /// See [`crate::StoreLayoutEngine::measure_overlay`].
    pub(crate) fn measure_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Option<overlay::Size> {
        let fit = self.overlay_fits[self.overlay_fit(id)?];
        let size = self.overlay_size_within(store, &fit, limits, interaction);
        Some(overlay::Size::new(size.width, size.height))
    }

    /// See [`crate::StoreLayoutEngine::fit_overlay`].
    pub(crate) fn fit_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Option<FittedOverlay> {
        let at = self.overlay_fit(id)?;
        let before = self.overlay_fits[at];
        let mut fitted = FittedOverlay::default();
        if before.limits != *limits {
            let size = self.overlay_size_within(store, &before, limits, interaction);
            self.overlay_fits[at].limits = *limits;
            // A share of the height of its contents is one of a height that is set.
            if size != before.size || limits.height.is_some() != before.limits.height.is_some() {
                fitted.is_laid_out = true;
                fitted.needs_pass = self.lay_out_overlay(store, at, interaction);
            }
        }
        let rect = self.rects[id.index()];
        fitted.size = overlay::Size::new(rect.width, rect.height);
        Some(fitted)
    }

    /// Where the overlay `id` is in `overlay_fits`, if the last pass has laid it out.
    fn overlay_fit(&self, id: NodeId) -> Option<usize> {
        self.overlay_fits.iter().position(|fit| fit.id == id).filter(|_| self.has_valid_rect(id))
    }

    fn overlay_size_within(
        &mut self,
        store: &NodeStore,
        fit: &OverlayFit,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Size<f32> {
        if fit.limits == *limits {
            return fit.size;
        }
        self.with_overlay_view(store, fit.id, interaction, |view, n| view.overlay_size(n, &fit.own, limits))
    }

    /// Lays out the contents of the overlay at `at` in `overlay_fits` within its limits, and commits their rects. Returns
    /// whether something outside of it has to follow in a pass.
    fn lay_out_overlay(&mut self, store: &NodeStore, at: usize, interaction: Option<&InteractionTracker>) -> bool {
        let OverlayFit { id, own, .. } = self.overlay_fits[at];
        let Some((root, width, height)) = self.last_viewport else { return false };
        self.paragraphs.begin_step();
        // The call gives `overlay_fits` the new size. A `fixed` box that it hands on belongs to the root.
        let mut needs_pass = self.with_overlay_view(store, id, interaction, |view, n| {
            !view.compute_child_layout(n, own).oof_candidates.is_empty()
        });
        self.hoisted.compact_if_fragmented();
        let size = self.overlay_fits[at].size;
        let laid_out = &mut self.boxes[id.index()];
        (laid_out.w, laid_out.h) = (size.width, size.height);
        let origin = self.unrounded_origins[root.index()];
        let corners = self.concentric.root_parent(width, height);
        // The walk resolves the container scope of a hoisted box itself.
        let scope = ContainerScope::default();
        let has_new_containers = self.commit_round_boundary(store, root, id, origin, scope, corners, true, interaction);
        if has_new_containers && self.container_env_consumer_count > 0 {
            self.responsive_epoch += 1;
            needs_pass |= self.reconcile_cq_order_changes(store, root, interaction);
            needs_pass |= self.refresh_top_layer_after_pass(store, root, interaction);
            self.sync_committed_responsive_paragraphs(store, interaction);
        }
        self.sync_placeholder_run_sizes(store);
        self.reconcile_placeholder_text_overflow(store, interaction, true);
        if needs_pass {
            self.layout_dirty = true;
            self.full_layout_needed = true;
            self.caches[root.index()].clear();
        }
        needs_pass
    }

    fn with_overlay_view<R>(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        run: impl FnOnce(&mut LayoutView<'_>, taffy::NodeId) -> R,
    ) -> R {
        let (root, width, height) = self.last_viewport.unwrap_or_default();
        let viewport = Viewport { width, height, scale_factor: self.last_scale_factor };
        self.with_subtree_view(store, root, id, viewport, interaction, |view| run(view, tid_from_nv(id)))
    }
}
