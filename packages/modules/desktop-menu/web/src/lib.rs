//! Pure-WASM browser leaf for `nativeview-desktop-menu` (`NV_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`).
//!
//! Browsers have no OS menu bar, native OS context menu hook, or system tray icon API, so
//! [`WebDesktopMenu::capabilities`] honestly returns all-`false` (`0` heap allocations) so apps
//! gracefully render portable `nativeview-ui` in-window menus while reusing zero-alloc shortcut matching
//! via [`Accelerator`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub use nativeview_desktop_menu::{
    validate_context_menu_request, validate_menu_item_patch, validate_menu_items,
    validate_tray_icon_patch, validate_tray_icon_spec, validate_tray_id, Accelerator,
    AcceleratorKey, AcceleratorPlatform, BarEdge, ContextMenuRequest, DesktopMenuBackend,
    DesktopMenuCapabilities, MenuBuilder, MenuItemPatch, MenuItemSpec, MenuTree, Modifiers,
    TrayAnchorRect, TrayIconFrame, TrayIconPatch, TrayIconSpec,
};
use nativeview_host_services::ServiceError;

/// Browser [`DesktopMenuBackend`] for `hosts/web-shell` Direct-FFI and `ServiceSlots`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WebDesktopMenu;

impl WebDesktopMenu {
    pub const fn new() -> Self {
        Self
    }

    /// Detects the browser's portable accelerator platform (`MacOs` when `is_macos_ua` is true).
    #[inline]
    pub const fn platform_for_user_agent(is_macos_ua: bool) -> AcceleratorPlatform {
        if is_macos_ua {
            AcceleratorPlatform::MacOs
        } else {
            AcceleratorPlatform::Linux
        }
    }

    /// Zero-allocation shortcut matcher for Web fallback menus (`nativeview-ui`).
    #[inline]
    pub fn matches_shortcut(
        spec: &str,
        key: &str,
        ctrl: bool,
        shift: bool,
        alt: bool,
        meta: bool,
        is_macos: bool,
    ) -> bool {
        Accelerator::matches_str(
            spec,
            key,
            ctrl,
            shift,
            alt,
            meta,
            Self::platform_for_user_agent(is_macos),
        )
    }
}

impl DesktopMenuBackend for WebDesktopMenu {
    #[inline]
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        Ok(DesktopMenuCapabilities {
            has_app_menu_bar: false,
            has_window_menu_bar: false,
            has_native_context_menu: false,
            has_system_tray: false,
            has_tray_title: false,
            has_tray_anchor_rect: false,
            has_tray_split_clicks: false,
            reserved: 0,
        })
    }

    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    fn set_window_menu(
        &self,
        _surface_id: u32,
        items: Vec<MenuItemSpec>,
    ) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
        validate_menu_item_patch(&patch).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
        validate_context_menu_request(&req).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        validate_tray_icon_spec(&spec).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), ServiceError> {
        validate_tray_icon_patch(&patch).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        validate_tray_id(tray_id).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }

    fn get_tray_anchor_rect(&self, tray_id: u32) -> Result<Option<TrayAnchorRect>, ServiceError> {
        validate_tray_id(tray_id).map_err(ServiceError::from)?;
        Err(ServiceError::Unsupported)
    }
}
