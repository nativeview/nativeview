//! macOS AppKit `NSMenu` / `NSStatusItem` implementation via `nve_host_services::apple_objc`.
//!
//! Zero external crates (`muda` / `tray-icon` banned by `[INV:desktop-zero-gtk3-muda-tray-icon]`).
//! Context menus dispatch asynchronously onto `dispatch_get_main_queue()` so `SurfaceRuntime::tick()`
//! is never blocked while an AppKit menu tracks pointer/keyboard input.

#[path = "native_macos_objc.rs"]
mod objc;

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use nve_abi::{NveDirectEventSink, SurfaceToken};
use nve_host_services::apple_objc::{
    cls, msg_id0, msg_id1, msg_isize0, nsstring_from_str, sel, with_autorelease_pool, Id, Sel,
};
use nve_host_services::ServiceError;

use crate::{
    emit_desktop_menu_context_menu_closed, emit_desktop_menu_menu_action,
    emit_desktop_menu_tray_activated, validate_context_menu_request, validate_menu_item_patch,
    validate_menu_items, validate_tray_icon_spec, validate_tray_id, ContextMenuRequest,
    DesktopMenuCapabilities, MenuEventSource, MenuItemKind, MenuItemPatch, MenuItemSpec,
    TrayIconSpec, TrayTrigger,
};
use objc::{
    class_addMethod, create_ns_image_rgba, create_ns_menu_item, dispatch_async_f, msg_bool0,
    msg_id_f64, msg_isize_u64, msg_point0, msg_popup_menu, msg_rect0, msg_void_bool1,
    msg_void_id1, msg_void_isize1, msg_void_sel1, objc_allocateClassPair, objc_registerClassPair,
    release_id, retain_id, NsPoint, _dispatch_main_q, NS_EVENT_MASK_LEFT_MOUSE_UP,
    NS_EVENT_MASK_RIGHT_MOUSE_UP, NS_EVENT_TYPE_RIGHT_MOUSE_UP,
};

#[derive(Clone, Copy)]
struct DispatchMeta {
    source: MenuEventSource,
    window_id: u64,
    item_id: u32,
    kind: MenuItemKind,
    radio_group: u16,
    parent_menu: usize,
}

struct GlobalTargetRegistry {
    sink: NveDirectEventSink,
    items: HashMap<usize, DispatchMeta>,
}

fn target_registry() -> &'static Mutex<GlobalTargetRegistry> {
    static REG: OnceLock<Mutex<GlobalTargetRegistry>> = OnceLock::new();
    REG.get_or_init(|| {
        Mutex::new(GlobalTargetRegistry {
            sink: NveDirectEventSink {
                sink_ctx: core::ptr::null_mut(),
                emit_fn: None,
            },
            items: HashMap::new(),
        })
    })
}

fn shared_objc_target() -> Id {
    static TARGET: OnceLock<usize> = OnceLock::new();
    *TARGET.get_or_init(|| {
        // SAFETY: Registers a single `NSObject` subclass once and allocates one immortal target instance.
        with_autorelease_pool(|| unsafe {
            let class_name = b"NveRustDesktopMenuTarget\0";
            let mut target_cls = cls(class_name);
            if target_cls.is_null() {
                let ns_object = cls(b"NSObject\0");
                target_cls = objc_allocateClassPair(ns_object, class_name.as_ptr().cast(), 0);
                if !target_cls.is_null() {
                    let _ = class_addMethod(
                        target_cls,
                        sel(b"nveOnMenuItem:\0"),
                        nve_on_menu_item as *const c_void,
                        c"v@:@".as_ptr(),
                    );
                    let _ = class_addMethod(
                        target_cls,
                        sel(b"nveOnTrayButton:\0"),
                        nve_on_tray_button as *const c_void,
                        c"v@:@".as_ptr(),
                    );
                    objc_registerClassPair(target_cls);
                }
            }
            if target_cls.is_null() {
                return 0;
            }
            msg_id0(msg_id0(target_cls, sel(b"alloc\0")), sel(b"init\0")) as usize
        })
    }) as Id
}

