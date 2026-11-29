//! Async frame, hot-patch, and host-service batch pumping helpers for [`DesktopWindowHost`].

use super::hot_reload_client::HotReloadClient;
use super::multi_window::SurfaceWindow;
use super::window_host::DesktopWindowHost;
use super::DesktopApp;

impl<A: DesktopApp> DesktopWindowHost<A> {
    pub(crate) fn process_pending_hot_patches(&mut self) {
        let msgs = self
            .hot_reload
            .as_ref()
            .map(HotReloadClient::try_drain)
            .unwrap_or_default();
        if msgs.is_empty() {
            return;
        }
        for sw in self.windows.values_mut() {
            let mut needs_redraw = false;
            for msg in &msgs {
                match sw.session.handle_hot_patch(msg.clone()) {
                    Ok(updated) => needs_redraw |= updated,
                    Err(err) => {
                        eprintln!("[nve-skia-shell] {err}");
                        needs_redraw = true;
                    }
                }
            }
            sw.sync_title();
            sw.sync_ime_state();
            sw.sync_a11y_state(false);
            if needs_redraw {
                sw.window.request_redraw();
            }
        }
    }

    /// Drains unscoped `Push`/`Channel` broadcasts once and fans them out to every open window,
    /// then drains owner-scoped `Response` records per window using one reusable builder.
    pub(crate) fn drain_host_service_batches(&mut self) -> bool {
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
            if let Some(primary) = self.primary_session.as_mut()
                && primary.dispatch_host_batch(bytes)
            {
                any_handled = true;
                let _ = primary.render_and_rasterize();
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
        if let Err(err) = sw.session.render_and_rasterize() {
            eprintln!("[nve-skia-shell] host batch render error: {err}");
        }
        sw.sync_title();
        sw.sync_ime_state();
        sw.sync_a11y_state(false);
        sw.window.request_redraw();
    }

    pub(crate) fn process_pending_remote_frames(&mut self) {
        let _ = self.drain_host_service_batches();
        if self.windows.is_empty() {
            return;
        }
        let mut reschedule = false;
        for sw in self.windows.values_mut() {
            let has_remote = sw.session.app().has_pending_remote_frame();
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
                sw.window.request_redraw();
            } else if banner_changed {
                sw.session.rasterize_current();
                sw.sync_title();
                sw.window.request_redraw();
            }
        }
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }

    pub(crate) fn process_app_wakes(&mut self) {
        let _ = self.drain_host_service_batches();
        if self.windows.is_empty() {
            return;
        }
        let host_woke = self.host_services.take_pending_app_wake();
        let mut reschedule = false;
        for sw in self.windows.values_mut() {
            let (rendered, exhausted) = Self::pump_window_async(sw, host_woke);
            reschedule |= exhausted;
            if rendered {
                sw.sync_title();
                sw.sync_ime_state();
                sw.sync_a11y_state(false);
                sw.window.request_redraw();
            }
        }
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }
}
