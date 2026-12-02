//! Native desktop menu bar, context menu, and system tray capability
//! (`NVE_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`, `SLOT_DESKTOP_MENU`) backed by
//! `spec/desktop_menu.nve.rs`.
//!
//! Zero GTK3, `muda`, `tray-icon`, or `libappindicator` dependencies (`[INV:desktop-zero-gtk3-muda-tray-icon]`).
//! Supports lock-free single-binary [`ServiceSlots`](nve_host_services::ServiceSlots) dispatch,
//! wire-free Direct-First C-ABI ops ([`NveModDesktopMenuHostOps`] / [`DirectDesktopMenuClient`]),
//! deterministic [`MemoryDesktopMenu`] for tests & SSR, strict ingress DAG validation ([`validate`]),
//! zero-allocation shortcut parsing/matching ([`accelerator`]), and OS [`NativeDesktopMenu`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/desktop_menu_hybrid.generated.rs"));
}

pub mod accelerator;
mod direct_ops;
mod memory;
pub mod native;
pub mod tree;
pub mod validate;

use std::mem::{offset_of, size_of};

pub use accelerator::{Accelerator, AcceleratorKey, AcceleratorPlatform, Modifiers};
pub use direct_ops::box_desktop_menu_backend_host_ops;
pub use generated::{
    box_desktop_menu_host_ops, decode_desktop_menu_context_menu_closed,
    decode_desktop_menu_menu_action, decode_desktop_menu_tray_activated,
    decode_desktop_menu_tray_availability_changed, emit_desktop_menu_context_menu_closed,
    emit_desktop_menu_menu_action, emit_desktop_menu_tray_activated,
    emit_desktop_menu_tray_availability_changed, register_desktop_menu_wire_bridge, BarEdge,
    ContextMenuRequest, DesktopMenuCapabilities, DesktopMenuContextMenuClosedEvent,
    DesktopMenuMenuActionEvent, DesktopMenuTrayActivatedEvent,
    DesktopMenuTrayAvailabilityChangedEvent, DirectDesktopMenuClient, MenuEventSource,
    MenuItemKind, MenuItemPatch, MenuItemSpec, NveModDesktopMenuHostOps, PredefinedMenuRole,
    TrayAnchorRect, TrayIconFrame, TrayIconPatch, TrayIconSpec, TrayTrigger,
    NVE_MOD_DESKTOP_MENU_SCHEMA_HASH, NVE_MOD_DESKTOP_MENU_SERVICE_ID,
};
pub use memory::MemoryDesktopMenu;
pub use native::NativeDesktopMenu;
pub use tree::{MenuBuilder, MenuItemId, MenuTree};
pub use validate::{
    validate_context_menu_request, validate_menu_item_patch, validate_menu_items,
    validate_tray_icon_patch, validate_tray_icon_spec, validate_tray_id, MAX_MENU_DEPTH,
    MAX_MENU_ITEMS, MAX_TRAY_ICON_DIM, MAX_TRAY_ICON_FRAMES,
};

use nve_abi::SurfaceToken;
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_DESKTOP_MENU};

pub const METHOD_CAPABILITIES: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_CAPABILITIES;
pub const METHOD_SET_APP_MENU: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_SET_APP_MENU;
pub const METHOD_SET_WINDOW_MENU: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_SET_WINDOW_MENU;
pub const METHOD_UPDATE_ITEM: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_UPDATE_ITEM;
pub const METHOD_SHOW_CONTEXT_MENU: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_SHOW_CONTEXT_MENU;
pub const METHOD_SET_TRAY_ICON: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_SET_TRAY_ICON;
pub const METHOD_UPDATE_TRAY_ICON: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_UPDATE_TRAY_ICON;
pub const METHOD_REMOVE_TRAY_ICON: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_REMOVE_TRAY_ICON;
pub const METHOD_GET_TRAY_ANCHOR_RECT: u32 =
    generated::NVE_MOD_DESKTOP_MENU_METHOD_GET_TRAY_ANCHOR_RECT;