unsafe extern "C" fn nve_on_menu_item(_self: Id, _cmd: Sel, sender: Id) {
    if sender.is_null() {
        return;
    }
    let (sink, meta) = {
        let reg = target_registry().lock().unwrap_or_else(|e| e.into_inner());
        (reg.sink, reg.items.get(&(sender as usize)).copied())
    };
    let Some(meta) = meta else {
        return;
    };
    // SAFETY: `sender` is a live `NSMenuItem*` passed directly by AppKit target-action.
    unsafe {
        match meta.kind {
            MenuItemKind::Checkbox => {
                let cur = msg_isize0(sender, sel(b"state\0"));
                msg_void_isize1(sender, sel(b"setState:\0"), if cur == 0 { 1 } else { 0 });
            }
            MenuItemKind::Radio if meta.radio_group != 0 => {
                let siblings: Vec<usize> = {
                    let reg = target_registry().lock().unwrap_or_else(|e| e.into_inner());
                    reg.items
                        .iter()
                        .filter_map(|(&ptr, m)| {
                            (m.kind == MenuItemKind::Radio
                                && m.radio_group == meta.radio_group
                                && m.parent_menu == meta.parent_menu)
                                .then_some(ptr)
                        })
                        .collect()
                };
                for ptr in siblings {
                    let state = if ptr == sender as usize { 1 } else { 0 };
                    msg_void_isize1(ptr as Id, sel(b"setState:\0"), state);
                }
            }
            _ => {}
        }
    }
    let _ = emit_desktop_menu_menu_action(
        sink,
        SurfaceToken::NULL,
        meta.source,
        meta.window_id,
        meta.item_id,
    );
}

unsafe extern "C" fn nve_on_tray_button(_self: Id, _cmd: Sel, sender: Id) {
    if sender.is_null() {
        return;
    }
    let sink = target_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sink;
    // SAFETY: `sender` is a live `NSStatusBarButton*` dispatched by AppKit on the main thread.
    let (tray_id, trigger, x, y) = unsafe {
        let tray_id = u32::try_from(msg_isize0(sender, sel(b"tag\0"))).unwrap_or(0);
        let ns_app = msg_id0(cls(b"NSApplication\0"), sel(b"sharedApplication\0"));
        let ev = if ns_app.is_null() {
            std::ptr::null_mut()
        } else {
            msg_id0(ns_app, sel(b"currentEvent\0"))
        };
        let trigger = if !ev.is_null() {
            if msg_isize0(ev, sel(b"type\0")) == NS_EVENT_TYPE_RIGHT_MOUSE_UP {
                TrayTrigger::RightClick
            } else if msg_isize0(ev, sel(b"clickCount\0")) >= 2 {
                TrayTrigger::DoubleClick
            } else {
                TrayTrigger::LeftClick
            }
        } else {
            TrayTrigger::LeftClick
        };
        let loc = if !ev.is_null() {
            msg_point0(ev, sel(b"locationInWindow\0"))
        } else {
            NsPoint { x: 0.0, y: 0.0 }
        };
        (tray_id, trigger, loc.x as f32, loc.y as f32)
    };
    if tray_id != 0 {
        let _ = emit_desktop_menu_tray_activated(sink, SurfaceToken::NULL, tray_id, trigger, x, y);
    }
}

struct OwnedMenu {
    root: usize,
    items: HashMap<u32, usize>,
    item_ptrs: Vec<usize>,
}

impl OwnedMenu {
    fn release_all(&mut self) {
        {
            let mut reg = target_registry().lock().unwrap_or_else(|e| e.into_inner());
            for ptr in &self.item_ptrs {
                reg.items.remove(ptr);
            }
        }
        // SAFETY: Every pointer in `item_ptrs` and `root` was retained on creation and is released once.
        unsafe {
            for ptr in self.item_ptrs.drain(..) {
                release_id(ptr as Id);
            }
            if self.root != 0 {
                release_id(self.root as Id);
                self.root = 0;
            }
        }
        self.items.clear();
    }
}

struct OwnedTray {
    status_item: usize,
    menu: Option<OwnedMenu>,
}

struct NativeMacState {
    app_menu: Option<OwnedMenu>,
    trays: HashMap<u32, OwnedTray>,
}

/// macOS AppKit desktop menu & status-item backend.
pub struct PlatformDesktopMenu {
    state: Mutex<NativeMacState>,
}

impl std::fmt::Debug for PlatformDesktopMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformDesktopMenu").finish()
    }
}

impl Drop for PlatformDesktopMenu {
    fn drop(&mut self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut menu) = st.app_menu.take() {
            menu.release_all();
        }
        let trays: Vec<OwnedTray> = st.trays.drain().map(|(_, v)| v).collect();
        drop(st);
        with_autorelease_pool(|| {
            // SAFETY: Removes each owned `NSStatusItem` from `NSStatusBar.systemStatusBar` and releases it.
            unsafe {
                let bar = msg_id0(cls(b"NSStatusBar\0"), sel(b"systemStatusBar\0"));
                for mut tray in trays {
                    if let Some(mut m) = tray.menu.take() {
                        m.release_all();
                    }
                    if tray.status_item != 0 {
                        if !bar.is_null() {
                            msg_void_id1(bar, sel(b"removeStatusItem:\0"), tray.status_item as Id);
                        }
                        release_id(tray.status_item as Id);
                    }
                }
            }
        });
    }
}

