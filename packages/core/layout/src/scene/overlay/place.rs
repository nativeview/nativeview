//! Where each hoisted overlay goes and how large it is there: beside its anchor, or in the window without one. The layout
//! engine lays its contents out at that size ([`StoreLayoutEngine::fit_overlay`]).

use nativeview_abi::ColorRgba;
use nativeview_abi::num::finite_non_neg_f32;
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AnchorFallbackKind, OverlayFlags, OverlayLayer, OverlayPlacement, OverlayRef, ResolvedAnchorFallback,
};
use nativeview_tables::transform::Transform2D;

use crate::anchor::AnchorIndex;
use crate::overlay::{
    FittedOverlay, OverlayLimits, PositionOptions, Rect, Size, Viewport as OverlayViewport, choose_placement,
};
use crate::{StoreLayoutEngine, round_to_pixel_grid};

use super::super::LaidOutScene;
use super::resolved::ResolvedOverlay;

/// A place in the window, and whether the contents were laid out again for it.
struct Place {
    x: f32,
    y: f32,
    fitted: FittedOverlay,
    placement: OverlayPlacement,
    fallback: ResolvedAnchorFallback,
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Resolves the hoisted overlay `id`, and lays its contents out again if it has another size now.
    pub(super) fn resolve_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        ov: OverlayRef<'_>,
        anchor_index: &mut AnchorIndex,
        resolve_transform: &impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> (ResolvedOverlay, FittedOverlay) {
        let anchor = anchor_index.lookup_scoped(store, id, ov.anchor_id(), true);
        let beside = anchor.and_then(|anchor| self.visual_rect_of_with_transform(store, anchor, resolve_transform));
        let place = match beside {
            Some(rect) => {
                self.place_beside(store, id, &ov, Rect::new(rect.x, rect.y, rect.width, rect.height))
            }
            None => self.place_in_window(store, id, &ov),
        };
        let options = ov.options();
        let layer = ov.layer();
        let is_modal = layer == OverlayLayer::Modal;
        let resolved = ResolvedOverlay {
            node: id,
            origin_x: place.x,
            origin_y: place.y,
            width: place.fitted.size.width,
            height: place.fitted.size.height,
            placement: place.placement,
            layer,
            presentation: ov.presentation(),
            is_modal,
            has_backdrop_scrim: is_modal || options.contains(OverlayFlags::BACKDROP_SCRIM),
            light_dismiss: options.light_dismiss_on(layer),
            close_on_escape: options.closes_on_escape(),
            backdrop_color: ColorRgba::from(ov.backdrop_color()),
            anchor: anchor.unwrap_or(NodeId::NULL),
            fallback: place.fallback,
        };
        (resolved, place.fitted)
    }

    fn window(&self) -> OverlayViewport {
        OverlayViewport::new(finite_non_neg_f32(self.viewport.width), finite_non_neg_f32(self.viewport.height))
    }

    /// A limit in whole pixels: an anchor that scrolls or is transformed has rounding errors in its size, and a menu must not
    /// be laid out again for those.
    fn limit(&self, length: f32) -> f32 {
        round_to_pixel_grid(finite_non_neg_f32(length), self.viewport.scale_factor)
    }

    /// No larger than the window without `padding` at each edge.
    fn within_window(&self, padding: f32) -> OverlayLimits {
        let window = self.window();
        OverlayLimits {
            max_width: self.limit(window.width - 2.0 * padding),
            max_height: self.limit(window.height - 2.0 * padding),
            ..OverlayLimits::NONE
        }
    }

    fn fit_overlay(&mut self, store: &NodeStore, id: NodeId, limits: &OverlayLimits) -> FittedOverlay {
        self.layout.fit_overlay(store, id, limits, Some(&self.interaction)).unwrap_or_default()
    }

