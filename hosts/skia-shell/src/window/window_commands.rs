//! `WindowCommand` dispatch and async/OS-file helpers for [`DesktopWindowHost`].

use std::sync::Arc;

use nve_engine::Viewport;
use nve_interop::{WindowCommand, WindowError};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowLevel;

use super::multi_window::{apply_window_state, HostWakeEvent, SurfaceWindow};
use super::session::DesktopSession;
use super::window_host::DesktopWindowHost;
use super::DesktopApp;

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
                    sw.window.request_redraw();
                    return;
                }
            }
        }
        if let Some(wid) = self.primary_window_id
            && let Some(sw) = self.windows.get_mut(&wid)
        {
            apply(&mut sw.session);
            sw.window.request_redraw();
            return;
        }
        for sw in self.windows.values_mut() {
            apply(&mut sw.session);
            sw.window.request_redraw();
        }
    }
    pub(crate) fn apply_window_command(&mut self, event_loop: &ActiveEventLoop, cmd: WindowCommand) {
        match cmd {
            WindowCommand::OpenWindow { surface_id, presentation } => {
                let Some(desc) = presentation.descriptor().cloned() else { return };
                let Some(factory) = self.secondary_app_factory.as_mut() else {
                    eprintln!("[nve-skia-shell] cannot open secondary surface {surface_id}: no app factory");
                    return;
                };
                match factory(surface_id, &desc) {
                    Ok(mut app) => {
                        if let Some(proxy) = self.proxy.clone() {
                            app.install_wake_callback(Arc::new(move || {
                                let _ = proxy.send_event(HostWakeEvent::RemoteFrame);
                            }));
                        }
                        let vp = Viewport {
                            width: desc.bounds.width,
                            height: desc.bounds.height,
                            scale_factor: if self.options.scale_factor.is_finite()
                                && self.options.scale_factor > 0.0
                            {
                                self.options.scale_factor
                            } else {
                                1.0
                            },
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
                                eprintln!("[nve-skia-shell] secondary layout engine failed: {err}");
                                return;
                            }
                        };
                        let _ = session.notify_viewport_resize();
                        let _ = session.ingest_frame();
                        if let Err(err) = self.spawn_os_window(event_loop, surface_id, presentation, session) {
                            eprintln!("[nve-skia-shell] failed to open secondary window: {err}");
                        }
                    }
                    Err(err) => eprintln!("[nve-skia-shell] secondary app creation failed: {err}"),
                }
            }
            WindowCommand::CloseWindow { handle } => {
                if let Some(modal_child) = self.window_manager.active_modal_blocker(handle) {
                    if let Some(wid) = self.window_id_for_handle(modal_child)
                        && let Some(sw) = self.windows.get(&wid)
                    {
                        sw.window.focus_window();
                    }
                    return;
                }
                if let Ok(closed) = self.window_manager.close_window(handle) {
                    self.finalize_closed_handles(event_loop, &closed);
                    let _ = self.flush_window_lifecycle_events();
                }
            }
            WindowCommand::SetTitle { handle, title } => {
                if self.window_manager.set_title(handle, title.clone()).is_ok()
                    && let Some(wid) = self.window_id_for_handle(handle)
                    && let Some(sw) = self.windows.get_mut(&wid)
                {
                    sw.base_title = title;
                    sw.sync_title();
                    sw.sync_a11y_state(false);
                }
            }
            WindowCommand::SetBounds { handle, bounds } => {
                if self.window_manager.set_bounds(handle, bounds).is_ok() {
                    if let Some(wid) = self.window_id_for_handle(handle)
                        && let Some(sw) = self.windows.get(&wid)
                    {
                        sw.window.set_outer_position(LogicalPosition::new(bounds.x as f64, bounds.y as f64));
                        let _ = sw.window.request_inner_size(LogicalSize::new(
                            bounds.width as f64,
                            bounds.height as f64,
                        ));
                    }
                    let _ = self.flush_window_lifecycle_events();
                }
            }
            WindowCommand::SetSizeConstraints { handle, min_size, max_size } => {
                if self.window_manager.set_size_constraints(handle, min_size, max_size).is_ok()
                    && let Some(wid) = self.window_id_for_handle(handle)
                    && let Some(sw) = self.windows.get(&wid)
                {
                    sw.window.set_min_inner_size(min_size.map(|(w, h)| LogicalSize::new(w as f64, h as f64)));
                    sw.window.set_max_inner_size(max_size.map(|(w, h)| LogicalSize::new(w as f64, h as f64)));
                }
            }
            WindowCommand::SetWindowState { handle, state } => {
                if self.window_manager.set_window_state(handle, state).is_ok() {
                    if let Some(wid) = self.window_id_for_handle(handle)
                        && let Some(sw) = self.windows.get(&wid)
                    {
                        apply_window_state(&sw.window, state);
                    }
                    let _ = self.flush_window_lifecycle_events();
                }
            }
            WindowCommand::FocusWindow { handle } => match self.window_manager.focus_window(handle) {
                Ok(()) => {
                    if let Some(wid) = self.window_id_for_handle(handle)
                        && let Some(sw) = self.windows.get(&wid)
                    {
                        sw.window.focus_window();
                    }
                    let _ = self.flush_window_lifecycle_events();
                }
                Err(WindowError::BlockedByModalChild { modal_child, .. }) => {
                    if let Some(wid) = self.window_id_for_handle(modal_child)
                        && let Some(sw) = self.windows.get(&wid)
                    {
                        sw.window.focus_window();
                    }
                }
                Err(_) => {}
            },
            WindowCommand::SetDecorations { handle, decorated } => {
                if self.window_manager.set_decorations(handle, decorated).is_ok()
                    && let Some(wid) = self.window_id_for_handle(handle)
                    && let Some(sw) = self.windows.get(&wid)
                {
                    sw.window.set_decorations(decorated);
                }
            }
            WindowCommand::SetAlwaysOnTop { handle, always_on_top } => {
                if self.window_manager.set_always_on_top(handle, always_on_top).is_ok()
                    && let Some(wid) = self.window_id_for_handle(handle)
                    && let Some(sw) = self.windows.get(&wid)
                {
                    sw.window.set_window_level(if always_on_top {
                        WindowLevel::AlwaysOnTop
                    } else {
                        WindowLevel::Normal
                    });
                }
            }
            WindowCommand::RespondCloseRequest { handle, allow } => {
                self.host_services.take_pending_close_response(handle);
                if allow && let Some(modal_child) = self.window_manager.active_modal_blocker(handle) {
                    let _ = self.window_manager.respond_close_request(handle, false);
                    if let Some(wid) = self.window_id_for_handle(modal_child)
                        && let Some(sw) = self.windows.get(&wid)
                    {
                        sw.window.focus_window();
                    }
                    return;
                }
                if let Ok(closed) = self.window_manager.respond_close_request(handle, allow) {
                    if allow {
                        self.finalize_closed_handles(event_loop, &closed);
                    }
                    let _ = self.flush_window_lifecycle_events();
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
                    sw.window.request_redraw();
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
