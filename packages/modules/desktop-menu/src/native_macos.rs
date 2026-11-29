//! macOS AppKit `NSMenu` / `NSStatusItem` implementation via `nve_host_services::apple_objc`.
//!
//! Zero external crates (`muda` / `tray-icon` banned by `[INV:desktop-zero-gtk3-muda-tray-icon]`).
//! All AppKit mutations and teardown marshal onto the main thread (`isMainThread` fast path +
//! `dispatch_sync_f` / main-queue cleanup), event sinks are owned per instance behind an `Arc<Mutex<Option<_>>>`
//! guard invalidated on `Drop`, and context menus dispatch asynchronously onto the main queue.

#[path = "native_macos_menu.rs"]
mod menu;
#[path = "native_macos_objc.rs"]
mod objc;

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use nve_abi::{NveDirectEventSink, SurfaceToken};
use nve_host_services::apple_objc::{
    cls, msg_id0, nsstring_from_str, sel, with_autorelease_pool, Id,
};
use nve_host_services::ServiceError;

use crate::{
    emit_desktop_menu_context_menu_closed, validate_context_menu_request, validate_menu_item_patch,
    validate_menu_items, validate_tray_icon_spec, validate_tray_id, ContextMenuRequest,
    DesktopMenuCapabilities, MenuEventSource, MenuItemPatch, MenuItemSpec, TrayIconSpec,
};
use menu::{
    build_ns_menu, run_teardown_on_main, shared_objc_target, snapshot_sink, target_registry,
    teardown_trampoline, OwnedMenu, OwnedTray, SinkSlot, TeardownPayload,
};
use objc::{
    create_ns_image_rgba, dispatch_async_f, is_main_thread, msg_bool0, msg_id_f64, msg_isize_u64,
    msg_popup_menu, msg_rect0, msg_void_bool1, msg_void_id1, msg_void_isize1, msg_void_sel1,
    on_main_thread_sync, retain_id, NsPoint, _dispatch_main_q, NS_EVENT_MASK_LEFT_MOUSE_UP,
    NS_EVENT_MASK_RIGHT_MOUSE_UP,
};

struct NativeMacState {
    app_menu: Option<OwnedMenu>,
    trays: HashMap<u32, OwnedTray>,
}

/// macOS AppKit desktop menu & status-item backend.
pub struct PlatformDesktopMenu {
    sink: SinkSlot,
    state: Arc<Mutex<NativeMacState>>,
}

impl std::fmt::Debug for PlatformDesktopMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformDesktopMenu").finish()
    }
}

impl Drop for PlatformDesktopMenu {
    fn drop(&mut self) {
        // Immediately prevent any pending async context-menu block or AppKit callback from
        // emitting through a stale `sink_ctx`.
        *self.sink.lock().unwrap_or_else(|e| e.into_inner()) = None;

        let payload = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let app_menu = st.app_menu.take();
            let trays: Vec<OwnedTray> = st.trays.drain().map(|(_, v)| v).collect();
            TeardownPayload { app_menu, trays }
        };
        if payload.app_menu.is_none() && payload.trays.is_empty() {
            return;
        }
        if is_main_thread() {
            run_teardown_on_main(payload);
        } else {
            // Unregister menu/tray dispatch pointers immediately so no late callback fires even
            // before the main queue drains, then release AppKit handles strictly on the main queue.
            {
                let mut reg = target_registry().lock().unwrap_or_else(|e| e.into_inner());
                if let Some(ref m) = payload.app_menu {
                    for ptr in &m.item_ptrs {
                        reg.items.remove(ptr);
                    }
                }
                for t in &payload.trays {
                    if t.button_ptr != 0 {
                        reg.tray_buttons.remove(&t.button_ptr);
                    }
                    if let Some(ref m) = t.menu {
                        for ptr in &m.item_ptrs {
                            reg.items.remove(ptr);
                        }
                    }
                }
            }
            let raw = Box::into_raw(Box::new(payload)).cast::<c_void>();
            // SAFETY: Transfers owned handles to the main GCD queue for safe AppKit teardown.
            unsafe {
                dispatch_async_f(&_dispatch_main_q, raw, teardown_trampoline);
            }
        }
    }
}

impl PlatformDesktopMenu {
    pub fn new(event_sink: NveDirectEventSink) -> Self {
        Self {
            sink: Arc::new(Mutex::new(Some(event_sink))),
            state: Arc::new(Mutex::new(NativeMacState {
                app_menu: None,
                trays: HashMap::new(),
            })),
        }
    }

    pub fn set_event_sink(&self, event_sink: NveDirectEventSink) {
        let mut guard = self.sink.lock().unwrap_or_else(|e| e.into_inner());
        *guard = if event_sink.emit_fn.is_some() {
            Some(event_sink)
        } else {
            None
        };
    }

