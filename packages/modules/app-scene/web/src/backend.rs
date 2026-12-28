//! `AppSceneBackend` (the `ServiceSlots` trait) of [`WebAppScene`]: shared validation and the
//! state machine in Rust, browser realization through the generated host.

use nativeview_abi::{NvModStatus, SurfaceId};
use nativeview_app_scene::convert::{
    compute_reanchored_flyout_bounds, map_wm_error, reanchor_to_interop, scene_state_to_interop,
    surface_bounds_in,
};
use nativeview_app_scene::{
    validate_badge, validate_flyout_reanchor_spec, validate_screen_rect, validate_surface_id,
    validate_surface_open_spec, validate_title, AppPresence, AppSceneBackend, AppSceneCapabilities,
    DisplayInfo, FlyoutAnchorKind, FlyoutReanchorSpec, SceneState, ScreenRect, SurfaceLifecycleKind,
    SurfaceOpenSpec, SurfaceRole,
};
use nativeview_interop::WindowRect;

use crate::popup::clamp_extension_popup_size;
use crate::WebAppScene;

impl AppSceneBackend for WebAppScene {
    #[inline]
    fn capabilities(&self) -> Result<AppSceneCapabilities, NvModStatus> {
        self.inner.browser.capabilities()
    }

    fn set_app_presence(&self, presence: AppPresence) -> Result<(), NvModStatus> {
        self.inner.browser.set_app_presence(presence)
    }

    fn set_app_badge(&self, label: Option<String>) -> Result<(), NvModStatus> {
        validate_badge(label.as_deref())?;
        self.inner.browser.set_app_badge(label.clone())?;
        self.inner.lock().badge = label;
        Ok(())
    }

    fn set_app_progress(&self, progress: nativeview_app_scene::AppProgress) -> Result<(), NvModStatus> {
        self.inner.browser.set_app_progress(progress.clamped())
    }

    fn request_app_quit(&self) -> Result<(), NvModStatus> {
        self.inner.browser.request_app_quit()
    }

    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<u32, NvModStatus> {
        self.inner
            .open_or_reuse(spec)
            .map(SurfaceId::raw)
            .map_err(Into::into)
    }

    fn toggle_surface(&self, mut spec: SurfaceOpenSpec) -> Result<Option<u32>, NvModStatus> {
        validate_surface_open_spec(&spec)?;
        let visible = {
            let mut st = self.inner.lock();
            let anchor_point = spec.anchor_rect.map(|r| (r.x + r.width * 0.5, r.y + r.height * 0.5));
            if spec.role == SurfaceRole::AnchoredFlyout
                && spec.anchor_kind == FlyoutAnchorKind::StatusItem
                && st.debounce.should_suppress_reopen(st.clock_ns, anchor_point)
            {
                st.debounce.clear();
                return Ok(None);
            }
            st.singletons
                .get(&spec.surface_key)
                .copied()
                .filter(|&sid| st.wm.contains(sid) && !st.is_hibernated(sid))
                .map(|sid| (sid, st.surfaces.get(&sid).is_none_or(|e| !e.hibernate_on_dismiss)))
        };
        if let Some((sid, force)) = visible {
            self.inner.close_or_hibernate(sid, force)?;
            return Ok(None);
        }
        spec.singleton = true;
        self.inner
            .open_or_reuse(spec)
            .map(|id| Some(id.raw()))
            .map_err(Into::into)
    }

    fn close_surface(&self, surface_id: u32, force: bool) -> Result<(), NvModStatus> {
        let surface_id = validate_surface_id(surface_id)?;
        self.inner
            .close_or_hibernate(surface_id, force)
            .map_err(Into::into)
    }

    fn focus_surface(&self, surface_id: u32) -> Result<(), NvModStatus> {
        let surface_id = validate_surface_id(surface_id)?;
        let sink = {
            let mut st = self.inner.lock();
            st.entry(surface_id)?;
            st.wm.focus_window(surface_id).map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            st.event_sink
        };
        self.inner.browser.focus_surface(surface_id.raw())?;
        self.inner.emit_lifecycle(sink, surface_id, SurfaceLifecycleKind::Focused);
        Ok(())
    }

    fn set_surface_title(&self, surface_id: u32, title: &str) -> Result<(), NvModStatus> {
        let surface_id = validate_surface_id(surface_id)?;
        validate_title(title)?;
        {
            let mut st = self.inner.lock();
            st.entry(surface_id)?;
            st.wm
                .set_title(surface_id, title.to_owned())
                .map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
        }
        self.inner.browser.set_surface_title(surface_id.raw(), title)
    }

