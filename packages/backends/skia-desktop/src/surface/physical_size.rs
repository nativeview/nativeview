//! Single path for applying a `(physical extent, scale)` change to one desktop window, shared by
//! the `winit` host (`Resized`, `ScaleFactorChanged`, deferred reconcile) and headless multi-window
//! hosts, so tests exercise the production code rather than a copy.

use nativeview_abi::SurfaceId;
use nativeview_engine::Viewport;
use nativeview_interop::{WindowManager, WindowRect};

use crate::host_bridge::DesktopHostBridge;
use crate::session::DesktopSession;
use crate::{DesktopApp, DesktopHostError};

/// Redraws to let pass after a `ScaleFactorChanged` that did not change the physical extent
/// before reconciling the logical viewport.
pub const SCALE_RECONCILE_GRACE_REDRAWS: u8 = 1;

/// Pending logical-viewport reconcile after a scale change with an unchanged physical extent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScaleReconcile {
    /// No deferred logical-viewport reconciliation is pending.
    #[default]
    Idle,
    /// Waiting `grace_redraws` redraws before reconciling logical extent against physical pixels.
    Pending {
        /// Remaining grace redraws before reconciling.
        grace_redraws: u8,
    },
}

impl ScaleReconcile {
    /// Returns a [`Self::Pending`] state armed with [`SCALE_RECONCILE_GRACE_REDRAWS`].
    #[inline]
    pub const fn armed() -> Self {
        Self::Pending {
            grace_redraws: SCALE_RECONCILE_GRACE_REDRAWS,
        }
    }

    /// Returns `true` when a deferred scale reconciliation is pending.
    #[inline]
    pub const fn is_pending(self) -> bool {
        matches!(self, Self::Pending { .. })
    }

    /// Advances on `RedrawRequested`; `true` means the reconcile is due now (state becomes `Idle`).
    #[inline]
    pub fn on_redraw(&mut self) -> bool {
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
pub enum Extent {
    /// New physical pixel extent; logical viewport becomes `physical / scale`.
    Physical(u32, u32),
    /// Physical extent not (yet) changed: keep the logical viewport, update only the scale.
    KeepLogical,
}

/// Extent for a `ScaleFactorChanged`: the OS already applied a new non-empty physical size
/// (`Physical`), or not yet / never will (`KeepLogical`, arm [`ScaleReconcile`]).
#[inline]
pub fn scale_change_extent(current_physical: (u32, u32), session_physical: (u32, u32)) -> Extent {
    let (w, h) = current_physical;
    if w > 0 && h > 0 && (w, h) != session_physical {
        Extent::Physical(w, h)
    } else {
        Extent::KeepLogical
    }
}

/// Applies the initial OS window physical extent and HiDPI scale on window spawn.
/// When either physical dimension is zero (e.g. minimized or deferred configure), preserves the
/// initial logical viewport and updates only the scale factor instead of collapsing to `1x1`.
pub(crate) fn apply_initial_window_size<A: DesktopApp>(
    session: &mut DesktopSession<A>,
    physical_size: (u32, u32),
    scale: f32,
) -> Result<(), DesktopHostError> {
    let (w, h) = physical_size;
    if w > 0 && h > 0 {
        session.resize(w, h, scale)
    } else {
        session.set_scale_factor(scale)
    }
}

/// Window-independent half of a size/scale change: session layout, per-surface scale + theme
/// broadcast, and window-manager / host bridge bounds update.
pub fn apply_physical_size<A: DesktopApp>(
    session: &mut DesktopSession<A>,
    services: &dyn DesktopHostBridge,
    window_manager: Option<&mut WindowManager>,
    surface_id: SurfaceId,
    extent: Extent,
    scale: f32,
) -> Result<Viewport, DesktopHostError> {
    if matches!(extent, Extent::Physical(0, _) | Extent::Physical(_, 0)) {
        return Ok(session.viewport());
    }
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
        Some(event) if session.dispatch_host_event(&event) => {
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
        let cur = services
            .window_bounds(surface_id)
            .unwrap_or(WindowRect::new(0.0, 0.0, vp.width, vp.height));
        services.on_os_surface_bounds_changed(
            surface_id,
            WindowRect::new(cur.x, cur.y, vp.width, vp.height),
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

    #[test]
    fn apply_initial_window_size_preserves_viewport_on_zero_extent_and_resizes_nonzero() {
        use nativeview_abi::ColorRgba;
        use nativeview_view::Node;

        let app = crate::ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, Node::new);
        let mut session = DesktopSession::new(
            app,
            SurfaceId::ROOT,
            Viewport { width: 420.0, height: 780.0, scale_factor: 1.0 },
            ColorRgba::BLACK,
            false,
        );
        session.ingest_frame().expect("initial ingest");

        // Zero extent on window spawn must NOT collapse logical viewport to 1x1, while still
        // applying the live OS scale factor.
        for zero in [(0, 0), (0, 780), (420, 0)] {
            apply_initial_window_size(&mut session, zero, 2.0).expect("zero spawn size");
            assert_eq!(session.viewport().width, 420.0);
            assert_eq!(session.viewport().height, 780.0);
            assert_eq!(session.viewport().scale_factor, 2.0);
        }

        // Non-zero extent applies exact physical size / scale.
        apply_initial_window_size(&mut session, (1280, 720), 2.0).expect("nonzero spawn size");
        assert_eq!(session.physical_size(), (1280, 720));
        assert_eq!(session.viewport().width, 640.0);
        assert_eq!(session.viewport().height, 360.0);
        assert_eq!(session.viewport().scale_factor, 2.0);
    }
}
