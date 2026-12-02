//! Zero-GTK3, zero-`muda`, zero-`tray-icon` native OS desktop menu & system tray backends.
//!
//! All three desktop OS targets delegate directly to their single canonical C-ABI cores compiled
//! by `build.rs` (zero duplicate Rust `objc_msgSend` or raw Win32 FFI):
//! - **macOS**: canonical ARC Objective-C `NveDesktopMenuAppleCore` (`NSMenu`, `NSStatusItem`).
//! - **Windows**: canonical C11 `nve_desktop_menu_win_core` (`HWND_MESSAGE`, `HMENU`, `HACCEL`,
//!   `TrackPopupMenuEx`, `Shell_NotifyIconW`, dynamic `comctl32` subclassing).
//! - **Linux**: canonical pure-GIO `nve_desktop_menu_linux_sni_core` (`org.kde.StatusNotifierItem`
//!   D-Bus tray on a dedicated GLib `GMainLoop` when `gio-2.0` is available); menu bars & context
//!   menus return honest `Unsupported` so `nve-ui` renders portable in-window menus.

use nve_abi::NveDirectEventSink;
use nve_host_services::ServiceError;

use crate::{
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities, MenuItemPatch, MenuItemSpec,
    TrayIconSpec,
};

#[cfg(any(target_os = "macos", target_os = "windows", all(target_os = "linux", nve_linux_gio)))]
mod c_common {
    use std::ffi::c_void;
    use std::sync::Mutex;

    use nve_abi::{NveDirectEventSink, NveModStatus, SurfaceToken};
    use nve_host_services::ServiceError;

    use crate::{emit_desktop_menu_tray_activated, TrayTrigger};

    pub type SinkBox = Mutex<Option<NveDirectEventSink>>;

    pub fn new_sink_box(sink: NveDirectEventSink) -> Box<SinkBox> {
        Box::new(Mutex::new(sink.emit_fn.map(|_| sink)))
    }

    pub fn update_sink_box(slot: &SinkBox, sink: NveDirectEventSink) {
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = sink.emit_fn.map(|_| sink);
    }

