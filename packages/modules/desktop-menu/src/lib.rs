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
pub mod native;
pub mod tree;
pub mod validate;

use std::collections::{BTreeMap, HashMap};
use std::mem::{offset_of, size_of};
use std::sync::{Arc, Mutex};

pub use accelerator::{Accelerator, AcceleratorKey, AcceleratorPlatform, Modifiers};
pub use generated::{
    box_desktop_menu_host_ops, decode_desktop_menu_context_menu_closed,
    decode_desktop_menu_menu_action, decode_desktop_menu_tray_activated,
    emit_desktop_menu_context_menu_closed, emit_desktop_menu_menu_action,
    emit_desktop_menu_tray_activated, register_desktop_menu_wire_bridge, ContextMenuRequest,
    DesktopMenuCapabilities, DesktopMenuContextMenuClosedEvent, DesktopMenuMenuActionEvent,
    DesktopMenuTrayActivatedEvent, DirectDesktopMenuClient, MenuEventSource, MenuItemKind,
    MenuItemPatch, MenuItemSpec, NveModDesktopMenuHostOps, PredefinedMenuRole, TrayIconSpec,
    TrayTrigger, NVE_MOD_DESKTOP_MENU_SCHEMA_HASH, NVE_MOD_DESKTOP_MENU_SERVICE_ID,
};
pub use native::NativeDesktopMenu;
pub use tree::{MenuBuilder, MenuItemId, MenuTree};
pub use validate::{
    validate_context_menu_request, validate_menu_item_patch, validate_menu_items,
    validate_tray_icon_spec, validate_tray_id, MAX_MENU_DEPTH, MAX_MENU_ITEMS, MAX_TRAY_ICON_DIM,
};

use nve_abi::{NveDirectEventSink, NveModStatus, OwnedHostOps, SurfaceToken};
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_DESKTOP_MENU};

pub const METHOD_CAPABILITIES: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_CAPABILITIES;
pub const METHOD_SET_APP_MENU: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_SET_APP_MENU;
pub const METHOD_SET_WINDOW_MENU: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_SET_WINDOW_MENU;
pub const METHOD_UPDATE_ITEM: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_UPDATE_ITEM;
pub const METHOD_SHOW_CONTEXT_MENU: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_SHOW_CONTEXT_MENU;
pub const METHOD_SET_TRAY_ICON: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_SET_TRAY_ICON;
pub const METHOD_REMOVE_TRAY_ICON: u32 = generated::NVE_MOD_DESKTOP_MENU_METHOD_REMOVE_TRAY_ICON;

pub const EVENT_MENU_ACTION: u32 = generated::NVE_MOD_DESKTOP_MENU_EVENT_MENU_ACTION;
pub const EVENT_CONTEXT_MENU_CLOSED: u32 =
    generated::NVE_MOD_DESKTOP_MENU_EVENT_CONTEXT_MENU_CLOSED;
pub const EVENT_TRAY_ACTIVATED: u32 = generated::NVE_MOD_DESKTOP_MENU_EVENT_TRAY_ACTIVATED;

/// Exact C-ABI POD size in bytes of [`DesktopMenuCapabilities`].
pub const DESKTOP_MENU_CAPABILITIES_REPR_C_LEN: usize = 4;

const _: () = {
    assert!(size_of::<DesktopMenuCapabilities>() == DESKTOP_MENU_CAPABILITIES_REPR_C_LEN);
    assert!(offset_of!(DesktopMenuCapabilities, has_app_menu_bar) == 0);
    assert!(offset_of!(DesktopMenuCapabilities, has_window_menu_bar) == 1);
    assert!(offset_of!(DesktopMenuCapabilities, has_native_context_menu) == 2);
    assert!(offset_of!(DesktopMenuCapabilities, has_system_tray) == 3);
};

