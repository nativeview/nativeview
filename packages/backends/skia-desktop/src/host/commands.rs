//! [`DesktopSceneCommand`] dispatch, flyout intrinsic sizing, debug overlay updates, and
//! async/OS-file helpers for [`DesktopWindowHost`].

use std::sync::Arc;

use nativeview_abi::{NvSizeConstraints, SurfaceId};
use nativeview_engine::Viewport;
use nativeview_interop::{DismissPolicy, FlyoutSizing, SurfacePresentation, WindowRect, WindowState};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::host_bridge::{
    chrome_hit_to_resize_direction, DesktopHostBridge, DesktopSceneCommand, DesktopSurfaceRole,
    SurfaceOpenRequest,
};
use crate::multi_window::{apply_window_state, HostWakeEvent, SurfaceWindow};
use crate::session::DesktopSession;
use crate::window::DesktopWindowHost;
use crate::DesktopApp;

impl<A: DesktopApp> DesktopWindowHost<A> {
    /// Clears plugin wake sinks before dropping windows/headless surfaces so closed event-loop
    /// proxies never leak into shared plugin caches.
    pub(crate) fn clear_for_exit(&mut self) {
        self.save_frame0_if_configured();
        self.plugin_wake_sink = None;
        self.set_all_plugin_wake_sinks(None);
        self.hot_reload.take();
        self.macos_observers.take();
        for &sid in self.surface_to_window.keys() {
            self.host_services.remove_surface_scale(sid);
        }
        self.host_services.set_primary_window(None);
        self.windows.clear();
        self.headless_surfaces.clear();
        self.surface_to_window.clear();
        self.flyout_specs.clear();
        self.primary_window_id = None;
        self.primary_surface = None;
    }

    /// Polls ready async tasks on `sw` and re-renders in a bounded loop until quiescent so
    /// newly spawned tasks start immediately and arm their host waker. Returns
    /// `(rendered_any, hit_pump_cap)`.
    pub(crate) fn pump_window_async(
        sw: &mut SurfaceWindow<A>,
        force_initial_render: bool,
    ) -> (bool, bool) {
        const MAX_PUMPS: usize = 8;
        let mut rendered = false;
        let mut force = force_initial_render;
        let mut exhausted = true;
        for _ in 0..MAX_PUMPS {
            let polled = sw.session.app_mut().poll_async_work();
            if !polled && !force {
                exhausted = false;
                break;
            }
            force = false;
            if let Err(err) = sw.session.render_and_rasterize() {
                eprintln!("[nativeview-backend-skia-desktop] async frame error: {err}");
            }
            rendered = true;
        }
        (rendered, exhausted)
    }

    pub(crate) fn apply_debug_overlay_event(&mut self, owner_tag: u64, bits: Option<u8>) {
        let apply = |session: &mut DesktopSession<A>| match bits {
            Some(b) => session.set_debug_overlay_flags_bits(b),
            None => {
                let _ = session.flip_debug_overlay();
            }
        };
        if owner_tag != 0 {
            for sw in self.windows.values_mut() {
                if sw.session.host_owner_tag() == owner_tag {
                    apply(&mut sw.session);
                    sw.request_redraw();
                    return;
                }
            }
        }
        if let Some(wid) = self.primary_window_id
            && let Some(sw) = self.windows.get_mut(&wid)
        {
            apply(&mut sw.session);
            sw.request_redraw();
            return;
        }
        for sw in self.windows.values_mut() {
            apply(&mut sw.session);
            sw.request_redraw();
        }
    }

    fn measure_intrinsic_flyout_bounds(
        bridge: &dyn DesktopHostBridge,
        surface_id: SurfaceId,
        spec: &SurfaceOpenRequest,
        session: &mut DesktopSession<A>,
    ) -> Option<WindowRect> {
        if spec.role != DesktopSurfaceRole::AnchoredFlyout || spec.sizing != FlyoutSizing::Intrinsic {
            return None;
        }
        let max_w = spec
            .max_size
            .map(|(w, _)| w)
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(spec.initial_bounds.width);
        let max_h = spec
            .max_size
            .map(|(_, h)| h)
            .filter(|h| h.is_finite() && *h > 0.0)
            .unwrap_or(spec.initial_bounds.height);
        let measured = session.app_mut().measure_surface(NvSizeConstraints {
            min_w: spec.min_size.map_or(0.0, |(w, _)| w),
            min_h: spec.min_size.map_or(0.0, |(_, h)| h),
            max_w,
            max_h,
        })?;
        bridge.compute_flyout_bounds_for_size(surface_id, measured.width, measured.height)
    }

