//! Platform-native-first [`ContextMenu`] consuming `InteractionEvent::ContextMenu` (unified
//! across right-click, touch long-press, Menu key, and Shift+F10).
//!
//! When a [`NativeContextMenuProvider`] is registered in reactive context via
//! [`provide_native_context_menu_provider`] (for example bridging `nativeview-desktop-menu`'s
//! `show_context_menu` and `DesktopMenuEvent::{MenuAction, ContextMenuClosed}` through
//! [`NativeContextMenuDispatcher`]) and returns `true`, [`ContextMenu`] delegates to the OS popup
//! menu and delivers item selection (`on_select`) and dismissal (`on_open_change(false)`) through
//! [`NativeContextMenuCallbacks`]. When no native provider is active or the provider declines, it
//! falls back seamlessly to the shared accessible top-layer menu panel.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_reactive::{
    create_effect, current_scope_id, current_surface_waker, has_current_runtime, provide_context,
    register_drain_hook, try_use_context, untrack, Callback, CopyProp, LocalSignal,
};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_view::{component, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, View};

use crate::components::interactive::use_instance_id;
use crate::components::overlays::close::use_close_latch_with;
use crate::components::overlays::dropdown::{build_menu_panel, MenuItem, MenuPanelConfig};
use crate::focus::{FocusableEntry, Orientation, RovingFocus};
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, ContextMenuRecipe, ContextMenuRecipeProps,
    ContextMenuSlots,
};

static NEXT_CONTEXT_MENU_REQ_ID: AtomicU64 = AtomicU64::new(1);

/// One item passed to a [`NativeContextMenuProvider`] (1-based `native_item_id = index + 1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeContextMenuItem {
    /// Stable application-defined action identifier.
    pub id: String,
    /// Localized display label shown in the OS menu.
    pub label: String,
    /// When `true`, the item is rendered disabled and cannot be invoked.
    pub disabled: bool,
    /// When `true`, hints destructive styling where supported by the OS.
    pub destructive: bool,
}

/// Request delivered to [`NativeContextMenuProvider::show_context_menu`].
#[derive(Debug, Clone, PartialEq)]
pub struct NativeContextMenuRequest {
    /// Monotonic identifier correlating dismissal callbacks with this menu open.
    pub request_id: u64,
    /// Surface identifier on which the context menu was invoked.
    pub surface_id: u32,
    /// Horizontal anchor coordinate in surface-local logical pixels.
    pub x: f32,
    /// Vertical anchor coordinate in surface-local logical pixels.
    pub y: f32,
    /// Ordered menu items to display.
    pub items: Vec<NativeContextMenuItem>,
}

/// Completion callbacks delivered by a [`NativeContextMenuProvider`] when the OS popup menu
/// invokes an action or closes.
pub struct NativeContextMenuCallbacks {
    on_select: Box<dyn Fn(&str)>,
    on_close: Box<dyn Fn()>,
    closed: Cell<bool>,
}

impl NativeContextMenuCallbacks {
    /// Creates a new callback pair delivering item selection and dismissal events.
    pub fn new(on_select: impl Fn(&str) + 'static, on_close: impl Fn() + 'static) -> Self {
        Self {
            on_select: Box::new(on_select),
            on_close: Box::new(on_close),
            closed: Cell::new(false),
        }
    }

    /// Delivers the selected [`MenuItem::id`] to `ContextMenu`'s `on_select` callback.
    pub fn select(&self, item_id: &str) {
        (self.on_select)(item_id);
    }

    /// Signals dismissal to `ContextMenu`'s `on_open_change(false)` callback (idempotent).
    pub fn close(&self) {
        if !self.closed.replace(true) {
            (self.on_close)();
        }
    }
}

/// Pluggable host/module provider for OS-native context menus.
///
/// Return `true` when a native OS popup menu was opened and will report selection / dismissal via
/// `callbacks`; return `false` to fall back to the in-scene top-layer popover panel.
pub trait NativeContextMenuProvider: 'static {
    /// Displays an OS-native context menu for `request`, returning `true` if handled natively.
    fn show_context_menu(
        &self,
        request: NativeContextMenuRequest,
        callbacks: NativeContextMenuCallbacks,
    ) -> bool;
}

/// Provides a [`NativeContextMenuProvider`] in the current reactive scope so nested
/// [`ContextMenu`] components delegate to native OS context menus automatically.
pub fn provide_native_context_menu_provider(provider: impl NativeContextMenuProvider) {
    provide_context::<Rc<dyn NativeContextMenuProvider>>(Rc::new(provider));
}

struct PendingNativeMenu {
    request_id: u64,
    surface_id: u32,
    items: Vec<(String, bool)>,
    callbacks: NativeContextMenuCallbacks,
}

