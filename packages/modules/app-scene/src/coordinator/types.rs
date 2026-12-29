//! Shared public coordinator types (`ResolvedStatusAnchor`, `AppSceneCommand`, `OsCloseAction`)
//! for [`super::HostAppScene`].

use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_interop::{BarEdge, SurfacePresentation};

use crate::morph::{MorphFrame, ScreenAnchorRect};
use crate::spec::{AppPresence, DisplayInfo, SceneState, ScreenRect, SurfaceOpenSpec};

/// Typed OS display identifier for [`ResolvedStatusAnchor`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct DisplayId(pub u32);

/// Resolved status-item anchor (`rect` in top-left logical coords, `bar_edge`, `display_id`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedStatusAnchor {
    pub rect: ScreenRect,
    pub bar_edge: BarEdge,
    pub display_id: DisplayId,
}

impl ResolvedStatusAnchor {
    /// Enriches this status-item anchor with its hosting display's work area and scale factor.
    #[must_use]
    pub fn to_screen_anchor(self, displays: &[DisplayInfo], is_rtl: bool) -> ScreenAnchorRect {
        let matched = displays
            .iter()
            .find(|d| self.display_id.0 != 0 && d.display_id == self.display_id.0);
        match matched {
            Some(d) => ScreenAnchorRect::from_raw(
                self.rect,
                ScreenRect::new(d.work_x, d.work_y, d.work_width, d.work_height),
                d.scale_factor,
                d.display_id,
                self.bar_edge,
                true,
                is_rtl,
            ),
            None => ScreenAnchorRect::resolve_from_displays(
                self.rect,
                displays,
                self.bar_edge,
                true,
                is_rtl,
            ),
        }
    }
}

/// Callback resolving a `desktop-menu` `tray_id` to its live screen-space anchor rectangle.
pub type StatusItemAnchorResolver =
    Arc<dyn Fn(u32) -> Option<ResolvedStatusAnchor> + Send + Sync>;

/// Callback receiving asynchronous OS realization commands emitted by [`super::HostAppScene`].
pub type AppSceneCommandSink = Arc<dyn Fn(AppSceneCommand) + Send + Sync>;

/// Asynchronous OS-window realization command emitted by [`super::HostAppScene`] for the host event loop.
#[derive(Debug, Clone, PartialEq)]
pub enum AppSceneCommand {
    SetPresence {
        requested: AppPresence,
        effective: AppPresence,
    },
    RequestAppQuit,
    OpenSurface {
        surface_id: SurfaceId,
        spec: SurfaceOpenSpec,
        presentation: SurfacePresentation,
        computed_bounds: ScreenRect,
    },
    ShowSurface {
        surface_id: SurfaceId,
        spec: SurfaceOpenSpec,
        computed_bounds: Option<ScreenRect>,
    },
    HibernateSurface {
        surface_id: SurfaceId,
    },
    CloseSurface {
        surface_id: SurfaceId,
        closed_ids: Vec<SurfaceId>,
    },
    FocusSurface {
        surface_id: SurfaceId,
    },
    SetTitle {
        surface_id: SurfaceId,
        title: String,
    },
    SetBounds {
        surface_id: SurfaceId,
        bounds: ScreenRect,
    },
    ApplyMorphFrame {
        surface_id: SurfaceId,
        frame: MorphFrame,
    },
    SetSceneState {
        surface_id: SurfaceId,
        state: SceneState,
    },
    ReanchorFlyout {
        surface_id: SurfaceId,
        bounds: ScreenRect,
    },
    RespondCloseRequest {
        surface_id: SurfaceId,
        allow: bool,
        closed_ids: Vec<SurfaceId>,
    },
}

/// Outcome of an OS window close button request routed through [`super::HostAppScene::request_os_close`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsCloseAction {
    /// Blocked by an active modal child; host should focus the modal child instead.
    BlockedByModal(SurfaceId),
    /// Surface has `hibernate_on_dismiss == true`; host should hide/hibernate instead of closing.
    Hibernate,
    /// `CloseRequested` lifecycle event emitted; host should deliver and await `respond_close_request`.
    CloseRequested,
    /// Surface unknown or already close-pending; host should ignore.
    Ignore,
}
