//! `AppSceneBackend` trait implementation for [`WebAppScene`].

use nve_abi::SurfaceId;
use nve_app_scene::convert::{edge_to_interop, map_wm_error, scene_state_to_interop};
use nve_app_scene::{
    validate_badge, validate_flyout_reanchor_spec, validate_screen_rect,
    validate_surface_open_spec, validate_title, AppPresence, AppSceneBackend, AppSceneCapabilities,
    DisplayInfo, FlyoutAnchorKind, FlyoutReanchorSpec, SceneState, ScreenRect,
    SurfaceLifecycleKind, SurfaceOpenSpec, SurfaceRole,
};
use nve_host_services::ServiceError;
use nve_interop::{
    compute_flyout_rect, BarEdge, SceneState as InteropSceneState, WindowRect,
    DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
};

use crate::driver::clamp_extension_popup_size;
use crate::{WebAppScene, WebSceneState};

impl AppSceneBackend for WebAppScene {
    #[inline]
    fn capabilities(&self) -> Result<AppSceneCapabilities, ServiceError> {
        Ok(self.driver.environment_caps().to_app_scene_capabilities())
    }

    fn set_app_presence(&self, presence: AppPresence) -> Result<(), ServiceError> {
        let caps = self.driver.environment_caps();
        if !caps.is_browser {
            return Err(ServiceError::Unsupported);
        }
        match presence {
            AppPresence::Standard => Ok(()),
            AppPresence::Accessory | AppPresence::Adaptive => Err(ServiceError::Unsupported),
        }
    }

    fn set_app_badge(&self, label: Option<String>) -> Result<(), ServiceError> {
        validate_badge(label.as_deref())?;
        let caps = self.driver.environment_caps().to_app_scene_capabilities();
        if !caps.supports_app_badge {
            return Err(ServiceError::Unsupported);
        }
        self.driver.set_badge(label.as_deref())?;
        self.lock().badge = label;
        Ok(())
    }

    fn request_app_quit(&self) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<SurfaceId, ServiceError> {
        self.open_or_reuse(spec)
    }

    fn toggle_surface(&self, spec: SurfaceOpenSpec) -> Result<Option<SurfaceId>, ServiceError> {
        validate_surface_open_spec(&spec)?;
        let caps = self.driver.environment_caps();
        self.check_open_capability(caps, &spec)?;

        let existing_visible = {
            let mut st = self.lock();
            let anchor_point = spec
                .anchor_rect
                .map(|r| (r.x + r.width * 0.5, r.y + r.height * 0.5));
            if spec.role == SurfaceRole::AnchoredFlyout
                && spec.anchor_kind == FlyoutAnchorKind::StatusItem
                && st.debounce.should_suppress_reopen(st.clock_ns, anchor_point)
            {
                st.debounce.clear();
                return Ok(None);
            }
            if let Some(&existing) = st.singletons.get(&spec.surface_key)
                && let Some(win) = st.wm.get(existing)
                && win.scene_state != InteropSceneState::Hibernated
            {
                let force = st
                    .surfaces
                    .get(&existing)
                    .is_none_or(|e| !e.hibernate_on_dismiss);
                Some((existing, force))
            } else {
                None
            }
        };
        if let Some((existing, force)) = existing_visible {
            self.close_or_hibernate(existing, force)?;
            return Ok(None);
        }
        let mut singleton_spec = spec;
        singleton_spec.singleton = true;
        self.open_or_reuse(singleton_spec).map(Some)
    }

    fn close_surface(&self, surface_id: SurfaceId, force: bool) -> Result<(), ServiceError> {
        if !self.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        self.close_or_hibernate(surface_id, force)
    }

    fn focus_surface(&self, surface_id: SurfaceId) -> Result<(), ServiceError> {
        if !self.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let (role, sink) = {
            let mut st = self.lock();
            let role = st
                .surfaces
                .get(&surface_id)
                .map(|e| e.role)
                .ok_or_else(|| {
                    ServiceError::InvalidArg(format!("surface {} not found", surface_id.raw()))
                })?;
            st.wm.focus_window(surface_id).map_err(map_wm_error)?;
            (role, st.event_sink)
        };
        self.driver.focus_surface(surface_id, role)?;
        self.emit_lifecycle(sink, surface_id, SurfaceLifecycleKind::Focused);
        Ok(())
    }

    fn set_surface_title(&self, surface_id: SurfaceId, title: String) -> Result<(), ServiceError> {
        validate_title(&title)?;
        if !self.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let role = {
            let mut st = self.lock();
            let role = st
                .surfaces
                .get(&surface_id)
                .map(|e| e.role)
                .ok_or_else(|| {
                    ServiceError::InvalidArg(format!("surface {} not found", surface_id.raw()))
                })?;
            st.wm.set_title(surface_id, title.clone()).map_err(map_wm_error)?;
            role
        };
        self.driver.set_surface_title(surface_id, role, &title)
    }