    fn window_for_surface(&self, surface_id: SurfaceId) -> Option<&SurfaceWindow<A>> {
        self.window_id_for_surface(surface_id)
            .and_then(|wid| self.windows.get(&wid))
    }

    fn reposition_window(&self, window: &Window, is_flyout: bool, bounds: WindowRect) {
        if is_flyout && self.host_services.reposition_flyout_window(window, bounds) {
            return;
        }
        window.set_outer_position(LogicalPosition::new(bounds.x as f64, bounds.y as f64));
        let _ = window.request_inner_size(LogicalSize::new(bounds.width as f64, bounds.height as f64));
    }

    pub(crate) fn apply_scene_command(
        &mut self,
        event_loop: &ActiveEventLoop,
        cmd: DesktopSceneCommand,
    ) {
        match cmd {
            DesktopSceneCommand::SetPresence(_) => {}
            DesktopSceneCommand::RequestAppQuit => {
                self.clear_for_exit();
                event_loop.exit();
            }
            DesktopSceneCommand::OpenSurface {
                surface_id,
                spec,
                mut presentation,
                mut computed_bounds,
            } => {
                let Some(factory) = self.secondary_app_factory.as_mut() else {
                    eprintln!("[nativeview-backend-skia-desktop] cannot open surface {surface_id}: no app factory");
                    return;
                };
                let mut app = match factory(surface_id, &spec.surface_key, &spec.initial_props) {
                    Ok(a) => a,
                    Err(err) => {
                        eprintln!("[nativeview-backend-skia-desktop] surface app creation failed: {err}");
                        return;
                    }
                };
                if let Some(proxy) = self.proxy.clone() {
                    app.install_wake_callback(Arc::new(move || {
                        let _ = proxy.send_event(HostWakeEvent::RemoteFrame);
                    }));
                }
                let scale = if self.options.scale_factor.is_finite() && self.options.scale_factor > 0.0 {
                    self.options.scale_factor
                } else {
                    1.0
                };
                let vp = Viewport {
                    width: computed_bounds.width.max(1.0),
                    height: computed_bounds.height.max(1.0),
                    scale_factor: scale,
                };
                let mut session = match DesktopSession::new_with_bridge(
                    app,
                    surface_id,
                    vp,
                    self.options.clear_color,
                    self.options.show_hud,
                    self.options.layout_engine,
                    Some(Arc::clone(&self.host_services)),
                ) {
                    Ok(s) => s,
                    Err(err) => {
                        eprintln!("[nativeview-backend-skia-desktop] surface layout engine failed: {err}");
                        return;
                    }
                };
                let _ = session.notify_viewport_resize();
                let _ = session.ingest_frame();
                if matches!(presentation, SurfacePresentation::Headless) {
                    self.insert_headless_surface(surface_id, session);
                    return;
                }
                if let Some(intrinsic) = Self::measure_intrinsic_flyout_bounds(
                    self.host_services.as_ref(),
                    surface_id,
                    &spec,
                    &mut session,
                ) {
                    computed_bounds = intrinsic;
                    if let SurfacePresentation::AnchoredFlyout { descriptor, .. } =
                        &mut presentation
                    {
                        descriptor.bounds = intrinsic;
                    }
                }
                match self.spawn_os_window(event_loop, surface_id, presentation, session) {
                    Ok(wid) => {
                        let is_transient = spec.role == DesktopSurfaceRole::AnchoredFlyout
                            && spec.dismiss == DismissPolicy::Transient;
                        if let Some(sw) = self.windows.get_mut(&wid) {
                            sw.transient_flyout = is_transient;
                            self.host_services.apply_flyout_window_polish(
                                &sw.window,
                                &spec,
                                computed_bounds,
                            );
                        }
                        if spec.role == DesktopSurfaceRole::AnchoredFlyout {
                            self.flyout_specs.insert(surface_id, spec);
                        }
                    }
                    Err(err) => eprintln!("[nativeview-backend-skia-desktop] failed to open surface {surface_id}: {err}"),
                }
            }
            DesktopSceneCommand::ShowSurface {
                surface_id,
                spec,
                computed_bounds,
            } => {
                if let Some(wid) = self.window_id_for_surface(surface_id) {
                    let bridge = self.host_services.as_ref();
                    let measured = self.windows.get_mut(&wid).and_then(|sw| {
                        Self::measure_intrinsic_flyout_bounds(
                            bridge,
                            surface_id,
                            &spec,
                            &mut sw.session,
                        )
                    });
                    if let Some(bounds) = measured.or(computed_bounds)
                        && let Some(sw) = self.windows.get(&wid)
                    {
                        self.reposition_window(
                            &sw.window,
                            spec.role == DesktopSurfaceRole::AnchoredFlyout,
                            bounds,
                        );
                    }
                    if let Some(sw) = self.windows.get_mut(&wid) {
                        sw.wake_from_hibernation();
                    }
                }
            }
            DesktopSceneCommand::HibernateSurface { surface_id } => {
                if let Some(wid) = self.window_id_for_surface(surface_id) {
                    self.hibernate_window(wid);
                }
            }
            DesktopSceneCommand::CloseSurface { closed_ids } => {
                self.finalize_closed_surfaces(event_loop, &closed_ids);
            }
            DesktopSceneCommand::FocusSurface { surface_id } => {
                let target = self
                    .host_services
                    .active_modal_blocker(surface_id)
                    .unwrap_or(surface_id);
                if let Some(sw) = self.window_for_surface(target) {
                    sw.window.focus_window();
                }
            }
            DesktopSceneCommand::SetTitle { surface_id, title } => {
                if let Some(wid) = self.window_id_for_surface(surface_id)
                    && let Some(sw) = self.windows.get_mut(&wid)
                {
                    sw.base_title = title;
                    sw.sync_title();
                    sw.sync_a11y_state(false);
                }
            }
            DesktopSceneCommand::SetBounds { surface_id, bounds } => {
                if let Some(sw) = self.window_for_surface(surface_id) {
                    self.reposition_window(
                        &sw.window,
                        self.flyout_specs.contains_key(&surface_id),
                        bounds,
                    );
                }
            }
            DesktopSceneCommand::SetSceneState { surface_id, state } => {
                if let Some(wid) = self.window_id_for_surface(surface_id) {
                    if state == WindowState::Hibernated {
                        self.hibernate_window(wid);
                    } else if let Some(sw) = self.windows.get_mut(&wid) {
                        if sw.hibernated && state == WindowState::Normal {
                            sw.wake_from_hibernation();
                        } else {
                            apply_window_state(&sw.window, state);
                        }
                        if sw.sync_display_corners() {
                            sw.request_redraw();
                        }
                    }
                }
            }
            DesktopSceneCommand::ReanchorFlyout { surface_id, bounds } => {
                if let Some(sw) = self.window_for_surface(surface_id) {
                    self.reposition_window(&sw.window, true, bounds);
                }
            }
            DesktopSceneCommand::RespondCloseRequest { allow, closed_ids } => {
                if allow {
                    self.finalize_closed_surfaces(event_loop, &closed_ids);
                }
            }
            DesktopSceneCommand::SetDecorations { surface_id, decorated } => {
                if let Some(wid) = self.window_id_for_surface(surface_id)
                    && let Some(sw) = self.windows.get_mut(&wid)
                {
                    sw.window.set_decorations(decorated);
                    if sw.sync_display_corners() {
                        sw.request_redraw();
                    }
                }
            }
            DesktopSceneCommand::StartDragWindow { surface_id } => {
                if let Some(sw) = self.window_for_surface(surface_id) { let _ = sw.window.drag_window(); }
            }
            DesktopSceneCommand::StartDragResizeWindow { surface_id, hit } => {
                if let Some(dir) = chrome_hit_to_resize_direction(hit) && let Some(sw) = self.window_for_surface(surface_id) {
                    let _ = sw.window.drag_resize_window(dir);
                }
            }
        }
    }

    pub(crate) fn flush_pending_os_file_events(&mut self) {
        let mut reschedule = false;
        for sw in self.windows.values_mut() {
            if !sw.session.has_pending_os_file_events() {
                continue;
            }
            let cursor = crate::drag_os::query_macos_cursor_logical(
                &sw.window,
                sw.session.viewport().height,
            );
            match sw.session.flush_pending_os_file_events(cursor) {
                Ok(true) => {
                    let (_, exhausted) = Self::pump_window_async(sw, false);
                    reschedule |= exhausted;
                    sw.sync_cursor_state();
                    if sw.session.has_pending_a11y_dirty() {
                        sw.sync_a11y_state(false);
                    }
                    sw.request_redraw();
                }
                Ok(false) => sw.sync_cursor_state(),
                Err(err) => eprintln!("[nativeview-backend-skia-desktop] OS file drop error: {err}"),
            }
        }
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }
}
