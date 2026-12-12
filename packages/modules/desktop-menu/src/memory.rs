//! Deterministic in-memory [`DesktopMenuBackend`] for headless tests, SSR, and simulation.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};

use crate::{
    emit_desktop_menu_context_menu_closed, emit_desktop_menu_menu_action,
    emit_desktop_menu_tray_activated, emit_desktop_menu_tray_availability_changed,
    validate_context_menu_request, validate_menu_item_patch, validate_menu_items,
    validate_tray_icon_patch, validate_tray_icon_spec, validate_tray_id, BarEdge,
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities, MenuEventSource,
    MenuItemPatch, MenuItemSpec, TrayAnchorRect, TrayIconPatch, TrayIconSpec, TrayTrigger,
};

#[derive(Debug, Default)]
struct MemoryDesktopMenuState {
    capabilities: DesktopMenuCapabilities,
    app_menu: Vec<MenuItemSpec>,
    window_menus: BTreeMap<u32, Vec<MenuItemSpec>>,
    context_requests: Vec<ContextMenuRequest>,
    last_context_surface: Option<SurfaceToken>,
    tray_icons: BTreeMap<u32, TrayIconSpec>,
    tray_anchors: BTreeMap<u32, TrayAnchorRect>,
    /// O(1) lookup index (`item_id -> storage location(s)`) maintained deterministically across
    /// app, window, and tray menus without silent overwrites when an `item_id` is reused.
    item_index: HashMap<u32, ItemLocations>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuItemLocation {
    App(usize),
    Window(u32, usize),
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
            has_tray_title: true,
            has_tray_anchor_rect: true,
            has_tray_split_clicks: true,
            reserved: 0,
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

    pub fn window_menu(&self, surface_id: u32) -> Option<Vec<MenuItemSpec>> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .window_menus
            .get(&surface_id)
            .cloned()
    }

