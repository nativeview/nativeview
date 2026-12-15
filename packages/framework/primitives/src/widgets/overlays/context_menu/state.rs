//! Reactive state, native spec/deferred synthesis, roving focus, focus restoration, and keyboard
//! dispatch for [`super`] (`context_menu`).

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_context_menu::{
    ContextMenuDeferred, ContextMenuItem, ContextMenuSpec, DeferredResolution, PreviewConfig,
};
#[cfg(feature = "overlays")]
use nativeview_engine::LayoutRect;
#[cfg(feature = "overlays")]
use nativeview_reactive::ReadSignal;
use nativeview_reactive::{try_use_context, untrack, Callback, CopyProp, LocalSignal};
use nativeview_store::ValidatedEvent;
use nativeview_view::{ControlledSignal, EventCx, NodeRef};

use crate::focus::{
    current_focused_id, notify_focus_scope, use_focus_scope, FocusScope, FocusableEntry,
    Orientation, RovingFocus,
};
#[cfg(feature = "overlays")]
use crate::hover_corridor::{CorridorConfig, HoverCorridorController};
use crate::overlay::CloseLatch;
use crate::presentation::PresentationMode;

#[cfg(feature = "overlays")]
use super::corridor::PendingHover;

/// Lifecycle state for a [`super::Deferred`] async menu element (`UIDeferredMenuElement`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeferredState {
    /// Not yet requested (menu has not opened).
    #[default]
    Idle,
    /// Menu opened; asynchronous provider is loading items.
    Loading,
    /// Items resolved and ready to display.
    Ready,
    /// Provider failed to load items.
    Error,
}

#[derive(Clone)]
pub(super) struct MenuEntry {
    pub id: String,
    pub disabled: bool,
    pub hidden: bool,
    pub on_activate: Callback<()>,
    pub submenu_id: Option<String>,
    pub open_submenu: Option<Callback<()>>,
}

#[derive(Clone)]
pub(super) struct MenuLevelContext {
    pub roving: LocalSignal<RovingFocus>,
    pub items: Rc<RefCell<Vec<MenuEntry>>>,
    pub open_sub: LocalSignal<Option<String>>,
    pub parent_close_sub: Option<Callback<()>>,
    #[cfg(feature = "overlays")]
    pub corridor: HoverCorridorController,
    #[cfg(feature = "overlays")]
    pub pending_hover: Rc<RefCell<Option<PendingHover>>>,
    #[cfg(feature = "overlays")]
    pub commit_pending: Callback<()>,
    #[cfg(feature = "overlays")]
    pub active_sub_trigger_rect: Rc<RefCell<Option<ReadSignal<Option<LayoutRect>>>>>,
    #[cfg(feature = "overlays")]
    pub active_sub_content_rect: Rc<RefCell<Option<ReadSignal<Option<LayoutRect>>>>>,
    #[cfg(feature = "overlays")]
    pub active_sub_level: Rc<RefCell<Option<MenuLevelContext>>>,
}

impl MenuLevelContext {
    pub fn new(parent_close_sub: Option<Callback<()>>) -> Self {
        let roving = LocalSignal::new(RovingFocus::new(Orientation::Vertical));
        let open_sub = LocalSignal::new(None);
        #[cfg(feature = "overlays")]
        let pending_hover: Rc<RefCell<Option<PendingHover>>> = Rc::new(RefCell::new(None));
        #[cfg(feature = "overlays")]
        let commit_pending = {
            let pending_cb = Rc::clone(&pending_hover);
            Callback::new(move |()| {
                let pending = pending_cb.borrow_mut().take();
                if let Some(h) = pending {
                    let _ = roving.try_write(|r| {
                        let _ = r.set_active_id(&h.item_id);
                    });
                    if let Some(open_cb) = h.open_sub_on_hover {
                        let key = h.submenu_id.unwrap_or(h.item_id);
                        let _ = open_sub.try_set(Some(key));
                        let _ = open_cb.try_call(());
                    } else if untrack(|| open_sub.get()).is_some() {
                        let _ = open_sub.try_set(None);
                    }
                }
            })
        };
        Self {
            roving,
            items: Rc::new(RefCell::new(Vec::new())),
            open_sub,
            parent_close_sub,
            #[cfg(feature = "overlays")]
            corridor: HoverCorridorController::new(CorridorConfig::default()),
            #[cfg(feature = "overlays")]
            pending_hover,
            #[cfg(feature = "overlays")]
            commit_pending,
            #[cfg(feature = "overlays")]
            active_sub_trigger_rect: Rc::new(RefCell::new(None)),
            #[cfg(feature = "overlays")]
            active_sub_content_rect: Rc::new(RefCell::new(None)),
            #[cfg(feature = "overlays")]
            active_sub_level: Rc::new(RefCell::new(None)),
        }
    }