/// Stateful router for native context-menu events (`MenuAction` + `ContextMenuClosed`), keyed by
/// `surface_id` / `request_id` with 1-based native item IDs (`native_item_id = idx + 1`).
#[derive(Default)]
pub struct NativeContextMenuDispatcher {
    pending: RefCell<Option<PendingNativeMenu>>,
}

impl NativeContextMenuDispatcher {
    /// Creates an empty native context-menu dispatcher with no active request.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an active native popup menu request, closing any previously pending menu first.
    pub fn register_pending(
        &self,
        request: &NativeContextMenuRequest,
        callbacks: NativeContextMenuCallbacks,
    ) {
        let prev = self.pending.borrow_mut().replace(PendingNativeMenu {
            request_id: request.request_id,
            surface_id: request.surface_id,
            items: request
                .items
                .iter()
                .map(|it| (it.id.clone(), it.disabled))
                .collect(),
            callbacks,
        });
        if let Some(old) = prev {
            old.callbacks.close();
        }
    }

    /// Routes a `MenuAction` event (`surface_id`, 1-based `native_item_id`) to the active menu's
    /// `on_select` callback. Returns `true` if a matching enabled item was dispatched.
    pub fn dispatch_menu_action(&self, surface_id: u32, native_item_id: u32) -> bool {
        let idx = match native_item_id.checked_sub(1) {
            Some(i) => i as usize,
            None => return false,
        };
        let borrow = self.pending.borrow();
        let Some(active) = borrow.as_ref() else {
            return false;
        };
        if active.surface_id != surface_id {
            return false;
        }
        let Some((id, disabled)) = active.items.get(idx) else {
            return false;
        };
        if *disabled {
            return false;
        }
        active.callbacks.select(id);
        true
    }

    /// Routes a `ContextMenuClosed` event (`request_id`) to the active menu's `on_open_change(false)`
    /// callback and clears pending state. Returns `true` if `request_id` matched.
    pub fn dispatch_context_menu_closed(&self, request_id: u64) -> bool {
        let matched = {
            let mut borrow = self.pending.borrow_mut();
            if borrow.as_ref().is_some_and(|p| p.request_id == request_id) {
                borrow.take()
            } else {
                None
            }
        };
        if let Some(pending) = matched {
            pending.callbacks.close();
            true
        } else {
            false
        }
    }
}

/// Resolves a 1-based native `item_id` back to its [`MenuItem::id`].
#[must_use]
pub fn menu_item_id_from_native(items: &[MenuItem], native_item_id: u32) -> Option<&str> {
    let idx = native_item_id.checked_sub(1)? as usize;
    items.get(idx).map(|it| it.id.as_str())
}

