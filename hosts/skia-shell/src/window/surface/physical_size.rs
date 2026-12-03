//! Single path for applying a `(physical extent, scale)` change to one desktop window, shared by
//! the `winit` host (`Resized`, `ScaleFactorChanged`, deferred reconcile) and the headless
//! multi-window test host, so tests exercise the production code rather than a copy.

use nve_abi::SurfaceId;
use nve_engine::Viewport;
use nve_interop::{WindowManager, WindowRect};

use crate::window::session::DesktopSession;
use crate::window::{DesktopApp, DesktopHostError};
use crate::host_services::{SkiaHostEvent, SkiaHostServices};

/// Redraws to let pass after a `ScaleFactorChanged` that did not change the physical extent
/// before reconciling the logical viewport. X11 delivers the matching `Resized` asynchronously
/// (after the server's `ConfigureNotify`), so the first `RedrawRequested` can precede it;
/// reconciling there would lay out at `old_physical / new_scale` for one frame.
pub(crate) const SCALE_RECONCILE_GRACE_REDRAWS: u8 = 1;

/// Pending logical-viewport reconcile after a scale change with an unchanged physical extent.
/// Fixed-size windows (maximized / fullscreen / tiled) never receive a follow-up `Resized`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScaleReconcile {
    #[default]
    Idle,
    Pending { grace_redraws: u8 },
}

impl ScaleReconcile {
    #[inline]
    pub(crate) const fn armed() -> Self {
        Self::Pending {
            grace_redraws: SCALE_RECONCILE_GRACE_REDRAWS,
        }
    }

    #[inline]
    pub(crate) const fn is_pending(self) -> bool {
        matches!(self, Self::Pending { .. })
    }

    /// Advances on `RedrawRequested`; `true` means the reconcile is due now (state becomes
    /// `Idle`). While still in grace the caller must request another redraw.
    #[inline]
    pub(crate) fn on_redraw(&mut self) -> bool {
        match *self {
            Self::Idle => false,
            Self::Pending { grace_redraws: 0 } => {
                *self = Self::Idle;
                true
            }
            Self::Pending { grace_redraws } => {
                *self = Self::Pending {
                    grace_redraws: grace_redraws - 1,
                };
                false
            }
        }
    }
}

/// Which extent a window change applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Extent {
    /// New physical pixel extent; logical viewport becomes `physical / scale`.
    Physical(u32, u32),
    /// Physical extent not (yet) changed: keep the logical viewport, update only the scale.
    KeepLogical,
}

/// Extent for a `ScaleFactorChanged`: the OS already applied a new non-empty physical size
/// (`Physical`), or not yet / never will (`KeepLogical`, arm [`ScaleReconcile`]).
#[inline]
pub(crate) fn scale_change_extent(current_physical: (u32, u32), session_physical: (u32, u32)) -> Extent {
    let (w, h) = current_physical;
    if w > 0 && h > 0 && (w, h) != session_physical {
        Extent::Physical(w, h)
    } else {
        Extent::KeepLogical
    }
}

/// Window-independent half of a size/scale change: session layout, per-surface scale + theme
/// broadcast, and window-manager / `HostAppScene` bounds update.
pub(crate) fn apply_physical_size<A: DesktopApp>(
    session: &mut DesktopSession<A>,
    services: &SkiaHostServices,
    window_manager: Option<&mut WindowManager>,
    surface_id: SurfaceId,
    extent: Extent,
    scale: f32,
) -> Result<Viewport, DesktopHostError> {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        session.viewport().scale_factor
    };
    let applied = match extent {
        Extent::Physical(w, h) => session.resize(w, h, scale),
        Extent::KeepLogical => session.set_scale_factor(scale),
    };
    let token = session.direct_surface_token();
    let themed = match services.update_scale_factor_for_surface(surface_id, token, scale) {
        Some(snap) if session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap)) => {
            session.render_and_rasterize().map(|_| ())
        }
        _ => Ok(()),
    };
    let vp = session.viewport();
    if let Some(wm) = window_manager {
        let cur = wm
            .get(surface_id)
            .map(|w| w.descriptor.bounds)
            .unwrap_or_default();
        let _ = wm.set_bounds_with_scale(
            surface_id,
            WindowRect::new(cur.x, cur.y, vp.width, vp.height),
            scale,
        );
    } else {
        let app_scene = services.app_scene();
        let cur = app_scene
            .window_bounds(surface_id)
            .unwrap_or(nve_app_scene::ScreenRect::new(0.0, 0.0, vp.width, vp.height));
        app_scene.on_os_surface_bounds_changed(
            surface_id,
            nve_app_scene::ScreenRect::new(cur.x, cur.y, vp.width, vp.height),
            scale,
        );
    }
    applied.and(themed).map(|()| vp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_reconcile_waits_grace_redraws_then_fires_once() {
        let mut r = ScaleReconcile::armed();
        for _ in 0..SCALE_RECONCILE_GRACE_REDRAWS {
            assert!(!r.on_redraw(), "grace redraw must not reconcile (X11 Resized may follow)");
            assert!(r.is_pending());
        }
        assert!(r.on_redraw());
        assert_eq!(r, ScaleReconcile::Idle);
        assert!(!r.on_redraw());
    }

    #[test]
    fn scale_change_extent_detects_applied_physical_resize_only() {
        assert_eq!(scale_change_extent((200, 100), (100, 50)), Extent::Physical(200, 100));
        assert_eq!(scale_change_extent((100, 50), (100, 50)), Extent::KeepLogical);
        assert_eq!(scale_change_extent((0, 50), (100, 50)), Extent::KeepLogical);
    }
}
