//! Deterministic in-memory [`AppSceneBackend`] backed by [`nve_interop::WindowManager`] and
//! [`nve_interop::ToggleDebounce`] for unit tests, SSR, and headless hosts.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use nve_abi::SurfaceId;
use nve_host_services::ServiceError;
use nve_interop::{
    AppPresence as InteropPresence, DismissPolicy as InteropDismiss, FlyoutAnchor,
    FlyoutChrome as InteropChrome, FlyoutEdge as InteropEdge, FlyoutSizing as InteropSizing,
    SceneState as InteropSceneState, SurfaceMaterial as InteropMaterial, SurfacePresentation,
    ToggleDebounce, WindowDescriptor, WindowError, WindowFlags, WindowManager, WindowRect,
    WindowState,
};

use crate::generated::{
    AppPresence, AppSceneCapabilities, DismissPolicy, DisplayInfo, FlyoutAnchorKind, FlyoutChrome,
    FlyoutEdge, FlyoutReanchorSpec, FlyoutSizing, SceneState, ScreenRect, SurfaceBoundsUpdate,
    SurfaceLifecycleKind, SurfaceMaterial, SurfaceOpenSpec, SurfaceRole,
};
use crate::policy::TRAY_TOGGLE_DEBOUNCE_MS;
use crate::validate::{
    validate_badge, validate_flyout_reanchor_spec, validate_screen_rect, validate_surface_open_spec,
    validate_title,
};
use crate::{AppSceneBackend, AppSceneEvent};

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
        st.debounce
            .record_dismissal(now, anchor_rect.map(rect_to_interop));
    }

    #[must_use]
    pub fn badge(&self) -> Option<String> {
        self.lock().badge.clone()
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

    pub fn take_events(&self) -> Vec<AppSceneEvent> {
        std::mem::take(&mut self.lock().events)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn map_wm_error(err: WindowError) -> ServiceError {
    match err {
        WindowError::WindowNotFound(sid) => {
            ServiceError::InvalidArg(format!("surface {} not found", sid.raw()))
        }
        WindowError::SurfaceAlreadyHasWindow(sid) => {
            ServiceError::InvalidArg(format!("surface {} already open", sid.raw()))
        }
        WindowError::ParentSurfaceNotWindow(sid) => {
            ServiceError::InvalidArg(format!("parent surface {} not found", sid.raw()))
        }
        WindowError::InvalidDescriptor(msg) => ServiceError::InvalidArg(msg),
        WindowError::BlockedByModalChild {
            target,
            modal_child,
        } => ServiceError::InternalError(format!(
            "surface {} blocked by modal child {}",
            target.raw(),
            modal_child.raw()
        )),
        WindowError::NotClosePending(sid) => {
            ServiceError::InvalidArg(format!("surface {} is not close-pending", sid.raw()))
        }
        WindowError::WindowAlreadyClosed(sid) => {
            ServiceError::InvalidArg(format!("surface {} already closed", sid.raw()))
        }
    }
}

fn rect_to_interop(r: ScreenRect) -> WindowRect {
    WindowRect::new(r.x, r.y, r.width, r.height)
}

fn presence_to_interop(p: AppPresence) -> InteropPresence {
    match p {
        AppPresence::Standard => InteropPresence::Standard,
        AppPresence::Accessory => InteropPresence::Accessory,
        AppPresence::Adaptive => InteropPresence::Adaptive,
    }
}

fn presence_from_interop(p: InteropPresence) -> AppPresence {
    match p {
        InteropPresence::Standard => AppPresence::Standard,
        InteropPresence::Accessory => AppPresence::Accessory,
        InteropPresence::Adaptive => AppPresence::Adaptive,
    }
}

fn scene_state_to_interop(s: SceneState) -> InteropSceneState {
    match s {
        SceneState::Normal => InteropSceneState::Normal,
        SceneState::Minimized => InteropSceneState::Minimized,
        SceneState::Maximized => InteropSceneState::Maximized,
        SceneState::Fullscreen => InteropSceneState::Fullscreen,
        SceneState::Hibernated => InteropSceneState::Hibernated,
    }
}

fn spec_to_presentation(spec: &SurfaceOpenSpec) -> Result<SurfacePresentation, ServiceError> {
    let descriptor = WindowDescriptor {
        title: spec.title.clone(),
        bounds: rect_to_interop(spec.initial_bounds),
        min_size: spec.min_size.map(|s| (s.width, s.height)),
        max_size: spec.max_size.map(|s| (s.width, s.height)),
        state: WindowState::Normal,
        flags: WindowFlags::from_bits_truncate(spec.flags),
    };
    let parent = SurfaceId::from_raw(spec.parent_surface_id);
    match spec.role {
        SurfaceRole::Primary => Ok(SurfacePresentation::PrimaryWindow(descriptor)),
        SurfaceRole::Secondary => Ok(SurfacePresentation::SecondaryWindow {
            parent,
            modal: descriptor.flags.contains(WindowFlags::MODAL),
            descriptor,
        }),
        SurfaceRole::FloatingPanel => Ok(SurfacePresentation::FloatingPanel {
            parent,
            always_on_top: descriptor.flags.contains(WindowFlags::ALWAYS_ON_TOP),
            follow_active_space: spec.follow_active_space,
            descriptor,
        }),
        SurfaceRole::PictureInPicture => Ok(SurfacePresentation::PictureInPicture {
            parent,
            descriptor,
        }),
        SurfaceRole::Sheet => {
            let parent_id = parent.ok_or_else(|| {
                ServiceError::InvalidArg("Sheet role requires parent_surface_id".to_owned())
            })?;
            Ok(SurfacePresentation::Sheet {
                parent: parent_id,
                descriptor,
            })
        }
        SurfaceRole::AnchoredFlyout => {
            let anchor = match spec.anchor_kind {
                FlyoutAnchorKind::StatusItem => FlyoutAnchor::StatusItem {
                    item_id: spec.anchor_id,
                    fallback_rect: spec.anchor_rect.map(rect_to_interop),
                },
                FlyoutAnchorKind::SurfaceRect => {
                    let parent_id = parent.ok_or_else(|| {
                        ServiceError::InvalidArg("SurfaceRect requires parent_surface_id".to_owned())
                    })?;
                    let rect = spec.anchor_rect.ok_or_else(|| {
                        ServiceError::InvalidArg("SurfaceRect requires anchor_rect".to_owned())
                    })?;
                    FlyoutAnchor::SurfaceRect {
                        surface_id: parent_id,
                        rect: rect_to_interop(rect),
                    }
                }
                FlyoutAnchorKind::ScreenRect => {
                    let rect = spec.anchor_rect.ok_or_else(|| {
                        ServiceError::InvalidArg("ScreenRect requires anchor_rect".to_owned())
                    })?;
                    FlyoutAnchor::ScreenRect(rect_to_interop(rect))
                }
                FlyoutAnchorKind::None => {
                    return Err(ServiceError::InvalidArg(
                        "AnchoredFlyout requires a non-None anchor_kind".to_owned(),
                    ));
                }
            };
            let preferred_edge = match spec.preferred_edge {
                FlyoutEdge::Auto => InteropEdge::Auto,
                FlyoutEdge::Top => InteropEdge::Top,
                FlyoutEdge::Bottom => InteropEdge::Bottom,
                FlyoutEdge::Left => InteropEdge::Left,
                FlyoutEdge::Right => InteropEdge::Right,
            };
            let chrome = match spec.chrome {
                FlyoutChrome::FloatingPanel => InteropChrome::FloatingPanel,
                FlyoutChrome::AttachedPopover => InteropChrome::AttachedPopover,
            };
            let sizing = match spec.sizing {
                FlyoutSizing::Fixed => InteropSizing::Fixed,
                FlyoutSizing::Intrinsic => InteropSizing::Intrinsic,
            };
            let dismiss = match spec.dismiss {
                DismissPolicy::Manual => InteropDismiss::Manual,
                DismissPolicy::Transient => InteropDismiss::Transient,
            };
            let material = match spec.material {
                SurfaceMaterial::Opaque => InteropMaterial::Opaque,
                SurfaceMaterial::Transparent => InteropMaterial::Transparent,
                SurfaceMaterial::PopoverVibrancy => InteropMaterial::PopoverVibrancy,
                SurfaceMaterial::WindowBackdrop => InteropMaterial::WindowBackdrop,
            };
            Ok(SurfacePresentation::AnchoredFlyout {
                anchor,
                sizing,
                preferred_edge,
                chrome,
                dismiss,
                material,
                descriptor,
            })
        }
    }
}

impl MemoryState {
    fn alloc_surface_id(&mut self) -> Result<SurfaceId, ServiceError> {
        loop {
            let raw = self.next_surface_raw;
            self.next_surface_raw = self
                .next_surface_raw
                .checked_add(1)
                .ok_or_else(|| ServiceError::InternalError("surface_id space exhausted".to_owned()))?;
            if let Some(sid) = SurfaceId::from_raw(raw)
                && !self.wm.contains(sid)
            {
                return Ok(sid);
            }
        }
    }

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
            self.events.push(AppSceneEvent::SurfaceLifecycle {
                surface_id: existing,
                kind: SurfaceLifecycleKind::Focused,
            });
            return Ok(existing);
        }

        let presentation = spec_to_presentation(&spec)?;
        let sid = self.alloc_surface_id()?;
        self.wm
            .open_window(sid, presentation)
            .map_err(map_wm_error)?;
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
            self.wm
                .set_scene_state(sid, InteropSceneState::Hibernated)
                .map_err(map_wm_error)?;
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
        let closed = self.wm.close_window(sid).map_err(map_wm_error)?;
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
        Ok(())
    }
}

