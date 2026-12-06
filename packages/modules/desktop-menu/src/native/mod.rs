//! Zero-GTK3, zero-`muda`, zero-`tray-icon` native OS desktop menu & system tray backends.
//!
//! All three desktop OS targets delegate directly to their single canonical C-ABI cores compiled
//! by `build.rs` (zero duplicate Rust `objc_msgSend` or raw Win32 FFI):
//! - **macOS**: canonical ARC Objective-C `NativeViewDesktopMenuAppleCore` (`NSMenu`, `NSStatusItem`).
//! - **Windows**: canonical C11 `nv_desktop_menu_win_core` (`HMENU`, `HACCEL`, `TrackPopupMenuEx`,
//!   `Shell_NotifyIconW` v4 + `TaskbarCreated` + `Shell_NotifyIconGetRect`, dynamic `comctl32` subclassing).
//! - **Linux**: canonical pure-GIO `nv_desktop_menu_linux_sni_core` (`org.kde.StatusNotifierItem`
//!   and `com.canonical.dbusmenu` on a dedicated GLib `GMainLoop` when `gio-2.0` is available);
//!   menu bars & context menus return honest `Unsupported` so `nativeview-ui` renders portable menus.

use nativeview_abi::{NvDirectEventSink, SurfaceId, SurfaceToken};

use crate::{
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities, MenuItemPatch, MenuItemSpec,
    TrayAnchorRect, TrayIconPatch, TrayIconSpec,
};

#[cfg(any(target_os = "macos", target_os = "windows", all(target_os = "linux", nv_linux_gio)))]
pub(crate) mod c_common;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod platform {
    use std::ffi::c_void;

