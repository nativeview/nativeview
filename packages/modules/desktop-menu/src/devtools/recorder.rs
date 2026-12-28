//! State mirror, bounded activation log, and trigger dispatcher for `"nv.desktop_menu"`.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvDirectEventSink, SurfaceToken};

use crate::{
    emit_desktop_menu_menu_action, DesktopMenuEvent, DesktopMenuEventKind, MemoryDesktopMenu, MenuEventSource,
    MenuItemKind, MenuItemSpec, TrayIconSpec,
};

/// Default bounded ring-buffer capacity for recorded menu/tray activation events.
pub const DEFAULT_MENU_LOG_CAPACITY: usize = 256;

impl DesktopMenuEventKind {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MenuAction => "menu_action",
            Self::ContextMenuClosed => "context_menu_closed",
            Self::TrayActivated => "tray_activated",
            Self::TrayAvailabilityChanged => "tray_availability_changed",
        }
    }

    #[inline]
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::MenuAction => "ACTION",
            Self::ContextMenuClosed => "CTX_CLOSE",
            Self::TrayActivated => "TRAY",
            Self::TrayAvailabilityChanged => "TRAY_AVAIL",
        }
    }
}

/// Typed desktop menu item identifier (`#[repr(transparent)]` over `u32`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct MenuItemId(pub u32);

impl MenuItemId {
    /// Returns the underlying `u32` menu item identifier.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the underlying `u32` menu item identifier.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for MenuItemId {
    #[inline(always)]
    fn from(id: u32) -> Self {
        Self(id)
    }
}

impl core::fmt::Display for MenuItemId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Typed surface or tray target identifier carried in [`MenuTriggerInfo`]
/// (`#[repr(transparent)]` over `u32`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct MenuSurfaceId(pub u32);

impl MenuSurfaceId {
    /// Returns the underlying `u32` surface/tray identifier.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the underlying `u32` surface/tray identifier.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for MenuSurfaceId {
    #[inline(always)]
    fn from(id: u32) -> Self {
        Self(id)
    }
}

impl core::fmt::Display for MenuSurfaceId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// One activation/lifecycle event stored in [`DesktopMenuDevToolsRecorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopMenuLogEntry {
    pub seq: u64,
    pub kind: DesktopMenuEventKind,
    pub source: Option<MenuEventSource>,
    pub item_id: Option<MenuItemId>,
    pub label: String,
    pub simulated: bool,
    pub detail: String,
}

/// Snapshot of active desktop menus & tray icons.
#[derive(Debug, Clone, Default)]
pub struct MenusSnapshot {
    pub app_menu: Vec<MenuItemSpec>,
    pub window_menus: Vec<(u32, Vec<MenuItemSpec>)>,
    pub tray_icons: Vec<TrayIconSpec>,
}

/// Result returned when [`DesktopMenuDevToolsRecorder::trigger_item`] fires an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuTriggerInfo {
    pub seq: u64,
    pub item_id: MenuItemId,
    pub source: MenuEventSource,
    pub surface_id: MenuSurfaceId,
    pub label: String,
}

type TriggerCallback = Arc<dyn Fn(DesktopMenuEvent) + Send + Sync>;

struct RecorderInner {
    capacity: usize,
    next_seq: u64,
    revision: u64,
    memory_backend: Option<Arc<MemoryDesktopMenu>>,
    app_menu: Vec<MenuItemSpec>,
    window_menus: BTreeMap<u32, Vec<MenuItemSpec>>,
    tray_icons: BTreeMap<u32, TrayIconSpec>,
    log: VecDeque<DesktopMenuLogEntry>,
    on_trigger: Option<TriggerCallback>,
    event_sink: Option<(NvDirectEventSink, SurfaceToken)>,
}

impl nativeview_abi::RevDequeState for RecorderInner {
    type Entry = DesktopMenuLogEntry;
    fn deque_and_rev_mut(&mut self) -> (&mut VecDeque<DesktopMenuLogEntry>, &mut u64) {
        (&mut self.log, &mut self.revision)
    }
}

