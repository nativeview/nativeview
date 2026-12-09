//! Linux pure-GIO SNI D-Bus tray + portable unsupported fallback for [`crate::NativeDesktopMenu`].

use nativeview_abi::{NvDirectEventSink, SurfaceToken};
use nativeview_host_services::ServiceError;

use crate::{
    validate_context_menu_request, validate_menu_item_patch, validate_menu_items,
    validate_tray_icon_patch, validate_tray_icon_spec, validate_tray_id, ContextMenuRequest,
    DesktopMenuCapabilities, MenuItemPatch, MenuItemSpec, TrayAnchorRect, TrayIconPatch,
    TrayIconSpec,
};

#[cfg(all(target_os = "linux", nv_linux_gio))]
mod gio_sni {
    use std::ffi::c_void;

    use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};
    use nativeview_host_services::ServiceError;

    use crate::{MenuItemPatch, TrayAnchorRect, TrayIconPatch, TrayIconSpec};

    use super::super::c_common::{
        anchor_into_public, clear_sink_box, emit_availability, emit_menu, emit_tray, new_sink_box,
        pack_frames, pack_items, pack_patch, pack_tray_patch, status_to_result, update_sink_box,
        RawItem, RawPatch, RawTrayAnchorRect, RawTrayFrame, RawTrayPatch, SinkBox,
    };

    #[repr(C)]
    struct RawLinuxSniTraySpec {
        tray_id: u32,
        title: *const u8,
        title_len: usize,
        tooltip: *const u8,
        tooltip_len: usize,
        accessible_label: *const u8,
        accessible_label_len: usize,
        frames: *const RawTrayFrame,
        frame_count: usize,
        is_template: u8,
        visible: u8,
        menu_on_left_click: u8,
        menu_items: *const RawItem,
        menu_item_count: usize,
    }

    #[repr(C)]
    struct RawLinuxSniCallbacks {
        ctx: *mut c_void,
        on_activated: Option<unsafe extern "C" fn(*mut c_void, u32, u8, *const RawTrayAnchorRect)>,
        on_menu_action: Option<unsafe extern "C" fn(*mut c_void, u8, u32, u32)>,
        on_availability_changed: Option<unsafe extern "C" fn(*mut c_void, u8)>,
    }

    unsafe extern "C" {
        fn nv_dm_linux_sni_rs_create(
            own_main_loop: u8,
            callbacks: RawLinuxSniCallbacks,
        ) -> *mut c_void;
        fn nv_dm_linux_sni_rs_set_callbacks(sni: *mut c_void, callbacks: RawLinuxSniCallbacks);
        fn nv_dm_linux_sni_rs_destroy(sni: *mut c_void);
        fn nv_dm_linux_sni_rs_watcher_present(sni: *const c_void) -> u8;
        fn nv_dm_linux_sni_rs_set_tray_icon(
            sni: *mut c_void,
            spec: *const RawLinuxSniTraySpec,
        ) -> i32;
        fn nv_dm_linux_sni_rs_update_tray_icon(
            sni: *mut c_void,
            patch: *const RawTrayPatch,
        ) -> i32;
        fn nv_dm_linux_sni_rs_update_menu_item(sni: *mut c_void, patch: *const RawPatch) -> i32;
        fn nv_dm_linux_sni_rs_remove_tray_icon(sni: *mut c_void, tray_id: u32) -> i32;
        fn nv_dm_linux_sni_rs_get_tray_anchor_rect(
            sni: *const c_void,
            tray_id: u32,
            out_rect: *mut RawTrayAnchorRect,
        ) -> i32;
    }

    unsafe extern "C" fn on_sni_activated(
        ctx: *mut c_void,
        tray_id: u32,
        trigger: u8,
        anchor: *const RawTrayAnchorRect,
    ) {
        emit_tray(ctx, SurfaceToken::NULL, tray_id, trigger, anchor);
    }

    unsafe extern "C" fn on_sni_menu_action(
        ctx: *mut c_void,
        source: u8,
        surface_id: u32,
        item_id: u32,
    ) {
        emit_menu(ctx, SurfaceToken::NULL, source, surface_id, item_id);
    }

    unsafe extern "C" fn on_sni_availability_changed(ctx: *mut c_void, available: u8) {
        emit_availability(ctx, available);
    }

    fn make_callbacks(ctx: *mut c_void) -> RawLinuxSniCallbacks {
        RawLinuxSniCallbacks {
            ctx,
            on_activated: Some(on_sni_activated),
            on_menu_action: Some(on_sni_menu_action),
            on_availability_changed: Some(on_sni_availability_changed),
        }
    }

    pub struct SniHandle {
        sni: *mut c_void,
        sink_box: Box<SinkBox>,
    }

    // SAFETY: `NvDmLinuxSni` marshals all GIO/GDBus work onto its private GMainLoop thread.
    unsafe impl Send for SniHandle {}
    // SAFETY: All `nv_dm_linux_sni_rs_*` entrypoints are thread-safe.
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
                unsafe { nv_dm_linux_sni_rs_destroy(self.sni) };
                self.sni = core::ptr::null_mut();
            }
        }
    }

    impl SniHandle {
        pub fn new(event_sink: NvDirectEventSink) -> Self {
            let sink_box = new_sink_box(event_sink);
            let ctx = (&*sink_box as *const SinkBox).cast::<c_void>().cast_mut();
            // SAFETY: `ctx` points to heap-allocated `sink_box` kept alive until after `destroy`.
            let sni = unsafe { nv_dm_linux_sni_rs_create(1, make_callbacks(ctx)) };
            Self { sni, sink_box }
        }

        pub fn set_event_sink(&self, event_sink: NvDirectEventSink) {
            update_sink_box(&self.sink_box, event_sink);
            if event_sink.emit_fn.is_some() && !self.sni.is_null() {
                let ctx = (&*self.sink_box as *const SinkBox)
                    .cast::<c_void>()
                    .cast_mut();
                // SAFETY: Re-applies callbacks so current watcher availability is retained-emitted.
                unsafe { nv_dm_linux_sni_rs_set_callbacks(self.sni, make_callbacks(ctx)) };
            }
        }

        pub fn watcher_present(&self) -> bool {
            // SAFETY: Lock-free atomic read on `self.sni`.
            unsafe { nv_dm_linux_sni_rs_watcher_present(self.sni) != 0 }
        }

        pub fn set_tray_icon(&self, spec: &TrayIconSpec) -> Result<(), ServiceError> {
            let packed_frames = pack_frames(&spec.icon_frames);
            let packed_items = pack_items(&spec.menu_items);
            let raw = RawLinuxSniTraySpec {
                tray_id: spec.tray_id,
                title: spec.title.as_ptr(),
                title_len: spec.title.len(),
                tooltip: spec.tooltip.as_ptr(),
                tooltip_len: spec.tooltip.len(),
                accessible_label: spec.accessible_label.as_ptr(),
                accessible_label_len: spec.accessible_label.len(),
                frames: packed_frames.as_ptr(),
                frame_count: packed_frames.len(),
                is_template: u8::from(spec.is_template),
                visible: u8::from(spec.visible),
                menu_on_left_click: u8::from(spec.menu_on_left_click),
                menu_items: packed_items.as_ptr(),
                menu_item_count: packed_items.len(),
            };
            // SAFETY: `raw` borrows `spec`, `packed_frames`, and `packed_items` for the call.
            status_to_result(unsafe { nv_dm_linux_sni_rs_set_tray_icon(self.sni, &raw) })
        }

        pub fn update_tray_icon(&self, patch: &TrayIconPatch) -> Result<(), ServiceError> {
            let raw = pack_tray_patch(patch);
            // SAFETY: `raw` borrows `patch` for the synchronous call.
            status_to_result(unsafe { nv_dm_linux_sni_rs_update_tray_icon(self.sni, &raw) })
        }

        pub fn update_menu_item(&self, patch: &MenuItemPatch) -> Result<(), ServiceError> {
            let raw = pack_patch(patch);
            // SAFETY: `raw` borrows `patch` for the synchronous call.
            status_to_result(unsafe { nv_dm_linux_sni_rs_update_menu_item(self.sni, &raw) })
        }

        pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
            // SAFETY: `self.sni` is live.
            status_to_result(unsafe { nv_dm_linux_sni_rs_remove_tray_icon(self.sni, tray_id) })
        }

        pub fn get_tray_anchor_rect(
            &self,
            tray_id: u32,
        ) -> Result<Option<TrayAnchorRect>, ServiceError> {
            let mut raw = RawTrayAnchorRect::default();
            // SAFETY: `self.sni` is live and `raw` is stack-allocated.
            let rc = unsafe { nv_dm_linux_sni_rs_get_tray_anchor_rect(self.sni, tray_id, &mut raw) };
            if rc == NvModStatus::OkNone.as_i32() {
                return Ok(None);
            }
            status_to_result(rc)?;
            Ok(Some(anchor_into_public(raw)))
        }
    }
}