    fn set_surface_bounds(
        &self,
        surface_id: SurfaceId,
        bounds: ScreenRect,
    ) -> Result<(), ServiceError> {
        validate_screen_rect(bounds, true, "bounds")?;
        if !self.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let (role, target_bounds) = {
            let st = self.lock();
            let Some(entry) = st.surfaces.get(&surface_id) else {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} not found",
                    surface_id.raw()
                )));
            };
            let adjusted = if entry.is_extension_popup_surface {
                let clamped = clamp_extension_popup_size(
                    bounds.width,
                    bounds.height,
                    entry.min_size,
                    entry.max_size,
                );
                ScreenRect::new(0.0, 0.0, clamped.width, clamped.height)
            } else {
                bounds
            };
            (entry.role, adjusted)
        };
        let actual = self.driver.set_surface_bounds(surface_id, role, target_bounds)?;
        let sink = {
            let mut st = self.lock();
            st.wm
                .set_bounds(
                    surface_id,
                    WindowRect::new(actual.x, actual.y, actual.width, actual.height),
                )
                .map_err(map_wm_error)?;
            st.event_sink
        };
        self.emit_bounds(sink, surface_id, actual);
        Ok(())
    }

    fn set_surface_state(&self, surface_id: SurfaceId, state: SceneState) -> Result<(), ServiceError> {
        if !self.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let (sink, changed, role) = {
            let mut st = self.lock();
            let role = st
                .surfaces
                .get(&surface_id)
                .map(|e| e.role)
                .ok_or_else(|| {
                    ServiceError::InvalidArg(format!("surface {} not found", surface_id.raw()))
                })?;
            let target = scene_state_to_interop(state);
            let unchanged = st
                .wm
                .get(surface_id)
                .is_some_and(|w| w.scene_state == target && w.descriptor.state == target);
            st.wm
                .set_scene_state(surface_id, target)
                .map_err(map_wm_error)?;
            (st.event_sink, !unchanged, role)
        };
        if state == SceneState::Hibernated {
            self.driver.close_surface(surface_id, role);
        }
        if changed {
            self.emit_state(sink, surface_id, state);
        }
        Ok(())
    }

    fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), ServiceError> {
        let sid = validate_flyout_reanchor_spec(&spec)?;
        let caps = self.driver.environment_caps();
        if !caps.is_browser {
            return Err(ServiceError::Unsupported);
        }
        if spec.anchor_kind == FlyoutAnchorKind::StatusItem && !caps.is_extension_mode() {
            return Err(ServiceError::Unsupported);
        }
        let work = self
            .driver
            .list_displays()
            .ok()
            .and_then(|d| d.into_iter().next())
            .map(|d| WindowRect::new(d.work_x, d.work_y, d.work_width, d.work_height))
            .unwrap_or(WindowRect::new(0.0, 0.0, 1280.0, 800.0));

        let (next_rect, is_ext, sink) = {
            let mut st = self.lock();
            let Some(entry) = st.surfaces.get(&sid).cloned() else {
                return Err(ServiceError::InvalidArg(format!("surface {} not found", sid.raw())));
            };
            if entry.role != SurfaceRole::AnchoredFlyout {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} is not an AnchoredFlyout",
                    sid.raw()
                )));
            }
            let current = st
                .wm
                .get(sid)
                .map(|w| w.descriptor.bounds)
                .unwrap_or_default();
            let placed = if let Some(anchor) = spec.anchor_rect {
                compute_flyout_rect(
                    WindowRect::new(anchor.x, anchor.y, anchor.width, anchor.height),
                    current.width,
                    current.height,
                    work,
                    edge_to_interop(spec.preferred_edge),
                    BarEdge::Unknown,
                    DEFAULT_FLYOUT_ANCHOR_GAP_PX,
                    DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
                )
            } else {
                current
            };
            st.wm.set_bounds(sid, placed).map_err(map_wm_error)?;
            (
                ScreenRect::new(placed.x, placed.y, placed.width, placed.height),
                entry.is_extension_popup_surface,
                st.event_sink,
            )
        };
        if !is_ext {
            let _ = self
                .driver
                .set_surface_bounds(sid, SurfaceRole::AnchoredFlyout, next_rect);
        }
        self.emit_bounds(sink, sid, next_rect);
        Ok(())
    }

    fn respond_close_request(&self, surface_id: SurfaceId, allow: bool) -> Result<(), ServiceError> {
        if !self.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let (sink, closed) = {
            let mut st = self.lock();
            let ids = st
                .wm
                .respond_close_request(surface_id, allow)
                .map_err(map_wm_error)?;
            let mut closed = Vec::with_capacity(ids.len());
            for cid in ids {
                if let Some(removed) = st.surfaces.remove(&cid) {
                    if removed.singleton {
                        st.singletons.remove(&removed.key);
                    }
                    closed.push((cid, removed.role));
                }
            }
            (st.event_sink, closed)
        };
        for (cid, role) in closed {
            self.driver.close_surface(cid, role);
            self.emit_lifecycle(sink, cid, SurfaceLifecycleKind::Closed);
        }
        Ok(())
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError> {
        self.driver.list_displays()
    }
}

pub(crate) fn alloc_surface_id(st: &mut WebSceneState) -> Result<SurfaceId, ServiceError> {
    loop {
        let raw = st.next_surface_raw;
        st.next_surface_raw = st
            .next_surface_raw
            .checked_add(1)
            .ok_or_else(|| ServiceError::InternalError("surface_id space exhausted".to_owned()))?;
        if let Some(sid) = SurfaceId::from_raw(raw)
            && !st.wm.contains(sid)
        {
            return Ok(sid);
        }
    }
}