pub const EVENT_MENU_ACTION: u32 = generated::NVE_MOD_DESKTOP_MENU_EVENT_MENU_ACTION;
pub const EVENT_CONTEXT_MENU_CLOSED: u32 =
    generated::NVE_MOD_DESKTOP_MENU_EVENT_CONTEXT_MENU_CLOSED;
pub const EVENT_TRAY_ACTIVATED: u32 = generated::NVE_MOD_DESKTOP_MENU_EVENT_TRAY_ACTIVATED;
pub const EVENT_TRAY_AVAILABILITY_CHANGED: u32 =
    generated::NVE_MOD_DESKTOP_MENU_EVENT_TRAY_AVAILABILITY_CHANGED;

/// Exact C-ABI POD size in bytes of [`DesktopMenuCapabilities`].
pub const DESKTOP_MENU_CAPABILITIES_REPR_C_LEN: usize = 8;

/// Exact C-ABI POD size in bytes of [`TrayAnchorRect`].
pub const TRAY_ANCHOR_RECT_REPR_C_LEN: usize = 28;

const _: () = {
    assert!(size_of::<DesktopMenuCapabilities>() == DESKTOP_MENU_CAPABILITIES_REPR_C_LEN);
    assert!(offset_of!(DesktopMenuCapabilities, has_app_menu_bar) == 0);
    assert!(offset_of!(DesktopMenuCapabilities, has_window_menu_bar) == 1);
    assert!(offset_of!(DesktopMenuCapabilities, has_native_context_menu) == 2);
    assert!(offset_of!(DesktopMenuCapabilities, has_system_tray) == 3);
    assert!(offset_of!(DesktopMenuCapabilities, has_tray_title) == 4);
    assert!(offset_of!(DesktopMenuCapabilities, has_tray_anchor_rect) == 5);
    assert!(offset_of!(DesktopMenuCapabilities, has_tray_split_clicks) == 6);
    assert!(offset_of!(DesktopMenuCapabilities, reserved) == 7);

    assert!(size_of::<TrayAnchorRect>() == TRAY_ANCHOR_RECT_REPR_C_LEN);
    assert!(offset_of!(TrayAnchorRect, x) == 0);
    assert!(offset_of!(TrayAnchorRect, y) == 4);
    assert!(offset_of!(TrayAnchorRect, width) == 8);
    assert!(offset_of!(TrayAnchorRect, height) == 12);
    assert!(offset_of!(TrayAnchorRect, scale_factor) == 16);
    assert!(offset_of!(TrayAnchorRect, display_id) == 20);
    assert!(offset_of!(TrayAnchorRect, bar_edge) == 24);
    assert!(offset_of!(TrayAnchorRect, is_exact) == 25);
    assert!(offset_of!(TrayAnchorRect, reserved0) == 26);
    assert!(offset_of!(TrayAnchorRect, reserved1) == 27);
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

/// Typed discriminant for `NVE_MOD_DESKTOP_MENU_SERVICE_ID` push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nve_abi::ReprEnum)]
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
    /// Parses a `NVE_MOD_DESKTOP_MENU_SERVICE_ID` Direct-FFI push event into [`DesktopMenuEvent`].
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

/// Direct typed in-process backend for desktop menu bars, native context menus, and system tray.
pub trait DesktopMenuBackend: Send + Sync {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError>;
    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError>;
    fn set_window_menu(&self, surface_id: u32, items: Vec<MenuItemSpec>)
        -> Result<(), ServiceError>;
    fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError>;
    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError>;
    /// Displays a context menu preserving the caller's Direct-FFI [`SurfaceToken`].
    fn show_context_menu_for_surface(
        &self,
        surface: SurfaceToken,
        req: ContextMenuRequest,
    ) -> Result<(), ServiceError> {
        let _ = surface;
        self.show_context_menu(req)
    }
    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError>;
    fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), ServiceError>;
    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError>;
    fn get_tray_anchor_rect(&self, tray_id: u32) -> Result<Option<TrayAnchorRect>, ServiceError>;
}

impl ServiceSlot for dyn DesktopMenuBackend {
    const SLOT: ServiceSlotId = SLOT_DESKTOP_MENU;
}