    fn place_beside(&mut self, store: &NodeStore, id: NodeId, ov: &OverlayRef<'_>, anchor: Rect) -> Place {
        let flags = ov.options();
        let options = PositionOptions {
            placement: ov.placement(),
            offset: ov.offset_px(),
            viewport_padding: finite_non_neg_f32(ov.viewport_padding_px()),
            flip: flags.contains(OverlayFlags::FLIP),
            shift: flags.contains(OverlayFlags::SHIFT),
            auto_size: flags.contains(OverlayFlags::AUTO_SIZE),
            fallback_placements: Vec::new(),
        };
        let matched = ov.size_match();
        let mut limits = if options.shift || options.auto_size {
            self.within_window(options.viewport_padding)
        } else {
            OverlayLimits::NONE
        };
        limits.height = matched.matches_height().then(|| self.limit(anchor.height));
        if matched.matches_width() {
            limits.width = Some(self.limit(anchor.width));
        } else if options.auto_size {
            limits.min_width = self.limit(anchor.width);
        }

        let wanted = self.layout.measure_overlay(store, id, &limits, Some(&self.interaction)).unwrap_or_default();
        let chosen = choose_placement(anchor, wanted, self.window(), &options);
        if options.auto_size {
            let room = chosen.room();
            limits.max_width = limits.max_width.min(self.limit(room.width));
            limits.max_height = limits.max_height.min(self.limit(room.height));
        }
        let fitted = self.fit_overlay(store, id, &limits);
        let position = chosen.position(fitted.size);
        Place { x: position.x, y: position.y, fitted, placement: position.placement, fallback: position.fallback }
    }

    /// Without an anchor, a dialog is in the middle of the window, unless it has insets: they are those of the window, so a
    /// bottom sheet or a corner overlay docks as it does in a browser.
    fn place_in_window(&mut self, store: &NodeStore, id: NodeId, ov: &OverlayRef<'_>) -> Place {
        let window = self.window();
        let padding = finite_non_neg_f32(ov.viewport_padding_px());
        let is_shifted = ov.options().contains(OverlayFlags::SHIFT);
        let layout = self.style_cascade().overlay_box_layout(store, id);
        let (cq_width, cq_height) = self.layout.committed_cq_basis(id);
        let or_window = |container: f32, window: f32| if container > 0.0 { container } else { window };
        let (cq_width, cq_height) = (or_window(cq_width, window.width), or_window(cq_height, window.height));
        let inset = |length: Length, side: f32| {
            length.resolve_with_container(side, cq_width, cq_height).filter(|inset| inset.is_finite())
        };
        let (left, right) = (inset(layout.inset_left, window.width), inset(layout.inset_right, window.width));
        let (top, bottom) = (inset(layout.inset_top, window.height), inset(layout.inset_bottom, window.height));
        let is_centered = ov.layer() == OverlayLayer::Modal && [left, right, top, bottom].iter().all(Option::is_none);

        let is_held = is_centered || is_shifted || ov.options().contains(OverlayFlags::AUTO_SIZE);
        let limits = if is_held { self.within_window(padding) } else { OverlayLimits::NONE };
        let fitted = self.fit_overlay(store, id, &limits);
        let Size { width, height } = fitted.size;

        let (mut x, mut y) = if is_centered {
            (((window.width - width) * 0.5).max(padding), ((window.height - height) * 0.5).max(padding))
        } else {
            let own = self.layout.layout_of(id).unwrap_or_default();
            (
                left.or(right.map(|right| window.width - right - width)).unwrap_or(own.x),
                top.or(bottom.map(|bottom| window.height - bottom - height)).unwrap_or(own.y),
            )
        };
        if is_shifted {
            x = x.clamp(padding, (window.width - padding - width).max(padding));
            y = y.clamp(padding, (window.height - padding - height).max(padding));
        }
        let placement = ov.placement();
        let fallback = ResolvedAnchorFallback::new(AnchorFallbackKind::None, Some(placement.side()));
        Place { x, y, fitted, placement, fallback }
    }
}