/// Accessible context-menu trigger wrapper: listens for `on_context_menu` (right-click, touch
/// long-press, Menu key, Shift+F10), delegates to [`NativeContextMenuProvider`] when provided,
/// and falls back cleanly to an anchored top-layer popover menu (`role="menu"`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ContextMenu(
    items: Prop<Vec<MenuItem>>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ContextMenuSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let items_copy = items.into_copy();
    let disabled_copy = disabled.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ContextMenuSlots {
        root: slot_root,
        trigger: slot_trigger,
        content: slot_content,
        item: slot_item,
        item_label: slot_item_label,
    } = slots;
    let resolve_cm = move || {
        let props = ContextMenuRecipeProps::default();
        match recipe_theme {
            Some(sig) => sig.with(|rt| (rt.context_menu)(&props)),
            None => ContextMenuRecipe.resolve_slots(&props),
        }
    };
    let native_provider = try_use_context::<Rc<dyn NativeContextMenuProvider>>();
    let waker = current_surface_waker();

    enum QueuedNativeEvent {
        Select(String),
        Close,
    }
    let queued_native: Rc<RefCell<Vec<QueuedNativeEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let drain_queue = Rc::clone(&queued_native);
    let _ = register_drain_hook(current_scope_id(), move || {
        let pending = std::mem::take(&mut *drain_queue.borrow_mut());
        for ev in pending {
            match ev {
                QueuedNativeEvent::Select(id) => {
                    if let Some(cb) = on_select {
                        let _ = cb.try_call(id);
                    }
                }
                QueuedNativeEvent::Close => {
                    if let Some(cb) = on_open_change {
                        let _ = cb.try_call(false);
                    }
                }
            }
        }
    });

    let fallback_open = LocalSignal::new(false);
    let anchor_point = LocalSignal::new(Option::<Rect>::None);

    let roving = LocalSignal::new(untrack(|| {
        items_copy.with(|list| {
            let entries: Vec<FocusableEntry> = list
                .iter()
                .map(|it| FocusableEntry::disabled(it.id.clone(), it.disabled))
                .collect();
            RovingFocus::with_items(Orientation::Vertical, entries)
        })
    }));

    create_effect(move || {
        items_copy.with(|list| {
            let entries: Vec<FocusableEntry> = list
                .iter()
                .map(|it| FocusableEntry::disabled(it.id.clone(), it.disabled))
                .collect();
            let differs = roving.with_untracked(|rv| rv.items() != entries.as_slice());
            if differs {
                roving.with_mut(|rv| rv.set_items(entries));
            }
        });
    });

    let open_prop = CopyProp::from_derived(move || fallback_open.get());
    let latch = use_close_latch_with(open_prop, move |is_open| {
        if is_open {
            roving.with_mut(|rv| {
                if let Some(idx) = rv.first_enabled() {
                    let _ = rv.set_active_index(idx);
                }
            });
        }
    });

    let handle_open_change = Callback::new(move |next: bool| {
        let _ = fallback_open.try_set(next);
        if let Some(cb) = on_open_change {
            let _ = cb.try_call(next);
        }
    });

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-context-menu", tid_init.as_deref());
    let trigger_id = format!("{base_id}-trigger");
    let menu_id = format!("{base_id}-menu");

    let anchor_rect = CopyProp::from_derived(move || anchor_point.get());
    let pos_opts = CopyProp::from_derived(move || {
        position_options
            .get()
            .or_else(|| Some(PositionOptions::new(Placement::BottomStart).with_offset(0.0)))
    });

    let menu_view = build_menu_panel(MenuPanelConfig {
        open: open_prop,
        items: items_copy,
        roving,
        latch,
        on_select,
        on_open_change: Some(handle_open_change),
        keep_mounted: false,
        anchor_rect,
        overlay_size,
        viewport,
        position_options: pos_opts,
        base_id: base_id.clone(),
        anchor_id: trigger_id.clone(),
        menu_id,
        slot_prefix: "context-menu",
        use_context_menu_recipe: true,
        content_slot: slot_content,
        item_slot: slot_item,
        item_label_slot: slot_item_label,
    });

    Node::new()
        .test_id(base_id)
        .data_slot("context-menu")
        .with(with)
        .class(move || {
            merge_slot_and_class(resolve_cm().root, slot_root.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(
            Node::new()
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .data_slot("context-menu-trigger")
                .class(move || resolve_cm().trigger.merge(slot_trigger.clone()))
                .on_context_menu(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let ev = cx.event();
                    let (x, y) = (ev.x(), ev.y());
                    let surface_id = ev.surface().raw();
                    let showed_native = native_provider.as_ref().is_some_and(|provider| {
                        if !x.is_finite() || !y.is_finite() {
                            return false;
                        }
                        let req_items = untrack(|| {
                            items_copy.with(|list| {
                                list.iter()
                                    .map(|it| NativeContextMenuItem {
                                        id: it.id.clone(),
                                        label: it.label.clone(),
                                        disabled: it.disabled,
                                        destructive: it.destructive,
                                    })
                                    .collect::<Vec<_>>()
                            })
                        });
                        if req_items.is_empty() {
                            return false;
                        }
                        let request = NativeContextMenuRequest {
                            request_id: NEXT_CONTEXT_MENU_REQ_ID.fetch_add(1, Ordering::Relaxed),
                            surface_id,
                            x,
                            y,
                            items: req_items,
                        };
                        let q_select = Rc::clone(&queued_native);
                        let q_close = Rc::clone(&queued_native);
                        let w_select = waker.clone();
                        let w_close = waker.clone();
                        let callbacks = NativeContextMenuCallbacks::new(
                            move |item_id| {
                                if has_current_runtime() {
                                    if let Some(cb) = on_select {
                                        let _ = cb.try_call(item_id.to_owned());
                                    }
                                } else {
                                    q_select
                                        .borrow_mut()
                                        .push(QueuedNativeEvent::Select(item_id.to_owned()));
                                    w_select.wake();
                                }
                            },
                            move || {
                                if has_current_runtime() {
                                    if let Some(cb) = on_open_change {
                                        let _ = cb.try_call(false);
                                    }
                                } else {
                                    q_close.borrow_mut().push(QueuedNativeEvent::Close);
                                    w_close.wake();
                                }
                            },
                        );
                        provider.show_context_menu(request, callbacks)
                    });
                    if showed_native {
                        let _ = fallback_open.try_set(false);
                        if let Some(cb) = on_open_change {
                            let _ = cb.try_call(true);
                        }
                    } else {
                        let _ = anchor_point.try_set(Some(Rect::new(x, y, 1.0, 1.0)));
                        let _ = handle_open_change.try_call(true);
                    }
                })
                .child(children),
        )
        .child(menu_view)
}
