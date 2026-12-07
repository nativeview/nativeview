//! Platform-native-first [`ContextMenu`] consuming `InteractionEvent::ContextMenu` (unified
//! across right-click, touch long-press, Menu key, and Shift+F10).
//!
//! When a native `nativeview-desktop-menu` backend is available (via reactive context
//! [`provide_desktop_menu_backend`], bound `DirectHostHandle`, or process-global
//! [`DirectDesktopMenuClient`]) and advertises `has_native_context_menu`, [`ContextMenu`] opens a
//! native OS popup menu via `show_context_menu`. On Web, mobile, headless, or hosts without a
//! native context menu, it falls back seamlessly to the shared accessible top-layer menu panel
//! ([`build_menu_panel`]) anchored at the pointer / focus trigger coordinates.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::SurfaceToken;
use nativeview_desktop_menu::{
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuService, DirectDesktopMenuClient,
    MenuItemKind, MenuItemSpec, PredefinedMenuRole,
};
use nativeview_reactive::{
    create_effect, provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal,
};
use nativeview_style::TypedStyle;
use nativeview_view::{component, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, View};

use crate::components::interactive::use_instance_id;
use crate::components::overlays::close::use_close_latch_with;
use crate::components::overlays::dropdown::{build_menu_panel, MenuItem, MenuPanelConfig};
use crate::focus::{FocusableEntry, Orientation, RovingFocus};
use crate::positioning::{Placement, PositionOptions, Rect, Size, Viewport};

static NEXT_CONTEXT_MENU_REQ_ID: AtomicU64 = AtomicU64::new(1);

/// Provides a [`DesktopMenuService`] in the current reactive scope so nested [`ContextMenu`]
/// components invoke native OS context menus automatically.
pub fn provide_desktop_menu_backend(service: DesktopMenuService) {
    provide_context(service);
}

/// Converts [`MenuItem`] entries to 1-based flat [`MenuItemSpec`] items for `desktop-menu`.
#[must_use]
pub fn menu_items_to_specs(items: &[MenuItem]) -> Vec<MenuItemSpec> {
    items
        .iter()
        .enumerate()
        .map(|(idx, item)| MenuItemSpec {
            id: (idx as u32).saturating_add(1),
            parent_id: 0,
            kind: MenuItemKind::Action,
            role: PredefinedMenuRole::None,
            label: item.label.clone(),
            accelerator: String::new(),
            enabled: !item.disabled,
            checked: false,
            radio_group: 0,
        })
        .collect()
}

/// Resolves a 1-based native `desktop-menu` `item_id` back to its [`MenuItem::id`].
#[must_use]
pub fn menu_item_id_from_native(items: &[MenuItem], native_item_id: u32) -> Option<&str> {
    let idx = native_item_id.checked_sub(1)? as usize;
    items.get(idx).map(|it| it.id.as_str())
}

/// Attempts to open a native OS context menu at `(x, y)` on `surface_id` via:
/// 1. Reactive context [`DesktopMenuService`] (from [`provide_desktop_menu_backend`]),
/// 2. Bound `DirectHostHandle` (`DirectDesktopMenuClient::from_env`),
/// 3. Process-global `DirectDesktopMenuClient::from_global`.
///
/// Returns `Some(request_id)` when a native menu backend accepted the request, or `None` when
/// no native context-menu capability is available (signalling the caller to show the in-scene
/// popover fallback).
pub fn show_native_context_menu(
    surface_id: u32,
    x: f32,
    y: f32,
    items: &[MenuItem],
) -> Option<u64> {
    if items.is_empty() || !x.is_finite() || !y.is_finite() {
        return None;
    }
    let build_req = || ContextMenuRequest {
        request_id: NEXT_CONTEXT_MENU_REQ_ID.fetch_add(1, Ordering::Relaxed),
        surface_id,
        x,
        y,
        items: menu_items_to_specs(items),
    };
    if let Some(service) = try_use_context::<DesktopMenuService>() {
        if service
            .capabilities()
            .is_ok_and(|c| c.has_native_context_menu)
        {
            let req = build_req();
            let req_id = req.request_id;
            if service.show_context_menu(req).is_ok() {
                return Some(req_id);
            }
        }
        return None;
    }
    if let Some(handle) = nativeview_app::try_use_direct_host()
        && let Some(env) = handle.peek_env()
        // SAFETY: `DirectHostHandle` guarantees `env` remains valid while bound to the surface,
        // and `client` is dropped synchronously before returning.
        && let Some(client) = unsafe {
            DirectDesktopMenuClient::from_env(env, Arc::clone(handle.local_async()))
        }
        && client
            .capabilities()
            .is_ok_and(|c| c.has_native_context_menu)
    {
        let req = build_req();
        let req_id = req.request_id;
        if client.show_context_menu(req).is_ok() {
            return Some(req_id);
        }
    }
    if let Some(client) = DirectDesktopMenuClient::from_global(SurfaceToken::NULL)
        && client
            .capabilities()
            .is_ok_and(|c| c.has_native_context_menu)
    {
        let req = build_req();
        let req_id = req.request_id;
        if client.show_context_menu(req).is_ok() {
            return Some(req_id);
        }
    }
    None
}

/// Accessible context-menu trigger wrapper: listens for `on_context_menu` (right-click, touch
/// long-press, Menu key, Shift+F10), prefers native OS `desktop-menu` `show_context_menu` when
/// available, and falls back cleanly to an anchored top-layer popover menu (`role="menu"`).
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
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let items_copy = items.into_copy();
    let disabled_copy = disabled.into_copy();
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    let nv_style = nv_style.into_copy();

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
    });

    Node::new()
        .test_id(base_id)
        .with(with)
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(
            Node::new()
                .debug_id(trigger_id.clone())
                .test_id(trigger_id)
                .on_context_menu(move |cx| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let ev = cx.event();
                    let (x, y) = (ev.x(), ev.y());
                    let surface = ev.surface().raw();
                    let showed_native = untrack(|| {
                        items_copy
                            .with(|list| show_native_context_menu(surface, x, y, list).is_some())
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
