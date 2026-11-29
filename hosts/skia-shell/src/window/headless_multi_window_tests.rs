//! Test-only [`HeadlessMultiWindowHost`] sharing the exact [`WindowManager`] lifecycle,
//! per-window session isolation, event routing, close veto, modal blocking, and cascading child
//! cleanup semantics as [`super::window_host::DesktopWindowHost`] without requiring a display.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::Arc;

use nve_abi::{ColorRgba, SurfaceId};
use nve_engine::{LayoutRect, Viewport};
use nve_interop::{
    SurfacePresentation, WindowCommand, WindowDescriptor, WindowError, WindowHandleId,
    WindowManager, WindowRect,
};
use nve_system_env::LocaleSnapshot;
use winit::window::Theme as WinitTheme;

use super::multi_window::{CloseVetoHandler, SecondaryAppFactory};
use super::session::DesktopSession;
use super::{DesktopApp, DesktopHostError};
use crate::host_services::{SkiaHostEvent, SkiaHostServices};

/// Outcome of handling a window close request or close command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseOutcome {
    pub vetoed: bool,
    pub closed_handles: Vec<WindowHandleId>,
    pub should_exit_loop: bool,
}

/// Headless multi-window session host for deterministic multi-window tests.
pub struct HeadlessMultiWindowHost<K: Eq + Hash + Copy, A: DesktopApp> {
    windows: HashMap<K, HeadlessSurfaceWindow<A>>,
    surface_to_window: BTreeMap<SurfaceId, K>,
    window_manager: WindowManager,
    host_services: Arc<SkiaHostServices>,
    primary_handle: Option<WindowHandleId>,
    exit_on_primary_close: bool,
    close_veto_handler: Option<CloseVetoHandler>,
    secondary_app_factory: Option<SecondaryAppFactory<A>>,
}

pub struct HeadlessSurfaceWindow<A: DesktopApp> {
    pub session: DesktopSession<A>,
    pub surface_id: SurfaceId,
    pub handle_id: WindowHandleId,
    pub ime_allowed: bool,
    pub ime_cursor_rect: Option<LayoutRect>,
    pub pending_scale_reconcile: bool,
}

impl<K: Eq + Hash + Copy, A: DesktopApp> Default for HeadlessMultiWindowHost<K, A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Eq + Hash + Copy, A: DesktopApp> HeadlessMultiWindowHost<K, A> {
    pub fn new() -> Self {
        Self::with_host_services(SkiaHostServices::new())
    }

    pub fn with_host_services(host_services: Arc<SkiaHostServices>) -> Self {
        Self {
            windows: HashMap::new(),
            surface_to_window: BTreeMap::new(),
            window_manager: WindowManager::new(),
            host_services,
            primary_handle: None,
            exit_on_primary_close: true,
            close_veto_handler: None,
            secondary_app_factory: None,
        }
    }

    pub fn set_exit_on_primary_close(&mut self, exit: bool) {
        self.exit_on_primary_close = exit;
    }

    pub fn set_close_veto_handler<F>(&mut self, handler: F)
    where
        F: FnMut(WindowHandleId, SurfaceId) -> bool + 'static,
    {
        self.close_veto_handler = Some(Box::new(handler));
    }

    pub fn set_secondary_app_factory<F>(&mut self, factory: F)
    where
        F: FnMut(SurfaceId, &WindowDescriptor) -> Result<A, DesktopHostError> + 'static,
    {
        self.secondary_app_factory = Some(Box::new(factory));
    }