    pub fn sync_roving(&self) {
        let entries: Vec<FocusableEntry> = self
            .items
            .borrow()
            .iter()
            .filter(|e| !e.hidden)
            .map(|e| FocusableEntry::disabled(e.id.clone(), e.disabled))
            .collect();
        let _ = self.roving.try_write(|r| {
            let prev_id = r.active_id().map(str::to_owned);
            r.set_items(entries);
            if let Some(id) = prev_id {
                if r.set_active_id(&id).is_none()
                    && let Some(first) = r.first_enabled()
                {
                    let _ = r.set_active_index(first);
                }
            } else if let Some(first) = r.first_enabled() {
                let _ = r.set_active_index(first);
            }
        });
    }

    pub fn register_item(&self, entry: MenuEntry) {
        {
            let mut list = self.items.borrow_mut();
            if let Some(existing) = list.iter_mut().find(|e| e.id == entry.id) {
                *existing = entry;
            } else {
                list.push(entry);
            }
        }
        self.sync_roving();
    }

    /// Updates `disabled` and `hidden` flags in-place without reordering `self.items`.
    pub fn update_item_flags(&self, id: &str, disabled: bool, hidden: bool) {
        let changed = {
            let mut list = self.items.borrow_mut();
            if let Some(existing) = list.iter_mut().find(|e| e.id == id) {
                if existing.disabled != disabled || existing.hidden != hidden {
                    existing.disabled = disabled;
                    existing.hidden = hidden;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if changed {
            self.sync_roving();
        }
    }

    pub fn unregister_item(&self, id: &str) {
        {
            let mut list = self.items.borrow_mut();
            list.retain(|e| e.id != id);
        }
        self.sync_roving();
    }

    pub fn set_active(&self, id: &str) {
        let _ = self.roving.try_write(|r| {
            let _ = r.set_active_id(id);
        });
    }

    pub fn focus_first(&self) {
        let _ = self.roving.try_write(|r| {
            if let Some(idx) = r.first_enabled() {
                let _ = r.set_active_index(idx);
            }
        });
    }

    pub fn activate_id(&self, id: &str) -> bool {
        let cb = {
            let list = self.items.borrow();
            list.iter()
                .find(|e| e.id == id && !e.disabled && !e.hidden)
                .map(|e| e.on_activate)
        };
        if let Some(cb) = cb {
            let _ = cb.try_call(());
            true
        } else {
            false
        }
    }

    pub fn open_submenu_for(&self, id: &str) -> bool {
        let target = {
            let list = self.items.borrow();
            list.iter()
                .find(|e| e.id == id && !e.disabled && !e.hidden)
                .and_then(|e| e.open_submenu.map(|cb| (e.submenu_id.clone(), cb)))
        };
        if let Some((sub_id, cb)) = target {
            let _ = self.open_sub.try_set(sub_id.or_else(|| Some(id.to_owned())));
            let _ = cb.try_call(());
            true
        } else {
            false
        }
    }
}

#[derive(Clone)]
pub(super) struct SubmenuContext {
    pub id: String,
    pub open: LocalSignal<bool>,
    pub level: MenuLevelContext,
    #[cfg(feature = "overlays")]
    pub parent_level: Option<MenuLevelContext>,
    #[cfg(feature = "overlays")]
    pub trigger_ref: NodeRef,
    #[cfg(feature = "overlays")]
    pub trigger_rect: ReadSignal<Option<LayoutRect>>,
    #[cfg(feature = "overlays")]
    pub content_ref: NodeRef,
    #[cfg(feature = "overlays")]
    pub content_rect: ReadSignal<Option<LayoutRect>>,
}

#[derive(Clone)]
pub(super) struct ContextMenuContext {
    pub open: ControlledSignal<bool>,
    pub latch: CloseLatch,
    pub disabled: CopyProp<bool>,
    pub presentation: LocalSignal<PresentationMode>,
    pub anchor_point: LocalSignal<Option<(f32, f32)>>,
    pub spec: CopyProp<Option<ContextMenuSpec>>,
    pub deferred_prop: CopyProp<Option<ContextMenuDeferred>>,
    pub deferred_entries: LocalSignal<(u32, Vec<DeferredResolution>)>,
    pub deferred_handlers: Rc<RefCell<Vec<(u32, Callback<()>)>>>,
    pub preview_config: CopyProp<Option<PreviewConfig>>,
    pub preview_node: NodeRef,
    pub aux_preview_node: NodeRef,
    pub content_id: String,
    pub trigger_id: LocalSignal<String>,
    pub return_focus_id: LocalSignal<Option<String>>,
    pub focus_scope: Option<LocalSignal<FocusScope>>,
    pub label: CopyProp<Option<Cow<'static, str>>>,
    pub on_action: Option<Callback<u32>>,
    pub on_deferred_request: Option<Callback<u32>>,
    pub on_will_open: Option<Callback<()>>,
    pub on_did_open: Option<Callback<()>>,
    pub on_will_close: Option<Callback<()>>,
    pub on_did_close: Option<Callback<()>>,
    pub on_preview_press: Option<Callback<()>>,
}

impl ContextMenuContext {
    #[inline]
    pub fn is_native(&self) -> bool {
        matches!(
            self.presentation.get(),
            PresentationMode::Native | PresentationMode::NativePopup
        )
    }

    pub fn restore_focus(&self) {
        let prev = untrack(|| self.return_focus_id.get());
        let _ = self.return_focus_id.try_set(None);
        if let Some(prev_id) = prev {
            if let Some(scope_sig) = self.focus_scope {
                let _ = scope_sig.try_write(|scope| {
                    scope.register(&prev_id);
                    let _ = scope.focus(&prev_id);
                });
            }
            notify_focus_scope(&prev_id);
        }
    }

    pub fn set_open(&self, next: bool) {
        if next {
            if !untrack(|| self.open.get()) {
                let prev = current_focused_id().or_else(|| Some(untrack(|| self.trigger_id.get())));
                let _ = self.return_focus_id.try_set(prev);
                if let Some(cb) = self.on_will_open {
                    let _ = cb.try_call(());
                }
                self.open.set(true);
                if untrack(|| self.open.get()) {
                    if let Some(cb) = self.on_did_open {
                        let _ = cb.try_call(());
                    }
                } else {
                    let _ = self.return_focus_id.try_set(None);
                    let _ = self.anchor_point.try_set(None);
                }
            }
        } else {
            let s = self.open.clone();
            let will_close = self.on_will_close;
            let did_close = self.on_did_close;
            let ctx_close = self.clone();
            let _ = self.latch.close(move || {
                if let Some(cb) = will_close {
                    let _ = cb.try_call(());
                }
                s.set(false);
                let _ = ctx_close.anchor_point.try_set(None);
                ctx_close.clear_local_deferred();
                ctx_close.restore_focus();
                if let Some(cb) = did_close {
                    let _ = cb.try_call(());
                }
            });
        }
    }

    fn next_monotonic_rev(&self, current_local: u32) -> u32 {
        let prop_rev = untrack(|| self.deferred_prop.get()).map_or(0, |d| d.revision);
        current_local.max(prop_rev).wrapping_add(1).max(1)
    }

    pub fn resolve_deferred(&self, deferred_id: u32, items: Vec<ContextMenuItem>) {
        let next_rev = self.next_monotonic_rev(untrack(|| self.deferred_entries.with(|(r, _)| *r)));
        let _ = self.deferred_entries.try_write(|(rev, entries)| {
            *rev = next_rev;
            if let Some(slot) = entries.iter_mut().find(|e| e.deferred_id == deferred_id) {
                slot.items = items;
            } else {
                entries.push(DeferredResolution::new(deferred_id, items));
            }
        });
    }

    pub fn remove_deferred_entry(&self, deferred_id: u32) {
        let present = untrack(|| {
            self.deferred_entries
                .with(|(_, entries)| entries.iter().any(|e| e.deferred_id == deferred_id))
        });
        if !present {
            return;
        }
        let next_rev = self.next_monotonic_rev(untrack(|| self.deferred_entries.with(|(r, _)| *r)));
        let _ = self.deferred_entries.try_write(|(rev, entries)| {
            *rev = next_rev;
            entries.retain(|e| e.deferred_id != deferred_id);
        });
    }

    pub fn clear_local_deferred(&self) {
        let non_empty = untrack(|| self.deferred_entries.with(|(_, entries)| !entries.is_empty()));
        if !non_empty {
            return;
        }
        let next_rev = self.next_monotonic_rev(untrack(|| self.deferred_entries.with(|(r, _)| *r)));
        let _ = self.deferred_entries.try_write(|(rev, entries)| {
            *rev = next_rev;
            entries.clear();
        });
    }

    pub fn register_deferred_handler(&self, deferred_id: u32, cb: Callback<()>) {
        let mut list = self.deferred_handlers.borrow_mut();
        if let Some(slot) = list.iter_mut().find(|(id, _)| *id == deferred_id) {
            slot.1 = cb;
        } else {
            list.push((deferred_id, cb));
        }
    }

    pub fn unregister_deferred_handler(&self, deferred_id: u32) {
        self.deferred_handlers
            .borrow_mut()
            .retain(|(id, _)| *id != deferred_id);
    }

    pub fn dispatch_action(&self, item_id: u32) {
        if let Some(cb) = self.on_action {
            let _ = cb.try_call(item_id);
        }
    }

    pub fn dispatch_will_open(&self) {
        if let Some(cb) = self.on_will_open {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_did_open(&self) {
        if !untrack(|| self.open.get()) {
            self.open.set(true);
        }
        if let Some(cb) = self.on_did_open {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_will_close(&self) {
        if let Some(cb) = self.on_will_close {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_did_close(&self) {
        let s = self.open.clone();
        let _ = self.latch.close(move || s.set(false));
        let _ = self.anchor_point.try_set(None);
        self.clear_local_deferred();
        if let Some(cb) = self.on_did_close {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_deferred_request(&self, deferred_id: u32) {
        if let Some(cb) = self.on_deferred_request {
            let _ = cb.try_call(deferred_id);
        }
        let handler = {
            let list = self.deferred_handlers.borrow();
            list.iter()
                .find(|(id, _)| *id == deferred_id)
                .map(|(_, cb)| *cb)
        };
        if let Some(cb) = handler {
            let _ = cb.try_call(());
        }
    }

    pub fn dispatch_preview_commit(&self) {
        if let Some(cb) = self.on_preview_press {
            let _ = cb.try_call(());
        }
    }

    pub fn build_effective_spec(&self) -> ContextMenuSpec {
        let mut spec = self.spec.get().unwrap_or_default();
        let preview_node_id = self.preview_node.get();
        if let Some(mut pv) = spec.preview.or_else(|| self.preview_config.get()) {
            if pv.custom_node_id.is_none() {
                pv.custom_node_id = preview_node_id;
            }
            spec.preview = Some(pv);
        } else if let Some(nid) = preview_node_id {
            spec.preview = Some(PreviewConfig::custom(nid));
        }
        if spec.auxiliary_preview_node_id.is_none() {
            spec.auxiliary_preview_node_id = self.aux_preview_node.get();
        }
        spec
    }

    pub fn build_effective_deferred(&self) -> Option<ContextMenuDeferred> {
        let prop_def = self.deferred_prop.get();
        let (local_rev, local_entries) = self.deferred_entries.get();
        match (prop_def, local_entries.is_empty()) {
            (Some(mut base), false) => {
                base.revision = if local_rev > base.revision {
                    local_rev
                } else {
                    base.revision.wrapping_add(1).max(1)
                };
                for entry in local_entries {
                    if let Some(slot) = base
                        .entries
                        .iter_mut()
                        .find(|e| e.deferred_id == entry.deferred_id)
                    {
                        slot.items = entry.items;
                    } else {
                        base.entries.push(entry);
                    }
                }
                Some(base)
            }
            (Some(base), true) => Some(base),
            (None, false) => Some(ContextMenuDeferred::new(local_rev, local_entries)),
            (None, true) => None,
        }
    }
}

/// Captures the active [`FocusScope`] once inside `Root`.
#[inline]
pub(super) fn capture_focus_scope() -> Option<LocalSignal<FocusScope>> {
    use_focus_scope()
}

/// Shared keyboard dispatcher for root [`super::Content`] and nested [`super::SubContent`].
///
/// `Escape` is intentionally NOT intercepted here so it flows through the single close-request
/// path (`[INV:close-request-single-path]`: `OverlayFlags::CLOSE_ON_ESCAPE` + `with_overlay_close`
/// / `LaidOutScene::close_request_target()` / browser CloseWatcher).
pub(super) fn handle_menu_keydown(
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
    level: &MenuLevelContext,
    explicit_item_id: Option<&str>,
) {
    let ev = cx.event();
    if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
        return;
    }
    match ev.key() {
        key @ ("ArrowUp" | "ArrowDown" | "Home" | "End") => {
            let key = key.to_owned();
            cx.stop_propagation();
            let _ = level.roving.try_write(|r| {
                let _ = r.handle_key(&key);
            });
        }
        "ArrowRight" => {
            let target = explicit_item_id
                .map(str::to_owned)
                .or_else(|| level.roving.with_untracked(|r| r.active_id().map(str::to_owned)));
            if let Some(id) = target
                && level.open_submenu_for(&id)
            {
                cx.stop_propagation();
            }
        }
        "ArrowLeft" => {
            if let Some(close_sub) = level.parent_close_sub {
                cx.stop_propagation();
                let _ = close_sub.try_call(());
            }
        }
        k @ ("Enter" | " " | "Space") if !ev.repeat() && (k == "Enter" || !ev.shift()) => {
            let target = explicit_item_id
                .map(str::to_owned)
                .or_else(|| level.roving.with_untracked(|r| r.active_id().map(str::to_owned)));
            if let Some(id) = target {
                cx.stop_propagation();
                if explicit_item_id.is_some() {
                    level.set_active(&id);
                }
                let _ = level.activate_id(&id);
            }
        }
        _ => {}
    }
}

/// Returns the resolved [`PresentationMode`] for the enclosing [`super::Root`] context menu.
#[inline]
pub fn use_context_menu_presentation() -> PresentationMode {
    try_use_context::<ContextMenuContext>()
        .map_or(PresentationMode::Custom, |c| c.presentation.get())
}

/// Returns the active [`PreviewConfig`] for the enclosing [`super::Root`] context menu, falling
/// back to `spec.preview` when `Root::preview` is unset (matching native spec synthesis).
#[inline]
pub fn use_context_menu_preview_config() -> PreviewConfig {
    try_use_context::<ContextMenuContext>()
        .and_then(|c| {
            c.preview_config
                .get()
                .or_else(|| c.spec.get().and_then(|s| s.preview))
        })
        .unwrap_or_default()
}

/// Returns `true` when `item_id` is the active roving-focus item in the enclosing
/// [`super::Content`] or [`super::SubContent`].
#[inline]
pub fn use_context_menu_item_active(item_id: &str) -> bool {
    try_use_context::<MenuLevelContext>()
        .is_some_and(|lvl| lvl.roving.with(|r| r.active_id() == Some(item_id)))
}

/// Resolves a [`nativeview_context_menu::ContextMenuItem::Deferred`] placeholder on the enclosing
/// [`super::Root`] context menu, publishing the updated `nv.res.context_menu_deferred` resource
/// immediately to the native host leaf.
#[inline]
pub fn resolve_context_menu_deferred(deferred_id: u32, items: Vec<ContextMenuItem>) {
    if let Some(ctx) = try_use_context::<ContextMenuContext>() {
        ctx.resolve_deferred(deferred_id, items);
    }
}
