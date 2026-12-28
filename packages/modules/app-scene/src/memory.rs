//! Deterministic in-memory [`AppSceneBackend`] backed by [`nativeview_interop::WindowManager`] and
//! [`nativeview_interop::ToggleDebounce`] for unit tests, SSR, and headless hosts.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use nativeview_abi::SurfaceId;
use nativeview_host_services::ServiceError;
use nativeview_interop::{SceneState as InteropSceneState, ToggleDebounce, WindowManager, WindowRect};

use crate::convert::{
    alloc_surface_id_in, compute_reanchored_flyout_bounds, map_wm_error, presence_from_interop,
    presence_to_interop, reanchor_to_interop, record_flyout_dismissal_in, rect_to_interop,
    scene_state_to_interop, spec_to_presentation, surface_bounds_in,
};
use crate::spec::{
    AppPresence, AppSceneCapabilities, DisplayInfo, FlyoutAnchorKind, FlyoutReanchorSpec,
    SceneState, ScreenRect, SurfaceBoundsUpdate, SurfaceLifecycleKind, SurfaceOpenSpec,
    SurfaceRole,
};
use crate::policy::TRAY_TOGGLE_DEBOUNCE_MS;
use crate::validate::{
    validate_badge, validate_flyout_reanchor_spec, validate_screen_rect, validate_surface_open_spec,
    validate_title,
};
use crate::{AppProgress, AppSceneBackend, AppSceneEvent};

#[derive(Debug, Clone)]
struct SurfaceEntry {
    key: String,
    singleton: bool,
    hibernate_on_dismiss: bool,
    role: SurfaceRole,
}

#[derive(Debug)]
struct MemoryState {
    capabilities: AppSceneCapabilities,
    wm: WindowManager,
    next_surface_raw: u32,
    surfaces: HashMap<SurfaceId, SurfaceEntry>,
    singletons: HashMap<String, SurfaceId>,
    badge: Option<String>,
    progress: AppProgress,
    quit_requests: usize,
    displays: Vec<DisplayInfo>,
    events: Vec<AppSceneEvent>,
    debounce: ToggleDebounce,
    clock_ns: u64,
}

impl Default for MemoryState {
    fn default() -> Self {
        Self {
            capabilities: AppSceneCapabilities {
                supports_multi_surface: true,
                supports_accessory_mode: true,
                supports_anchored_flyout: true,
                supports_status_item_anchor: true,
                supports_global_positioning: true,
                supports_sheet: true,
                supports_pip: true,
                supports_backdrop_material: true,
                supports_app_badge: true,
                reserved0: 0,
                reserved1: 0,
                reserved2: 0,
            },
            wm: WindowManager::new(),
            next_surface_raw: 1,
            surfaces: HashMap::new(),
            singletons: HashMap::new(),
            badge: None,
            progress: AppProgress::Clear,
            quit_requests: 0,
            displays: vec![DisplayInfo {
                display_id: 1,
                bounds_x: 0.0,
                bounds_y: 0.0,
                bounds_width: 1440.0,
                bounds_height: 900.0,
                work_x: 0.0,
                work_y: 25.0,
                work_width: 1440.0,
                work_height: 875.0,
                scale_factor: 2.0,
                is_primary: true,
                reserved0: 0,
                reserved1: 0,
                reserved2: 0,
            }],
            events: Vec::new(),
            debounce: ToggleDebounce::new(TRAY_TOGGLE_DEBOUNCE_MS),
            clock_ns: 0,
        }
    }
}

/// Deterministic in-memory implementation of [`AppSceneBackend`].
#[derive(Debug, Default)]
pub struct MemoryAppScene {
    state: Mutex<MemoryState>,
}

impl MemoryAppScene {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the reported [`AppSceneCapabilities`].
    pub fn set_capabilities(&self, caps: AppSceneCapabilities) {
        self.lock().capabilities = caps;
    }

    /// Replaces the synthetic display list and records a `DisplaysChanged` event.
    pub fn set_displays(&self, displays: Vec<DisplayInfo>) {
        let mut st = self.lock();
        st.displays = displays.clone();
        st.events.push(AppSceneEvent::DisplaysChanged { displays });
    }

