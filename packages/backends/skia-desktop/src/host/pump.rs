//! Async frame, hot-patch, and host-service batch pumping helpers for [`DesktopWindowHost`].

use std::time::Instant;

use nativeview_engine::{HotPatchMsg, NvAppModule};
use winit::window::WindowId;

use crate::hot_reload_client::{resolve_dylib_path, HotReloadClient};
use crate::multi_window::{SurfaceWindow, WindowPresenter};
use crate::session::DesktopSession;
use crate::window::DesktopWindowHost;
use crate::DesktopApp;

impl<A: DesktopApp> DesktopWindowHost<A> {
    /// Composes and dispatches a per-window `ThemeChanged` snapshot for every open window using
    /// shared global OS theme state paired with each window's own `scale_factor_x100` and
    /// `SurfaceToken` so multi-monitor windows never clobber sibling scales.
    pub(crate) fn dispatch_per_window_theme(&mut self) -> bool {
        if self.windows.is_empty() {
            self.host_services.publish_global_theme_direct();
            if let Some(global) = self.host_services.current_global_theme_event()
                && let Some(primary) = self.primary_session.as_mut()
                && primary.dispatch_host_event(&global)
            {
                let _ = primary.render_and_rasterize();
                return true;
            }
            return false;
        }
        let mut any_handled = false;
        for sw in self.windows.values_mut() {
            let scale = sw.session.viewport().scale_factor;
            if let Some(ev) = self.host_services.publish_theme_for_surface(
                sw.surface_id,
                sw.session.direct_surface_token(),
                scale,
            ) && sw.session.dispatch_host_event(&ev)
            {
                any_handled = true;
                if let Err(err) = sw.session.render_and_rasterize() {
                    eprintln!("[nativeview-backend-skia-desktop] per-window theme render error: {err}");
                }
                sw.sync_ime_state();
                sw.sync_a11y_state(false);
                sw.request_redraw();
            }
        }
        if !self.headless_surfaces.is_empty()
            && let Some(global) = self.host_services.current_global_theme_event()
        {
            for session in self.headless_surfaces.values_mut() {
                if session.dispatch_host_event(&global) {
                    any_handled = true;
                    let _ = session.ingest_frame();
                }
            }
        }
        any_handled
    }

    pub(crate) fn pump_headless_session(
        session: &mut DesktopSession<A>,
        force_initial_render: bool,
    ) -> bool {
        const MAX_PUMPS: usize = 8;
        let mut force = force_initial_render;
        for _ in 0..MAX_PUMPS {
            let polled = session.app_mut().poll_async_work();
            if !polled && !force {
                return false;
            }
            force = false;
            let _ = session.ingest_frame();
        }
        true
    }

    fn emit_reload_ack(hr: Option<&HotReloadClient>, generation: u64, ok: bool, applied: bool, applied_ms: u64, detail: String) {
        if let Some(hr) = hr {
            let _ = hr.send_ack(&HotPatchMsg::ReloadAck { generation, ok, applied, applied_ms, detail });
        }
    }

    fn queue_or_flush_reload_ack(&mut self, generation: u64, applied: bool, started: Instant) {
        let visible: Vec<WindowId> = self.windows.iter()
            .filter(|(_, sw)| !sw.hibernated && !sw.occluded && !matches!(sw.presenter, WindowPresenter::Vacant))
            .map(|(&wid, _)| wid)
            .collect();
        let hr = self.hot_reload.as_ref();
        self.pending_reload_acks.queue_or_emit(generation, applied, started, visible, |g, a, ms| {
            Self::emit_reload_ack(hr, g, true, a, ms, String::new());
        });
    }

    pub(crate) fn complete_reload_ack_for_window(&mut self, window_id: WindowId) {
        let hr = self.hot_reload.as_ref();
        self.pending_reload_acks.complete_window(window_id, |g, a, ms| {
            Self::emit_reload_ack(hr, g, true, a, ms, String::new());
        });
    }