#[derive(Debug)]
pub struct PlatformDesktopMenu {
    #[cfg(all(target_os = "linux", nv_linux_gio))]
    sni: gio_sni::SniHandle,
}

impl PlatformDesktopMenu {
    pub fn new(event_sink: NvDirectEventSink) -> Self {
        #[cfg(all(target_os = "linux", nv_linux_gio))]
        {
            Self {
                sni: gio_sni::SniHandle::new(event_sink),
            }
        }
        #[cfg(not(all(target_os = "linux", nv_linux_gio)))]
        {
            let _ = event_sink;
            Self {}
        }
    }

    pub fn set_event_sink(&self, event_sink: NvDirectEventSink) {
        #[cfg(all(target_os = "linux", nv_linux_gio))]
        self.sni.set_event_sink(event_sink);
        #[cfg(not(all(target_os = "linux", nv_linux_gio)))]
        let _ = event_sink;
    }

    pub fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        #[cfg(all(target_os = "linux", nv_linux_gio))]
        let has_system_tray = self.sni.watcher_present();
        #[cfg(not(all(target_os = "linux", nv_linux_gio)))]
        let has_system_tray = false;
        Ok(DesktopMenuCapabilities {
            has_app_menu_bar: false,
            has_window_menu_bar: false,
            has_native_context_menu: false,
            has_system_tray,
            has_tray_title: has_system_tray,
            has_tray_anchor_rect: false,
            has_tray_split_clicks: has_system_tray,
            reserved: 0,
        })
    }

    pub fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    pub fn set_window_menu(
        &self,
        _surface_id: u32,
        items: Vec<MenuItemSpec>,
    ) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    pub fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
        validate_menu_item_patch(&patch).map_err(ServiceError::from)?;
        #[cfg(all(target_os = "linux", nv_linux_gio))]
        {
            self.sni.update_menu_item(&patch)
        }
        #[cfg(not(all(target_os = "linux", nv_linux_gio)))]
        {
            Err(ServiceError::Unsupported)
        }
    }

    pub fn show_context_menu(
        &self,
        _surface: SurfaceToken,
        req: ContextMenuRequest,
    ) -> Result<(), ServiceError> {
        validate_context_menu_request(&req).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    pub fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        validate_tray_icon_spec(&spec).map_err(ServiceError::from)?;
        #[cfg(all(target_os = "linux", nv_linux_gio))]
        {
            self.sni.set_tray_icon(&spec)
        }
        #[cfg(not(all(target_os = "linux", nv_linux_gio)))]
        {
            Err(ServiceError::Unsupported)
        }
    }

    pub fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), ServiceError> {
        validate_tray_icon_patch(&patch).map_err(ServiceError::from)?;
        #[cfg(all(target_os = "linux", nv_linux_gio))]
        {
            self.sni.update_tray_icon(&patch)
        }
        #[cfg(not(all(target_os = "linux", nv_linux_gio)))]
        {
            Err(ServiceError::Unsupported)
        }
    }

    pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        validate_tray_id(tray_id).map_err(ServiceError::from)?;
        #[cfg(all(target_os = "linux", nv_linux_gio))]
        {
            self.sni.remove_tray_icon(tray_id)
        }
        #[cfg(not(all(target_os = "linux", nv_linux_gio)))]
        {
            Err(ServiceError::Unsupported)
        }
    }

    pub fn get_tray_anchor_rect(&self, tray_id: u32) -> Result<Option<TrayAnchorRect>, ServiceError> {
        validate_tray_id(tray_id).map_err(ServiceError::from)?;
        #[cfg(all(target_os = "linux", nv_linux_gio))]
        {
            self.sni.get_tray_anchor_rect(tray_id)
        }
        #[cfg(not(all(target_os = "linux", nv_linux_gio)))]
        {
            Err(ServiceError::Unsupported)
        }
    }
}
