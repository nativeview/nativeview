//! Native desktop menu bars, per-window menus, non-blocking context menus, system tray / status
//! bar icons, and zero-allocation keyboard shortcut parsing and matching for Native View Engine.
//!
//! Zero GTK3, `muda`, `tray-icon`, or `libappindicator` dependencies.
//!
//! ## Platform backends
//!
//! | Platform | Implementation |
//! | :--- | :--- |
//! | macOS | AppKit `NSMenu` / `NSStatusItem` (app menu bar, context menus, tray icons, live tray titles, anchor rects) |
//! | Windows | Win32 `HMENU` / `TrackPopupMenuEx` / `Shell_NotifyIconW` (per-window menu bar, context menus, DPI-aware tray icons, anchor rects) |
//! | Linux (Rust `native` feature) | GIO D-Bus `StatusNotifierItem` + `com.canonical.dbusmenu` (system tray and tray menu) |
//! | Linux GTK4 / Qt 6 hosts | `GMenu` / `GtkPopoverMenu` / SNI (GTK4) and `QMenuBar` / `QMenu` / `QSystemTrayIcon` (Qt 6) |
//! | Web | `nativeview-desktop-menu-web` (validates inputs and reports all capabilities as unsupported) |
//! | Tests & SSR | [`MemoryDesktopMenu`] |
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_desktop_menu::{
//!     DesktopMenuBackend, MemoryDesktopMenu, MenuBuilder, MenuItemPatch, PredefinedMenuRole,
//! };
//!
//! let backend = MemoryDesktopMenu::new();
//! let tree = MenuBuilder::new()
//!     .submenu(1, "File", |m| {
//!         m.action(10, "Save", "CmdOrCtrl+S")
//!             .separator(11)
//!             .predefined(12, PredefinedMenuRole::Quit)
//!     })
//!     .build()
//!     .expect("valid menu tree");
//!
//! backend.set_app_menu(tree.into_items()).expect("set app menu");
//! backend
//!     .update_item(MenuItemPatch {
//!         item_id: 10,
//!         label: Some("Save Changes".to_owned()),
//!         enabled: Some(true),
//!         checked: None,
//!     })
//!     .expect("patch item");
//! assert_eq!(backend.app_menu()[1].label, "Save Changes");
//! ```
//!
//! Full guides live in `packages/modules/desktop-menu/docs/`.

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
    #[doc = include_str!("../docs/context-menus-and-tray.mdx")]
    mod context_menus_and_tray {}
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

pub mod c_abi;
pub mod spec;

pub mod accelerator;
pub mod anchor;
#[cfg(feature = "devtools")]
pub mod devtools;
mod memory;
#[cfg(feature = "native")]
pub mod native;
pub mod tree;
pub mod validate;

use std::mem::size_of;

pub use accelerator::{Accelerator, AcceleratorKey, AcceleratorPlatform, Modifiers};
pub use anchor::{resolve_screen_anchor, ScreenAnchorRect};
pub use spec::{
    box_desktop_menu_host_ops, decode_desktop_menu_context_menu_closed,
    decode_desktop_menu_menu_action, decode_desktop_menu_tray_activated,
    decode_desktop_menu_tray_availability_changed, emit_desktop_menu_context_menu_closed,
    emit_desktop_menu_menu_action, emit_desktop_menu_tray_activated,
    emit_desktop_menu_tray_availability_changed, register_desktop_menu_wire_bridge, BarEdge,
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities,
    DesktopMenuContextMenuClosedEvent, DesktopMenuContract, DesktopMenuMenuActionEvent,
    DesktopMenuProvider, DesktopMenuService, DesktopMenuTrayActivatedEvent,
    DesktopMenuTrayAvailabilityChangedEvent, DirectDesktopMenuClient, MenuEventSource,
    MenuItemKind, MenuItemPatch, MenuItemSpec, NvModDesktopMenuHostOps, PredefinedMenuRole,
    TrayAnchorRect, TrayIconFrame, TrayIconPatch, TrayIconSpec, TrayTrigger,
    NV_MOD_DESKTOP_MENU_SCHEMA_HASH, NV_MOD_DESKTOP_MENU_SERVICE_ID,
};
pub use memory::MemoryDesktopMenu;
#[cfg(feature = "native")]
pub use native::NativeDesktopMenu;
#[cfg(feature = "devtools")]
pub use devtools::{
    desktop_menu_devtools_plugin, register_desktop_menu_devtools_plugin,
    DesktopMenuDevToolsRecorder, DesktopMenuLogEntry,
    DEFAULT_MENU_LOG_CAPACITY, DESKTOP_MENU_DEVTOOLS_PLUGIN_ID,
};
pub use tree::{MenuBuilder, MenuItemId, MenuTree};
pub use validate::{
    validate_context_menu_request, validate_menu_item_patch, validate_menu_items,
    validate_tray_icon_patch, validate_tray_icon_spec, validate_tray_id, MAX_MENU_DEPTH,
    MAX_MENU_ITEMS, MAX_TRAY_ICON_DIM, MAX_TRAY_ICON_FRAMES,
};

use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_DESKTOP_MENU};

