//! Per-window `winit::event::WindowEvent` routing for [`DesktopWindowHost`].

use std::time::Instant;

use nve_app_scene::{AppSceneBackend, OsCloseAction, ScreenRect};
use nve_backend_skia::gpu::{GpuFramePresenter, MemoryPressureLevel};
use winit::event::{ElementState, WindowEvent};
use winit::keyboard::{Key, NamedKey};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use super::multi_window::{SurfaceWindow, WindowPresenter};
use super::window_host::DesktopWindowHost;
use crate::window::pointer::mouse_button_code;
use crate::window::surface::physical_size::{
    apply_physical_size, scale_change_extent, Extent, ScaleReconcile,
};
use crate::window::DesktopApp;

impl<A: DesktopApp> DesktopWindowHost<A> {
    fn resize_hardware_presenter(
        sw: &mut SurfaceWindow<A>,
        width: u32,
        height: u32,
        scale: f32,
        label: &'static str,
    ) {
        let mut lost_reason = None;
        if let WindowPresenter::Hardware(ref mut hw) = sw.presenter
            && let Err(err) = hw.resize(width, height, scale)
        {
            if let Some(reason) = err.context_loss_reason() {
                lost_reason = Some(reason);
            } else {
                eprintln!("[nve-skia-shell] hardware swapchain {label} error: {err}");
            }
        }
        if let Some(reason) = lost_reason {
            sw.handle_context_loss(reason, Instant::now());
        }
    }

    /// Applies a size/scale change through the shared [`apply_physical_size`] path, then syncs
    /// the hardware presenter, IME, and AccessKit, requests a redraw, and flushes lifecycle events.
    fn apply_window_extent(&mut self, window_id: WindowId, extent: Extent, scale: f32, label: &'static str) {
        let Some(sw) = self.windows.get_mut(&window_id) else {
            return;
        };
        let (pw, ph) = match extent {
            Extent::Physical(w, h) => (w, h),
            Extent::KeepLogical => sw.session.physical_size(),
        };
        Self::resize_hardware_presenter(sw, pw, ph, scale, label);
        if let Err(err) = apply_physical_size(
            &mut sw.session,
            &self.host_services,
            None,
            sw.surface_id,
            extent,
            scale,
        ) {
            eprintln!("[nve-skia-shell] {label} error: {err}");
        }
        sw.sync_ime_state();
        sw.sync_a11y_state(true);
        sw.request_redraw();
    }