    /// Advances the synthetic monotonic clock used by `toggle_surface` debounce checks.
    pub fn set_clock_ns(&self, now_ns: u64) {
        self.lock().clock_ns = now_ns;
    }

    /// Records a synthetic flyout dismissal at the current synthetic clock.
    pub fn record_flyout_dismissal(&self, anchor_rect: Option<ScreenRect>) {
        let mut st = self.lock();
        let now = st.clock_ns;
        record_flyout_dismissal_in(&mut st.debounce, now, anchor_rect);
    }

    #[must_use]
    pub fn badge(&self) -> Option<String> {
        self.lock().badge.clone()
    }

    #[must_use]
    pub fn progress(&self) -> AppProgress {
        self.lock().progress.clone()
    }

    #[must_use]
    pub fn quit_requests(&self) -> usize {
        self.lock().quit_requests
    }

    #[must_use]
    pub fn effective_presence(&self) -> AppPresence {
        presence_from_interop(self.lock().wm.effective_presence())
    }

    #[must_use]
    pub fn should_exit_on_last_window_closed(&self) -> bool {
        self.lock().wm.should_exit_on_last_window_closed()
    }

    #[must_use]
    pub fn open_surface_count(&self) -> usize {
        self.lock().wm.open_window_count()
    }

    #[must_use]
    pub fn visible_surface_count(&self) -> usize {
        self.lock().wm.visible_window_count()
    }

    /// Returns `(surface_id, surface_key, role)` for every currently open surface.
    #[must_use]
    pub fn open_surface_roles(&self) -> Vec<(SurfaceId, String, SurfaceRole)> {
        self.lock()
            .surfaces
            .iter()
            .map(|(&sid, e)| (sid, e.key.clone(), e.role))
            .collect()
    }

    #[must_use]
    pub fn surface_bounds(&self, sid: SurfaceId) -> Option<ScreenRect> {
        surface_bounds_in(&self.lock().wm, sid)
    }