/// Thread-safe state mirror, event log, and trigger dispatcher for the desktop-menu DevTools plugin.
#[derive(Clone)]
pub struct DesktopMenuDevToolsRecorder {
    inner: Arc<Mutex<RecorderInner>>,
}

impl Default for DesktopMenuDevToolsRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopMenuDevToolsRecorder {
    /// Creates an empty recorder with [`DEFAULT_MENU_LOG_CAPACITY`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_MENU_LOG_CAPACITY)
    }

    /// Creates an empty recorder retaining at most `capacity` (clamped to `>= 1`) log entries.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Arc::new(Mutex::new(RecorderInner {
                capacity: cap,
                next_seq: 1,
                revision: 1,
                memory_backend: None,
                app_menu: Vec::new(),
                window_menus: BTreeMap::new(),
                tray_icons: BTreeMap::new(),
                log: VecDeque::with_capacity(cap.min(64)),
                on_trigger: None,
                event_sink: None,
            })),
        }
    }

    /// Creates a recorder automatically reflecting a live [`MemoryDesktopMenu`] backend.
    #[must_use]
    pub fn from_memory(backend: Arc<MemoryDesktopMenu>) -> Self {
        let rec = Self::new();
        rec.attach_memory(backend);
        rec
    }

    /// Attaches a live [`MemoryDesktopMenu`] whose app/window/tray menus are read dynamically.
    pub fn attach_memory(&self, backend: Arc<MemoryDesktopMenu>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.memory_backend = Some(backend);
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Registers a real activation callback invoked whenever DevTools simulates an item click.
    pub fn set_on_trigger(&self, cb: impl Fn(DesktopMenuEvent) + Send + Sync + 'static) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.on_trigger = Some(Arc::new(cb));
    }

    /// Attaches a Direct-FFI [`NvDirectEventSink`] that also receives simulated `menu_action` pushes.
    pub fn set_event_sink(&self, sink: Option<(NvDirectEventSink, SurfaceToken)>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.event_sink = sink;
    }

    /// Updates the mirrored application menu bar items (when not attached to a `MemoryDesktopMenu`).
    pub fn set_app_menu(&self, items: Vec<MenuItemSpec>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.app_menu = items;
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Updates a mirrored per-window menu bar.
    pub fn set_window_menu(&self, surface_id: u32, items: Vec<MenuItemSpec>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.window_menus.insert(surface_id, items);
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Updates or inserts a mirrored tray icon and its menu items.
    pub fn set_tray_icon(&self, spec: TrayIconSpec) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.tray_icons.insert(spec.tray_id, spec);
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Removes a mirrored tray icon by `tray_id`.
    pub fn remove_tray_icon(&self, tray_id: u32) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.tray_icons.remove(&tray_id);
        guard.revision = guard.revision.wrapping_add(1);
    }

    /// Records a real incoming [`DesktopMenuEvent`] into the bounded activation log.
    pub fn record_event(&self, event: DesktopMenuEvent) -> u64 {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let label = match event {
            DesktopMenuEvent::MenuAction { item_id, .. } => {
                find_item_label_locked(&guard, item_id).unwrap_or_else(|| format!("item #{item_id}"))
            }
            DesktopMenuEvent::ContextMenuClosed { request_id } => format!("request #{request_id}"),
            DesktopMenuEvent::TrayActivated { tray_id, .. } => format!("tray #{tray_id}"),
            DesktopMenuEvent::TrayAvailabilityChanged { available } => {
                if available {
                    "tray available".to_owned()
                } else {
                    "tray unavailable".to_owned()
                }
            }
        };
        push_event_locked(&mut guard, event, label, false)
    }

    /// Simulates activating menu item `item_id`: validates item existence/enabled state, logs the
    /// activation, invokes the registered `on_trigger` callback, and emits to `event_sink` if set.
    pub fn trigger_item(&self, item_id: u32) -> Result<MenuTriggerInfo, String> {
        let (info, event, cb, sink) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let found = find_triggerable_item_locked(&guard, item_id)?;
            let event = DesktopMenuEvent::MenuAction {
                source: found.source,
                surface_id: found.surface_id,
                item_id,
            };
            let seq = push_event_locked(&mut guard, event, found.label.clone(), true);
            let info = MenuTriggerInfo {
                seq,
                item_id: MenuItemId(item_id),
                source: found.source,
                surface_id: MenuSurfaceId(found.surface_id),
                label: found.label,
            };
            (info, event, guard.on_trigger.clone(), guard.event_sink)
        };

        if let Some(cb) = cb {
            cb(event);
        }
        if let Some((sink, target)) = sink
            && !target.is_null()
        {
            let _ = emit_desktop_menu_menu_action(
                sink,
                target,
                info.source,
                info.surface_id.0,
                info.item_id.0,
            );
        }
        Ok(info)
    }

    /// Returns a consistent snapshot of active app menu, window menus, and tray icons.
    pub fn menus_snapshot(&self) -> MenusSnapshot {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        snapshot_menus_locked(&guard)
    }

    /// Returns all currently retained log entries in oldest-to-newest order.
    pub fn log(&self) -> Vec<DesktopMenuLogEntry> {
        nativeview_abi::clone_deque_entries(&nativeview_abi::lock_unpoison(&self.inner).log)
    }

    /// Clears the activation event log.
    pub fn clear_log(&self) {
        nativeview_abi::clear_rev_mutex(&self.inner);
    }

    /// Monotonic revision bumped on recorder mutations.
    pub fn revision(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revision
    }
}

