//! Zero-GTK3, zero-`muda`, zero-`tray-icon` native OS desktop menu & system tray backends.
//!
//! - **macOS**: direct AppKit (`NSMenu`, non-blocking `popUpMenuPositioningItem:atLocation:inView:`,
//!   `NSStatusItem`) via `nve_host_services::apple_objc` + Objective-C runtime target-action.
//! - **Windows**: direct Win32 (`CreateMenu`, `CreatePopupMenu`, `PostMessageW` -> `TrackPopupMenuEx`,
//!   `Shell_NotifyIconW`) via raw `user32`/`shell32`/`gdi32` FFI.
//! - **Linux / raw winit**: honest `capabilities = all false` / `ServiceError::Unsupported` so
//!   `nve-ui` renders portable in-window menus (native Linux desktop hosts `gtk-shell` and `qt-shell`
//!   register GTK4 `GMenu` / Qt 6 `QMenuBar` directly over C ABI).

#[cfg(target_os = "macos")]
#[path = "native_macos.rs"]
mod platform;

#[cfg(target_os = "windows")]
#[path = "native_windows.rs"]
mod platform;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use nve_abi::NveDirectEventSink;
    use nve_host_services::ServiceError;

    use crate::{
        validate_context_menu_request, validate_menu_item_patch, validate_menu_items,
        validate_tray_icon_spec, validate_tray_id, ContextMenuRequest, DesktopMenuCapabilities,
        MenuItemPatch, MenuItemSpec, TrayIconSpec,
    };

    #[derive(Debug, Default)]
    pub struct PlatformDesktopMenu;

    impl PlatformDesktopMenu {
        pub fn new(_event_sink: NveDirectEventSink) -> Self {
            Self
        }

        pub fn set_event_sink(&self, _event_sink: NveDirectEventSink) {}

        pub fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
            Ok(DesktopMenuCapabilities {
                has_app_menu_bar: false,
                has_window_menu_bar: false,
                has_native_context_menu: false,
                has_system_tray: false,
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
            Err(ServiceError::Unsupported)
        }

        pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
            validate_tray_id(tray_id).map_err(ServiceError::from)?;
            Err(ServiceError::Unsupported)
        }
    }
}

use nve_abi::NveDirectEventSink;
use nve_host_services::ServiceError;

use crate::{
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities, MenuItemPatch, MenuItemSpec,
    TrayIconSpec,
};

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
