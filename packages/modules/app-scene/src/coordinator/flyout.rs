//! Anchored flyout display-selection and geometry helpers for [`HostAppScene`].

use std::sync::PoisonError;

use nativeview_abi::SurfaceId;
use nativeview_host_services::ServiceError;
use nativeview_interop::{compute_flyout_rect, snap_rect_to_scale, BarEdge, WindowRect};

use crate::convert::{edge_to_interop, map_wm_error, rect_to_interop};
use crate::morph::{MorphFrame, ScreenAnchorRect};
use crate::spec::{
    DisplayInfo, FlyoutAnchorKind, ScreenRect, SurfaceBoundsUpdate, SurfaceOpenSpec, SurfaceRole,
};
use crate::policy::{FLYOUT_ANCHOR_GAP_PX, FLYOUT_SCREEN_MARGIN_PX};

use super::{AppSceneCommand, HostAppScene};

#[inline]
pub(super) fn rect_contains_point(r: ScreenRect, x: f32, y: f32) -> bool {
    x >= r.x && x <= r.x + r.width && y >= r.y && y <= r.y + r.height
}

pub(super) fn pick_display_for_anchor(
    displays: &[DisplayInfo],
    anchor: ScreenRect,
) -> (WindowRect, f32) {
    let cx = anchor.x + anchor.width * 0.5;
    let cy = anchor.y + anchor.height * 0.5;
    let chosen = displays
        .iter()
        .find(|d| {
            cx >= d.bounds_x
                && cx <= d.bounds_x + d.bounds_width
                && cy >= d.bounds_y
                && cy <= d.bounds_y + d.bounds_height
        })
        .or_else(|| displays.iter().find(|d| d.is_primary))
        .or_else(|| displays.first());
    match chosen {
        Some(d) => (
            WindowRect::new(d.work_x, d.work_y, d.work_width, d.work_height),
            if d.scale_factor.is_finite() && d.scale_factor > 0.0 {
                d.scale_factor
            } else {
                1.0
            },
        ),
        None => (WindowRect::new(0.0, 25.0, 1440.0, 875.0), 1.0),
    }
}

impl HostAppScene {
    /// Resolves a `desktop-menu` `tray_id` into a work-area-aware [`ScreenAnchorRect`] for
    /// cross-surface flyout and multi-detent morph positioning across Apple, Windows, and Linux.
    pub fn resolve_screen_anchor_for_tray(
        &self,
        tray_id: u32,
        is_rtl: bool,
    ) -> Option<ScreenAnchorRect> {
        let resolved = self.resolve_status_anchor(tray_id)?;
        let displays = self.platform.list_displays().unwrap_or_default();
        Some(resolved.to_screen_anchor(&displays, is_rtl))
    }

