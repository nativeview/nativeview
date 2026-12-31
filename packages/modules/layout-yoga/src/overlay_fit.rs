//! The sizes of hoisted overlays within their [`OverlayLimits`]. Yoga knows no such limits: a pass lays an overlay out at
//! its own size, and one that has another size within its limits once more.

use nativeview_engine::{InteractionTracker, Viewport};
use nativeview_layout::overlay::{FittedOverlay, OverlayLimits, OwnSize, Size};
use nativeview_store::{NodeId, NodeStore};

use crate::anchor::SubtreeRelayoutRequest;
use crate::ffi::{NvYogaLayoutExt, NvYogaLayoutProps};
use crate::real::YogaLayoutEngine;

/// One hoisted overlay as the last pass, or [`YogaLayoutEngine::fit_overlay_within`] after it, has laid it out.
#[derive(Clone, Copy, Debug)]
pub(crate) struct YogaOverlayFit {
    id: NodeId,
    limits: OverlayLimits,
    own: OwnSize,
    /// The height does not follow from the width.
    has_height: bool,
    /// The last width that the contents were measured at, and how high they are there.
    measured: Option<Size>,
    /// Its size within the limits.
    size: Size,
}

/// Padding and border of a box.
pub(crate) fn box_insets(props: &NvYogaLayoutProps, ext: &NvYogaLayoutExt) -> Size {
    let sides = if ext.has_pad_start != 0 || ext.has_pad_end != 0 {
        ext.pad_start + ext.pad_end
    } else {
        props.pad_left + props.pad_right
    };
    let border = 2.0 * ext.border_width;
    Size::new(sides + border, props.pad_top + props.pad_bottom + border)
}

/// What the lengths of a box leave out: its padding and border, unless they are those of its border box.
pub(crate) fn outside_lengths(props: &NvYogaLayoutProps, ext: &NvYogaLayoutExt) -> Size {
    if ext.box_sizing == 0 { Size::new(0.0, 0.0) } else { box_insets(props, ext) }
}

impl YogaLayoutEngine {
    /// The overlay `id` as a pass has laid it out at its own size.
    fn own_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> Option<YogaOverlayFit> {
        let rect = self.computed_rects.get(&id)?;
        let size = Size::new(rect.width, rect.height);
        let (props, ext) =
            self.sync_node_props_with_deferred(store, id, None, None, None, interaction)?;
        let outside = outside_lengths(&props, &ext);
        let length = |tag: u8, value: f32, window: f32, outside: f32| match tag {
            1 => Some(value + outside),
            2 => Some(value / 100.0 * window + outside),
            _ => None,
        };
        let width = |tag, value| length(tag, value, viewport.width, outside.width);
        let height = |tag, value| length(tag, value, viewport.height, outside.height);
        let own = OwnSize {
            size,
            min: Size::new(
                width(props.min_width_tag, props.min_width_val).unwrap_or(0.0),
                height(props.min_height_tag, props.min_height_val).unwrap_or(0.0),
            ),
            max: Size::new(
                width(props.max_width_tag, props.max_width_val).unwrap_or(f32::INFINITY),
                height(props.max_height_tag, props.max_height_val).unwrap_or(f32::INFINITY),
            ),
            insets: box_insets(&props, &ext),
        };
        let has_height = props.height_tag != 0;
        Some(YogaOverlayFit { id, limits: OverlayLimits::NONE, own, has_height, measured: None, size })
    }

    fn last_window(&self) -> Viewport {
        let (_, width, height, scale_factor) = self.last_pass.unwrap_or((NodeId::ROOT, 0.0, 0.0, 1.0));
        Viewport { width, height, scale_factor }
    }

    /// Where the overlay `id` is in `overlay_fits`, if the last pass has laid it out.
    fn overlay_fit(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> Option<usize> {
        if let Some(at) = self.overlay_fits.iter().position(|fit| fit.id == id) {
            return Some(at);
        }
        let fit = self.own_overlay(store, id, self.last_window(), interaction)?;
        self.overlay_fits.push(fit);
        Some(self.overlay_fits.len() - 1)
    }

    fn overlay_size_within(
        &mut self,
        store: &NodeStore,
        fit: &mut YogaOverlayFit,
        limits: &OverlayLimits,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> Size {
        let YogaOverlayFit { id, own, has_height, .. } = *fit;
        limits.fit(&own, |width| match fit.measured {
            _ if has_height => own.size.height,
            Some(known) if known.width == width => known.height,
            _ => {
                let height = self
                    .calculate_subtree(store, id, (Some(width), None), (true, true), viewport, interaction)
                    .map_or(own.size.height, |(_, height)| height);
                let _ = self.sync_node_props_with_deferred(store, id, None, None, None, interaction);
                fit.measured = Some(Size::new(width, height));
                height
            }
        })
    }

    fn lay_out_overlay(
        &mut self,
        store: &NodeStore,
        fit: &YogaOverlayFit,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) {
        let Some(rect) = self.computed_rects.get(&fit.id) else { return };
        let request = SubtreeRelayoutRequest {
            id: fit.id,
            origin_x: rect.x,
            origin_y: rect.y,
            known_w: Some(fit.size.width),
            known_h: Some(fit.size.height),
            viewport,
            clear_min_max: true,
        };
        let _ = self.relayout_subtree_with_size(store, request, interaction);
    }

    /// Lays the overlays out within their limits after a pass, which has laid them out at their own size.
    pub(crate) fn refit_overlays(
        &mut self,
        store: &NodeStore,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) {
        let mut fits = core::mem::take(&mut self.overlay_fits);
        fits.retain_mut(|fit| {
            if !self.top_layer.is_hoisted(fit.id) {
                return false;
            }
            let Some(mut own) = self.own_overlay(store, fit.id, viewport, interaction) else { return false };
            own.limits = fit.limits;
            own.size = self.overlay_size_within(store, &mut own, &fit.limits, viewport, interaction);
            if own.size != own.own.size {
                self.lay_out_overlay(store, &own, viewport, interaction);
            }
            *fit = own;
            true
        });
        self.overlay_fits = fits;
    }

    /// See [`nativeview_layout::StoreLayoutEngine::measure_overlay`].
    pub(crate) fn measure_overlay_within(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Option<Size> {
        let at = self.overlay_fit(store, id, interaction)?;
        let mut fit = self.overlay_fits[at];
        if fit.limits == *limits {
            return Some(fit.size);
        }
        let size = self.overlay_size_within(store, &mut fit, limits, self.last_window(), interaction);
        self.overlay_fits[at] = fit;
        Some(size)
    }

    /// See [`nativeview_layout::StoreLayoutEngine::fit_overlay`].
    pub(crate) fn fit_overlay_within(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Option<FittedOverlay> {
        let size = self.measure_overlay_within(store, id, limits, interaction)?;
        let at = self.overlay_fit(store, id, interaction)?;
        let fit = &mut self.overlay_fits[at];
        fit.limits = *limits;
        let is_laid_out = fit.size != size;
        fit.size = size;
        let fit = *fit;
        if is_laid_out {
            self.lay_out_overlay(store, &fit, self.last_window(), interaction);
        }
        Some(FittedOverlay { size, is_laid_out, needs_pass: false })
    }
}