    pub(crate) fn flush_all_pending_reload_acks(&mut self) {
        for sw in self.windows.values_mut() {
            sw.session.app_mut().ack_presented_frame();
        }
        let hr = self.hot_reload.as_ref();
        self.pending_reload_acks.flush_all(|g, a, ms| {
            Self::emit_reload_ack(hr, g, true, a, ms, String::new());
        });
    }

    pub(crate) fn hibernate_window(&mut self, window_id: WindowId) {
        if let Some(sw) = self.windows.get_mut(&window_id) {
            sw.hibernate();
            sw.session.app_mut().ack_presented_frame();
        }
        self.complete_reload_ack_for_window(window_id);
    }

    pub(crate) fn process_pending_hot_patches(&mut self) {
        if self.primary_session.is_some() {
            return;
        }
        let msgs = self
            .hot_reload
            .as_ref()
            .map(HotReloadClient::try_drain)
            .unwrap_or_default();
        if msgs.is_empty() {
            return;
        }
        for msg in &msgs {
            if let HotPatchMsg::DebugRequest { req_id, payload } = msg {
                #[cfg(feature = "devtools")]
                let resp_payload = if let Some(sw) = self.windows.values_mut().next() {
                    let (bytes, redraw) = sw.session.handle_devtools_request(payload);
                    if redraw && !sw.hibernated {
                        sw.request_redraw();
                    }
                    bytes
                } else if let Some(session) = self.headless_surfaces.values_mut().next() {
                    session.handle_devtools_request(payload).0
                } else {
                    nativeview_engine::devtools::DevToolsResponse::Error {
                        code: 404,
                        message: "no active surface".into(),
                    }
                    .to_bytes()
                    .unwrap_or_default()
                };
                #[cfg(not(feature = "devtools"))]
                let resp_payload: Vec<u8> = {
                    let _ = payload;
                    Vec::new()
                };
                if let Some(hr) = self.hot_reload.as_ref() {
                    let _ = hr.send_ack(&HotPatchMsg::DebugResponse {
                        req_id: *req_id,
                        payload: resp_payload,
                    });
                }
                continue;
            }
            let t0 = Instant::now();
            if let HotPatchMsg::DylibReload {
                generation,
                dylib_path,
                build_ms,
            } = msg
                && let Some(shared) = self.shared_module.clone()
            {
                let resolved = resolve_dylib_path(dylib_path);
                let next_gen = shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .generation()
                    .saturating_add(1);
                match NvAppModule::load_generation(&resolved, "nv-hotswap", next_gen) {
                    Ok(new_mod) => {
                        let mut first_err: Option<String> = None;
                        for session in self.headless_surfaces.values_mut() {
                            if let Err(err) = session.handle_shared_module_reload(
                                &new_mod,
                                *generation,
                                *build_ms,
                                false,
                            ) {
                                eprintln!("[nativeview-backend-skia-desktop] headless reload error: {err}");
                                if first_err.is_none() {
                                    first_err = Some(err.to_string());
                                }
                            }
                        }
                        for sw in self.windows.values_mut() {
                            if let Err(err) = sw.session.handle_shared_module_reload(
                                &new_mod,
                                *generation,
                                *build_ms,
                                !sw.hibernated,
                            ) {
                                eprintln!("[nativeview-backend-skia-desktop] {err}");
                                if first_err.is_none() {
                                    first_err = Some(err.to_string());
                                }
                            }
                            if !sw.hibernated {
                                sw.sync_title();
                                sw.sync_ime_state();
                                sw.sync_a11y_state(false);
                                sw.request_redraw();
                            }
                        }
                        if let Some(detail) = first_err {
                            Self::emit_reload_ack(self.hot_reload.as_ref(), *generation, false, false, t0.elapsed().as_millis() as u64, detail);
                        } else {
                            *shared.lock().unwrap_or_else(|e| e.into_inner()) = new_mod;
                            self.queue_or_flush_reload_ack(*generation, true, t0);
                        }
                        continue;
                    }
                    Err(err) => {
                        eprintln!("[nativeview-backend-skia-desktop] shared module load failed: {err}");
                        Self::emit_reload_ack(self.hot_reload.as_ref(), *generation, false, false, t0.elapsed().as_millis() as u64, err.to_string());
                        continue;
                    }
                }
            }
            let ack_gen = match msg {
                HotPatchMsg::TemplatePatch { generation, .. } | HotPatchMsg::DylibReload { generation, .. } => Some(*generation),
                _ => None,
            };
            let encoded = matches!(msg, HotPatchMsg::TemplatePatch { .. })
                .then(|| msg.to_bytes().ok())
                .flatten();
            let mut first_err: Option<String> = None;
            let mut any_updated = false;
            for session in self.headless_surfaces.values_mut() {
                match session.handle_hot_patch_ref(msg, encoded.as_deref()) {
                    Ok(u) => any_updated |= u,
                    Err(err) if first_err.is_none() => first_err = Some(err.to_string()),
                    Err(_) => {}
                }
            }
            let force_redraw = matches!(msg, HotPatchMsg::TemplatePatch { .. } | HotPatchMsg::DevStatus { .. });
            for sw in self.windows.values_mut() {
                let updated = match sw.session.handle_hot_patch_ref(msg, encoded.as_deref()) {
                    Ok(updated) => updated,
                    Err(err) => {
                        eprintln!("[nativeview-backend-skia-desktop] {err}");
                        if first_err.is_none() { first_err = Some(err.to_string()); }
                        true
                    }
                };
                any_updated |= updated;
                sw.sync_title();
                sw.sync_ime_state();
                sw.sync_a11y_state(false);
                if updated || force_redraw { sw.request_redraw(); }
            }
            if let Some(generation) = ack_gen {
                if let Some(detail) = first_err {
                    Self::emit_reload_ack(self.hot_reload.as_ref(), generation, false, false, t0.elapsed().as_millis() as u64, detail);
                } else {
                    self.queue_or_flush_reload_ack(generation, any_updated, t0);
                }
            }
        }
    }