    pub fn clear_sink_box(slot: &SinkBox) {
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn snapshot_sink(ctx: *mut c_void) -> Option<NveDirectEventSink> {
        if ctx.is_null() {
            return None;
        }
        // SAFETY: `ctx` points to heap-pinned `Box<SinkBox>` alive until after C core destroy.
        let slot = unsafe { &*ctx.cast::<SinkBox>() };
        *slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status_to_result(rc: i32) -> Result<(), ServiceError> {
        if rc == 0 {
            return Ok(());
        }
        Err(match NveModStatus::from_i32(rc) {
            NveModStatus::Unsupported => ServiceError::Unsupported,
            NveModStatus::NotFound => ServiceError::NotFound,
            NveModStatus::Cancelled => ServiceError::Cancelled,
            NveModStatus::InvalidArg => ServiceError::InvalidArg(String::new()),
            NveModStatus::PermissionDenied => ServiceError::PermissionDenied,
            _ => ServiceError::InternalError(format!("desktop-menu core error {rc}")),
        })
    }

    pub fn emit_tray(
        ctx: *mut c_void,
        target: SurfaceToken,
        tray_id: u32,
        trigger_raw: u8,
        x: f32,
        y: f32,
    ) {
        let Some(trigger) = TrayTrigger::try_from_u8(trigger_raw) else {
            return;
        };
        if let Some(sink) = snapshot_sink(ctx) {
            let _ = emit_desktop_menu_tray_activated(sink, target, tray_id, trigger, x, y);
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod platform {
    use std::ffi::c_void;

    use nve_abi::{NveDirectEventSink, SurfaceId, SurfaceToken};
    use nve_host_services::ServiceError;

    use crate::{
        emit_desktop_menu_context_menu_closed, emit_desktop_menu_menu_action, ContextMenuRequest,
        DesktopMenuCapabilities, MenuEventSource, MenuItemPatch, MenuItemSpec, TrayIconSpec,
    };

    use super::c_common::{
        clear_sink_box, emit_tray, new_sink_box, snapshot_sink, status_to_result, update_sink_box,
        SinkBox,
    };

    #[repr(C)]
    struct RawItem {
        id: u32,
        parent_id: u32,
        kind: u8,
        role: u8,
        enabled: u8,
        checked: u8,
        radio_group: u16,
        label: *const u8,
        label_len: usize,
        accelerator: *const u8,
        accelerator_len: usize,
    }

    #[repr(C)]
    struct RawPatch {
        item_id: u32,
        has_label: u8,
        has_enabled: u8,
        has_checked: u8,
        enabled: u8,
        checked: u8,
        label: *const u8,
        label_len: usize,
    }

    #[repr(C)]
    struct RawContextMenuReq {
        request_id: u64,
        window_id: u64,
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
        tooltip: *const u8,
        tooltip_len: usize,
        icon_width: u32,
        icon_height: u32,
        icon_rgba: *const u8,
        icon_rgba_len: usize,
        is_template: u8,
        menu_items: *const RawItem,
        menu_item_count: usize,
    }

    #[repr(C)]
    struct RawCallbacks {
        ctx: *mut c_void,
        on_menu_action: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u8, u64, u32)>,
        on_context_menu_closed: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u64)>,
        on_tray_activated: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u32, u8, f32, f32)>,
    }

    unsafe extern "C" {
        #[cfg_attr(target_os = "macos", link_name = "nve_dm_apple_rs_host_create")]
        #[cfg_attr(target_os = "windows", link_name = "nve_dm_win_rs_host_create")]
        fn c_host_create(flag: u8, callbacks: RawCallbacks) -> *mut c_void;

        #[cfg_attr(target_os = "macos", link_name = "nve_dm_apple_rs_host_destroy")]
        #[cfg_attr(target_os = "windows", link_name = "nve_dm_win_rs_host_destroy")]
        fn c_host_destroy(host: *mut c_void);

        #[cfg_attr(target_os = "macos", link_name = "nve_dm_apple_rs_set_app_menu")]
        #[cfg_attr(target_os = "windows", link_name = "nve_dm_win_rs_set_app_menu")]
        fn c_set_app_menu(host: *mut c_void, items: *const RawItem, count: usize) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nve_dm_apple_rs_set_window_menu")]
        #[cfg_attr(target_os = "windows", link_name = "nve_dm_win_rs_set_window_menu")]
        fn c_set_window_menu(
            host: *mut c_void,
            window_id: u64,
            items: *const RawItem,
            count: usize,
        ) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nve_dm_apple_rs_update_item")]
        #[cfg_attr(target_os = "windows", link_name = "nve_dm_win_rs_update_item")]
        fn c_update_item(host: *mut c_void, patch: *const RawPatch) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nve_dm_apple_rs_show_context_menu")]
        #[cfg_attr(target_os = "windows", link_name = "nve_dm_win_rs_show_context_menu")]
        fn c_show_context_menu(host: *mut c_void, req: *const RawContextMenuReq) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nve_dm_apple_rs_set_tray_icon")]
        #[cfg_attr(target_os = "windows", link_name = "nve_dm_win_rs_set_tray_icon")]
        fn c_set_tray_icon(host: *mut c_void, spec: *const RawTraySpec) -> i32;

        #[cfg_attr(target_os = "macos", link_name = "nve_dm_apple_rs_remove_tray_icon")]
        #[cfg_attr(target_os = "windows", link_name = "nve_dm_win_rs_remove_tray_icon")]
        fn c_remove_tray_icon(host: *mut c_void, tray_id: u32) -> i32;

        #[cfg(target_os = "macos")]
        fn nve_dm_apple_rs_capabilities(app: *mut u8, win: *mut u8, ctx: *mut u8, tray: *mut u8);

        #[cfg(target_os = "windows")]
        fn nve_dm_win_rs_capabilities(
            host: *const c_void,
            app: *mut u8,
            win: *mut u8,
            ctx: *mut u8,
            tray: *mut u8,
        );
        #[cfg(target_os = "windows")]
        fn nve_dm_win_rs_bind_window_hwnd(host: *mut c_void, window_id: u64, hwnd: *mut c_void);
        #[cfg(target_os = "windows")]
        fn nve_dm_win_rs_unbind_window_hwnd(host: *mut c_void, window_id: u64);
    }

    unsafe extern "C" fn on_menu_action(
        ctx: *mut c_void,
        surface_id: u32,
        reload_gen: u32,
        source_raw: u8,
        window_id: u64,
        item_id: u32,
    ) {
        let Some(source) = MenuEventSource::try_from_u8(source_raw) else {
            return;
        };
        if let Some(sink) = snapshot_sink(ctx) {
            let target = SurfaceToken {
                surface_id: SurfaceId::from_raw_or_null(surface_id),
                reload_gen,
            };
            let _ = emit_desktop_menu_menu_action(sink, target, source, window_id, item_id);
        }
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
        x: f32,
        y: f32,
    ) {
        let target = SurfaceToken {
            surface_id: SurfaceId::from_raw_or_null(surface_id),
            reload_gen,
        };
        emit_tray(ctx, target, tray_id, trigger_raw, x, y);
    }

    fn pack_items(items: &[MenuItemSpec]) -> Vec<RawItem> {
        items
            .iter()
            .map(|s| RawItem {
                id: s.id,
                parent_id: s.parent_id,
                kind: s.kind as u8,
                role: s.role as u8,
                enabled: u8::from(s.enabled),
                checked: u8::from(s.checked),
                radio_group: s.radio_group,
                label: s.label.as_ptr(),
                label_len: s.label.len(),
                accelerator: s.accelerator.as_ptr(),
                accelerator_len: s.accelerator.len(),
            })
            .collect()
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
        pub fn new(event_sink: NveDirectEventSink) -> Self {
            let sink_box = new_sink_box(event_sink);
            let ctx = (&*sink_box as *const SinkBox).cast::<c_void>().cast_mut();
            let cbs = RawCallbacks {
                ctx,
                on_menu_action: Some(on_menu_action),
                on_context_menu_closed: Some(on_context_menu_closed),
                on_tray_activated: Some(on_tray_activated),
            };
            // SAFETY: `ctx` points to heap-allocated `sink_box` kept alive until after `destroy`.
            let core = unsafe { c_host_create(1, cbs) };
            Self { core, sink_box }
        }

        pub fn set_event_sink(&self, event_sink: NveDirectEventSink) {
            update_sink_box(&self.sink_box, event_sink);
        }

        #[cfg(target_os = "windows")]
        pub fn bind_window_hwnd(&self, window_id: u64, hwnd: *mut c_void) {
            // SAFETY: `self.core` is live; C core validates same-thread ownership before subclassing.
            unsafe { nve_dm_win_rs_bind_window_hwnd(self.core, window_id, hwnd) };
        }

        #[cfg(target_os = "windows")]
        pub fn unbind_window_hwnd(&self, window_id: u64) {
            // SAFETY: `self.core` is live.
            unsafe { nve_dm_win_rs_unbind_window_hwnd(self.core, window_id) };
        }

        pub fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
            let (mut app, mut win, mut ctx, mut tray) = (0u8, 0u8, 0u8, 0u8);
            #[cfg(target_os = "macos")]
            // SAFETY: Out-pointers are valid stack bytes.
            unsafe {
                nve_dm_apple_rs_capabilities(&mut app, &mut win, &mut ctx, &mut tray);
            }
            #[cfg(target_os = "windows")]
            // SAFETY: `self.core` is live and out-pointers are valid stack bytes.
            unsafe {
                nve_dm_win_rs_capabilities(self.core, &mut app, &mut win, &mut ctx, &mut tray);
            }
            Ok(DesktopMenuCapabilities {
                has_app_menu_bar: app != 0,
                has_window_menu_bar: win != 0,
                has_native_context_menu: ctx != 0,
                has_system_tray: tray != 0,
            })
        }

        pub fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
            let packed = pack_items(&items);
            // SAFETY: `packed` borrows `items` for the duration of the call.
            status_to_result(unsafe { c_set_app_menu(self.core, packed.as_ptr(), packed.len()) })
        }

        pub fn set_window_menu(
            &self,
            window_id: u64,
            items: Vec<MenuItemSpec>,
        ) -> Result<(), ServiceError> {
            let packed = pack_items(&items);
            // SAFETY: `packed` borrows `items` for the duration of the call.
            status_to_result(unsafe {
                c_set_window_menu(self.core, window_id, packed.as_ptr(), packed.len())
            })
        }

        pub fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
            let (has_label, label, label_len) = match patch.label.as_deref() {
                Some(s) => (1u8, s.as_ptr(), s.len()),
                None => (0u8, core::ptr::null(), 0usize),
            };
            let raw = RawPatch {
                item_id: patch.item_id,
                has_label,
                has_enabled: u8::from(patch.enabled.is_some()),
                has_checked: u8::from(patch.checked.is_some()),
                enabled: u8::from(patch.enabled.unwrap_or(false)),
                checked: u8::from(patch.checked.unwrap_or(false)),
                label,
                label_len,
            };
            // SAFETY: `raw` borrows `patch` for the duration of the call.
            status_to_result(unsafe { c_update_item(self.core, &raw) })
        }