impl AppSceneBackend for MemoryAppScene {
    fn capabilities(&self) -> Result<AppSceneCapabilities, ServiceError> {
        Ok(self.lock().capabilities)
    }

    fn set_app_presence(&self, presence: AppPresence) -> Result<(), ServiceError> {
        let mut st = self.lock();
        st.wm.set_presence(presence_to_interop(presence));
        st.events.push(AppSceneEvent::PresenceChanged { presence });
        Ok(())
    }

    fn set_app_badge(&self, label: Option<String>) -> Result<(), ServiceError> {
        validate_badge(label.as_deref())?;
        self.lock().badge = label;
        Ok(())
    }

    fn request_app_quit(&self) -> Result<(), ServiceError> {
        self.lock().quit_requests += 1;
        Ok(())
    }

    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<SurfaceId, ServiceError> {
        self.lock().open_or_reuse(spec)
    }

    fn toggle_surface(&self, spec: SurfaceOpenSpec) -> Result<Option<SurfaceId>, ServiceError> {
        validate_surface_open_spec(&spec)?;
        let mut st = self.lock();
        if spec.role == SurfaceRole::AnchoredFlyout
            && spec.anchor_kind == FlyoutAnchorKind::StatusItem
            && st.debounce.should_suppress_reopen(st.clock_ns, None)
        {
            st.debounce.clear();
            return Ok(None);
        }
        if let Some(&existing) = st.singletons.get(&spec.surface_key)
            && let Some(win) = st.wm.get(existing)
            && win.scene_state != InteropSceneState::Hibernated
        {
            st.close_or_hibernate(existing, false)?;
            return Ok(None);
        }
        let mut singleton_spec = spec;
        singleton_spec.singleton = true;
        st.open_or_reuse(singleton_spec).map(Some)
    }