    /// Drains unscoped `Push`/`Channel` broadcasts once and fans them out to every open window,
    /// then drains owner-scoped `Response` records per window using one reusable builder.
    pub fn drain_host_service_batches(&mut self) -> bool {
        let mut any_handled = false;
        self.host_batch_builder.clear();
        if self
            .host_services
            .drain_broadcasts_into(&mut self.host_batch_builder)
            > 0
        {
            let bytes = self.host_batch_builder.as_bytes();
            for sw in self.windows.values_mut() {
                if sw.session.dispatch_host_batch(bytes) {
                    any_handled = true;
                    Self::refresh_window_after_host_batch(sw);
                }
            }
            for session in self.headless_surfaces.values_mut() {
                if session.dispatch_host_batch(bytes) {
                    any_handled = true;
                    let _ = session.ingest_frame();
                }
            }
            if let Some(primary) = self.primary_session.as_mut()
                && primary.dispatch_host_batch(bytes)
            {
                any_handled = true;
                let _ = primary.render_and_rasterize();
            }
        }
        for session in self.headless_surfaces.values_mut() {
            let mut dirty = session.drain_direct_host_events();
            let owner_tag = session.host_owner_tag();
            self.host_batch_builder.clear();
            if self
                .host_services
                .drain_batch_for_owner_into(owner_tag, &mut self.host_batch_builder)
                > 0
                && session.dispatch_host_batch(self.host_batch_builder.as_bytes())
            {
                dirty = true;
            }
            if dirty {
                any_handled = true;
                let _ = session.ingest_frame();
            }
        }
        for sw in self.windows.values_mut() {
            let mut window_dirty = sw.session.drain_direct_host_events();
            let owner_tag = sw.session.host_owner_tag();
            self.host_batch_builder.clear();
            if self
                .host_services
                .drain_batch_for_owner_into(owner_tag, &mut self.host_batch_builder)
                > 0
                && sw
                    .session
                    .dispatch_host_batch(self.host_batch_builder.as_bytes())
            {
                window_dirty = true;
            }
            if window_dirty {
                any_handled = true;
                Self::refresh_window_after_host_batch(sw);
            }
        }
        if let Some(primary) = self.primary_session.as_mut() {
            let mut primary_dirty = primary.drain_direct_host_events();
            let owner_tag = primary.host_owner_tag();
            self.host_batch_builder.clear();
            if self
                .host_services
                .drain_batch_for_owner_into(owner_tag, &mut self.host_batch_builder)
                > 0
                && primary.dispatch_host_batch(self.host_batch_builder.as_bytes())
            {
                primary_dirty = true;
            }
            if primary_dirty {
                any_handled = true;
                let _ = primary.render_and_rasterize();
            }
        }
        any_handled
    }