        pub fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
            let packed = pack_items(&req.items);
            let raw = RawContextMenuReq {
                request_id: req.request_id,
                window_id: req.window_id,
                surface_id: 0,
                reload_gen: 0,
                x: req.x,
                y: req.y,
                items: packed.as_ptr(),
                item_count: packed.len(),
            };
            // SAFETY: C core deep-copies `raw` before returning.
            status_to_result(unsafe { c_show_context_menu(self.core, &raw) })
        }

        pub fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
            let packed = pack_items(&spec.menu_items);
            let raw = RawTraySpec {
                tray_id: spec.tray_id,
                tooltip: spec.tooltip.as_ptr(),
                tooltip_len: spec.tooltip.len(),
                icon_width: spec.icon_width,
                icon_height: spec.icon_height,
                icon_rgba: spec.icon_rgba.as_ptr(),
                icon_rgba_len: spec.icon_rgba.len(),
                is_template: u8::from(spec.is_template),
                menu_items: packed.as_ptr(),
                menu_item_count: packed.len(),
            };
            // SAFETY: `raw` borrows `spec` and `packed` for the duration of the call.
            status_to_result(unsafe { c_set_tray_icon(self.core, &raw) })
        }

        pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
            // SAFETY: `self.core` is live.
            status_to_result(unsafe { c_remove_tray_icon(self.core, tray_id) })
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[path = "native_linux.rs"]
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
        Self::with_event_sink(NveDirectEventSink {
            sink_ctx: core::ptr::null_mut(),
            emit_fn: None,
        })
    }

    /// Creates a native desktop menu backend dispatching OS menu/tray events into `event_sink`.
    pub fn with_event_sink(event_sink: NveDirectEventSink) -> Self {
        Self {
            inner: platform::PlatformDesktopMenu::new(event_sink),
        }
    }

    /// Replaces the [`NveDirectEventSink`] receiving `menu_action`, `context_menu_closed`,
    /// and `tray_activated` push events.
    pub fn set_event_sink(&self, event_sink: NveDirectEventSink) {
        self.inner.set_event_sink(event_sink);
    }

    /// Binds a Win32 `HWND` to `window_id` so `set_window_menu` attaches its `HMENU` to that window.
    #[cfg(target_os = "windows")]
    pub fn bind_window_hwnd(&self, window_id: u64, hwnd: *mut core::ffi::c_void) {
        self.inner.bind_window_hwnd(window_id, hwnd);
    }

    /// Detaches any bound Win32 `HWND` for `window_id`, removing any attached `HMENU` first.
    #[cfg(target_os = "windows")]
    pub fn unbind_window_hwnd(&self, window_id: u64) {
        self.inner.unbind_window_hwnd(window_id);
    }
}

impl DesktopMenuBackend for NativeDesktopMenu {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        self.inner.capabilities()
    }

    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        self.inner.set_app_menu(items)
    }

    fn set_window_menu(&self, window_id: u64, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        self.inner.set_window_menu(window_id, items)
    }

    fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
        self.inner.update_item(patch)
    }

    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
        self.inner.show_context_menu(req)
    }

    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        self.inner.set_tray_icon(spec)
    }

    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        self.inner.remove_tray_icon(tray_id)
    }
}