/// Direct typed desktop-menu push event decoded from `DirectEventHub` or emitted in-process.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DesktopMenuEvent {
    MenuAction {
        source: MenuEventSource,
        window_id: u64,
        item_id: u32,
    },
    ContextMenuClosed {
        request_id: u64,
    },
    TrayActivated {
        tray_id: u32,
        trigger: TrayTrigger,
        x: f32,
        y: f32,
    },
}

/// Typed discriminant for `NVE_MOD_DESKTOP_MENU_SERVICE_ID` push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nve_abi::ReprEnum)]
pub enum DesktopMenuEventKind {
    MenuAction = 1,
    ContextMenuClosed = 2,
    TrayActivated = 3,
}

const _: () = {
    assert!(DesktopMenuEventKind::MenuAction as u32 == EVENT_MENU_ACTION);
    assert!(DesktopMenuEventKind::ContextMenuClosed as u32 == EVENT_CONTEXT_MENU_CLOSED);
    assert!(DesktopMenuEventKind::TrayActivated as u32 == EVENT_TRAY_ACTIVATED);
};

impl DesktopMenuEvent {
    /// Parses a `NVE_MOD_DESKTOP_MENU_SERVICE_ID` Direct-FFI push event into [`DesktopMenuEvent`].
    #[inline]
    pub fn read_direct(event_id: u32, payload: &[u8]) -> Option<Self> {
        match DesktopMenuEventKind::try_from_u32(event_id)? {
            DesktopMenuEventKind::MenuAction => decode_desktop_menu_menu_action(payload).ok().map(
                |ev| Self::MenuAction {
                    source: ev.source,
                    window_id: ev.window_id,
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
                        x: ev.x,
                        y: ev.y,
                    }
                })
            }
        }
    }
}

/// Direct typed in-process backend for desktop menu bars, native context menus, and system tray.
pub trait DesktopMenuBackend: Send + Sync {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError>;
    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError>;
    fn set_window_menu(&self, window_id: u64, items: Vec<MenuItemSpec>) -> Result<(), ServiceError>;
    fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError>;
    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError>;
    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError>;
    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError>;
}

impl ServiceSlot for dyn DesktopMenuBackend {
    const SLOT: ServiceSlotId = SLOT_DESKTOP_MENU;
}

struct OwnedBackendAdapter<B: DesktopMenuBackend + ?Sized>(Arc<B>);

impl<B: DesktopMenuBackend + ?Sized> generated::DesktopMenuBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, NveModStatus> {
        self.0.capabilities().map_err(NveModStatus::from)
    }

    #[inline]
    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), NveModStatus> {
        self.0.set_app_menu(items).map_err(NveModStatus::from)
    }

    #[inline]
    fn set_window_menu(&self, window_id: u64, items: Vec<MenuItemSpec>) -> Result<(), NveModStatus> {
        self.0
            .set_window_menu(window_id, items)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn update_item(&self, patch: MenuItemPatch) -> Result<(), NveModStatus> {
        self.0.update_item(patch).map_err(NveModStatus::from)
    }

    #[inline]
    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), NveModStatus> {
        self.0.show_context_menu(req).map_err(NveModStatus::from)
    }

    #[inline]
    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), NveModStatus> {
        self.0.set_tray_icon(spec).map_err(NveModStatus::from)
    }

    #[inline]
    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), NveModStatus> {
        self.0.remove_tray_icon(tray_id).map_err(NveModStatus::from)
    }
}