    pub fn open_window(
        &mut self,
        window_key: K,
        surface_id: SurfaceId,
        presentation: SurfacePresentation,
        mut session: DesktopSession<A>,
    ) -> Result<WindowHandleId, DesktopHostError> {
        let is_primary = presentation.is_primary();
        let handle_id = self
            .window_manager
            .open_window(surface_id, presentation)
            .map_err(|e| DesktopHostError::Window(e.to_string()))?;
        let _ = session
            .app_mut()
            .bind_host_services(Some(Arc::clone(&self.host_services)));
        let init_scale = session.viewport().scale_factor;
        let _ = self
            .host_services
            .register_surface_scale(surface_id, init_scale);
        let init_theme = self.host_services.publish_theme_for_surface(
            surface_id,
            session.direct_surface_token(),
            init_scale,
        );
        let _ = session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(init_theme));
        session.render_and_rasterize()?;
        let ime_cursor_rect = session.ime_cursor_rect_physical();
        let ime_allowed = ime_cursor_rect.is_some();
        if is_primary || self.primary_handle.is_none() {
            self.primary_handle = Some(handle_id);
        }
        self.surface_to_window.insert(surface_id, window_key);
        self.windows.insert(
            window_key,
            HeadlessSurfaceWindow {
                session,
                surface_id,
                handle_id,
                ime_allowed,
                ime_cursor_rect,
                pending_scale_reconcile: false,
            },
        );
        let _ = self.flush_window_lifecycle_events();
        Ok(handle_id)
    }

    pub fn route_click(&mut self, window_key: K, x: f32, y: f32) -> Result<bool, DesktopHostError> {
        let Some(win) = self.windows.get_mut(&window_key) else {
            return Ok(false);
        };
        if self.window_manager.active_modal_blocker(win.handle_id).is_some() {
            return Ok(false);
        }
        let handled = win.session.handle_click_logical(x, y)?;
        win.ime_cursor_rect = win.session.ime_cursor_rect_physical();
        win.ime_allowed = win.ime_cursor_rect.is_some();
        Ok(handled)
    }

    pub fn route_resize(
        &mut self,
        window_key: K,
        width_px: u32,
        height_px: u32,
        scale_factor: f32,
    ) -> Result<bool, DesktopHostError> {
        let Some(win) = self.windows.get_mut(&window_key) else {
            return Ok(false);
        };
        win.pending_scale_reconcile = false;
        win.session.resize(width_px, height_px, scale_factor)?;
        let handle_id = win.handle_id;
        let cur = self
            .window_manager
            .get(handle_id)
            .map(|w| w.descriptor.bounds)
            .unwrap_or_default();
        let next_bounds = WindowRect::new(
            cur.x,
            cur.y,
            width_px as f32 / scale_factor.max(0.001),
            height_px as f32 / scale_factor.max(0.001),
        );
        let surface_id = win.surface_id;
        let token = win.session.direct_surface_token();
        if let Some(snap) =
            self.host_services
                .update_scale_factor_for_surface(surface_id, token, scale_factor)
            && win.session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap))
        {
            let _ = win.session.render_and_rasterize();
        }
        win.ime_cursor_rect = win.session.ime_cursor_rect_physical();
        win.ime_allowed = win.ime_cursor_rect.is_some();
        let _ = self
            .window_manager
            .set_bounds_with_scale(handle_id, next_bounds, scale_factor);
        let _ = self.flush_window_lifecycle_events();
        Ok(true)
    }

    /// Simulates `winit` `WindowEvent::ScaleFactorChanged` arriving before `WindowEvent::Resized`
    /// (physical extent unchanged until `Resized` follows), mirroring `window_events.rs`.
    pub fn route_scale_factor_changed(
        &mut self,
        window_key: K,
        scale_factor: f32,
        new_physical_size: Option<(u32, u32)>,
    ) -> Result<bool, DesktopHostError> {
        let Some(win) = self.windows.get_mut(&window_key) else {
            return Ok(false);
        };
        let prev_phys = win.session.physical_size();
        if let Some((pw, ph)) = new_physical_size
            && pw > 0
            && ph > 0
            && (pw != prev_phys.0 || ph != prev_phys.1)
        {
            win.pending_scale_reconcile = false;
            win.session.resize(pw, ph, scale_factor)?;
        } else {
            win.pending_scale_reconcile = true;
            win.session.set_scale_factor(scale_factor)?;
        }
        let handle_id = win.handle_id;
        let surface_id = win.surface_id;
        let token = win.session.direct_surface_token();
        let vp = win.session.viewport();
        if let Some(snap) =
            self.host_services
                .update_scale_factor_for_surface(surface_id, token, scale_factor)
            && win.session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap))
        {
            let _ = win.session.render_and_rasterize();
        }
        win.ime_cursor_rect = win.session.ime_cursor_rect_physical();
        win.ime_allowed = win.ime_cursor_rect.is_some();
        let cur = self
            .window_manager
            .get(handle_id)
            .map(|w| w.descriptor.bounds)
            .unwrap_or_default();
        let _ = self.window_manager.set_bounds_with_scale(
            handle_id,
            WindowRect::new(cur.x, cur.y, vp.width, vp.height),
            scale_factor,
        );
        let _ = self.flush_window_lifecycle_events();
        Ok(true)
    }

    /// Simulates `WindowEvent::RedrawRequested` reconciling `pending_scale_reconcile` for
    /// fixed-physical-size windows (maximized/fullscreen/tiled where no `Resized` follows).
    /// Returns `Ok(true)` when a pending scale reconciliation occurred.
    pub fn route_redraw_requested(
        &mut self,
        window_key: K,
        actual_physical_size: (u32, u32),
        scale_factor: f32,
    ) -> Result<bool, DesktopHostError> {
        let Some(win) = self.windows.get_mut(&window_key) else {
            return Ok(false);
        };
        if !win.pending_scale_reconcile {
            return Ok(false);
        }
        win.pending_scale_reconcile = false;
        let (pw, ph) = actual_physical_size;
        if pw == 0 || ph == 0 {
            return Ok(false);
        }
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            win.session.viewport().scale_factor
        };
        win.session.resize(pw, ph, scale)?;
        let handle_id = win.handle_id;
        let surface_id = win.surface_id;
        let token = win.session.direct_surface_token();
        let vp = win.session.viewport();
        if let Some(snap) =
            self.host_services
                .update_scale_factor_for_surface(surface_id, token, scale)
            && win.session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap))
        {
            let _ = win.session.render_and_rasterize();
        }
        win.ime_cursor_rect = win.session.ime_cursor_rect_physical();
        win.ime_allowed = win.ime_cursor_rect.is_some();
        let cur = self
            .window_manager
            .get(handle_id)
            .map(|w| w.descriptor.bounds)
            .unwrap_or_default();
        let _ = self.window_manager.set_bounds_with_scale(
            handle_id,
            WindowRect::new(cur.x, cur.y, vp.width, vp.height),
            scale,
        );
        let _ = self.flush_window_lifecycle_events();
        Ok(true)
    }

    pub fn route_focus(&mut self, window_key: K) -> Result<(), WindowError> {
        let Some(win) = self.windows.get(&window_key) else {
            return Ok(());
        };
        let handle_id = win.handle_id;
        self.window_manager.focus_window(handle_id)?;
        let _ = self.flush_window_lifecycle_events();
        Ok(())
    }

    pub fn handle_close_requested(&mut self, window_key: K) -> Result<CloseOutcome, WindowError> {
        let Some((handle_id, surface_id)) = self
            .windows
            .get(&window_key)
            .map(|w| (w.handle_id, w.surface_id))
        else {
            return Ok(CloseOutcome {
                vetoed: false,
                closed_handles: Vec::new(),
                should_exit_loop: self.windows.is_empty(),
            });
        };
        if let Some(modal_child) = self.window_manager.active_modal_blocker(handle_id) {
            return Err(WindowError::BlockedByModalChild {
                target: handle_id,
                modal_child,
            });
        }
        self.window_manager.request_close(handle_id)?;
        let app_intercepted = self.flush_window_lifecycle_events();
        if app_intercepted || self.host_services.has_pending_close_response(handle_id) {
            return Ok(CloseOutcome {
                vetoed: true,
                closed_handles: Vec::new(),
                should_exit_loop: false,
            });
        }
        let allow = match self.close_veto_handler.as_mut() {
            Some(cb) => cb(handle_id, surface_id),
            None => true,
        };
        self.finish_close_response(handle_id, allow)
    }

    pub fn close_window(&mut self, handle_id: WindowHandleId) -> Result<CloseOutcome, WindowError> {
        if let Some(modal_child) = self.window_manager.active_modal_blocker(handle_id) {
            return Err(WindowError::BlockedByModalChild {
                target: handle_id,
                modal_child,
            });
        }
        let closed_handles = self.window_manager.close_window(handle_id)?;
        let outcome = self.finalize_closed(closed_handles);
        let _ = self.flush_window_lifecycle_events();
        Ok(outcome)
    }

    pub fn respond_close_request(
        &mut self,
        handle_id: WindowHandleId,
        allow: bool,
    ) -> Result<CloseOutcome, WindowError> {
        self.host_services.take_pending_close_response(handle_id);
        if allow && let Some(modal_child) = self.window_manager.active_modal_blocker(handle_id) {
            let _ = self.window_manager.respond_close_request(handle_id, false);
            return Err(WindowError::BlockedByModalChild {
                target: handle_id,
                modal_child,
            });
        }
        self.finish_close_response(handle_id, allow)
    }

    pub fn apply_window_command(
        &mut self,
        cmd: WindowCommand,
        mut key_alloc: impl FnMut(SurfaceId) -> K,
    ) -> Result<Option<WindowHandleId>, WindowError> {
        match cmd {
            WindowCommand::OpenWindow { surface_id, presentation } => {
                let desc = presentation
                    .descriptor()
                    .ok_or_else(|| WindowError::InvalidDescriptor("Embedded presentation".into()))?
                    .clone();
                let app = match self.secondary_app_factory.as_mut() {
                    Some(factory) => factory(surface_id, &desc)
                        .map_err(|e| WindowError::InvalidDescriptor(e.to_string()))?,
                    None => {
                        return Err(WindowError::InvalidDescriptor(
                            "no secondary_app_factory".into(),
                        ));
                    }
                };
                let vp = Viewport {
                    width: desc.bounds.width,
                    height: desc.bounds.height,
                    scale_factor: 1.0,
                };
                let session = DesktopSession::new(app, surface_id, vp, ColorRgba::BLACK, false);
                let handle = self
                    .open_window(key_alloc(surface_id), surface_id, presentation, session)
                    .map_err(|e| WindowError::InvalidDescriptor(e.to_string()))?;
                Ok(Some(handle))
            }
            WindowCommand::CloseWindow { handle } => {
                self.close_window(handle)?;
                Ok(None)
            }
            WindowCommand::RespondCloseRequest { handle, allow } => {
                self.respond_close_request(handle, allow)?;
                Ok(None)
            }
            other => {
                let res = self.window_manager.apply_command(other)?;
                let _ = self.flush_window_lifecycle_events();
                Ok(res)
            }
        }
    }

    pub fn drain_window_commands(
        &mut self,
        mut key_alloc: impl FnMut(SurfaceId) -> K,
    ) -> Vec<Result<Option<WindowHandleId>, WindowError>> {
        self.host_services
            .drain_queued_window_commands()
            .into_iter()
            .map(|cmd| self.apply_window_command(cmd, &mut key_alloc))
            .collect()
    }

    pub fn simulate_theme_change(&mut self, theme: WinitTheme) -> bool {
        let _ = self.host_services.update_global_theme_from_winit(theme);
        let mut any_handled = false;
        for win in self.windows.values_mut() {
            let scale = win.session.viewport().scale_factor;
            let snap = self.host_services.publish_theme_for_surface(
                win.surface_id,
                win.session.direct_surface_token(),
                scale,
            );
            if win.session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap)) {
                any_handled = true;
                let _ = win.session.render_and_rasterize();
            }
        }
        any_handled
    }

    pub fn simulate_focus_os_theme_refresh(&mut self) -> bool {
        if self.host_services.refresh_os_theme_on_focus().is_none() {
            return false;
        }
        let mut any_handled = false;
        for win in self.windows.values_mut() {
            let scale = win.session.viewport().scale_factor;
            let snap = self.host_services.publish_theme_for_surface(
                win.surface_id,
                win.session.direct_surface_token(),
                scale,
            );
            if win.session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap)) {
                any_handled = true;
                let _ = win.session.render_and_rasterize();
            }
        }
        any_handled
    }

    pub fn simulate_locale_change(&mut self, locale: LocaleSnapshot) -> bool {
        let updated = self.host_services.update_locale(locale);
        self.broadcast_host_event(&SkiaHostEvent::LocaleChanged(updated))
    }

    pub fn flush_window_lifecycle_events(&mut self) -> bool {
        let events = self.window_manager.drain_events();
        if events.is_empty() {
            return false;
        }
        self.broadcast_host_event(&SkiaHostEvent::WindowLifecycle(events))
    }

    fn broadcast_host_event(&mut self, event: &SkiaHostEvent) -> bool {
        let mut any_handled = false;
        for win in self.windows.values_mut() {
            if win.session.dispatch_host_event(event) {
                any_handled = true;
                let _ = win.session.render_and_rasterize();
            }
        }
        any_handled
    }

    fn finish_close_response(
        &mut self,
        handle_id: WindowHandleId,
        allow: bool,
    ) -> Result<CloseOutcome, WindowError> {
        let closed_handles = self.window_manager.respond_close_request(handle_id, allow)?;
        if !allow {
            let _ = self.flush_window_lifecycle_events();
            return Ok(CloseOutcome {
                vetoed: true,
                closed_handles,
                should_exit_loop: false,
            });
        }
        let outcome = self.finalize_closed(closed_handles);
        let _ = self.flush_window_lifecycle_events();
        Ok(outcome)
    }

    fn finalize_closed(&mut self, closed_handles: Vec<WindowHandleId>) -> CloseOutcome {
        let primary_closed = self.primary_handle.is_some_and(|p| closed_handles.contains(&p));
        self.remove_closed_handles(&closed_handles);
        if primary_closed {
            self.primary_handle = None;
        }
        let should_exit_loop =
            self.windows.is_empty() || (primary_closed && self.exit_on_primary_close);
        CloseOutcome {
            vetoed: false,
            closed_handles,
            should_exit_loop,
        }
    }

    fn remove_closed_handles(&mut self, closed_handles: &[WindowHandleId]) {
        let keys: Vec<(K, SurfaceId)> = self
            .windows
            .iter()
            .filter(|(_, w)| closed_handles.contains(&w.handle_id))
            .map(|(&k, w)| (k, w.surface_id))
            .collect();
        for (k, sid) in keys {
            self.windows.remove(&k);
            self.surface_to_window.remove(&sid);
            self.host_services.remove_surface_scale(sid);
        }
    }

    pub fn window(&self, key: K) -> Option<&HeadlessSurfaceWindow<A>> {
        self.windows.get(&key)
    }

    pub fn window_mut(&mut self, key: K) -> Option<&mut HeadlessSurfaceWindow<A>> {
        self.windows.get_mut(&key)
    }

    pub fn window_by_surface(&self, sid: SurfaceId) -> Option<&HeadlessSurfaceWindow<A>> {
        self.surface_to_window.get(&sid).and_then(|k| self.windows.get(k))
    }

    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    pub fn window_manager(&self) -> &WindowManager {
        &self.window_manager
    }
}
