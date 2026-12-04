//! `AppSceneBackend` trait implementation for [`WebAppScene`].

use nativeview_abi::{NvDirectEventSink, SurfaceId};
use nativeview_app_scene::convert::{
    compute_reanchored_flyout_bounds, map_wm_error, reanchor_to_interop, scene_state_to_interop,
    surface_bounds_in,
};
use nativeview_app_scene::{
    validate_badge, validate_flyout_reanchor_spec, validate_screen_rect,
    validate_surface_open_spec, validate_title, AppPresence, AppSceneBackend, AppSceneCapabilities,
    DisplayInfo, FlyoutAnchorKind, FlyoutReanchorSpec, SceneState, ScreenRect,
    SurfaceLifecycleKind, SurfaceOpenSpec, SurfaceRole,
};
use nativeview_host_services::ServiceError;
use nativeview_interop::{SceneState as InteropSceneState, WindowRect};

use crate::driver::clamp_extension_popup_size;
use crate::{WebAppScene, WebSceneInner};

impl WebSceneInner {
    pub(crate) fn close_or_hibernate(&self, sid: SurfaceId, force: bool) -> Result<(), ServiceError> {
        enum Action {
            AlreadyHibernated,
            Hibernated(Option<NvDirectEventSink>, SurfaceRole),
            CloseRequested(Option<NvDirectEventSink>, bool),
            Closed(Option<NvDirectEventSink>, Vec<(SurfaceId, SurfaceRole)>),
        }

        let action = {
            let mut st = self.lock();
            let Some(entry) = st.surfaces.get(&sid).cloned() else {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} not found",
                    sid.raw()
                )));
            };
            let sink = st.event_sink;
            if !force && entry.hibernate_on_dismiss {
                let already = st
                    .wm
                    .get(sid)
                    .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
                if already {
                    Action::AlreadyHibernated
                } else {
                    st.wm
                        .set_scene_state(sid, InteropSceneState::Hibernated)
                        .map_err(map_wm_error)?;
                    let _ = st.wm.drain_events();
                    Action::Hibernated(sink, entry.role)
                }
            } else if !force {
                let emitted = st.wm.request_close(sid).map_err(map_wm_error)?;
                let _ = st.wm.drain_events();
                Action::CloseRequested(sink, emitted)
            } else {
                let closed_ids = st.wm.close_window(sid).map_err(map_wm_error)?;
                let _ = st.wm.drain_events();
                let mut closed = Vec::with_capacity(closed_ids.len());
                for cid in closed_ids {
                    let role = if let Some(removed) = st.surfaces.remove(&cid) {
                        if removed.singleton {
                            st.singletons.remove(&removed.key);
                        }
                        removed.role
                    } else {
                        entry.role
                    };
                    closed.push((cid, role));
                }
                Action::Closed(sink, closed)
            }
        };

        match action {
            Action::AlreadyHibernated => Ok(()),
            Action::Hibernated(sink, role) => {
                self.driver.close_surface(sid, role);
                self.emit_state(sink, sid, SceneState::Hibernated);
                self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::Hibernated);
                Ok(())
            }
            Action::CloseRequested(sink, emitted) => {
                if emitted {
                    self.emit_lifecycle(sink, sid, SurfaceLifecycleKind::CloseRequested);
                }
                Ok(())
            }
            Action::Closed(sink, closed) => {
                for (cid, role) in closed {
                    self.driver.close_surface(cid, role);
                    self.emit_lifecycle(sink, cid, SurfaceLifecycleKind::Closed);
                }
                Ok(())
            }
        }
    }
}

impl AppSceneBackend for WebAppScene {
    #[inline]
    fn capabilities(&self) -> Result<AppSceneCapabilities, ServiceError> {
        Ok(self.inner.driver.environment_caps().to_app_scene_capabilities())
    }

    fn set_app_presence(&self, presence: AppPresence) -> Result<(), ServiceError> {
        let caps = self.inner.driver.environment_caps();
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
        let caps = self.inner.driver.environment_caps().to_app_scene_capabilities();
        if !caps.supports_app_badge {
            return Err(ServiceError::Unsupported);
        }
        self.inner.driver.set_badge(label.as_deref())?;
        self.inner.lock().badge = label;
        Ok(())
    }