    /// Applies one [`MorphFrame`] produced by [`crate::DetentMorphEngine`] to a live flyout
    /// surface, updating `WindowManager`, dispatching `AppSceneCommand::ApplyMorphFrame`, and
    /// emitting `SurfaceBoundsUpdate`.
    pub fn apply_morph_frame(
        &self,
        surface_id: SurfaceId,
        frame: MorphFrame,
    ) -> Result<(), ServiceError> {
        let (actual, scale_factor) = {
            let mut st = self.lock();
            if !st.surfaces.contains_key(&surface_id) {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} not found",
                    surface_id.raw()
                )));
            }
            let sf = st
                .surfaces
                .get(&surface_id)
                .map(|e| e.scale_factor)
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(1.0);
            st.wm
                .set_bounds_with_scale(surface_id, rect_to_interop(frame.bounds), sf)
                .map_err(map_wm_error)?;
            st.drain_wm_events();
            let actual = st
                .wm
                .get(surface_id)
                .map(|w| {
                    let b = w.descriptor.bounds;
                    ScreenRect::new(b.x, b.y, b.width, b.height)
                })
                .unwrap_or(frame.bounds);
            (actual, sf)
        };
        let mut applied = frame;
        applied.bounds = actual;
        self.dispatch_command(AppSceneCommand::ApplyMorphFrame {
            surface_id,
            frame: applied,
        });
        self.emit_bounds(SurfaceBoundsUpdate {
            surface_id: surface_id.raw(),
            x: actual.x,
            y: actual.y,
            width: actual.width,
            height: actual.height,
            scale_factor,
        });
        Ok(())
    }

    /// Computes clamped flyout bounds for `surface_id` given an intrinsic/requested content size,
    /// respecting `[min_size, max_size]`, live status-item anchor, display work area, and scale.
    pub fn compute_flyout_bounds_for_size(
        &self,
        surface_id: SurfaceId,
        raw_width: f32,
        raw_height: f32,
    ) -> Option<ScreenRect> {
        let (spec, parent_bounds) = {
            let st = self.lock();
            let entry = st.surfaces.get(&surface_id)?;
            if entry.role != SurfaceRole::AnchoredFlyout {
                return None;
            }
            let parent_bounds = SurfaceId::from_raw(entry.spec.parent_surface_id)
                .and_then(|pid| st.wm.get(pid))
                .map(|w| w.descriptor.bounds);
            (entry.spec.clone(), parent_bounds)
        };
        let mut w = if raw_width.is_finite() && raw_width > 0.0 {
            raw_width
        } else {
            spec.initial_bounds.width
        };
        let mut h = if raw_height.is_finite() && raw_height > 0.0 {
            raw_height
        } else {
            spec.initial_bounds.height
        };
        if let Some(min_s) = spec.min_size {
            w = w.max(min_s.width);
            h = h.max(min_s.height);
        }
        if let Some(max_s) = spec.max_size {
            w = w.min(max_s.width);
            h = h.min(max_s.height);
        }
        Some(self.resolve_flyout_bounds(&spec, w, h, parent_bounds).0)
    }

    pub(super) fn resolve_flyout_bounds(
        &self,
        spec: &SurfaceOpenSpec,
        width: f32,
        height: f32,
        parent_bounds: Option<WindowRect>,
    ) -> (ScreenRect, Option<ScreenRect>, f32) {
        let displays = self.platform.list_displays().unwrap_or_default();
        if spec.role != SurfaceRole::AnchoredFlyout {
            let rect = ScreenRect::new(spec.initial_bounds.x, spec.initial_bounds.y, width, height);
            let (_, scale) = pick_display_for_anchor(&displays, rect);
            return (rect, spec.anchor_rect, scale);
        }
        let (anchor_rect, bar_edge) = match spec.anchor_kind {
            FlyoutAnchorKind::StatusItem => {
                let resolved = self
                    .anchor_resolver
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .and_then(|f| f(spec.anchor_id));
                if let Some(r) = resolved {
                    (Some(r.rect), r.bar_edge)
                } else {
                    (spec.anchor_rect, BarEdge::Top)
                }
            }
            FlyoutAnchorKind::SurfaceRect => {
                let r = spec.anchor_rect.map(|local| match parent_bounds {
                    Some(pb) => {
                        ScreenRect::new(pb.x + local.x, pb.y + local.y, local.width, local.height)
                    }
                    None => local,
                });
                (r, BarEdge::Unknown)
            }
            FlyoutAnchorKind::ScreenRect => (spec.anchor_rect, BarEdge::Unknown),
            FlyoutAnchorKind::None => (None, BarEdge::Unknown),
        };
        let Some(anchor) = anchor_rect else {
            let rect = ScreenRect::new(spec.initial_bounds.x, spec.initial_bounds.y, width, height);
            let (_, scale) = pick_display_for_anchor(&displays, rect);
            return (rect, None, scale);
        };
        let (work_area, scale) = pick_display_for_anchor(&displays, anchor);
        let placed = compute_flyout_rect(
            rect_to_interop(anchor),
            width,
            height,
            work_area,
            edge_to_interop(spec.preferred_edge),
            bar_edge,
            FLYOUT_ANCHOR_GAP_PX as f32,
            FLYOUT_SCREEN_MARGIN_PX as f32,
        );
        let snapped = snap_rect_to_scale(placed, work_area, scale);
        (
            ScreenRect::new(snapped.x, snapped.y, snapped.width, snapped.height),
            Some(anchor),
            scale,
        )
    }
}