    pub fn take_events(&self) -> Vec<AppSceneEvent> {
        std::mem::take(&mut self.lock().events)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl MemoryState {
    fn open_or_reuse(&mut self, spec: SurfaceOpenSpec) -> Result<SurfaceId, ServiceError> {
        validate_surface_open_spec(&spec)?;
        if spec.singleton
            && let Some(&existing) = self.singletons.get(&spec.surface_key)
            && self.wm.contains(existing)
        {
            let was_hibernated = self
                .wm
                .get(existing)
                .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
            if was_hibernated {
                self.wm
                    .set_scene_state(existing, InteropSceneState::Normal)
                    .map_err(map_wm_error)?;
                self.events.push(AppSceneEvent::SurfaceStateChanged {
                    surface_id: existing,
                    state: SceneState::Normal,
                });
                self.events.push(AppSceneEvent::SurfaceLifecycle {
                    surface_id: existing,
                    kind: SurfaceLifecycleKind::Shown,
                });
            }
            self.wm.focus_window(existing).map_err(map_wm_error)?;
            let _ = self.wm.drain_events();
            self.events.push(AppSceneEvent::SurfaceLifecycle {
                surface_id: existing,
                kind: SurfaceLifecycleKind::Focused,
            });
            return Ok(existing);
        }

        let presentation = spec_to_presentation(&spec)?;
        let sid = alloc_surface_id_in(&self.wm, &mut self.next_surface_raw)?;
        self.wm
            .open_window(sid, presentation)
            .map_err(map_wm_error)?;
        let _ = self.wm.drain_events();
        let entry = SurfaceEntry {
            key: spec.surface_key.clone(),
            singleton: spec.singleton,
            hibernate_on_dismiss: spec.hibernate_on_dismiss,
            role: spec.role,
        };
        if spec.singleton {
            self.singletons.insert(spec.surface_key, sid);
        }
        self.surfaces.insert(sid, entry);
        self.events.push(AppSceneEvent::SurfaceLifecycle {
            surface_id: sid,
            kind: SurfaceLifecycleKind::Opened,
        });
        Ok(sid)
    }

    fn close_or_hibernate(&mut self, sid: SurfaceId, force: bool) -> Result<(), ServiceError> {
        let Some(entry) = self.surfaces.get(&sid).cloned() else {
            return Err(ServiceError::InvalidArg(format!(
                "surface {} not found",
                sid.raw()
            )));
        };
        if !force && entry.hibernate_on_dismiss {
            let already_hibernated = self
                .wm
                .get(sid)
                .is_some_and(|w| w.scene_state == InteropSceneState::Hibernated);
            if already_hibernated {
                return Ok(());
            }
            self.wm
                .set_scene_state(sid, InteropSceneState::Hibernated)
                .map_err(map_wm_error)?;
            let _ = self.wm.drain_events();
            self.events.push(AppSceneEvent::SurfaceStateChanged {
                surface_id: sid,
                state: SceneState::Hibernated,
            });
            self.events.push(AppSceneEvent::SurfaceLifecycle {
                surface_id: sid,
                kind: SurfaceLifecycleKind::Hibernated,
            });
            return Ok(());
        }
        if !force {
            let emitted = self.wm.request_close(sid).map_err(map_wm_error)?;
            let _ = self.wm.drain_events();
            if emitted {
                self.events.push(AppSceneEvent::SurfaceLifecycle {
                    surface_id: sid,
                    kind: SurfaceLifecycleKind::CloseRequested,
                });
            }
            return Ok(());
        }
        let closed = self.wm.close_window(sid).map_err(map_wm_error)?;
        let _ = self.wm.drain_events();
        self.record_closed(closed);
        Ok(())
    }

    fn record_closed(&mut self, closed: Vec<SurfaceId>) {
        if closed.is_empty() {
            return;
        }
        for cid in closed {
            if let Some(removed) = self.surfaces.remove(&cid)
                && removed.singleton
            {
                self.singletons.remove(&removed.key);
            }
            self.events.push(AppSceneEvent::SurfaceLifecycle {
                surface_id: cid,
                kind: SurfaceLifecycleKind::Closed,
            });
        }
        if self.surfaces.is_empty() {
            self.progress = AppProgress::Clear;
        }
    }
}

impl AppSceneBackend for MemoryAppScene {
    fn capabilities(&self) -> Result<AppSceneCapabilities, nativeview_abi::NvModStatus> {
        Ok(self.lock().capabilities)
    }

    fn set_app_presence(&self, presence: AppPresence) -> Result<(), nativeview_abi::NvModStatus> {
        let mut st = self.lock();
        st.wm.set_presence(presence_to_interop(presence));
        let _ = st.wm.drain_events();
        st.events.push(AppSceneEvent::PresenceChanged { presence });
        Ok(())
    }

    fn set_app_badge(&self, label: Option<String>) -> Result<(), nativeview_abi::NvModStatus> {
        validate_badge(label.as_deref())?;
        self.lock().badge = label;
        Ok(())
    }

    fn set_app_progress(&self, progress: AppProgress) -> Result<(), nativeview_abi::NvModStatus> {
        self.lock().progress = progress.clamped();
        Ok(())
    }

    fn request_app_quit(&self) -> Result<(), nativeview_abi::NvModStatus> {
        self.lock().quit_requests += 1;
        Ok(())
    }

    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<u32, nativeview_abi::NvModStatus> {
        self.lock()
            .open_or_reuse(spec)
            .map(SurfaceId::raw)
            .map_err(Into::into)
    }

    fn toggle_surface(
        &self,
        spec: SurfaceOpenSpec,
    ) -> Result<Option<u32>, nativeview_abi::NvModStatus> {
        validate_surface_open_spec(&spec)?;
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
            let force_close = st
                .surfaces
                .get(&existing)
                .is_none_or(|e| !e.hibernate_on_dismiss);
            st.close_or_hibernate(existing, force_close)?;
            return Ok(None);
        }
        let mut singleton_spec = spec;
        singleton_spec.singleton = true;
        st.open_or_reuse(singleton_spec)
            .map(|id| Some(id.raw()))
            .map_err(Into::into)
    }

    fn close_surface(&self, surface_id: u32, force: bool) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        self.lock()
            .close_or_hibernate(surface_id, force)
            .map_err(Into::into)
    }