struct LocatedMenuItem {
    source: MenuEventSource,
    surface_id: u32,
    label: String,
}

pub(super) fn menu_item_kind_str(kind: MenuItemKind) -> &'static str {
    match kind {
        MenuItemKind::Action => "action",
        MenuItemKind::Submenu => "submenu",
        MenuItemKind::Separator => "separator",
        MenuItemKind::Checkbox => "checkbox",
        MenuItemKind::Radio => "radio",
        MenuItemKind::Predefined => "predefined",
    }
}

pub(super) const fn menu_item_kind_badge(kind: MenuItemKind) -> &'static str {
    match kind {
        MenuItemKind::Action => "ACTION",
        MenuItemKind::Submenu => "SUBMENU",
        MenuItemKind::Separator => "SEPARATOR",
        MenuItemKind::Checkbox => "CHECKBOX",
        MenuItemKind::Radio => "RADIO",
        MenuItemKind::Predefined => "PREDEFINED",
    }
}

pub(super) fn menu_source_str(source: MenuEventSource) -> &'static str {
    match source {
        MenuEventSource::AppMenuBar => "app_menu",
        MenuEventSource::WindowMenuBar => "window_menu",
        MenuEventSource::ContextMenu => "context_menu",
        MenuEventSource::TrayMenu => "tray_menu",
    }
}

pub(super) fn item_display_label(item: &MenuItemSpec) -> String {
    if !item.label.is_empty() {
        return item.label.clone();
    }
    match item.kind {
        MenuItemKind::Separator => "---".to_owned(),
        MenuItemKind::Predefined => format!("{:?}", item.role),
        _ => format!("item #{}", item.id),
    }
}

pub(super) fn is_triggerable_item(item: &MenuItemSpec) -> bool {
    item.enabled && !matches!(item.kind, MenuItemKind::Separator | MenuItemKind::Submenu)
}

fn snapshot_menus_locked(guard: &RecorderInner) -> MenusSnapshot {
    if let Some(ref mem) = guard.memory_backend {
        MenusSnapshot {
            app_menu: mem.app_menu(),
            window_menus: mem.window_menus(),
            tray_icons: mem.tray_icons(),
        }
    } else {
        MenusSnapshot {
            app_menu: guard.app_menu.clone(),
            window_menus: guard
                .window_menus
                .iter()
                .map(|(&sid, items)| (sid, items.clone()))
                .collect(),
            tray_icons: guard.tray_icons.values().cloned().collect(),
        }
    }
}