pub const METHOD_CAPABILITIES: u32 = spec::NV_MOD_DESKTOP_MENU_METHOD_CAPABILITIES;
pub const METHOD_SET_APP_MENU: u32 = spec::NV_MOD_DESKTOP_MENU_METHOD_SET_APP_MENU;
pub const METHOD_SET_WINDOW_MENU: u32 = spec::NV_MOD_DESKTOP_MENU_METHOD_SET_WINDOW_MENU;
pub const METHOD_UPDATE_ITEM: u32 = spec::NV_MOD_DESKTOP_MENU_METHOD_UPDATE_ITEM;
pub const METHOD_SHOW_CONTEXT_MENU: u32 = spec::NV_MOD_DESKTOP_MENU_METHOD_SHOW_CONTEXT_MENU;
pub const METHOD_SET_TRAY_ICON: u32 = spec::NV_MOD_DESKTOP_MENU_METHOD_SET_TRAY_ICON;
pub const METHOD_UPDATE_TRAY_ICON: u32 = spec::NV_MOD_DESKTOP_MENU_METHOD_UPDATE_TRAY_ICON;
pub const METHOD_REMOVE_TRAY_ICON: u32 = spec::NV_MOD_DESKTOP_MENU_METHOD_REMOVE_TRAY_ICON;
pub const METHOD_GET_TRAY_ANCHOR_RECT: u32 =
    spec::NV_MOD_DESKTOP_MENU_METHOD_GET_TRAY_ANCHOR_RECT;

pub const EVENT_MENU_ACTION: u32 = spec::NV_MOD_DESKTOP_MENU_EVENT_MENU_ACTION;
pub const EVENT_CONTEXT_MENU_CLOSED: u32 = spec::NV_MOD_DESKTOP_MENU_EVENT_CONTEXT_MENU_CLOSED;
pub const EVENT_TRAY_ACTIVATED: u32 = spec::NV_MOD_DESKTOP_MENU_EVENT_TRAY_ACTIVATED;
pub const EVENT_TRAY_AVAILABILITY_CHANGED: u32 =
    spec::NV_MOD_DESKTOP_MENU_EVENT_TRAY_AVAILABILITY_CHANGED;

/// Exact C-ABI POD size in bytes of [`DesktopMenuCapabilities`].
pub const DESKTOP_MENU_CAPABILITIES_REPR_C_LEN: usize = 8;

/// Exact C-ABI POD size in bytes of [`TrayAnchorRect`].
pub const TRAY_ANCHOR_RECT_REPR_C_LEN: usize = 28;

const _: () = {
    assert!(size_of::<DesktopMenuCapabilities>() == DESKTOP_MENU_CAPABILITIES_REPR_C_LEN);
    assert!(size_of::<TrayAnchorRect>() == TRAY_ANCHOR_RECT_REPR_C_LEN);
};

/// Direct typed desktop-menu push event decoded from `DirectEventHub` or emitted in-process.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DesktopMenuEvent {
    MenuAction {
        source: MenuEventSource,
        surface_id: u32,
        item_id: u32,
    },
    ContextMenuClosed {
        request_id: u64,
    },
    TrayActivated {
        tray_id: u32,
        trigger: TrayTrigger,
        anchor: TrayAnchorRect,
    },
    TrayAvailabilityChanged {
        available: bool,
    },
}

/// Typed discriminant for `NV_MOD_DESKTOP_MENU_SERVICE_ID` push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
pub enum DesktopMenuEventKind {
    MenuAction = 1,
    ContextMenuClosed = 2,
    TrayActivated = 3,
    TrayAvailabilityChanged = 4,
}

const _: () = {
    assert!(DesktopMenuEventKind::MenuAction as u32 == EVENT_MENU_ACTION);
    assert!(DesktopMenuEventKind::ContextMenuClosed as u32 == EVENT_CONTEXT_MENU_CLOSED);
    assert!(DesktopMenuEventKind::TrayActivated as u32 == EVENT_TRAY_ACTIVATED);
    assert!(
        DesktopMenuEventKind::TrayAvailabilityChanged as u32 == EVENT_TRAY_AVAILABILITY_CHANGED
    );
};

impl DesktopMenuEvent {
    /// Parses a `NV_MOD_DESKTOP_MENU_SERVICE_ID` Direct-FFI push event into [`DesktopMenuEvent`].
    #[inline]
    pub fn read_direct(event_id: u32, payload: &[u8]) -> Option<Self> {
        match DesktopMenuEventKind::try_from_u32(event_id)? {
            DesktopMenuEventKind::MenuAction => decode_desktop_menu_menu_action(payload).ok().map(
                |ev| Self::MenuAction {
                    source: ev.source,
                    surface_id: ev.surface_id,
                    item_id: ev.item_id,
                },
            ),
            DesktopMenuEventKind::ContextMenuClosed => {
                decode_desktop_menu_context_menu_closed(payload)
                    .ok()
                    .map(|ev| Self::ContextMenuClosed {
                        request_id: ev.request_id,
                    })
            }
            DesktopMenuEventKind::TrayActivated => {
                decode_desktop_menu_tray_activated(payload).ok().map(|ev| {
                    Self::TrayActivated {
                        tray_id: ev.tray_id,
                        trigger: ev.trigger,
                        anchor: ev.anchor,
                    }
                })
            }
            DesktopMenuEventKind::TrayAvailabilityChanged => {
                decode_desktop_menu_tray_availability_changed(payload)
                    .ok()
                    .map(|ev| Self::TrayAvailabilityChanged {
                        available: ev.available,
                    })
            }
        }
    }
}

impl ServiceSlot for DesktopMenuService {
    const SLOT: ServiceSlotId = SLOT_DESKTOP_MENU;
}