    fn focus_surface(&self, surface_id: u32) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        let mut st = self.lock();
        st.wm.focus_window(surface_id).map_err(map_wm_error)?;
        let _ = st.wm.drain_events();
        st.events.push(AppSceneEvent::SurfaceLifecycle {
            surface_id,
            kind: SurfaceLifecycleKind::Focused,
        });
        Ok(())
    }

    fn set_surface_title(&self, surface_id: u32, title: &str) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        validate_title(title)?;
        let mut st = self.lock();
        st.wm
            .set_title(surface_id, title.to_owned())
            .map_err(map_wm_error)?;
        let _ = st.wm.drain_events();
        Ok(())
    }

    fn set_surface_bounds(
        &self,
        surface_id: u32,
        bounds: ScreenRect,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        validate_screen_rect(bounds, true, "bounds")?;
        let mut st = self.lock();
        st.wm
            .set_bounds(surface_id, rect_to_interop(bounds))
            .map_err(map_wm_error)?;
        let _ = st.wm.drain_events();
        let actual = st
            .wm
            .get(surface_id)
            .map(|w| w.descriptor.bounds)
            .unwrap_or_else(|| rect_to_interop(bounds));
        st.events.push(AppSceneEvent::SurfaceBoundsChanged {
            update: SurfaceBoundsUpdate {
                surface_id: surface_id.raw(),
                x: actual.x,
                y: actual.y,
                width: actual.width,
                height: actual.height,
                scale_factor: 1.0,
            },
        });
        Ok(())
    }

    fn set_surface_state(
        &self,
        surface_id: u32,
        state: SceneState,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        let mut st = self.lock();
        let target = scene_state_to_interop(state);
        let unchanged = st
            .wm
            .get(surface_id)
            .is_some_and(|w| w.scene_state == target && w.descriptor.state == target);
        st.wm
            .set_scene_state(surface_id, target)
            .map_err(map_wm_error)?;
        let _ = st.wm.drain_events();
        if !unchanged {
            st.events
                .push(AppSceneEvent::SurfaceStateChanged { surface_id, state });
        }
        Ok(())
    }

    fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), nativeview_abi::NvModStatus> {
        let sid = validate_flyout_reanchor_spec(&spec)?;
        let mut st = self.lock();
        let Some(entry) = st.surfaces.get(&sid) else {
            return Err(nativeview_abi::NvModStatus::InvalidArg);
        };
        if entry.role != SurfaceRole::AnchoredFlyout {
            return Err(nativeview_abi::NvModStatus::InvalidArg);
        }
        let (anchor, edge) = reanchor_to_interop(&spec)?;
        let work = st
            .displays
            .iter()
            .find(|d| d.is_primary)
            .or_else(|| st.displays.first())
            .map(|d| WindowRect::new(d.work_x, d.work_y, d.work_width, d.work_height))
            .unwrap_or(WindowRect::new(0.0, 0.0, 1440.0, 900.0));
        let actual = compute_reanchored_flyout_bounds(&mut st.wm, sid, anchor, edge, work)?;
        st.events.push(AppSceneEvent::SurfaceBoundsChanged {
            update: SurfaceBoundsUpdate {
                surface_id: sid.raw(),
                x: actual.x,
                y: actual.y,
                width: actual.width,
                height: actual.height,
                scale_factor: 1.0,
            },
        });
        Ok(())
    }

    fn respond_close_request(&self, surface_id: u32, allow: bool) -> Result<(), nativeview_abi::NvModStatus> {
        let surface_id = crate::validate_surface_id(surface_id)?;
        let mut st = self.lock();
        let closed = st
            .wm
            .respond_close_request(surface_id, allow)
            .map_err(map_wm_error)?;
        let _ = st.wm.drain_events();
        st.record_closed(closed);
        Ok(())
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, nativeview_abi::NvModStatus> {
        Ok(self.lock().displays.clone())
    }
}