    pub fn context_requests(&self) -> Vec<ContextMenuRequest> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .context_requests
            .clone()
    }

    pub fn last_context_surface(&self) -> Option<SurfaceToken> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_context_surface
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

    /// Returns a cloned snapshot of all registered per-window menus `(surface_id, items)`.
    pub fn window_menus(&self) -> Vec<(u32, Vec<MenuItemSpec>)> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .window_menus
            .iter()
            .map(|(&sid, items)| (sid, items.clone()))
            .collect()
    }

    /// Returns a cloned snapshot of all registered tray icons in `tray_id` order.
    pub fn tray_icons(&self) -> Vec<TrayIconSpec> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tray_icons
            .values()
            .cloned()
            .collect()
    }

    /// Overrides the simulated [`TrayAnchorRect`] returned by `get_tray_anchor_rect` for `tray_id`.
    pub fn set_tray_anchor_rect(&self, tray_id: u32, anchor: TrayAnchorRect) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tray_anchors
            .insert(tray_id, anchor);
    }

    /// Simulates a user clicking a menu item and emits `menu_action` onto `sink`.
    pub fn simulate_menu_action(
        &self,
        sink: NvDirectEventSink,
        target: SurfaceToken,
        source: MenuEventSource,
        surface_id: u32,
        item_id: u32,
    ) -> NvModStatus {
        emit_desktop_menu_menu_action(sink, target, source, surface_id, item_id)
    }

    /// Simulates a context menu closing and emits `context_menu_closed` onto `sink`.
    pub fn simulate_context_menu_closed(
        &self,
        sink: NvDirectEventSink,
        target: SurfaceToken,
        request_id: u64,
    ) -> NvModStatus {
        emit_desktop_menu_context_menu_closed(sink, target, request_id)
    }

    /// Simulates clicking a system tray icon and emits `tray_activated` onto `sink`.
    pub fn simulate_tray_activated(
        &self,
        sink: NvDirectEventSink,
        target: SurfaceToken,
        tray_id: u32,
        trigger: TrayTrigger,
        anchor: TrayAnchorRect,
    ) -> NvModStatus {
        emit_desktop_menu_tray_activated(sink, target, tray_id, trigger, anchor)
    }

    /// Simulates a retained `tray_availability_changed` event onto `sink`.
    pub fn simulate_tray_availability_changed(
        &self,
        sink: NvDirectEventSink,
        target: SurfaceToken,
        available: bool,
    ) -> NvModStatus {
        emit_desktop_menu_tray_availability_changed(sink, target, available)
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
    for (&sid, items) in &st.window_menus {
        for (idx, item) in items.iter().enumerate() {
            index_insert(
                &mut st.item_index,
                item.id,
                MenuItemLocation::Window(sid, idx),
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

fn apply_patch_at(
    st: &mut MemoryDesktopMenuState,
    loc: MenuItemLocation,
    patch: &MenuItemPatch,
) -> bool {
    let target = match loc {
        MenuItemLocation::App(idx) => st.app_menu.get_mut(idx),
        MenuItemLocation::Window(sid, idx) => {
            st.window_menus.get_mut(&sid).and_then(|v| v.get_mut(idx))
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

fn default_memory_anchor(tray_id: u32) -> TrayAnchorRect {
    TrayAnchorRect {
        x: 100.0 + (tray_id as f32) * 28.0,
        y: 0.0,
        width: 24.0,
        height: 22.0,
        scale_factor: 2.0,
        display_id: 1,
        bar_edge: BarEdge::Top,
        is_exact: true,
        reserved0: 0,
        reserved1: 0,
    }
}

impl DesktopMenuBackend for MemoryDesktopMenu {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, nativeview_abi::NvModStatus> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .capabilities)
    }

    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), nativeview_abi::NvModStatus> {
        validate_menu_items(&items)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_app_menu_bar {
            return Err(nativeview_abi::NvModStatus::Unsupported);
        }
        st.app_menu = items;
        rebuild_index(&mut st);
        Ok(())
    }

    fn set_window_menu(
        &self,
        surface_id: u32,
        items: Vec<MenuItemSpec>,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_menu_items(&items)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_window_menu_bar {
            return Err(nativeview_abi::NvModStatus::Unsupported);
        }
        st.window_menus.insert(surface_id, items);
        rebuild_index(&mut st);
        Ok(())
    }

    fn update_item(&self, patch: MenuItemPatch) -> Result<(), nativeview_abi::NvModStatus> {
        validate_menu_item_patch(&patch)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(locs) = st.item_index.get(&patch.item_id) else {
            return Err(nativeview_abi::NvModStatus::NotFound);
        };
        let first = locs.first;
        if locs.extra.is_empty() {
            return if apply_patch_at(&mut st, first, &patch) {
                Ok(())
            } else {
                Err(nativeview_abi::NvModStatus::NotFound)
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
            Err(nativeview_abi::NvModStatus::NotFound)
        }
    }

    fn show_context_menu(
        &self,
        req: ContextMenuRequest,
    ) -> Result<(), nativeview_abi::NvModStatus> {
        validate_context_menu_request(&req)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_native_context_menu {
            return Err(nativeview_abi::NvModStatus::Unsupported);
        }
        st.last_context_surface = Some(SurfaceToken::new(
            nativeview_abi::SurfaceId::from_raw_or_null(req.surface_id),
            0,
        ));
        st.context_requests.push(req);
        Ok(())
    }

    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), nativeview_abi::NvModStatus> {
        validate_tray_icon_spec(&spec)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_system_tray {
            return Err(nativeview_abi::NvModStatus::Unsupported);
        }
        let tid = spec.tray_id;
        st.tray_icons.insert(tid, spec);
        st.tray_anchors
            .entry(tid)
            .or_insert_with(|| default_memory_anchor(tid));
        rebuild_index(&mut st);
        Ok(())
    }

    fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), nativeview_abi::NvModStatus> {
        validate_tray_icon_patch(&patch)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_system_tray {
            return Err(nativeview_abi::NvModStatus::Unsupported);
        }
        let Some(spec) = st.tray_icons.get_mut(&patch.tray_id) else {
            return Err(nativeview_abi::NvModStatus::NotFound);
        };
        if let Some(title) = patch.title {
            spec.title = title;
        }
        if let Some(tooltip) = patch.tooltip {
            spec.tooltip = tooltip;
        }
        if let Some(visible) = patch.visible {
            spec.visible = visible;
        }
        Ok(())
    }

    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), nativeview_abi::NvModStatus> {
        validate_tray_id(tray_id)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_system_tray {
            return Err(nativeview_abi::NvModStatus::Unsupported);
        }
        if st.tray_icons.remove(&tray_id).is_none() {
            return Err(nativeview_abi::NvModStatus::NotFound);
        }
        st.tray_anchors.remove(&tray_id);
        rebuild_index(&mut st);
        Ok(())
    }

    fn get_tray_anchor_rect(
        &self,
        tray_id: u32,
    ) -> Result<Option<TrayAnchorRect>, nativeview_abi::NvModStatus> {
        validate_tray_id(tray_id)?;
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.capabilities.has_system_tray {
            return Err(nativeview_abi::NvModStatus::Unsupported);
        }
        let Some(spec) = st.tray_icons.get(&tray_id) else {
            return Err(nativeview_abi::NvModStatus::NotFound);
        };
        if !spec.visible || !st.capabilities.has_tray_anchor_rect {
            return Ok(None);
        }
        Ok(st.tray_anchors.get(&tray_id).copied())
    }
}