    fn refresh_window_after_host_batch(sw: &mut SurfaceWindow<A>) {
        if sw.hibernated {
            let _ = sw.session.ingest_frame();
            return;
        }
        if let Err(err) = sw.session.render_and_rasterize() {
            eprintln!("[nativeview-backend-skia-desktop] host batch render error: {err}");
        }
        sw.sync_title();
        sw.sync_ime_state();
        sw.sync_a11y_state(false);
        sw.request_redraw();
    }

    /// Drains and applies queued remote frames for all open windows and headless surfaces.
    pub fn process_pending_remote_frames(&mut self) {
        let _ = self.drain_host_service_batches();
        if self.windows.is_empty() && self.headless_surfaces.is_empty() {
            return;
        }
        let mut reschedule = false;
        for session in self.headless_surfaces.values_mut() {
            let has_remote = session.app().has_pending_remote_frame();
            reschedule |= Self::pump_headless_session(session, has_remote);
            session.app_mut().ack_presented_frame();
        }
        for sw in self.windows.values_mut() {
            let has_remote = sw.session.app().has_pending_remote_frame();
            if sw.hibernated {
                reschedule |= Self::pump_headless_session(&mut sw.session, has_remote);
                sw.session.app_mut().ack_presented_frame();
                continue;
            }
            let mut banner_changed = false;
            if let Some(banner) = sw.session.app().remote_status_banner()
                && sw.session.status_banner() != Some(banner.as_str())
            {
                sw.session.set_status_banner(Some(banner));
                banner_changed = true;
            }
            let (rendered, exhausted) = Self::pump_window_async(sw, has_remote);
            reschedule |= exhausted;
            if rendered {
                sw.sync_title();
                sw.sync_ime_state();
                sw.sync_a11y_state(false);
                if sw.occluded || matches!(sw.presenter, WindowPresenter::Vacant) {
                    sw.session.app_mut().ack_presented_frame();
                } else {
                    sw.request_redraw();
                }
            } else if banner_changed {
                sw.sync_title();
                sw.request_redraw();
            }
        }
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }

    pub(crate) fn process_app_wakes(&mut self) {
        let _ = self.drain_host_service_batches();
        if self.windows.is_empty() && self.headless_surfaces.is_empty() {
            return;
        }
        let host_woke = self.host_services.take_pending_app_wake();
        let mut reschedule = false;
        for session in self.headless_surfaces.values_mut() {
            reschedule |= Self::pump_headless_session(session, host_woke);
        }
        for sw in self.windows.values_mut() {
            if sw.hibernated {
                reschedule |= Self::pump_headless_session(&mut sw.session, host_woke);
                continue;
            }
            let (rendered, exhausted) = Self::pump_window_async(sw, host_woke);
            reschedule |= exhausted;
            let tick_woken = sw.session.take_tick_wake_pending();
            if rendered {
                sw.sync_title();
                sw.sync_ime_state();
                sw.sync_a11y_state(false);
                sw.request_redraw();
            } else if tick_woken {
                let demand = sw.session.next_tick_demand();
                sw.set_tick_demand(demand, Instant::now());
                if demand == nativeview_engine::TickDemand::NextFrame {
                    sw.request_redraw();
                }
            }
        }
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }
}
