//! Per-window `winit::event::WindowEvent` routing for [`DesktopWindowHost`].

use std::time::Instant;

use nativeview_backend_skia::gpu::{GpuFramePresenter, MemoryPressureLevel};
use nativeview_engine::VsyncPacer;
use nativeview_abi::{InteractionEvent, TimestampUs};
use nativeview_interop::WindowRect;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};
use winit::window::WindowId;

use crate::host_bridge::{chrome_hit_to_scene_command, DesktopCloseAction};
use crate::multi_window::{SurfaceWindow, WindowPresenter};
use crate::physical_size::{apply_physical_size, scale_change_extent, Extent, ScaleReconcile};
use crate::pointer::pointer_btn_code;
use crate::pointer::trackpad::{pinch_scale, rotation_rad};
use crate::window::DesktopWindowHost;
use crate::DesktopApp;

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
                eprintln!("[nativeview-backend-skia-desktop] hardware swapchain {label} error: {err}");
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
            self.host_services.as_ref(),
            None,
            sw.surface_id,
            extent,
            scale,
        ) {
            eprintln!("[nativeview-backend-skia-desktop] {label} error: {err}");
        }
        sw.sync_display_corners();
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
            sw.a11y_adapter.process_window_event(&sw.window, &event);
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
                match self.host_services.request_os_close(surface_id) {
                    DesktopCloseAction::BlockedByModal(modal_child) => {
                        if let Some(modal_wid) = self.window_id_for_surface(modal_child)
                            && let Some(modal_win) = self.windows.get(&modal_wid)
                        {
                            modal_win.window.focus_window();
                        }
                    }
                    DesktopCloseAction::Hibernate => self.hibernate_window(window_id),
                    DesktopCloseAction::CloseRequested => {
                        let app_intercepted = self.drain_host_service_batches();
                        if app_intercepted || !self.host_services.is_close_pending(surface_id) {
                            return;
                        }
                        let allow = match self.close_veto_handler.as_mut() {
                            Some(cb) => cb(surface_id),
                            None => true,
                        };
                        self.host_services.respond_close_request(surface_id, allow);
                    }
                    DesktopCloseAction::Ignore => {}
                }
            }
            WindowEvent::Focused(true) => {
                if self.options.initial_color_scheme.is_none() {
                    let scheme = self
                        .windows
                        .get(&window_id)
                        .and_then(|w| w.window.theme())
                        .map(crate::winit_theme_to_color_scheme)
                        .unwrap_or_else(crate::detect_os_color_scheme);
                    self.apply_os_color_scheme(scheme);
                }
                if self.host_services.refresh_os_theme_on_focus() {
                    let _ = self.dispatch_per_window_theme();
                    self.host_services.request_frame_wake();
                }
                let Some(surface_id) = self.windows.get(&window_id).map(|w| w.surface_id) else {
                    return;
                };
                if let Err(modal_child) = self
                    .host_services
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
                let mut unfocused_sid = None;
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    unfocused_sid = Some(sw.surface_id);
                    if sw.transient_flyout && !sw.hibernated {
                        transient_dismiss_sid = Some(sw.surface_id);
                    }
                    sw.session.clear_latched_scroll_target();
                    match sw.session.handle_window_unfocus() {
                        Ok(true) => {
                            let _ = Self::pump_window_async(sw, false);
                            sw.sync_cursor_state();
                            if sw.session.has_pending_a11y_dirty() {
                                sw.sync_a11y_state(false);
                            }
                            sw.request_redraw();
                        }
                        Ok(false) => sw.sync_cursor_state(),
                        Err(err) => eprintln!("[nativeview-backend-skia-desktop] window unfocus error: {err}"),
                    }
                }
                if let Some(sid) = unfocused_sid {
                    let _ = self.host_services.on_os_surface_focused(sid, false);
                }
                if let Some(sid) = transient_dismiss_sid
                    && let Some(cmd) = self
                        .host_services
                        .handle_transient_dismiss(sid, false, None)
                {
                    self.apply_scene_command(event_loop, cmd);
                }
                if self.primary_window_id == Some(window_id) {
                    self.save_frame0_if_configured();
                }
            }
            WindowEvent::Moved(pos) => {
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    sw.vsync_pacer.sync_display(&sw.window);
                    let scale = sw.window.scale_factor().max(0.001) as f32;
                    let surface_id = sw.surface_id;
                    let cur = self
                        .host_services
                        .window_bounds(surface_id)
                        .unwrap_or(WindowRect::new(0.0, 0.0, 0.0, 0.0));
                    self.host_services.on_os_surface_bounds_changed(
                        surface_id,
                        WindowRect::new(pos.x as f32 / scale, pos.y as f32 / scale, cur.width, cur.height),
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
                sw.vsync_pacer.sync_display(&sw.window);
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
                sw.vsync_pacer.sync_display(&sw.window);
                let size = sw.window.inner_size();
                let extent = scale_change_extent((size.width, size.height), sw.session.physical_size());
                sw.scale_reconcile = match extent {
                    Extent::Physical(..) => ScaleReconcile::Idle,
                    Extent::KeepLogical => ScaleReconcile::armed(),
                };
                self.apply_window_extent(window_id, extent, scale_factor as f32, "scale factor");
            }
            WindowEvent::ThemeChanged(theme) => {
                if self.options.initial_color_scheme.is_none() {
                    self.apply_os_color_scheme(crate::winit_theme_to_color_scheme(theme));
                }
                let _ = self.host_services.update_global_theme_from_winit(theme);
                let _ = self.dispatch_per_window_theme();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let ts = TimestampUs(crate::session::now_us());
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                let scale = sw.session.viewport().scale_factor.max(0.001);
                let mods = sw.modifiers;
                sw.pending_input.queue_cursor_move_at(
                    position.x as f32 / scale,
                    position.y as f32 / scale,
                    mods,
                    ts,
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
                let ts = TimestampUs(crate::session::now_us());
                self.flush_pending_input(window_id, true);
                let mut reschedule = false;
                let mut chrome_cmd = None;
                {
                    let Some(sw) = self.windows.get_mut(&window_id) else {
                        return;
                    };
                    if self
                        .host_services
                        .active_modal_blocker(sw.surface_id)
                        .is_some()
                    {
                        return;
                    }
                    let (x, y) = sw.session.cursor_logical();
                    let btn = pointer_btn_code(button);
                    if btn == 0 {
                        let hit = self.host_services.classify_chrome_hit(sw.surface_id, x, y);
                        chrome_cmd = chrome_hit_to_scene_command(sw.surface_id, hit);
                    }
                    if chrome_cmd.is_none() {
                        let mods = sw.modifiers;
                        match sw.session.handle_pointer_down_logical_at(x, y, btn, mods, ts) {
                            Ok(true) => {
                                let (_, exhausted) = Self::pump_window_async(sw, false);
                                reschedule = exhausted;
                                sw.sync_ime_state();
                                sw.sync_cursor_state();
                                sw.sync_a11y_state(false);
                                sw.request_redraw();
                            }
                            Ok(false) => sw.sync_cursor_state(),
                            Err(err) => eprintln!("[nativeview-backend-skia-desktop] pointer down error: {err}"),
                        }
                    }
                }
                if let Some(cmd) = chrome_cmd {
                    self.apply_scene_command(event_loop, cmd);
                    return;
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
                let ts = TimestampUs(crate::session::now_us());
                self.flush_pending_input(window_id, true);
                let mut reschedule = false;
                {
                    let Some(sw) = self.windows.get_mut(&window_id) else {
                        return;
                    };
                    let (x, y) = sw.session.cursor_logical();
                    let mods = sw.modifiers;
                    match sw.session.handle_pointer_up_logical_ex_at(
                        x,
                        y,
                        pointer_btn_code(button),
                        mods,
                        ts,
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
                        Err(err) => eprintln!("[nativeview-backend-skia-desktop] pointer up error: {err}"),
                    }
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::Touch(touch) => {
                let ts = nativeview_abi::TimestampUs(crate::session::now_us());
                self.flush_pending_input(window_id, true);
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                let scale = sw.session.viewport().scale_factor.max(0.001);
                let phase = match touch.phase {
                    winit::event::TouchPhase::Started => crate::pointer::TouchPhase::Started,
                    winit::event::TouchPhase::Moved => crate::pointer::TouchPhase::Moved,
                    winit::event::TouchPhase::Ended => crate::pointer::TouchPhase::Ended,
                    winit::event::TouchPhase::Cancelled => crate::pointer::TouchPhase::Cancelled,
                };
                let pressure = touch.force.map(|f| f.normalized() as f32);
                let (x, y) = (touch.location.x as f32 / scale, touch.location.y as f32 / scale);
                match sw.session.handle_touch_logical_at(phase, touch.id, x, y, pressure, ts) {
                    Ok(true) => {
                        sw.sync_cursor_state();
                        sw.sync_a11y_state(false);
                        sw.request_redraw();
                    }
                    Ok(false) => {}
                    Err(err) => eprintln!("[nativeview-backend-skia-desktop] touch error: {err}"),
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
            WindowEvent::PinchGesture { delta, phase, .. } => {
                self.handle_trackpad_gesture(window_id, InteractionEvent::Magnify, pinch_scale(delta), phase);
            }
            WindowEvent::RotationGesture { delta, phase, .. } => {
                self.handle_trackpad_gesture(window_id, InteractionEvent::Rotate, rotation_rad(delta), phase);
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
                        Err(err) => eprintln!("[nativeview-backend-skia-desktop] keyboard dispatch error: {err}"),
                    }
                }
                if let Some(sid) = dismiss_escape_sid
                    && let Some(cmd) = self
                        .host_services
                        .handle_transient_dismiss(sid, true, None)
                {
                    self.apply_scene_command(event_loop, cmd);
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let Some(sw) = self.windows.get_mut(&window_id) else {
                    return;
                };
                match sw.session.handle_keyboard_release(&event.logical_key, event.physical_key, sw.modifiers) {
                    Ok(true) => sw.request_redraw(),
                    Ok(false) => {}
                    Err(err) => eprintln!("[nativeview-backend-skia-desktop] key up dispatch error: {err}"),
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
                        Err(err) => eprintln!("[nativeview-backend-skia-desktop] IME dispatch error: {err}"),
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
                        Err(err) => eprintln!("[nativeview-backend-skia-desktop] hovered file cancel error: {err}"),
                    }
                }
                if reschedule {
                    self.host_services.request_frame_wake();
                }
            }
            WindowEvent::Occluded(occluded) => {
                let mut flush_ack = false;
                if let Some(sw) = self.windows.get_mut(&window_id) {
                    sw.occluded = occluded;
                    if occluded && let WindowPresenter::Hardware(ref mut hw) = sw.presenter {
                        hw.trim_gpu_memory(MemoryPressureLevel::Moderate);
                    }
                    let outcome = crate::vsync::on_occluded_change(
                        occluded,
                        sw.can_present(),
                        &mut sw.redraw_pending,
                        &mut sw.deferred_redraw,
                    );
                    if outcome.ack_pending_frame {
                        sw.session.app_mut().ack_presented_frame();
                        flush_ack = true;
                    }
                    if outcome.request_redraw {
                        sw.window.request_redraw();
                    }
                    sw.sync_vsync_pacer();
                }
                if flush_ack {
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
                    let frame_now = Instant::now();
                    let demand = sw.session.tick_animations_demand_for_a11y(sw.a11y_adapter.is_active());
                    if sw.session.has_pending_a11y_dirty() {
                        sw.sync_a11y_state(false);
                    }
                    sw.last_frame_time = Some(frame_now);
                    let did_present = sw.present_pixels();
                    let can_present = did_present || sw.can_present();
                    if !did_present && !sw.hibernated && !can_present {
                        sw.mark_deferred_redraw();
                    }
                    ack_ready = crate::vsync::redraw_ack_ready(
                        did_present,
                        can_present,
                        matches!(sw.presenter, WindowPresenter::Vacant),
                    );
                    if ack_ready {
                        sw.session.app_mut().ack_presented_frame();
                    }
                    if did_present {
                        let actual_ns = frame_now.elapsed().as_nanos().min(u64::MAX as u128) as u64;
                        let target_us = sw.vsync_pacer.nominal_interval_us().unwrap_or(16_666);
                        sw.vsync_pacer.report_actual_work_duration_ns(actual_ns, u64::from(target_us) * 1_000);
                    }
                    sw.set_tick_demand(demand, frame_now);
                    sw.sync_vsync_pacer();
                }
                if ack_ready {
                    self.complete_reload_ack_for_window(window_id);
                }
            }
            _ => {}
        }
    }

    fn apply_os_color_scheme(&mut self, scheme: nativeview_abi::ColorScheme) {
        for sw in self.windows.values_mut() {
            if sw.session.app_mut().set_color_scheme(scheme) {
                if let Err(err) = sw.session.render_and_rasterize() {
                    eprintln!("[nativeview-backend-skia-desktop] theme-change render error: {err}");
                }
                sw.sync_ime_state();
                sw.sync_a11y_state(false);
                sw.request_redraw();
            }
        }
        if let Some(primary) = self.primary_session.as_mut()
            && primary.app_mut().set_color_scheme(scheme)
        {
            let _ = primary.render_and_rasterize();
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