/// Boxes any [`DesktopMenuBackend`] into a Direct-First C-ABI [`NveModDesktopMenuHostOps`] table.
pub fn box_desktop_menu_backend_host_ops<B: DesktopMenuBackend + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModDesktopMenuHostOps> {
    box_desktop_menu_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

#[derive(Debug, Default)]
struct MemoryDesktopMenuState {
    capabilities: DesktopMenuCapabilities,
    app_menu: Vec<MenuItemSpec>,
    window_menus: BTreeMap<u64, Vec<MenuItemSpec>>,
    context_requests: Vec<ContextMenuRequest>,
    tray_icons: BTreeMap<u32, TrayIconSpec>,
    /// O(1) lookup index (`item_id -> storage location(s)`) maintained deterministically across
    /// app, window, and tray menus without silent overwrites when an `item_id` is reused.
    item_index: HashMap<u32, ItemLocations>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuItemLocation {
    App(usize),
    Window(u64, usize),
    Tray(u32, usize),
}

#[derive(Debug, Clone)]
struct ItemLocations {
    first: MenuItemLocation,
    extra: Vec<MenuItemLocation>,
}

impl ItemLocations {
    #[inline]
    const fn single(loc: MenuItemLocation) -> Self {
        Self {
            first: loc,
            extra: Vec::new(),
        }
    }

    #[inline]
    fn push(&mut self, loc: MenuItemLocation) {
        self.extra.push(loc);
    }
}

/// Deterministic in-memory [`DesktopMenuBackend`] for headless tests, SSR, and simulation.
#[derive(Debug)]
pub struct MemoryDesktopMenu {
    state: Mutex<MemoryDesktopMenuState>,
}

impl Default for MemoryDesktopMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryDesktopMenu {
    /// Creates an in-memory backend advertising full desktop capabilities.
    pub fn new() -> Self {
        Self::with_capabilities(DesktopMenuCapabilities {
            has_app_menu_bar: true,
            has_window_menu_bar: true,
            has_native_context_menu: true,
            has_system_tray: true,
        })
    }

    /// Creates an in-memory backend advertising explicit capability flags.
    pub fn with_capabilities(capabilities: DesktopMenuCapabilities) -> Self {
        Self {
            state: Mutex::new(MemoryDesktopMenuState {
                capabilities,
                ..MemoryDesktopMenuState::default()
            }),
        }
    }

    pub fn app_menu(&self) -> Vec<MenuItemSpec> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .app_menu
            .clone()
    }

    pub fn window_menu(&self, window_id: u64) -> Option<Vec<MenuItemSpec>> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .window_menus
            .get(&window_id)
            .cloned()
    }

    pub fn context_requests(&self) -> Vec<ContextMenuRequest> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .context_requests
            .clone()
    }

    pub fn tray_icon(&self, tray_id: u32) -> Option<TrayIconSpec> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tray_icons
            .get(&tray_id)
            .cloned()
    }

    pub fn tray_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tray_icons
            .len()
    }

    /// Simulates a user clicking a menu item and emits `menu_action` onto `sink`.
    pub fn simulate_menu_action(
        &self,
        sink: NveDirectEventSink,
        target: SurfaceToken,
        source: MenuEventSource,
        window_id: u64,
        item_id: u32,
    ) -> NveModStatus {
        emit_desktop_menu_menu_action(sink, target, source, window_id, item_id)
    }

    /// Simulates a context menu closing and emits `context_menu_closed` onto `sink`.
    pub fn simulate_context_menu_closed(
        &self,
        sink: NveDirectEventSink,
        target: SurfaceToken,
        request_id: u64,
    ) -> NveModStatus {
        emit_desktop_menu_context_menu_closed(sink, target, request_id)
    }

    /// Simulates clicking a system tray icon and emits `tray_activated` onto `sink`.
    pub fn simulate_tray_activated(
        &self,
        sink: NveDirectEventSink,
        target: SurfaceToken,
        tray_id: u32,
        trigger: TrayTrigger,
        x: f32,
        y: f32,
    ) -> NveModStatus {
        emit_desktop_menu_tray_activated(sink, target, tray_id, trigger, x, y)
    }
}

fn index_insert(index: &mut HashMap<u32, ItemLocations>, id: u32, loc: MenuItemLocation) {
    match index.get_mut(&id) {
        Some(existing) => existing.push(loc),
        None => {
            index.insert(id, ItemLocations::single(loc));
        }
    }
}