    fn close_surface(&self, surface_id: SurfaceId, force: bool) -> Result<(), ServiceError> {
        self.lock().close_or_hibernate(surface_id, force)
    }

    fn focus_surface(&self, surface_id: SurfaceId) -> Result<(), ServiceError> {
        let mut st = self.lock();
        st.wm.focus_window(surface_id).map_err(map_wm_error)?;
        st.events.push(AppSceneEvent::SurfaceLifecycle {
            surface_id,
            kind: SurfaceLifecycleKind::Focused,
        });
        Ok(())
    }

    fn set_surface_title(&self, surface_id: SurfaceId, title: String) -> Result<(), ServiceError> {
        validate_title(&title)?;
        self.lock()
            .wm
            .set_title(surface_id, title)
            .map_err(map_wm_error)
    }

    fn set_surface_bounds(
        &self,
        surface_id: SurfaceId,
        bounds: ScreenRect,
    ) -> Result<(), ServiceError> {
        validate_screen_rect(bounds, true, "bounds")?;
        let mut st = self.lock();
        st.wm
            .set_bounds(surface_id, rect_to_interop(bounds))
            .map_err(map_wm_error)?;
        st.events.push(AppSceneEvent::SurfaceBoundsChanged {
            update: SurfaceBoundsUpdate {
                surface_id: surface_id.raw(),
                x: bounds.x,
                y: bounds.y,
                width: bounds.width,
                height: bounds.height,
                scale_factor: 1.0,
            },
        });
        Ok(())
    }

    fn set_surface_state(
        &self,
        surface_id: SurfaceId,
        state: SceneState,
    ) -> Result<(), ServiceError> {
        let mut st = self.lock();
        st.wm
            .set_scene_state(surface_id, scene_state_to_interop(state))
            .map_err(map_wm_error)?;
        st.events
            .push(AppSceneEvent::SurfaceStateChanged { surface_id, state });
        Ok(())
    }

    fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), ServiceError> {
        let sid = validate_flyout_reanchor_spec(&spec)?;
        let st = self.lock();
        let Some(entry) = st.surfaces.get(&sid) else {
            return Err(ServiceError::InvalidArg(format!(
                "surface {} not found",
                sid.raw()
            )));
        };
        if entry.role != SurfaceRole::AnchoredFlyout {
            return Err(ServiceError::InvalidArg(format!(
                "surface {} is not an AnchoredFlyout",
                sid.raw()
            )));
        }
        Ok(())
    }

    fn respond_close_request(&self, surface_id: SurfaceId, allow: bool) -> Result<(), ServiceError> {
        let mut st = self.lock();
        let closed = st
            .wm
            .respond_close_request(surface_id, allow)
            .map_err(map_wm_error)?;
        for cid in closed {
            if let Some(removed) = st.surfaces.remove(&cid)
                && removed.singleton
            {
                st.singletons.remove(&removed.key);
            }
            st.events.push(AppSceneEvent::SurfaceLifecycle {
                surface_id: cid,
                kind: SurfaceLifecycleKind::Closed,
            });
        }
        Ok(())
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError> {
        Ok(self.lock().displays.clone())
    }
}