    fn set_surface_bounds(&self, surface_id: u32, bounds: ScreenRect) -> Result<(), NvModStatus> {
        let surface_id = validate_surface_id(surface_id)?;
        validate_screen_rect(bounds, true, "bounds")?;
        let (applied, sink) = {
            let mut st = self.inner.lock();
            let entry = st.entry(surface_id)?.clone();
            let target = if entry.is_extension_popup_surface {
                let c = clamp_extension_popup_size(bounds.width, bounds.height, entry.min_size, entry.max_size);
                ScreenRect::new(0.0, 0.0, c.width, c.height)
            } else {
                bounds
            };
            st.wm
                .set_bounds(surface_id, WindowRect::new(target.x, target.y, target.width, target.height))
                .map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            (surface_bounds_in(&st.wm, surface_id).unwrap_or(target), st.event_sink)
        };
        self.inner.browser.set_surface_bounds(surface_id.raw(), applied)?;
        self.inner.emit_bounds(sink, surface_id, applied);
        Ok(())
    }

    fn set_surface_state(&self, surface_id: u32, state: SceneState) -> Result<(), NvModStatus> {
        let surface_id = validate_surface_id(surface_id)?;
        let target = scene_state_to_interop(state);
        let (was_hibernated, unchanged, sink) = {
            let st = self.inner.lock();
            st.entry(surface_id)?;
            let win = st.wm.get(surface_id);
            let unchanged = win.is_some_and(|w| w.scene_state == target && w.descriptor.state == target);
            (st.is_hibernated(surface_id), unchanged, st.event_sink)
        };
        let hibernating = state == SceneState::Hibernated;
        // The browser only distinguishes realized from hibernated surfaces.
        if was_hibernated != hibernating {
            self.inner.browser.set_surface_state(surface_id.raw(), state)?;
        }
        {
            let mut st = self.inner.lock();
            st.wm.set_scene_state(surface_id, target).map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
        }
        if !unchanged {
            self.inner.emit_state(sink, surface_id, state);
            if was_hibernated && !hibernating {
                self.inner.emit_lifecycle(sink, surface_id, SurfaceLifecycleKind::Shown);
            } else if hibernating {
                self.inner.emit_lifecycle(sink, surface_id, SurfaceLifecycleKind::Hibernated);
            }
        }
        Ok(())
    }

    fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), NvModStatus> {
        let sid = validate_flyout_reanchor_spec(&spec)?;
        if spec.anchor_kind == FlyoutAnchorKind::StatusItem
            && !self.inner.browser.capabilities()?.supports_status_item_anchor
        {
            return Err(NvModStatus::Unsupported);
        }
        let (anchor, edge) = reanchor_to_interop(&spec)?;
        let work = self.inner.work_area();
        let (rect, is_ext, sink) = {
            let mut st = self.inner.lock();
            let entry = st.entry(sid)?.clone();
            if entry.role != SurfaceRole::AnchoredFlyout {
                return Err(NvModStatus::InvalidArg);
            }
            let r = compute_reanchored_flyout_bounds(&mut st.wm, sid, anchor, edge, work)?;
            (ScreenRect::new(r.x, r.y, r.width, r.height), entry.is_extension_popup_surface, st.event_sink)
        };
        // The extension popup document is placed by the browser next to its action button.
        if !is_ext {
            self.inner.browser.set_surface_bounds(sid.raw(), rect)?;
        }
        self.inner.emit_bounds(sink, sid, rect);
        Ok(())
    }

    fn respond_close_request(&self, surface_id: u32, allow: bool) -> Result<(), NvModStatus> {
        let surface_id = validate_surface_id(surface_id)?;
        let (sink, closed) = {
            let mut st = self.inner.lock();
            let ids = st.wm.respond_close_request(surface_id, allow).map_err(map_wm_error)?;
            let _ = st.wm.drain_events();
            let closed: Vec<SurfaceId> = ids.into_iter().filter(|&cid| st.forget(cid).is_some()).collect();
            (st.event_sink, closed)
        };
        self.inner.close_in_browser(&closed);
        for cid in closed {
            self.inner.emit_lifecycle(sink, cid, SurfaceLifecycleKind::Closed);
        }
        Ok(())
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, NvModStatus> {
        self.inner.browser.list_displays()
    }
}