fn rebuild_index(st: &mut MemoryDesktopMenuState) {
    st.item_index.clear();
    for (idx, item) in st.app_menu.iter().enumerate() {
        index_insert(&mut st.item_index, item.id, MenuItemLocation::App(idx));
    }
    for (&wid, items) in &st.window_menus {
        for (idx, item) in items.iter().enumerate() {
            index_insert(
                &mut st.item_index,
                item.id,
                MenuItemLocation::Window(wid, idx),
            );
        }
    }
    for (&tid, spec) in &st.tray_icons {
        for (idx, item) in spec.menu_items.iter().enumerate() {
            index_insert(
                &mut st.item_index,
                item.id,
                MenuItemLocation::Tray(tid, idx),
            );
        }
    }
}

fn apply_patch_ref(item: &mut MenuItemSpec, patch: &MenuItemPatch) {
    if let Some(ref label) = patch.label {
        item.label.clone_from(label);
    }
    if let Some(enabled) = patch.enabled {
        item.enabled = enabled;
    }
    if let Some(checked) = patch.checked {
        item.checked = checked;
    }
}

fn apply_patch_at(st: &mut MemoryDesktopMenuState, loc: MenuItemLocation, patch: &MenuItemPatch) -> bool {
    let target = match loc {
        MenuItemLocation::App(idx) => st.app_menu.get_mut(idx),
        MenuItemLocation::Window(wid, idx) => {
            st.window_menus.get_mut(&wid).and_then(|v| v.get_mut(idx))
        }
        MenuItemLocation::Tray(tid, idx) => st
            .tray_icons
            .get_mut(&tid)
            .and_then(|spec| spec.menu_items.get_mut(idx)),
    };
    if let Some(item) = target {
        apply_patch_ref(item, patch);
        true
    } else {
        false
    }
}

impl DesktopMenuBackend for MemoryDesktopMenu {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities)
    }

    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_app_menu_bar {
            return Err(ServiceError::Unsupported);
        }
        st.app_menu = items;
        rebuild_index(&mut st);
        Ok(())
    }

    fn set_window_menu(&self, window_id: u64, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_window_menu_bar {
            return Err(ServiceError::Unsupported);
        }
        st.window_menus.insert(window_id, items);
        rebuild_index(&mut st);
        Ok(())
    }

    fn update_item(&self, patch: MenuItemPatch) -> Result<(), ServiceError> {
        validate_menu_item_patch(&patch).map_err(ServiceError::from)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(locs) = st.item_index.get(&patch.item_id) else {
            return Err(ServiceError::NotFound);
        };
        let first = locs.first;
        if locs.extra.is_empty() {
            return if apply_patch_at(&mut st, first, &patch) {
                Ok(())
            } else {
                Err(ServiceError::NotFound)
            };
        }
        let extra = locs.extra.clone();
        let mut updated = apply_patch_at(&mut st, first, &patch);
        for loc in extra {
            updated |= apply_patch_at(&mut st, loc, &patch);
        }
        if updated {
            Ok(())
        } else {
            Err(ServiceError::NotFound)
        }
    }

    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
        validate_context_menu_request(&req).map_err(ServiceError::from)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_native_context_menu {
            return Err(ServiceError::Unsupported);
        }
        st.context_requests.push(req);
        Ok(())
    }

    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        validate_tray_icon_spec(&spec).map_err(ServiceError::from)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_system_tray {
            return Err(ServiceError::Unsupported);
        }
        st.tray_icons.insert(spec.tray_id, spec);
        rebuild_index(&mut st);
        Ok(())
    }

    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        validate_tray_id(tray_id).map_err(ServiceError::from)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_system_tray {
            return Err(ServiceError::Unsupported);
        }
        if st.tray_icons.remove(&tray_id).is_none() {
            return Err(ServiceError::NotFound);
        }
        rebuild_index(&mut st);
        Ok(())
    }
}
