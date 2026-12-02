//! Linux pure-GIO SNI D-Bus tray + portable unsupported fallback for [`crate::NativeDesktopMenu`].

use nve_abi::NveDirectEventSink;
use nve_host_services::ServiceError;

use crate::{
    validate_context_menu_request, validate_menu_item_patch, validate_menu_items,
    validate_tray_icon_spec, validate_tray_id, ContextMenuRequest, DesktopMenuCapabilities,
    MenuItemPatch, MenuItemSpec, TrayIconSpec,
};

#[cfg(all(target_os = "linux", nve_linux_gio))]
mod gio_sni {
    use std::ffi::c_void;

    use nve_abi::{NveDirectEventSink, SurfaceToken};
    use nve_host_services::ServiceError;

    use crate::TrayIconSpec;

    use super::super::c_common::{
        clear_sink_box, emit_tray, new_sink_box, status_to_result, update_sink_box, SinkBox,
    };

    #[repr(C)]
    struct RawLinuxSniTraySpec {
        tray_id: u32,
        tooltip: *const u8,
        tooltip_len: usize,
        icon_width: u32,
        icon_height: u32,
        icon_rgba: *const u8,
        icon_rgba_len: usize,
    }

    unsafe extern "C" {
        fn nve_dm_linux_sni_rs_create(
            own_main_loop: u8,
            on_activated: Option<unsafe extern "C" fn(*mut c_void, u32, u8, f32, f32)>,
            ctx: *mut c_void,
        ) -> *mut c_void;
        fn nve_dm_linux_sni_rs_destroy(sni: *mut c_void);
        fn nve_dm_linux_sni_rs_watcher_present(sni: *const c_void) -> u8;
        fn nve_dm_linux_sni_rs_set_tray_icon(
            sni: *mut c_void,
            spec: *const RawLinuxSniTraySpec,
        ) -> i32;
        fn nve_dm_linux_sni_rs_remove_tray_icon(sni: *mut c_void, tray_id: u32) -> i32;
    }

    unsafe extern "C" fn on_sni_activated(
        ctx: *mut c_void,
        tray_id: u32,
        trigger: u8,
        x: f32,
        y: f32,
    ) {
        emit_tray(ctx, SurfaceToken::NULL, tray_id, trigger, x, y);
    }

    pub struct SniHandle {
        sni: *mut c_void,
        sink_box: Box<SinkBox>,
    }

    // SAFETY: `NveDmLinuxSni` marshals all GIO/GDBus work onto its private GMainLoop thread.
    unsafe impl Send for SniHandle {}
    // SAFETY: All `nve_dm_linux_sni_rs_*` entrypoints are thread-safe.
    unsafe impl Sync for SniHandle {}

    impl std::fmt::Debug for SniHandle {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("SniHandle").finish()
        }
    }

    impl Drop for SniHandle {
        fn drop(&mut self) {
            clear_sink_box(&self.sink_box);
            if !self.sni.is_null() {
                // SAFETY: `destroy` joins the GMainLoop thread before `sink_box` drops.
                unsafe { nve_dm_linux_sni_rs_destroy(self.sni) };
                self.sni = core::ptr::null_mut();
            }
        }
    }

    impl SniHandle {
        pub fn new(event_sink: NveDirectEventSink) -> Self {
            let sink_box = new_sink_box(event_sink);
            let ctx = (&*sink_box as *const SinkBox).cast::<c_void>().cast_mut();
            // SAFETY: `ctx` points to heap-allocated `sink_box` kept alive until after `destroy`.
            let sni = unsafe { nve_dm_linux_sni_rs_create(1, Some(on_sni_activated), ctx) };
            Self { sni, sink_box }
        }

        pub fn set_event_sink(&self, event_sink: NveDirectEventSink) {
            update_sink_box(&self.sink_box, event_sink);
        }

        pub fn watcher_present(&self) -> bool {
            // SAFETY: Lock-free atomic read on `self.sni`.
            unsafe { nve_dm_linux_sni_rs_watcher_present(self.sni) != 0 }
        }

        pub fn set_tray_icon(&self, spec: &TrayIconSpec) -> Result<(), ServiceError> {
            let raw = RawLinuxSniTraySpec {
                tray_id: spec.tray_id,
                tooltip: spec.tooltip.as_ptr(),
                tooltip_len: spec.tooltip.len(),
                icon_width: spec.icon_width,
                icon_height: spec.icon_height,
                icon_rgba: spec.icon_rgba.as_ptr(),
                icon_rgba_len: spec.icon_rgba.len(),
            };
            // SAFETY: `raw` borrows `spec` for the synchronous call.
            status_to_result(unsafe { nve_dm_linux_sni_rs_set_tray_icon(self.sni, &raw) })
        }

        pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
            // SAFETY: `self.sni` is live.
            status_to_result(unsafe { nve_dm_linux_sni_rs_remove_tray_icon(self.sni, tray_id) })
        }
    }
}

#[derive(Debug)]
pub struct PlatformDesktopMenu {
    #[cfg(all(target_os = "linux", nve_linux_gio))]
    sni: gio_sni::SniHandle,
}

impl PlatformDesktopMenu {
    pub fn new(event_sink: NveDirectEventSink) -> Self {
        #[cfg(all(target_os = "linux", nve_linux_gio))]
        {
            Self {
                sni: gio_sni::SniHandle::new(event_sink),
            }
        }
        #[cfg(not(all(target_os = "linux", nve_linux_gio)))]
        {
            let _ = event_sink;
            Self {}
        }
    }

    pub fn set_event_sink(&self, event_sink: NveDirectEventSink) {
        #[cfg(all(target_os = "linux", nve_linux_gio))]
        self.sni.set_event_sink(event_sink);
        #[cfg(not(all(target_os = "linux", nve_linux_gio)))]
        let _ = event_sink;
    }

    pub fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        #[cfg(all(target_os = "linux", nve_linux_gio))]
        let has_system_tray = self.sni.watcher_present();
        #[cfg(not(all(target_os = "linux", nve_linux_gio)))]
        let has_system_tray = false;
        Ok(DesktopMenuCapabilities {
            has_app_menu_bar: false,
            has_window_menu_bar: false,
            has_native_context_menu: false,
            has_system_tray,
        })
    }

    pub fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    pub fn set_window_menu(
        &self,
        _window_id: u64,
        items: Vec<MenuItemSpec>,
    ) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    pub fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
        validate_menu_item_patch(&patch).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    pub fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
        validate_context_menu_request(&req).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    pub fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        validate_tray_icon_spec(&spec).map_err(ServiceError::from)?;
        #[cfg(all(target_os = "linux", nve_linux_gio))]
        {
            self.sni.set_tray_icon(&spec)
        }
        #[cfg(not(all(target_os = "linux", nve_linux_gio)))]
        {
            Err(ServiceError::Unsupported)
        }
    }

    pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        validate_tray_id(tray_id).map_err(ServiceError::from)?;
        #[cfg(all(target_os = "linux", nve_linux_gio))]
        {
            self.sni.remove_tray_icon(tray_id)
        }
        #[cfg(not(all(target_os = "linux", nve_linux_gio)))]
        {
            Err(ServiceError::Unsupported)
        }
    }
}
