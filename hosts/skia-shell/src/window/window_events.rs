//! Per-window `winit::event::WindowEvent` routing for [`DesktopWindowHost`].

use std::time::Instant;

use nve_backend_skia::gpu::{GpuFramePresenter, MemoryPressureLevel};
use nve_interop::{WindowError, WindowRect};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use super::multi_window::{SurfaceWindow, WindowPresenter};
use super::pointer::mouse_button_code;
use super::window_host::DesktopWindowHost;
use super::DesktopApp;
use crate::host_services::SkiaHostEvent;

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
                let Some((handle_id, surface_id)) =
                    self.windows.get(&window_id).map(|w| (w.handle_id, w.surface_id))
                else {
                    return;
                };
                if let Some(modal_child) = self.window_manager.active_modal_blocker(handle_id) {
                    if let Some(modal_wid) = self.window_id_for_handle(modal_child)
                        && let Some(modal_win) = self.windows.get(&modal_wid)
                    {
                        modal_win.window.focus_window();
                    }
                    return;
                }
                if self.window_manager.request_close(handle_id).is_err() {
                    return;
                }
                let app_intercepted = self.flush_window_lifecycle_events();
                if app_intercepted || self.host_services.has_pending_close_response(handle_id) {
                    return;
                }
                let allow = match self.close_veto_handler.as_mut() {
                    Some(cb) => cb(handle_id, surface_id),
                    None => true,
                };
                if let Ok(closed) = self.window_manager.respond_close_request(handle_id, allow) {
                    if allow {
                        self.finalize_closed_handles(event_loop, &closed);
                    }
                    let _ = self.flush_window_lifecycle_events();
                }
            }
            WindowEvent::Focused(true) => {
                if self.host_services.refresh_os_theme_on_focus().is_some() {
                    let _ = self.dispatch_per_window_theme();
                    self.host_services.request_frame_wake();
                }
                let Some(handle_id) = self.windows.get(&window_id).map(|w| w.handle_id) else {
                    return;
                };
                match self.window_manager.focus_window(handle_id) {
                    Ok(()) => {
                        let _ = self.flush_window_lifecycle_events();
                    }
                    Err(WindowError::BlockedByModalChild { modal_child, .. }) => {
                        if let Some(modal_wid) = self.window_id_for_handle(modal_child)
                            && let Some(modal_win) = self.windows.get(&modal_wid)
                        {
                            modal_win.window.focus_window();
                        }
                    }
                    Err(_) => {}
                }
            }
            WindowEvent::Focused(false) => {
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    match sw.session.handle_window_blur() {
                        Ok(true) => {
                            let _ = Self::pump_window_async(sw, false);
                            sw.sync_cursor_state();
                            if sw.session.has_pending_a11y_dirty() {
                                sw.sync_a11y_state(false);
                            }
                            sw.window.request_redraw();
                        }
                        Ok(false) => sw.sync_cursor_state(),
                        Err(err) => eprintln!("[nve-skia-shell] window blur error: {err}"),
                    }
                }
                if self.primary_window_id == Some(window_id) {
                    self.save_frame0_if_configured();
                }
            }
            WindowEvent::Moved(pos) => {
                if let Some(sw) = self.windows.get(&window_id) {
                    let scale = sw.window.scale_factor().max(0.001) as f32;
                    let cur = self
                        .window_manager
                        .get(sw.handle_id)
                        .map(|w| w.descriptor.bounds)
                        .unwrap_or_default();
                    let _ = self.window_manager.set_bounds_with_scale(
                        sw.handle_id,
                        WindowRect::new(pos.x as f32 / scale, pos.y as f32 / scale, cur.width, cur.height),
                        scale,
                    );
                    let _ = self.flush_window_lifecycle_events();
                }
            }
            WindowEvent::Resized(new_size) => {
                if new_size.width == 0 || new_size.height == 0 {
                    return;
                }
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                sw.pending_scale_reconcile = false;
                let scale = sw.window.scale_factor() as f32;
                if let Err(err) = sw.session.resize(new_size.width, new_size.height, scale) {
                    eprintln!("[nve-skia-shell] resize error: {err}");
                }
                Self::resize_hardware_presenter(
                    sw,
                    new_size.width,
                    new_size.height,
                    scale,
                    "resize",
                );
                let handle_id = sw.handle_id;
                let surface_id = sw.surface_id;
                let token = sw.session.direct_surface_token();
                if let Some(snap) =
                    self.host_services
                        .update_scale_factor_for_surface(surface_id, token, scale)
                    && sw.session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap))
                    && let Err(err) = sw.session.render_and_rasterize()
                {
                    eprintln!("[nve-skia-shell] resize scale theme render error: {err}");
                }
                sw.sync_ime_state();
                sw.sync_a11y_state(true);
                sw.window.request_redraw();
                let cur = self
                    .window_manager
                    .get(handle_id)
                    .map(|w| w.descriptor.bounds)
                    .unwrap_or_default();
                let _ = self.window_manager.set_bounds_with_scale(
                    handle_id,
                    WindowRect::new(
                        cur.x,
                        cur.y,
                        new_size.width as f32 / scale.max(0.001),
                        new_size.height as f32 / scale.max(0.001),
                    ),
                    scale,
                );
                let _ = self.flush_window_lifecycle_events();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // Intentionally do NOT call `inner_size_writer.request_inner_size(...)`: let
                // winit 0.30 / OS apply native DPI-scaled/clamped physical bounds and emit
                // `WindowEvent::Resized`. When physical extent has not changed yet, update
                // interim scale + hardware layer scale (`CAMetalLayer::setContentsScale` / D3D12
                // `buffer_extent.scale_factor`) immediately and arm `pending_scale_reconcile` so
                // fixed-physical-size windows (maximized/fullscreen/tiled where no `Resized`
                // follows) reconcile logical `viewport = cur / scale` on `RedrawRequested`.
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                let scale = scale_factor as f32;
                let size = sw.window.inner_size();
                let prev_phys = sw.session.physical_size();
                if size.width > 0
                    && size.height > 0
                    && (size.width != prev_phys.0 || size.height != prev_phys.1)
                {
                    sw.pending_scale_reconcile = false;
                    if let Err(err) = sw.session.resize(size.width, size.height, scale) {
                        eprintln!("[nve-skia-shell] scale change error: {err}");
                    }
                    Self::resize_hardware_presenter(
                        sw,
                        size.width,
                        size.height,
                        scale,
                        "scale resize",
                    );
                } else {
                    sw.pending_scale_reconcile = true;
                    if let Err(err) = sw.session.set_scale_factor(scale) {
                        eprintln!("[nve-skia-shell] scale factor update error: {err}");
                    }
                    Self::resize_hardware_presenter(
                        sw,
                        prev_phys.0,
                        prev_phys.1,
                        scale,
                        "scale factor",
                    );
                }
                let handle_id = sw.handle_id;
                let surface_id = sw.surface_id;
                let token = sw.session.direct_surface_token();
                let vp = sw.session.viewport();
                if let Some(snap) =
                    self.host_services
                        .update_scale_factor_for_surface(surface_id, token, scale)
                    && sw.session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap))
                    && let Err(err) = sw.session.render_and_rasterize()
                {
                    eprintln!("[nve-skia-shell] scale theme render error: {err}");
                }
                sw.sync_ime_state();
                sw.sync_a11y_state(true);
                sw.window.request_redraw();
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
            }
            WindowEvent::ThemeChanged(theme) => {
                let _ = self.host_services.update_global_theme_from_winit(theme);
                let _ = self.dispatch_per_window_theme();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let mut reschedule = false;
                {
                    let Some(sw) = self.windows.get_mut(&window_id) else {
                        return;
                    };
                    let scale = sw.session.viewport().scale_factor.max(0.001);
                    let mods = sw.modifiers;
                    match sw.session.handle_pointer_move_logical_with_mods(
                        position.x as f32 / scale,
                        position.y as f32 / scale,
                        mods,
                    ) {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule = exhausted;
                            sw.sync_ime_state();
                            sw.sync_cursor_state();
                            if sw.session.has_pending_a11y_dirty() {
                                sw.sync_a11y_state(false);
                            }
                            sw.window.request_redraw();
                        }
                        Ok(false) => sw.sync_cursor_state(),
                        Err(err) => eprintln!("[nve-skia-shell] pointer move error: {err}"),
                    }
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                let dirty = sw.session.handle_pointer_leave();
                sw.sync_cursor_state();
                if dirty {
                    if sw.session.has_pending_a11y_dirty() {
                        sw.sync_a11y_state(false);
                    }
                    sw.window.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => {
                let mut reschedule = false;
                {
                    let Some(sw) = self.windows.get_mut(&window_id) else {
                        return;
                    };
                    if self.window_manager.active_modal_blocker(sw.handle_id).is_some() {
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
                            sw.window.request_redraw();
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
                            sw.window.request_redraw();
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
                let mut reschedule = false;
                {
                    let Some(sw) = self.windows.get_mut(&window_id) else {
                        return;
                    };
                    if self.window_manager.active_modal_blocker(sw.handle_id).is_some() {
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
                            sw.window.request_redraw();
                        }
                        Ok(false) => {}
                        Err(err) => eprintln!("[nve-skia-shell] keyboard dispatch error: {err}"),
                    }
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::Ime(ime) => {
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
                            sw.window.request_redraw();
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
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    sw.session.queue_hovered_file(path);
                }
            }
            WindowEvent::DroppedFile(path) => {
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    sw.session.queue_dropped_file(path);
                }
            }
            WindowEvent::HoveredFileCancelled => {
                let mut reschedule = false;
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    match sw.session.handle_hovered_file_cancelled() {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule = exhausted;
                            sw.sync_cursor_state();
                            sw.window.request_redraw();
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
                    if occluded {
                        if let WindowPresenter::Hardware(ref mut hw) = sw.presenter {
                            hw.trim_gpu_memory(MemoryPressureLevel::Moderate);
                        }
                    } else {
                        sw.window.request_redraw();
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.process_pending_hot_patches();
                self.process_pending_remote_frames();
                self.process_app_wakes();
                self.reconcile_pending_scale(window_id);
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    let animating = sw.session.tick_animations_for_a11y(sw.a11y_bridge.is_active());
                    if sw.session.has_pending_a11y_dirty() {
                        sw.sync_a11y_state(false);
                    }
                    sw.present_pixels();
                    if animating {
                        sw.window.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }

    fn reconcile_pending_scale(&mut self, window_id: WindowId) {
        let updated = {
            let Some(sw) = self.windows.get_mut(&window_id) else {
                return;
            };
            if !sw.pending_scale_reconcile {
                return;
            }
            sw.pending_scale_reconcile = false;
            let cur = sw.window.inner_size();
            if cur.width == 0 || cur.height == 0 {
                return;
            }
            let raw_scale = sw.window.scale_factor() as f32;
            let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
                raw_scale
            } else {
                sw.session.viewport().scale_factor
            };
            if let Err(err) = sw.session.resize(cur.width, cur.height, scale) {
                eprintln!("[nve-skia-shell] scale reconcile error: {err}");
            }
            Self::resize_hardware_presenter(sw, cur.width, cur.height, scale, "scale reconcile");
            let surface_id = sw.surface_id;
            let token = sw.session.direct_surface_token();
            if let Some(snap) =
                self.host_services
                    .update_scale_factor_for_surface(surface_id, token, scale)
                && sw.session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap))
                && let Err(err) = sw.session.render_and_rasterize()
            {
                eprintln!("[nve-skia-shell] scale reconcile theme render error: {err}");
            }
            sw.sync_ime_state();
            sw.sync_a11y_state(true);
            (sw.handle_id, sw.session.viewport(), scale)
        };
        let (handle_id, vp, scale) = updated;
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
    }
}