fn find_item_label_locked(guard: &RecorderInner, item_id: u32) -> Option<String> {
    let snap = snapshot_menus_locked(guard);
    if let Some(item) = snap.app_menu.iter().find(|i| i.id == item_id) {
        return Some(item_display_label(item));
    }
    for (_, items) in &snap.window_menus {
        if let Some(item) = items.iter().find(|i| i.id == item_id) {
            return Some(item_display_label(item));
        }
    }
    for tray in &snap.tray_icons {
        if let Some(item) = tray.menu_items.iter().find(|i| i.id == item_id) {
            return Some(item_display_label(item));
        }
    }
    None
}

fn validate_located(
    item: &MenuItemSpec,
    source: MenuEventSource,
    surface_id: u32,
) -> Result<LocatedMenuItem, String> {
    if matches!(item.kind, MenuItemKind::Separator | MenuItemKind::Submenu) {
        return Err(format!(
            "menu item #{} ({}) cannot be triggered directly",
            item.id,
            menu_item_kind_str(item.kind)
        ));
    }
    if !item.enabled {
        return Err(format!("menu item #{} is disabled", item.id));
    }
    Ok(LocatedMenuItem {
        source,
        surface_id,
        label: item_display_label(item),
    })
}

fn find_triggerable_item_locked(
    guard: &RecorderInner,
    item_id: u32,
) -> Result<LocatedMenuItem, String> {
    let snap = snapshot_menus_locked(guard);
    if let Some(item) = snap.app_menu.iter().find(|i| i.id == item_id) {
        return validate_located(item, MenuEventSource::AppMenuBar, 0);
    }
    for (sid, items) in &snap.window_menus {
        if let Some(item) = items.iter().find(|i| i.id == item_id) {
            return validate_located(item, MenuEventSource::WindowMenuBar, *sid);
        }
    }
    for tray in &snap.tray_icons {
        if let Some(item) = tray.menu_items.iter().find(|i| i.id == item_id) {
            return validate_located(item, MenuEventSource::TrayMenu, tray.tray_id);
        }
    }
    Err(format!("menu item #{item_id} not found"))
}

fn push_event_locked(
    guard: &mut RecorderInner,
    event: DesktopMenuEvent,
    label: String,
    simulated: bool,
) -> u64 {
    let seq = guard.next_seq;
    guard.next_seq = guard.next_seq.wrapping_add(1).max(1);
    let (kind, source, item_id, detail) = match event {
        DesktopMenuEvent::MenuAction {
            source,
            surface_id,
            item_id,
        } => (
            DesktopMenuEventKind::MenuAction,
            Some(source),
            Some(item_id),
            format!("{} · surface={surface_id}", menu_source_str(source)),
        ),
        DesktopMenuEvent::ContextMenuClosed { request_id } => (
            DesktopMenuEventKind::ContextMenuClosed,
            Some(MenuEventSource::ContextMenu),
            None,
            format!("request_id={request_id}"),
        ),
        DesktopMenuEvent::TrayActivated {
            tray_id, trigger, ..
        } => (
            DesktopMenuEventKind::TrayActivated,
            Some(MenuEventSource::TrayMenu),
            None,
            format!("tray={tray_id} · {trigger:?}"),
        ),
        DesktopMenuEvent::TrayAvailabilityChanged { available } => (
            DesktopMenuEventKind::TrayAvailabilityChanged,
            None,
            None,
            format!("available={available}"),
        ),
    };
    if guard.log.len() == guard.capacity {
        guard.log.pop_front();
    }
    guard.log.push_back(DesktopMenuLogEntry {
        seq,
        kind,
        source,
        item_id: item_id.map(MenuItemId),
        label,
        simulated,
        detail,
    });
    guard.revision = guard.revision.wrapping_add(1);
    seq
}