    pub fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        Ok(DesktopMenuCapabilities {
            has_app_menu_bar: true,
            has_window_menu_bar: false,
            has_native_context_menu: true,
            has_system_tray: true,
        })
    }

    pub fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        validate_menu_items(&items).map_err(ServiceError::from)?;
        let sink = Arc::clone(&self.sink);
        let state = Arc::clone(&self.state);
        on_main_thread_sync(move || {
            with_autorelease_pool(|| {
                let built = build_ns_menu(&items, MenuEventSource::AppMenuBar, 0, &sink)?;
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(mut old) = st.app_menu.take() {
                    old.release_all_on_main();
                }
                // SAFETY: Runs on the AppKit main thread inside an active autorelease pool.
                unsafe {
                    let ns_app = msg_id0(cls(b"NSApplication\0"), sel(b"sharedApplication\0"));
                    if !ns_app.is_null() {
                        msg_void_id1(ns_app, sel(b"setMainMenu:\0"), built.root as Id);
                    }
                }
                st.app_menu = Some(built);
                Ok(())
            })
        })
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
        let state = Arc::clone(&self.state);
        on_main_thread_sync(move || {
            with_autorelease_pool(|| {
                let st = state.lock().unwrap_or_else(|e| e.into_inner());
                let mut targets: Vec<usize> = Vec::with_capacity(2);
                if let Some(ptr) = st
                    .app_menu
                    .as_ref()
                    .and_then(|m| m.items.get(&patch.item_id).copied())
                {
                    targets.push(ptr);
                }
                for tray in st.trays.values() {
                    if let Some(ptr) = tray
                        .menu
                        .as_ref()
                        .and_then(|m| m.items.get(&patch.item_id).copied())
                    {
                        targets.push(ptr);
                    }
                }
                if targets.is_empty() {
                    return Err(ServiceError::NotFound);
                }
                // SAFETY: Every pointer in `targets` is a retained `NSMenuItem*` mutated on main.
                unsafe {
                    for item_ptr in targets {
                        let item = item_ptr as Id;
                        if let Some(ref label) = patch.label {
                            let ns_label = nsstring_from_str(label);
                            if !ns_label.is_null() {
                                msg_void_id1(item, sel(b"setTitle:\0"), ns_label);
                                let sub = msg_id0(item, sel(b"submenu\0"));
                                if !sub.is_null() {
                                    msg_void_id1(sub, sel(b"setTitle:\0"), ns_label);
                                }
                            }
                        }
                        if let Some(enabled) = patch.enabled {
                            msg_void_bool1(item, sel(b"setEnabled:\0"), enabled);
                        }
                        if let Some(checked) = patch.checked {
                            msg_void_isize1(item, sel(b"setState:\0"), if checked { 1 } else { 0 });
                        }
                    }
                }
                Ok(())
            })
        })
    }

    pub fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
        validate_context_menu_request(&req).map_err(ServiceError::from)?;
        let sink = Arc::clone(&self.sink);
        let raw = Box::into_raw(Box::new((req, sink))).cast::<c_void>();
        // SAFETY: Dispatches asynchronously onto the main GCD queue; `run_context_menu_on_main`
        // reclaims `raw` and checks the `SinkSlot` guard before touching AppKit or emitting.
        unsafe {
            dispatch_async_f(&_dispatch_main_q, raw, run_context_menu_on_main);
        }
        Ok(())
    }

    pub fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        validate_tray_icon_spec(&spec).map_err(ServiceError::from)?;
        let sink = Arc::clone(&self.sink);
        let state = Arc::clone(&self.state);
        on_main_thread_sync(move || {
            with_autorelease_pool(|| {
                let built_menu = if spec.menu_items.is_empty() {
                    None
                } else {
                    Some(build_ns_menu(&spec.menu_items, MenuEventSource::TrayMenu, 0, &sink)?)
                };
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                let entry = if let Some(existing) = st.trays.get_mut(&spec.tray_id) {
                    if let Some(mut old_menu) = existing.menu.take() {
                        old_menu.release_all_on_main();
                    }
                    existing
                } else {
                    // SAFETY: Allocates `NSStatusItem` on the AppKit main thread inside an autorelease pool.
                    let status_item = unsafe {
                        let bar = msg_id0(cls(b"NSStatusBar\0"), sel(b"systemStatusBar\0"));
                        if bar.is_null() {
                            0usize
                        } else {
                            let item = msg_id_f64(bar, sel(b"statusItemWithLength:\0"), -1.0);
                            if item.is_null() { 0usize } else { retain_id(item) as usize }
                        }
                    };
                    if status_item == 0 {
                        if let Some(mut m) = built_menu {
                            m.release_all_on_main();
                        }
                        return Err(ServiceError::Unsupported);
                    }
                    st.trays.entry(spec.tray_id).or_insert(OwnedTray {
                        status_item,
                        button_ptr: 0,
                        menu: None,
                    })
                };

                // SAFETY: Updates retained `NSStatusItem` on the main thread inside an autorelease pool.
                unsafe {
                    let status_item = entry.status_item as Id;
                    let button = msg_id0(status_item, sel(b"button\0"));
                    if !button.is_null() {
                        let btn_ptr = button as usize;
                        if entry.button_ptr != 0 && entry.button_ptr != btn_ptr {
                            target_registry()
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .tray_buttons
                                .remove(&entry.button_ptr);
                        }
                        entry.button_ptr = btn_ptr;
                        target_registry()
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .tray_buttons
                            .insert(btn_ptr, Arc::clone(&sink));

                        let tip = nsstring_from_str(&spec.tooltip);
                        if !tip.is_null() {
                            msg_void_id1(button, sel(b"setToolTip:\0"), tip);
                        }
                        if !spec.icon_rgba.is_empty() {
                            let img = create_ns_image_rgba(
                                spec.icon_width,
                                spec.icon_height,
                                &spec.icon_rgba,
                                spec.is_template,
                            );
                            if !img.is_null() {
                                msg_void_id1(button, sel(b"setImage:\0"), img);
                            }
                        } else {
                            msg_void_id1(button, sel(b"setImage:\0"), std::ptr::null_mut());
                        }
                        msg_void_isize1(button, sel(b"setTag:\0"), spec.tray_id as isize);
                        if built_menu.is_none() {
                            msg_void_id1(button, sel(b"setTarget:\0"), shared_objc_target());
                            msg_void_sel1(button, sel(b"setAction:\0"), sel(b"nveOnTrayButton:\0"));
                            msg_isize_u64(
                                button,
                                sel(b"sendActionOn:\0"),
                                NS_EVENT_MASK_LEFT_MOUSE_UP | NS_EVENT_MASK_RIGHT_MOUSE_UP,
                            );
                        } else {
                            msg_void_id1(button, sel(b"setTarget:\0"), std::ptr::null_mut());
                            msg_void_sel1(button, sel(b"setAction:\0"), std::ptr::null_mut());
                        }
                    }
                    let menu_id = built_menu
                        .as_ref()
                        .map_or(std::ptr::null_mut(), |m| m.root as Id);
                    msg_void_id1(status_item, sel(b"setMenu:\0"), menu_id);
                }
                entry.menu = built_menu;
                Ok(())
            })
        })
    }

    pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        validate_tray_id(tray_id).map_err(ServiceError::from)?;
        let state = Arc::clone(&self.state);
        on_main_thread_sync(move || {
            with_autorelease_pool(|| {
                let mut removed = {
                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                    st.trays.remove(&tray_id).ok_or(ServiceError::NotFound)?
                };
                removed.release_all_on_main();
                Ok(())
            })
        })
    }
}