    pub(crate) fn dispatch_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if let Some(sw) = self.windows.get_mut(&window_id) {
            sw.a11y_adapter.process_event(&sw.window, &event);
        }
        if !matches!(
            event,
            WindowEvent::HoveredFile(_) | WindowEvent::DroppedFile(_)
        ) {
            self.flush_pending_os_file_events();
        }
        match event {
            WindowEvent::CloseRequested => {
                let Some(surface_id) = self.windows.get(&window_id).map(|w| w.surface_id) else {
                    return;
                };
                match self.host_services.app_scene().request_os_close(surface_id) {
                    OsCloseAction::BlockedByModal(modal_child) => {
                        if let Some(modal_wid) = self.window_id_for_surface(modal_child)
                            && let Some(modal_win) = self.windows.get(&modal_wid)
                        {
                            modal_win.window.focus_window();
                        }
                    }
                    OsCloseAction::Hibernate => self.hibernate_window(window_id),
                    OsCloseAction::CloseRequested => {
                        let app_intercepted = self.drain_host_service_batches();
                        if app_intercepted
                            || !self.host_services.app_scene().is_close_pending(surface_id)
                        {
                            return;
                        }
                        let allow = match self.close_veto_handler.as_mut() {
                            Some(cb) => cb(surface_id),
                            None => true,
                        };
                        let _ = self
                            .host_services
                            .app_scene()
                            .respond_close_request(surface_id, allow);
                    }
                    OsCloseAction::Ignore => {}
                }
            }
            WindowEvent::Focused(true) => {
                if self.host_services.refresh_os_theme_on_focus().is_some() {
                    let _ = self.dispatch_per_window_theme();
                    self.host_services.request_frame_wake();
                }
                let Some(surface_id) = self.windows.get(&window_id).map(|w| w.surface_id) else {
                    return;
                };
                if let Err(modal_child) = self
                    .host_services
                    .app_scene()
                    .on_os_surface_focused(surface_id, true)
                    && let Some(modal_wid) = self.window_id_for_surface(modal_child)
                    && let Some(modal_win) = self.windows.get(&modal_wid)
                {
                    modal_win.window.focus_window();
                }
            }
            WindowEvent::Focused(false) => {
                self.flush_pending_input(window_id, true);
                let mut transient_dismiss_sid = None;
                let mut blurred_sid = None;
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    blurred_sid = Some(sw.surface_id);
                    if sw.transient_flyout && !sw.hibernated {
                        transient_dismiss_sid = Some(sw.surface_id);
                    }
                    sw.session.clear_latched_scroll_target();
                    match sw.session.handle_window_blur() {
                        Ok(true) => {
                            let _ = Self::pump_window_async(sw, false);
                            sw.sync_cursor_state();
                            if sw.session.has_pending_a11y_dirty() {
                                sw.sync_a11y_state(false);
                            }
                            sw.request_redraw();
                        }
                        Ok(false) => sw.sync_cursor_state(),
                        Err(err) => eprintln!("[nve-skia-shell] window blur error: {err}"),
                    }
                }
                if let Some(sid) = blurred_sid {
                    let _ = self.host_services.app_scene().on_os_surface_focused(sid, false);
                }
                if let Some(sid) = transient_dismiss_sid
                    && let Some(cmd) = self
                        .host_services
                        .app_scene()
                        .handle_transient_dismiss(sid, false, None)
                {
                    self.apply_app_scene_command(event_loop, cmd);
                }
                if self.primary_window_id == Some(window_id) {
                    self.save_frame0_if_configured();
                }
            }
            WindowEvent::Moved(pos) => {
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    if let Some(pacer) = sw.vsync_pacer.as_mut() {
                        pacer.sync_display(&sw.window);
                    }
                    let scale = sw.window.scale_factor().max(0.001) as f32;
                    let surface_id = sw.surface_id;
                    let app_scene = self.host_services.app_scene();
                    let cur = app_scene
                        .window_bounds(surface_id)
                        .unwrap_or(ScreenRect::new(0.0, 0.0, 0.0, 0.0));
                    app_scene.on_os_surface_bounds_changed(
                        surface_id,
                        ScreenRect::new(pos.x as f32 / scale, pos.y as f32 / scale, cur.width, cur.height),
                        scale,
                    );
                }
            }
            WindowEvent::Resized(new_size) => {
                if new_size.width == 0 || new_size.height == 0 {
                    return;
                }
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                if let Some(pacer) = sw.vsync_pacer.as_mut() {
                    pacer.sync_display(&sw.window);
                }
                sw.scale_reconcile = ScaleReconcile::Idle;
                let scale = sw.window.scale_factor() as f32;
                let extent = Extent::Physical(new_size.width, new_size.height);
                self.apply_window_extent(window_id, extent, scale, "resize");
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // Intentionally do NOT call `inner_size_writer.request_inner_size(...)`: let
                // winit 0.30 / OS apply native DPI-scaled/clamped physical bounds and emit
                // `WindowEvent::Resized`. When the physical extent has not changed yet, update the
                // interim scale + hardware layer scale (`CAMetalLayer::setContentsScale` / D3D12
                // `buffer_extent.scale_factor`) now and arm `ScaleReconcile` so fixed-size windows
                // (maximized/fullscreen/tiled: no `Resized` follows) reconcile on a later redraw.
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                if let Some(pacer) = sw.vsync_pacer.as_mut() {
                    pacer.sync_display(&sw.window);
                }
                let size = sw.window.inner_size();
                let extent = scale_change_extent((size.width, size.height), sw.session.physical_size());
                sw.scale_reconcile = match extent {
                    Extent::Physical(..) => ScaleReconcile::Idle,
                    Extent::KeepLogical => ScaleReconcile::armed(),
                };
                self.apply_window_extent(window_id, extent, scale_factor as f32, "scale factor");
            }
            WindowEvent::ThemeChanged(theme) => {
                let _ = self.host_services.update_global_theme_from_winit(theme);
                let _ = self.dispatch_per_window_theme();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                let scale = sw.session.viewport().scale_factor.max(0.001);
                let mods = sw.modifiers;
                sw.pending_input.queue_cursor_move(
                    position.x as f32 / scale,
                    position.y as f32 / scale,
                    mods,
                );
            }
            WindowEvent::CursorLeft { .. } => {
                self.flush_pending_input(window_id, true);
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                let dirty = sw.session.handle_pointer_leave();
                sw.sync_cursor_state();
                if dirty {
                    if sw.session.has_pending_a11y_dirty() {
                        sw.sync_a11y_state(false);
                    }
                    sw.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => {
                self.flush_pending_input(window_id, true);
                let mut reschedule = false;
                {
                    let Some(sw) = self.windows.get_mut(&window_id) else {
                        return;
                    };
                    if self
                        .host_services
                        .app_scene()
                        .active_modal_blocker(sw.surface_id)
                        .is_some()
                    {
                        return;
                    }
                    let (x, y) = sw.session.cursor_logical();
                    let mods = sw.modifiers;
                    match sw.session.handle_pointer_down_logical(
                        x,
                        y,
                        mouse_button_code(button),
                        mods,
                    ) {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule = exhausted;
                            sw.sync_ime_state();
                            sw.sync_cursor_state();
                            sw.sync_a11y_state(false);
                            sw.request_redraw();
                        }
                        Ok(false) => sw.sync_cursor_state(),
                        Err(err) => eprintln!("[nve-skia-shell] pointer down error: {err}"),
                    }
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button,
                ..
            } => {
                self.flush_pending_input(window_id, true);
                let mut reschedule = false;
                {
                    let Some(sw) = self.windows.get_mut(&window_id) else {
                        return;
                    };
                    let (x, y) = sw.session.cursor_logical();
                    let mods = sw.modifiers;
                    match sw.session.handle_pointer_up_logical_ex(
                        x,
                        y,
                        mouse_button_code(button),
                        mods,
                    ) {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule = exhausted;
                            sw.sync_ime_state();
                            sw.sync_cursor_state();
                            sw.sync_a11y_state(false);
                            sw.request_redraw();
                        }
                        Ok(false) => sw.sync_cursor_state(),
                        Err(err) => eprintln!("[nve-skia-shell] pointer up error: {err}"),
                    }
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::ModifiersChanged(new_mods) => {
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    sw.modifiers = new_mods.state();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                self.handle_mouse_wheel(window_id, delta, phase);
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.flush_pending_input(window_id, true);
                let mut reschedule = false;
                let mut dismiss_escape_sid = None;
                let is_fresh_escape =
                    !event.repeat && matches!(event.logical_key, Key::Named(NamedKey::Escape));
                {
                    let Some(sw) = self.windows.get_mut(&window_id) else {
                        return;
                    };
                    if self
                        .host_services
                        .app_scene()
                        .active_modal_blocker(sw.surface_id)
                        .is_some()
                    {
                        return;
                    }
                    match sw.session.handle_keyboard_input_ex(
                        &event.logical_key,
                        event.physical_key,
                        event.text.as_deref(),
                        sw.modifiers,
                        event.repeat,
                    ) {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule = exhausted;
                            sw.sync_ime_state();
                            sw.sync_a11y_state(false);
                            sw.request_redraw();
                        }
                        Ok(false) => {
                            if is_fresh_escape && sw.transient_flyout && !sw.hibernated {
                                dismiss_escape_sid = Some(sw.surface_id);
                            }
                        }
                        Err(err) => eprintln!("[nve-skia-shell] keyboard dispatch error: {err}"),
                    }
                }
                if let Some(sid) = dismiss_escape_sid
                    && let Some(cmd) = self
                        .host_services
                        .app_scene()
                        .handle_transient_dismiss(sid, true, None)
                {
                    self.apply_app_scene_command(event_loop, cmd);
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::Ime(ime) => {
                self.flush_pending_input(window_id, true);
                let mut reschedule = false;
                {
                    let Some(sw) = self.windows.get_mut(&window_id) else {
                        return;
                    };
                    match sw.session.handle_ime(&ime) {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule = exhausted;
                            sw.sync_ime_state();
                            sw.sync_a11y_state(false);
                            sw.request_redraw();
                        }
                        Ok(false) => {}
                        Err(err) => eprintln!("[nve-skia-shell] IME dispatch error: {err}"),
                    }
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::HoveredFile(path) => {
                self.flush_pending_input(window_id, true);
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    sw.session.queue_hovered_file(path);
                }
            }
            WindowEvent::DroppedFile(path) => {
                self.flush_pending_input(window_id, true);
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    sw.session.queue_dropped_file(path);
                }
            }
            WindowEvent::HoveredFileCancelled => {
                self.flush_pending_input(window_id, true);
                let mut reschedule = false;
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    match sw.session.handle_hovered_file_cancelled() {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule = exhausted;
                            sw.sync_cursor_state();
                            sw.request_redraw();
                        }
                        Ok(false) => sw.sync_cursor_state(),
                        Err(err) => eprintln!("[nve-skia-shell] hovered file cancel error: {err}"),
                    }
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::Occluded(occluded) => {
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    sw.occluded = occluded;
                    sw.redraw_pending = false;
                    if occluded {
                        if let WindowPresenter::Hardware(ref mut hw) = sw.presenter {
                            hw.trim_gpu_memory(MemoryPressureLevel::Moderate);
                        }
                        sw.session.app_mut().ack_presented_frame();
                    } else if !sw.hibernated {
                        sw.request_redraw();
                    }
                    sw.sync_vsync_pacer();
                }
                if occluded {
                    self.complete_reload_ack_for_window(window_id);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    sw.redraw_pending = false;
                }
                self.flush_pending_input(window_id, false);
                self.process_pending_hot_patches();
                self.process_pending_remote_frames();
                self.process_app_wakes();
                self.reconcile_pending_scale(window_id);
                let mut ack_ready = false;
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    let animating = sw.session.tick_animations_for_a11y(sw.a11y_bridge.is_active());
                    if sw.session.has_pending_a11y_dirty() {
                        sw.sync_a11y_state(false);
                    }
                    sw.last_frame_time = Some(Instant::now());
                    let did_present = sw.present_pixels();
                    ack_ready = did_present
                        || sw.occluded
                        || sw.hibernated
                        || matches!(sw.presenter, WindowPresenter::Vacant);
                    if ack_ready {
                        sw.session.app_mut().ack_presented_frame();
                    }
                    sw.animating = animating;
                    sw.sync_vsync_pacer();
                }
                if ack_ready {
                    self.complete_reload_ack_for_window(window_id);
                }
            }
            _ => {}
        }
    }

    fn reconcile_pending_scale(&mut self, window_id: WindowId) {
        let Some(sw) = self.windows.get_mut(&window_id) else {
            return;
        };
        if !sw.scale_reconcile.on_redraw() {
            if sw.scale_reconcile.is_pending() {
                sw.request_redraw();
            }
            return;
        }
        let cur = sw.window.inner_size();
        if cur.width == 0 || cur.height == 0 {
            return;
        }
        let scale = sw.window.scale_factor() as f32;
        let extent = Extent::Physical(cur.width, cur.height);
        self.apply_window_extent(window_id, extent, scale, "scale reconcile");
    }
}