    use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceId, SurfaceToken};
    use nativeview_host_services::ServiceError;
    
    use crate::{
        emit_desktop_menu_context_menu_closed, ContextMenuRequest, DesktopMenuCapabilities,
        MenuItemPatch, MenuItemSpec, TrayAnchorRect, TrayIconPatch, TrayIconSpec,
    };

    use super::c_common::{
        clear_sink_box, emit_availability, emit_menu, emit_tray, new_sink_box, pack_frames,
        pack_items, pack_patch, pack_tray_patch, snapshot_sink, status_to_result, update_sink_box,
        RawItem, RawPatch, RawTrayAnchorRect, RawTrayFrame, RawTrayPatch, SinkBox,
    };

    #[repr(C)]
    #[derive(Default)]
    struct RawCapabilities {
        has_app_menu_bar: u8,
        has_window_menu_bar: u8,
        has_native_context_menu: u8,
        has_system_tray: u8,
        has_tray_title: u8,
        has_tray_anchor_rect: u8,
        has_tray_split_clicks: u8,
        reserved: u8,
    }

    #[repr(C)]
    struct RawContextMenuReq {
        request_id: u64,
        target_surface_id: u32,
        surface_id: u32,
        reload_gen: u32,
        x: f32,
        y: f32,
        items: *const RawItem,
        item_count: usize,
    }

    #[repr(C)]
    struct RawTraySpec {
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
    struct RawCallbacks {
        ctx: *mut c_void,
        on_menu_action: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u8, u32, u32)>,
        on_context_menu_closed: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64)>,
        on_tray_activated:
            Option<unsafe extern "C" fn(*mut c_void, u32, u32, u32, u8, *const RawTrayAnchorRect)>,
        on_tray_availability_changed: Option<unsafe extern "C" fn(*mut c_void, u8)>,
    }

    unsafe extern "C" {
        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_host_create")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_host_create")]
        fn c_host_create(flag: u8, callbacks: RawCallbacks) -> *mut c_void;

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_host_set_callbacks")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_host_set_callbacks")]
        fn c_host_set_callbacks(host: *mut c_void, callbacks: RawCallbacks);

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_host_destroy")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_host_destroy")]
        fn c_host_destroy(host: *mut c_void);

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_set_app_menu")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_set_app_menu")]
        fn c_set_app_menu(host: *mut c_void, items: *const RawItem, count: usize) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_set_window_menu")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_set_window_menu")]
        fn c_set_window_menu(
            host: *mut c_void,
            surface_id: u32,
            items: *const RawItem,
            count: usize,
        ) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_update_item")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_update_item")]
        fn c_update_item(host: *mut c_void, patch: *const RawPatch) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_show_context_menu")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_show_context_menu")]
        fn c_show_context_menu(host: *mut c_void, req: *const RawContextMenuReq) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_set_tray_icon")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_set_tray_icon")]
        fn c_set_tray_icon(host: *mut c_void, spec: *const RawTraySpec) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_update_tray_icon")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_update_tray_icon")]
        fn c_update_tray_icon(host: *mut c_void, patch: *const RawTrayPatch) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_remove_tray_icon")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_remove_tray_icon")]
        fn c_remove_tray_icon(host: *mut c_void, tray_id: u32) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nv_dm_apple_rs_get_tray_anchor_rect")]
        #[cfg_attr(target_os = "windows", link_name = "nv_dm_win_rs_get_tray_anchor_rect")]
        fn c_get_tray_anchor_rect(
            host: *const c_void,
            tray_id: u32,
            out_rect: *mut RawTrayAnchorRect,
        ) -> i32;

        #[cfg(target_os = "macos")]
        fn nv_dm_apple_rs_capabilities(out: *mut RawCapabilities);

        #[cfg(target_os = "windows")]
        fn nv_dm_win_rs_capabilities(host: *const c_void, out: *mut RawCapabilities);
        #[cfg(target_os = "windows")]
        fn nv_dm_win_rs_bind_window_hwnd(host: *mut c_void, surface_id: u32, hwnd: *mut c_void);
        #[cfg(target_os = "windows")]
        fn nv_dm_win_rs_unbind_window_hwnd(host: *mut c_void, surface_id: u32);
    }

    unsafe extern "C" fn on_menu_action(
        ctx: *mut c_void,
        surface_id: u32,
        reload_gen: u32,
        source_raw: u8,
        target_surface_id: u32,
        item_id: u32,
    ) {
        let target = SurfaceToken {
            surface_id: SurfaceId::from_raw_or_null(surface_id),
            reload_gen,
        };
        emit_menu(ctx, target, source_raw, target_surface_id, item_id);
    }

    unsafe extern "C" fn on_context_menu_closed(
        ctx: *mut c_void,
        surface_id: u32,
        reload_gen: u32,
        request_id: u64,
    ) {
        if let Some(sink) = snapshot_sink(ctx) {
            let target = SurfaceToken {
                surface_id: SurfaceId::from_raw_or_null(surface_id),
                reload_gen,
            };
            let _ = emit_desktop_menu_context_menu_closed(sink, target, request_id);
        }
    }

    unsafe extern "C" fn on_tray_activated(
        ctx: *mut c_void,
        surface_id: u32,
        reload_gen: u32,
        tray_id: u32,
        trigger_raw: u8,
        anchor: *const RawTrayAnchorRect,
    ) {
        let target = SurfaceToken {
            surface_id: SurfaceId::from_raw_or_null(surface_id),
            reload_gen,
        };
        emit_tray(ctx, target, tray_id, trigger_raw, anchor);
    }

    unsafe extern "C" fn on_tray_availability_changed(ctx: *mut c_void, available: u8) {
        emit_availability(ctx, available);
    }

    fn make_callbacks(ctx: *mut c_void) -> RawCallbacks {
        RawCallbacks {
            ctx,
            on_menu_action: Some(on_menu_action),
            on_context_menu_closed: Some(on_context_menu_closed),
            on_tray_activated: Some(on_tray_activated),
            on_tray_availability_changed: Some(on_tray_availability_changed),
        }
    }

    pub struct PlatformDesktopMenu {
        core: *mut c_void,
        sink_box: Box<SinkBox>,
    }

    // SAFETY: Canonical Apple/Win32 C cores synchronize state internally and marshal UI ops safely.
    unsafe impl Send for PlatformDesktopMenu {}
    // SAFETY: All canonical C-ABI entrypoints are thread-safe.
    unsafe impl Sync for PlatformDesktopMenu {}

    impl std::fmt::Debug for PlatformDesktopMenu {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("PlatformDesktopMenu").finish()
        }
    }

    impl Drop for PlatformDesktopMenu {
        fn drop(&mut self) {
            clear_sink_box(&self.sink_box);
            if !self.core.is_null() {
                // SAFETY: `c_host_destroy` stops all callbacks before `sink_box` drops.
                unsafe { c_host_destroy(self.core) };
                self.core = core::ptr::null_mut();
            }
        }
    }

    impl PlatformDesktopMenu {
        pub fn new(event_sink: NvDirectEventSink) -> Self {
            let sink_box = new_sink_box(event_sink);
            let ctx = (&*sink_box as *const SinkBox).cast::<c_void>().cast_mut();
            // SAFETY: `ctx` points to heap-allocated `sink_box` kept alive until after `destroy`.
            let core = unsafe { c_host_create(1, make_callbacks(ctx)) };
            Self { core, sink_box }
        }

        pub fn set_event_sink(&self, event_sink: NvDirectEventSink) {
            update_sink_box(&self.sink_box, event_sink);
            if event_sink.emit_fn.is_some() && !self.core.is_null() {
                let ctx = (&*self.sink_box as *const SinkBox)
                    .cast::<c_void>()
                    .cast_mut();
                // SAFETY: Re-applies callbacks so the C core emits retained tray availability.
                unsafe { c_host_set_callbacks(self.core, make_callbacks(ctx)) };
            }
        }

        #[cfg(target_os = "windows")]
        pub fn bind_window_hwnd(&self, surface_id: u32, hwnd: *mut c_void) {
            // SAFETY: `self.core` is live; C core validates same-thread ownership before subclassing.
            unsafe { nv_dm_win_rs_bind_window_hwnd(self.core, surface_id, hwnd) };
        }

        #[cfg(target_os = "windows")]
        pub fn unbind_window_hwnd(&self, surface_id: u32) {
            // SAFETY: `self.core` is live.
            unsafe { nv_dm_win_rs_unbind_window_hwnd(self.core, surface_id) };
        }

        pub fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
            let mut raw = RawCapabilities::default();
            #[cfg(target_os = "macos")]
            // SAFETY: Out-pointer is valid stack memory.
            unsafe {
                nv_dm_apple_rs_capabilities(&mut raw);
            }
            #[cfg(target_os = "windows")]
            // SAFETY: `self.core` is live and out-pointer is valid stack memory.
            unsafe {
                nv_dm_win_rs_capabilities(self.core, &mut raw);
            }
            Ok(DesktopMenuCapabilities {
                has_app_menu_bar: raw.has_app_menu_bar != 0,
                has_window_menu_bar: raw.has_window_menu_bar != 0,
                has_native_context_menu: raw.has_native_context_menu != 0,
                has_system_tray: raw.has_system_tray != 0,
                has_tray_title: raw.has_tray_title != 0,
                has_tray_anchor_rect: raw.has_tray_anchor_rect != 0,
                has_tray_split_clicks: raw.has_tray_split_clicks != 0,
                reserved: 0,
            })
        }

        pub fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
            let packed = pack_items(&items);
            // SAFETY: `packed` borrows `items` for the duration of the call.
            status_to_result(unsafe { c_set_app_menu(self.core, packed.as_ptr(), packed.len()) })
        }

        pub fn set_window_menu(
            &self,
            surface_id: u32,
            items: Vec<MenuItemSpec>,
        ) -> Result<(), ServiceError> {
            let packed = pack_items(&items);
            // SAFETY: `packed` borrows `items` for the duration of the call.
            status_to_result(unsafe {
                c_set_window_menu(self.core, surface_id, packed.as_ptr(), packed.len())
            })
        }

        pub fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
            let raw = pack_patch(&patch);
            // SAFETY: `raw` borrows `patch` for the duration of the call.
            status_to_result(unsafe { c_update_item(self.core, &raw) })
        }

        pub fn show_context_menu(
            &self,
            surface: SurfaceToken,
            req: ContextMenuRequest,
        ) -> Result<(), ServiceError> {
            let packed = pack_items(&req.items);
            let canon = surface.canonicalize();
            let raw = RawContextMenuReq {
                request_id: req.request_id,
                target_surface_id: req.surface_id,
                surface_id: canon.surface_id.raw(),
                reload_gen: canon.reload_gen,
                x: req.x,
                y: req.y,
                items: packed.as_ptr(),
                item_count: packed.len(),
            };
            // SAFETY: C core deep-copies `raw` before returning.
            status_to_result(unsafe { c_show_context_menu(self.core, &raw) })
        }

        pub fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
            let packed_items = pack_items(&spec.menu_items);
            let packed_frames = pack_frames(&spec.icon_frames);
            let raw = RawTraySpec {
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
            status_to_result(unsafe { c_set_tray_icon(self.core, &raw) })
        }

        pub fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), ServiceError> {
            let raw = pack_tray_patch(&patch);
            // SAFETY: `raw` borrows `patch` for the duration of the call.
            status_to_result(unsafe { c_update_tray_icon(self.core, &raw) })
        }

        pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
            // SAFETY: `self.core` is live.
            status_to_result(unsafe { c_remove_tray_icon(self.core, tray_id) })
        }

        pub fn get_tray_anchor_rect(
            &self,
            tray_id: u32,
        ) -> Result<Option<TrayAnchorRect>, ServiceError> {
            let mut raw = RawTrayAnchorRect::default();
            // SAFETY: `self.core` is live and `raw` is stack-allocated.
            let rc = unsafe { c_get_tray_anchor_rect(self.core, tray_id, &mut raw) };
            if rc == NvModStatus::OkNone.as_i32() {
                return Ok(None);
            }
            status_to_result(rc)?;
            Ok(Some(raw.into_public()))
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[path = "linux.rs"]
mod platform;

/// Native OS [`DesktopMenuBackend`] for Rust desktop hosts (`hosts/skia-shell`).
#[derive(Debug)]
pub struct NativeDesktopMenu {
    inner: platform::PlatformDesktopMenu,
}

impl Default for NativeDesktopMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeDesktopMenu {
    /// Creates a native desktop menu backend with an unbound event sink.
    pub fn new() -> Self {
        Self::with_event_sink(NvDirectEventSink {
            sink_ctx: core::ptr::null_mut(),
            emit_fn: None,
        })
    }

    /// Creates a native desktop menu backend dispatching OS menu/tray events into `event_sink`.
    pub fn with_event_sink(event_sink: NvDirectEventSink) -> Self {
        Self {
            inner: platform::PlatformDesktopMenu::new(event_sink),
        }
    }

    /// Replaces the [`NvDirectEventSink`] receiving `menu_action`, `context_menu_closed`,
    /// `tray_activated`, and retained `tray_availability_changed` push events.
    pub fn set_event_sink(&self, event_sink: NvDirectEventSink) {
        self.inner.set_event_sink(event_sink);
    }

    /// Binds a Win32 `HWND` to `surface_id` so `set_window_menu` attaches its `HMENU` to that window.
    #[cfg(target_os = "windows")]
    pub fn bind_window_hwnd(&self, surface_id: u32, hwnd: *mut core::ffi::c_void) {
        self.inner.bind_window_hwnd(surface_id, hwnd);
    }

    /// Detaches any bound Win32 `HWND` for `surface_id`, removing any attached `HMENU` first.
    #[cfg(target_os = "windows")]
    pub fn unbind_window_hwnd(&self, surface_id: u32) {
        self.inner.unbind_window_hwnd(surface_id);
    }
}

impl DesktopMenuBackend for NativeDesktopMenu {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, nativeview_abi::NvModStatus> {
        self.inner.capabilities().map_err(nativeview_abi::NvModStatus::from)
    }

    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), nativeview_abi::NvModStatus> {
        self.inner.set_app_menu(items).map_err(nativeview_abi::NvModStatus::from)
    }

    fn set_window_menu(
        &self,
        surface_id: u32,
        items: Vec<MenuItemSpec>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        self.inner
            .set_window_menu(surface_id, items)
            .map_err(nativeview_abi::NvModStatus::from)
    }

    fn update_item(&self, patch: MenuItemPatch) -> Result<(), nativeview_abi::NvModStatus> {
        self.inner.update_item(patch).map_err(nativeview_abi::NvModStatus::from)
    }

    fn show_context_menu(
        &self,
        req: ContextMenuRequest,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        let token = SurfaceToken::new(SurfaceId::from_raw_or_null(req.surface_id), 0);
        self.inner
            .show_context_menu(token, req)
            .map_err(nativeview_abi::NvModStatus::from)
    }

    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), nativeview_abi::NvModStatus> {
        self.inner.set_tray_icon(spec).map_err(nativeview_abi::NvModStatus::from)
    }

    fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), nativeview_abi::NvModStatus> {
        self.inner
            .update_tray_icon(patch)
            .map_err(nativeview_abi::NvModStatus::from)
    }

    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), nativeview_abi::NvModStatus> {
        self.inner
            .remove_tray_icon(tray_id)
            .map_err(nativeview_abi::NvModStatus::from)
    }

    fn get_tray_anchor_rect(
        &self,
        tray_id: u32,
    ) -> Result<Option<TrayAnchorRect>, nativeview_abi::NvModStatus> {
        self.inner
            .get_tray_anchor_rect(tray_id)
            .map_err(nativeview_abi::NvModStatus::from)
    }
}