impl PlatformDesktopMenu {
    pub fn new(event_sink: NveDirectEventSink) -> Self {
        target_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sink = event_sink;
        Self {
            state: Mutex::new(NativeMacState {
                app_menu: None,
                trays: HashMap::new(),
            }),
        }
    }

    pub fn set_event_sink(&self, event_sink: NveDirectEventSink) {
        target_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sink = event_sink;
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
        let built = build_ns_menu(&items, MenuEventSource::AppMenuBar, 0)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut old) = st.app_menu.take() {
            old.release_all();
        }
        with_autorelease_pool(|| {
            // SAFETY: Calls `[NSApplication sharedApplication].mainMenu = root` inside an active autorelease pool.
            unsafe {
                let ns_app = msg_id0(cls(b"NSApplication\0"), sel(b"sharedApplication\0"));
                if !ns_app.is_null() {
                    msg_void_id1(ns_app, sel(b"setMainMenu:\0"), built.root as Id);
                }
            }
        });
        st.app_menu = Some(built);
        Ok(())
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
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let item_ptr = st
            .app_menu
            .as_ref()
            .and_then(|m| m.items.get(&patch.item_id).copied())
            .or_else(|| {
                st.trays.values().find_map(|t| {
                    t.menu
                        .as_ref()
                        .and_then(|m| m.items.get(&patch.item_id).copied())
                })
            })
            .ok_or(ServiceError::NotFound)?;
        with_autorelease_pool(|| {
            // SAFETY: `item_ptr` is a retained `NSMenuItem*` owned by `st` under the lock.
            unsafe {
                let item = item_ptr as Id;
                if let Some(ref label) = patch.label {
                    let ns_label = nsstring_from_str(label);
                    if !ns_label.is_null() {
                        msg_void_id1(item, sel(b"setTitle:\0"), ns_label);
                    }
                }
                if let Some(enabled) = patch.enabled {
                    msg_void_bool1(item, sel(b"setEnabled:\0"), enabled);
                }
                if let Some(checked) = patch.checked {
                    msg_void_isize1(item, sel(b"setState:\0"), if checked { 1 } else { 0 });
                }
            }
        });
        Ok(())
    }

    pub fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), ServiceError> {
        validate_context_menu_request(&req).map_err(ServiceError::from)?;
        let sink = target_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sink;
        let raw = Box::into_raw(Box::new((req, sink))).cast::<c_void>();
        // SAFETY: Dispatches onto the main GCD queue so `popUpMenuPositioningItem` never blocks
        // the calling frame or holds any Rust mutex; `run_context_menu_on_main` reclaims `raw`.
        unsafe {
            dispatch_async_f(&_dispatch_main_q, raw, run_context_menu_on_main);
        }
        Ok(())
    }

    pub fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), ServiceError> {
        validate_tray_icon_spec(&spec).map_err(ServiceError::from)?;
        let built_menu = if spec.menu_items.is_empty() {
            None
        } else {
            Some(build_ns_menu(&spec.menu_items, MenuEventSource::TrayMenu, 0)?)
        };
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let entry = if let Some(existing) = st.trays.get_mut(&spec.tray_id) {
            if let Some(mut old_menu) = existing.menu.take() {
                old_menu.release_all();
            }
            existing
        } else {
            let status_item = with_autorelease_pool(|| {
                // SAFETY: Allocates an `NSStatusItem` from `NSStatusBar.systemStatusBar` and retains it.
                unsafe {
                    let bar = msg_id0(cls(b"NSStatusBar\0"), sel(b"systemStatusBar\0"));
                    if bar.is_null() {
                        return 0usize;
                    }
                    let item = msg_id_f64(bar, sel(b"statusItemWithLength:\0"), -1.0);
                    if item.is_null() { 0usize } else { retain_id(item) as usize }
                }
            });
            if status_item == 0 {
                if let Some(mut m) = built_menu {
                    m.release_all();
                }
                return Err(ServiceError::Unsupported);
            }
            st.trays.entry(spec.tray_id).or_insert(OwnedTray {
                status_item,
                menu: None,
            })
        };

        with_autorelease_pool(|| {
            // SAFETY: Updates retained `NSStatusItem` button tooltip, RGBA image, menu, and target-action.
            unsafe {
                let status_item = entry.status_item as Id;
                let button = msg_id0(status_item, sel(b"button\0"));
                if !button.is_null() {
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
        });
        entry.menu = built_menu;
        Ok(())
    }

    pub fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        validate_tray_id(tray_id).map_err(ServiceError::from)?;
        let mut removed = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.trays.remove(&tray_id).ok_or(ServiceError::NotFound)?
        };
        if let Some(mut m) = removed.menu.take() {
            m.release_all();
        }
        with_autorelease_pool(|| {
            // SAFETY: Removes the owned `NSStatusItem` from `NSStatusBar.systemStatusBar` and releases it.
            unsafe {
                let bar = msg_id0(cls(b"NSStatusBar\0"), sel(b"systemStatusBar\0"));
                if !bar.is_null() && removed.status_item != 0 {
                    msg_void_id1(bar, sel(b"removeStatusItem:\0"), removed.status_item as Id);
                }
                if removed.status_item != 0 {
                    release_id(removed.status_item as Id);
                }
            }
        });
        Ok(())
    }
}