    fn request_app_quit(&self) -> Result<(), ServiceError> {
        Err(ServiceError::Unsupported)
    }

    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<SurfaceId, ServiceError> {
        self.inner.open_or_reuse(spec)
    }

    fn toggle_surface(&self, spec: SurfaceOpenSpec) -> Result<Option<SurfaceId>, ServiceError> {
        validate_surface_open_spec(&spec)?;
        let caps = self.inner.driver.environment_caps();
        self.inner.check_open_capability(caps, &spec)?;

        let existing_visible = {
            let mut st = self.inner.lock();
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
            self.inner.close_or_hibernate(existing, force)?;
            return Ok(None);
        }
        let mut singleton_spec = spec;
        singleton_spec.singleton = true;
        self.inner.open_or_reuse(singleton_spec).map(Some)
    }

    fn close_surface(&self, surface_id: SurfaceId, force: bool) -> Result<(), ServiceError> {
        if !self.inner.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        self.inner.close_or_hibernate(surface_id, force)
    }

    fn focus_surface(&self, surface_id: SurfaceId) -> Result<(), ServiceError> {
        if !self.inner.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let (role, sink) = {
            let mut st = self.inner.lock();
            let role = st
                .surfaces
                .get(&surface_id)
                .map(|e| e.role)
                .ok_or_else(|| {
                    ServiceError::InvalidArg(format!("surface {} not found", surface_id.raw()))
                })?;
            st.wm.focus_window(surface_id).map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            (role, st.event_sink)
        };
        self.inner.driver.focus_surface(surface_id, role)?;
        self.inner
            .emit_lifecycle(sink, surface_id, SurfaceLifecycleKind::Focused);
        Ok(())
    }

    fn set_surface_title(&self, surface_id: SurfaceId, title: String) -> Result<(), ServiceError> {
        validate_title(&title)?;
        if !self.inner.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let role = {
            let mut st = self.inner.lock();
            let role = st
                .surfaces
                .get(&surface_id)
                .map(|e| e.role)
                .ok_or_else(|| {
                    ServiceError::InvalidArg(format!("surface {} not found", surface_id.raw()))
                })?;
            st.wm
                .set_title(surface_id, title.clone())
                .map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            if let Some(entry) = st.surfaces.get_mut(&surface_id) {
                entry.title = title.clone();
            }
            role
        };
        self.inner.driver.set_surface_title(surface_id, role, &title)
    }