extern "C" fn run_context_menu_on_main(ctx: *mut c_void) {
    // SAFETY: `ctx` came from `Box::into_raw` in `show_context_menu`.
    let (req, sink_slot) =
        unsafe { *Box::from_raw(ctx.cast::<(ContextMenuRequest, SinkSlot)>()) };
    if snapshot_sink(&sink_slot).is_none() {
        return;
    }
    with_autorelease_pool(|| {
        let Ok(mut built) =
            build_ns_menu(&req.items, MenuEventSource::ContextMenu, req.window_id, &sink_slot)
        else {
            if let Some(sink) = snapshot_sink(&sink_slot) {
                let _ = emit_desktop_menu_context_menu_closed(
                    sink,
                    SurfaceToken::NULL,
                    req.request_id,
                );
            }
            return;
        };
        // SAFETY: Runs on the main queue inside an active autorelease pool with valid `NSMenu`.
        unsafe {
            let ns_app = msg_id0(cls(b"NSApplication\0"), sel(b"sharedApplication\0"));
            let key_win = if ns_app.is_null() {
                std::ptr::null_mut()
            } else {
                msg_id0(ns_app, sel(b"keyWindow\0"))
            };
            let content_view = if key_win.is_null() {
                std::ptr::null_mut()
            } else {
                msg_id0(key_win, sel(b"contentView\0"))
            };
            let pt = if !content_view.is_null() {
                let bounds = msg_rect0(content_view, sel(b"bounds\0"));
                let flipped = msg_bool0(content_view, sel(b"isFlipped\0"));
                NsPoint {
                    x: f64::from(req.x),
                    y: if flipped {
                        f64::from(req.y)
                    } else {
                        (bounds.size.height - f64::from(req.y)).max(0.0)
                    },
                }
            } else {
                NsPoint {
                    x: f64::from(req.x),
                    y: f64::from(req.y),
                }
            };
            let _ = msg_popup_menu(
                built.root as Id,
                sel(b"popUpMenuPositioningItem:atLocation:inView:\0"),
                std::ptr::null_mut(),
                pt,
                content_view,
            );
        }
        built.release_all_on_main();
        if let Some(sink) = snapshot_sink(&sink_slot) {
            let _ = emit_desktop_menu_context_menu_closed(sink, SurfaceToken::NULL, req.request_id);
        }
    });
}