extern "C" fn run_context_menu_on_main(ctx: *mut c_void) {
    // SAFETY: `ctx` came from `Box::into_raw` in `show_context_menu`.
    let (req, sink) =
        unsafe { *Box::from_raw(ctx.cast::<(ContextMenuRequest, NveDirectEventSink)>()) };
    let Ok(mut built) = build_ns_menu(&req.items, MenuEventSource::ContextMenu, req.window_id)
    else {
        let _ = emit_desktop_menu_context_menu_closed(sink, SurfaceToken::NULL, req.request_id);
        return;
    };
    with_autorelease_pool(|| {
        // SAFETY: Runs on the main queue with an active autorelease pool and valid `NSMenu`.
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
    });
    built.release_all();
    let _ = emit_desktop_menu_context_menu_closed(sink, SurfaceToken::NULL, req.request_id);
}

fn build_ns_menu(
    items: &[MenuItemSpec],
    source: MenuEventSource,
    window_id: u64,
) -> Result<OwnedMenu, ServiceError> {
    with_autorelease_pool(|| {
        // SAFETY: Constructs `NSMenu` / `NSMenuItem` graph inside an active autorelease pool.
        unsafe {
            let ns_menu_cls = cls(b"NSMenu\0");
            let ns_item_cls = cls(b"NSMenuItem\0");
            if ns_menu_cls.is_null() || ns_item_cls.is_null() {
                return Err(ServiceError::Unsupported);
            }
            let empty = nsstring_from_str("");
            let root = msg_id1(
                msg_id0(ns_menu_cls, sel(b"alloc\0")),
                sel(b"initWithTitle:\0"),
                empty,
            );
            if root.is_null() {
                return Err(ServiceError::InternalError(
                    "failed to allocate NSMenu".to_owned(),
                ));
            }
            msg_void_bool1(root, sel(b"setAutoenablesItems:\0"), false);

            let mut menus_by_parent: HashMap<u32, Id> = HashMap::with_capacity(16);
            menus_by_parent.insert(0, root);

            let mut owned = OwnedMenu {
                root: root as usize,
                items: HashMap::with_capacity(items.len()),
                item_ptrs: Vec::with_capacity(items.len()),
            };
            let target = shared_objc_target();
            let mut metas: Vec<(usize, DispatchMeta)> = Vec::with_capacity(items.len());

            for spec in items {
                let Some(&parent_menu) = menus_by_parent.get(&spec.parent_id) else {
                    owned.release_all();
                    return Err(ServiceError::InvalidArg("missing parent submenu".to_owned()));
                };
                let (ns_item, sub) = create_ns_menu_item(spec, ns_item_cls, ns_menu_cls, target);
                if let Some(sub_menu) = sub {
                    menus_by_parent.insert(spec.id, sub_menu);
                }

                if ns_item.is_null() {
                    owned.release_all();
                    return Err(ServiceError::InternalError(
                        "failed to allocate NSMenuItem".to_owned(),
                    ));
                }
                msg_void_id1(parent_menu, sel(b"addItem:\0"), ns_item);
                let ptr_key = ns_item as usize;
                owned.items.insert(spec.id, ptr_key);
                owned.item_ptrs.push(ptr_key);
                if !matches!(
                    spec.kind,
                    MenuItemKind::Separator | MenuItemKind::Submenu | MenuItemKind::Predefined
                ) {
                    metas.push((
                        ptr_key,
                        DispatchMeta {
                            source,
                            window_id,
                            item_id: spec.id,
                            kind: spec.kind,
                            radio_group: spec.radio_group,
                            parent_menu: parent_menu as usize,
                        },
                    ));
                }
            }

            {
                let mut reg = target_registry().lock().unwrap_or_else(|e| e.into_inner());
                for (ptr, meta) in metas {
                    reg.items.insert(ptr, meta);
                }
            }
            Ok(owned)
        }
    })
}
