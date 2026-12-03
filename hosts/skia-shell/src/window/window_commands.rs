//! `AppSceneCommand` dispatch, macOS `NSWindow` flyout polish, intrinsic sizing, and async/OS-file
//! helpers for [`DesktopWindowHost`].

use std::sync::Arc;

use nve_abi::{NveSizeConstraints, SurfaceId};
use nve_app_scene::{
    AppSceneCommand, DismissPolicy, FlyoutSizing, SceneState, ScreenRect, SurfaceOpenSpec,
    SurfaceRole,
};
use nve_engine::Viewport;
use nve_interop::{SurfacePresentation, WindowRect, WindowState};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use super::multi_window::{apply_window_state, HostWakeEvent, SurfaceWindow};
use super::session::DesktopSession;
use super::window_host::DesktopWindowHost;
use super::DesktopApp;

fn scene_state_to_window_state(state: SceneState) -> WindowState {
    match state {
        SceneState::Normal => WindowState::Normal,
        SceneState::Minimized => WindowState::Minimized,
        SceneState::Maximized => WindowState::Maximized,
        SceneState::Fullscreen => WindowState::Fullscreen,
        SceneState::Hibernated => WindowState::Hibernated,
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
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
                eprintln!("[nve-skia-shell] async frame error: {err}");
            }
            rendered = true;
        }
        (rendered, exhausted)
    }

    pub(crate) fn apply_inspector_event(&mut self, owner_tag: u64, bits: Option<u8>) {
        let apply = |session: &mut DesktopSession<A>| match bits {
            Some(b) => session.set_inspector_flags(nve_inspector_skia::InspectorFlags::from_bits_truncate(b)),
            None => {
                let _ = session.toggle_inspector();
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
        app_scene: &nve_app_scene::HostAppScene,
        surface_id: SurfaceId,
        spec: &SurfaceOpenSpec,
        session: &mut DesktopSession<A>,
    ) -> Option<ScreenRect> {
        if spec.role != SurfaceRole::AnchoredFlyout || spec.sizing != FlyoutSizing::Intrinsic {
            return None;
        }
        let max_w = spec
            .max_size
            .map(|s| s.width)
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(spec.initial_bounds.width);
        let max_h = spec
            .max_size
            .map(|s| s.height)
            .filter(|h| h.is_finite() && *h > 0.0)
            .unwrap_or(spec.initial_bounds.height);
        let measured = session.app_mut().measure_surface(NveSizeConstraints {
            min_w: spec.min_size.map_or(0.0, |s| s.width),
            min_h: spec.min_size.map_or(0.0, |s| s.height),
            max_w,
            max_h,
        })?;
        app_scene.compute_flyout_bounds_for_size(surface_id, measured.width, measured.height)
    }

    #[cfg(target_os = "macos")]
    fn macos_nswindow(
        app_scene: &nve_app_scene::HostAppScene,
        window: &Window,
    ) -> *mut std::ffi::c_void {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(wh) = window.window_handle()
            && let RawWindowHandle::AppKit(h) = wh.as_raw()
        {
            // SAFETY: `h.ns_view` is a live `NSView*` owned by `window`.
            return unsafe { app_scene.platform().nswindow_from_nsview(h.ns_view.as_ptr()) };
        }
        std::ptr::null_mut()
    }

    fn apply_macos_flyout_polish(
        app_scene: &nve_app_scene::HostAppScene,
        window: &Window,
        spec: &SurfaceOpenSpec,
        bounds: ScreenRect,
    ) {
        #[cfg(target_os = "macos")]
        {
            let ns_window = Self::macos_nswindow(app_scene, window);
            if !ns_window.is_null() {
                let floating = matches!(
                    spec.role,
                    SurfaceRole::AnchoredFlyout | SurfaceRole::FloatingPanel | SurfaceRole::PictureInPicture
                );
                let p = app_scene.platform();
                // SAFETY: `ns_window` is the live `NSWindow*` backing `window`.
                unsafe {
                    p.configure_nswindow_for_flyout(ns_window, spec.material, spec.follow_active_space, floating);
                    if spec.role == SurfaceRole::AnchoredFlyout {
                        p.set_nswindow_position_top_left(ns_window, bounds.x, bounds.y, bounds.width, bounds.height);
                    }
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app_scene, window, spec, bounds);
    }

    fn reposition_window(&self, window: &Window, is_flyout: bool, bounds: ScreenRect) {
        #[cfg(target_os = "macos")]
        if is_flyout {
            let app_scene = self.host_services.app_scene();
            let ns_window = Self::macos_nswindow(app_scene, window);
            if !ns_window.is_null() {
                // SAFETY: `ns_window` is the live `NSWindow*` backing `window`.
                unsafe {
                    app_scene.platform().set_nswindow_position_top_left(
                        ns_window, bounds.x, bounds.y, bounds.width, bounds.height,
                    );
                }
                return;
            }
        }
        let _ = is_flyout;
        window.set_outer_position(LogicalPosition::new(bounds.x as f64, bounds.y as f64));
        let _ = window.request_inner_size(LogicalSize::new(bounds.width as f64, bounds.height as f64));
    }

    pub(crate) fn apply_app_scene_command(
        &mut self,
        event_loop: &ActiveEventLoop,
        cmd: AppSceneCommand,
    ) {
        match cmd {
            AppSceneCommand::SetPresence { .. } => {}
            AppSceneCommand::RequestAppQuit => {
                self.save_frame0_if_configured();
                self.hot_reload.take();
                self.macos_observers.take();
                self.windows.clear();
                self.headless_surfaces.clear();
                self.surface_to_window.clear();
                event_loop.exit();
            }
            AppSceneCommand::OpenSurface {
                surface_id,
                spec,
                mut presentation,
                mut computed_bounds,
            } => {
                let Some(factory) = self.secondary_app_factory.as_mut() else {
                    eprintln!("[nve-skia-shell] cannot open surface {surface_id}: no app factory");
                    return;
                };
                let mut app = match factory(surface_id, &spec.surface_key, &spec.initial_props) {
                    Ok(a) => a,
                    Err(err) => {
                        eprintln!("[nve-skia-shell] surface app creation failed: {err}");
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
                let mut session = match DesktopSession::new_with_layout(
                    app,
                    surface_id,
                    vp,
                    self.options.clear_color,
                    self.options.show_hud,
                    self.options.layout_engine,
                ) {
                    Ok(s) => s,
                    Err(err) => {
                        eprintln!("[nve-skia-shell] surface layout engine failed: {err}");
                        return;
                    }
                };
                session.register_camera_preview_hub(self.host_services.camera_frame_hub());
                let _ = session.notify_viewport_resize();
                let _ = session.ingest_frame();
                if matches!(presentation, SurfacePresentation::Headless) {
                    self.headless_surfaces.insert(surface_id, session);
                    return;
                }
                if let Some(intrinsic) = Self::measure_intrinsic_flyout_bounds(
                    self.host_services.app_scene(),
                    surface_id,
                    &spec,
                    &mut session,
                ) {
                    computed_bounds = intrinsic;
                    if let SurfacePresentation::AnchoredFlyout { descriptor, .. } =
                        &mut presentation
                    {
                        descriptor.bounds = WindowRect::new(
                            intrinsic.x,
                            intrinsic.y,
                            intrinsic.width,
                            intrinsic.height,
                        );
                    }
                }
                match self.spawn_os_window(event_loop, surface_id, presentation, session) {
                    Ok(wid) => {
                        let is_transient = spec.role == SurfaceRole::AnchoredFlyout
                            && spec.dismiss == DismissPolicy::Transient;
                        if let Some(sw) = self.windows.get_mut(&wid) {
                            sw.transient_flyout = is_transient;
                            Self::apply_macos_flyout_polish(
                                self.host_services.app_scene(),
                                &sw.window,
                                &spec,
                                computed_bounds,
                            );
                        }
                        if spec.role == SurfaceRole::AnchoredFlyout {
                            self.flyout_specs.insert(surface_id, spec);
                        }
                    }
                    Err(err) => eprintln!("[nve-skia-shell] failed to open surface {surface_id}: {err}"),
                }
            }
            AppSceneCommand::ShowSurface {
                surface_id,
                spec,
                computed_bounds,
            } => {
                if let Some(wid) = self.window_id_for_surface(surface_id) {
                    let app_scene = self.host_services.app_scene();
                    let measured = self.windows.get_mut(&wid).and_then(|sw| {
                        Self::measure_intrinsic_flyout_bounds(
                            app_scene,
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
                            spec.role == SurfaceRole::AnchoredFlyout,
                            bounds,
                        );
                    }
                    if let Some(sw) = self.windows.get_mut(&wid) {
                        sw.wake_from_hibernation();
                    }
                }
            }
            AppSceneCommand::HibernateSurface { surface_id } => {
                if let Some(wid) = self.window_id_for_surface(surface_id)
                    && let Some(sw) = self.windows.get_mut(&wid)
                {
                    sw.hibernate();
                }
            }
            AppSceneCommand::CloseSurface { closed_ids, .. } => {
                self.finalize_closed_surfaces(event_loop, &closed_ids);
            }
            AppSceneCommand::FocusSurface { surface_id } => {
                let target = self
                    .host_services
                    .app_scene()
                    .active_modal_blocker(surface_id)
                    .unwrap_or(surface_id);
                if let Some(wid) = self.window_id_for_surface(target)
                    && let Some(sw) = self.windows.get(&wid)
                {
                    sw.window.focus_window();
                }
            }
            AppSceneCommand::SetTitle { surface_id, title } => {
                if let Some(wid) = self.window_id_for_surface(surface_id)
                    && let Some(sw) = self.windows.get_mut(&wid)
                {
                    sw.base_title = title;
                    sw.sync_title();
                    sw.sync_a11y_state(false);
                }
            }
            AppSceneCommand::SetBounds { surface_id, bounds } => {
                if let Some(wid) = self.window_id_for_surface(surface_id)
                    && let Some(sw) = self.windows.get(&wid)
                {
                    self.reposition_window(
                        &sw.window,
                        self.flyout_specs.contains_key(&surface_id),
                        bounds,
                    );
                }
            }
            AppSceneCommand::SetSceneState { surface_id, state } => {
                let ws = scene_state_to_window_state(state);
                if let Some(wid) = self.window_id_for_surface(surface_id)
                    && let Some(sw) = self.windows.get_mut(&wid)
                {
                    if state == SceneState::Hibernated {
                        sw.hibernate();
                    } else if sw.hibernated && state == SceneState::Normal {
                        sw.wake_from_hibernation();
                    } else {
                        apply_window_state(&sw.window, ws);
                    }
                }
            }
            AppSceneCommand::ReanchorFlyout { surface_id, bounds } => {
                if let Some(wid) = self.window_id_for_surface(surface_id)
                    && let Some(sw) = self.windows.get(&wid)
                {
                    self.reposition_window(&sw.window, true, bounds);
                }
            }
            AppSceneCommand::RespondCloseRequest {
                allow, closed_ids, ..
            } => {
                if allow {
                    self.finalize_closed_surfaces(event_loop, &closed_ids);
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
            let cursor = super::drag_os::query_macos_cursor_logical(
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
                Err(err) => eprintln!("[nve-skia-shell] OS file drop error: {err}"),
            }
        }
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }
}