    fn set_surface_bounds(
        &self,
        surface_id: SurfaceId,
        bounds: ScreenRect,
    ) -> Result<(), ServiceError> {
        validate_screen_rect(bounds, true, "bounds")?;
        if !self.inner.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let (role, is_ext, clamped_bounds, sink) = {
            let mut st = self.inner.lock();
            let Some(entry) = st.surfaces.get(&surface_id).cloned() else {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} not found",
                    surface_id.raw()
                )));
            };
            let target = if entry.is_extension_popup_surface {
                let c = clamp_extension_popup_size(
                    bounds.width,
                    bounds.height,
                    entry.min_size,
                    entry.max_size,
                );
                ScreenRect::new(0.0, 0.0, c.width, c.height)
            } else {
                bounds
            };
            st.wm
                .set_bounds(
                    surface_id,
                    WindowRect::new(target.x, target.y, target.width, target.height),
                )
                .map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            let clamped = surface_bounds_in(&st.wm, surface_id).unwrap_or(target);
            (entry.role, entry.is_extension_popup_surface, clamped, st.event_sink)
        };
        let actual = if is_ext {
            let applied = self
                .inner
                .driver
                .apply_extension_popup_size(clamped_bounds.width, clamped_bounds.height)?;
            ScreenRect::new(0.0, 0.0, applied.width, applied.height)
        } else {
            self.inner
                .driver
                .set_surface_bounds(surface_id, role, clamped_bounds)?
        };
        if actual != clamped_bounds {
            let mut st = self.inner.lock();
            let _ = st.wm.set_bounds(
                surface_id,
                WindowRect::new(actual.x, actual.y, actual.width, actual.height),
            );
            let _ = st.wm.drain_events();
        }
        self.inner.emit_bounds(sink, surface_id, actual);
        Ok(())
    }

    fn set_surface_state(&self, surface_id: SurfaceId, state: SceneState) -> Result<(), ServiceError> {
        if !self.inner.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let (was_hibernated, entry, bounds, target, unchanged, sink) = {
            let st = self.inner.lock();
            let Some(entry) = st.surfaces.get(&surface_id).cloned() else {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} not found",
                    surface_id.raw()
                )));
            };
            let target = scene_state_to_interop(state);
            let win = st.wm.get(surface_id);
            let was_hibernated =
                win.is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
            let unchanged =
                win.is_some_and(|w| w.scene_state == target && w.descriptor.state == target);
            let bounds = surface_bounds_in(&st.wm, surface_id)
                .unwrap_or(ScreenRect::new(0.0, 0.0, 320.0, 240.0));
            (was_hibernated, entry, bounds, target, unchanged, st.event_sink)
        };

        if was_hibernated && state != SceneState::Hibernated {
            self.inner.realize_surface(
                surface_id,
                entry.role,
                &entry.title,
                bounds,
                entry.dismiss,
                entry.is_extension_popup_surface,
            )?;
        }

        {
            let mut st = self.inner.lock();
            st.wm
                .set_scene_state(surface_id, target)
                .map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
        }

        if state == SceneState::Hibernated && !was_hibernated {
            self.inner.driver.close_surface(surface_id, entry.role);
        }
        if !unchanged {
            self.inner.emit_state(sink, surface_id, state);
            if was_hibernated && state != SceneState::Hibernated {
                self.inner
                    .emit_lifecycle(sink, surface_id, SurfaceLifecycleKind::Shown);
            } else if state == SceneState::Hibernated {
                self.inner
                    .emit_lifecycle(sink, surface_id, SurfaceLifecycleKind::Hibernated);
            }
        }
        Ok(())
    }

    fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), ServiceError> {
        let sid = validate_flyout_reanchor_spec(&spec)?;
        let caps = self.inner.driver.environment_caps();
        if !caps.is_browser {
            return Err(ServiceError::Unsupported);
        }
        if spec.anchor_kind == FlyoutAnchorKind::StatusItem && !caps.is_extension_mode() {
            return Err(ServiceError::Unsupported);
        }
        let (anchor, edge) = reanchor_to_interop(&spec)?;
        let work = self
            .inner
            .driver
            .list_displays()
            .ok()
            .and_then(|d| d.into_iter().next())
            .map(|d| WindowRect::new(d.work_x, d.work_y, d.work_width, d.work_height))
            .unwrap_or(WindowRect::new(0.0, 0.0, 1280.0, 800.0));

        let (next_rect, is_ext, sink) = {
            let mut st = self.inner.lock();
            let Some(entry) = st.surfaces.get(&sid).cloned() else {
                return Err(ServiceError::InvalidArg(format!("surface {} not found", sid.raw())));
            };
            if entry.role != SurfaceRole::AnchoredFlyout {
                return Err(ServiceError::InvalidArg(format!(
                    "surface {} is not an AnchoredFlyout",
                    sid.raw()
                )));
            }
            let actual = compute_reanchored_flyout_bounds(&mut st.wm, sid, anchor, edge, work)?;
            (
                ScreenRect::new(actual.x, actual.y, actual.width, actual.height),
                entry.is_extension_popup_surface,
                st.event_sink,
            )
        };
        if !is_ext {
            self.inner
                .driver
                .set_surface_bounds(sid, SurfaceRole::AnchoredFlyout, next_rect)?;
        }
        self.inner.emit_bounds(sink, sid, next_rect);
        Ok(())
    }

    fn respond_close_request(&self, surface_id: SurfaceId, allow: bool) -> Result<(), ServiceError> {
        if !self.inner.driver.environment_caps().is_browser {
            return Err(ServiceError::Unsupported);
        }
        let (sink, closed) = {
            let mut st = self.inner.lock();
            let ids = st
                .wm
                .respond_close_request(surface_id, allow)
                .map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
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
            self.inner.driver.close_surface(cid, role);
            self.inner
                .emit_lifecycle(sink, cid, SurfaceLifecycleKind::Closed);
        }
        Ok(())
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError> {
        self.inner.driver.list_displays()
    }
}
