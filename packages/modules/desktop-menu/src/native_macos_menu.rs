//! Owned AppKit `NSMenu` / `NSStatusItem` builders, target dispatch registry, and main-thread teardown.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

use nve_abi::{NveDirectEventSink, SurfaceToken};
use nve_host_services::apple_objc::{
    cls, msg_id0, msg_id1, msg_isize0, nsstring_from_str, sel, with_autorelease_pool, Id, Sel,
};
use nve_host_services::ServiceError;

use super::objc::{
    class_addMethod, create_ns_menu_item, msg_point0, msg_void_bool1, msg_void_id1,
    msg_void_isize1, msg_void_sel1, objc_allocateClassPair, objc_registerClassPair, release_id,
    retain_id, NsPoint, NS_EVENT_TYPE_RIGHT_MOUSE_UP,
};
use crate::{
    emit_desktop_menu_menu_action, emit_desktop_menu_tray_activated, MenuEventSource, MenuItemKind,
    MenuItemSpec, TrayTrigger,
};

pub(super) type SinkSlot = Arc<Mutex<Option<NveDirectEventSink>>>;

#[derive(Clone)]
pub(super) struct DispatchMeta {
    pub(super) sink: SinkSlot,
    pub(super) source: MenuEventSource,
    pub(super) window_id: u64,
    pub(super) item_id: u32,
    pub(super) kind: MenuItemKind,
    pub(super) radio_group: u16,
    pub(super) parent_menu: usize,
}

pub(super) struct GlobalTargetRegistry {
    pub(super) items: HashMap<usize, DispatchMeta>,
    pub(super) tray_buttons: HashMap<usize, SinkSlot>,
}

pub(super) fn target_registry() -> &'static Mutex<GlobalTargetRegistry> {
    static REG: OnceLock<Mutex<GlobalTargetRegistry>> = OnceLock::new();
    REG.get_or_init(|| {
        Mutex::new(GlobalTargetRegistry {
            items: HashMap::new(),
            tray_buttons: HashMap::new(),
        })
    })
}

pub(super) fn snapshot_sink(slot: &SinkSlot) -> Option<NveDirectEventSink> {
    let guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    guard.filter(|s| s.emit_fn.is_some())
}

pub(super) fn shared_objc_target() -> Id {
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
    // Always runs on the AppKit main thread; all menu mutations & releases also marshal to main,
    // so sibling `NSMenuItem*` pointers cannot be freed concurrently. Retain each sibling across
    // the loop for defense-in-depth before messaging.
    let (meta, siblings): (Option<DispatchMeta>, Vec<usize>) = {
        let reg = target_registry().lock().unwrap_or_else(|e| e.into_inner());
        let Some(m) = reg.items.get(&(sender as usize)).cloned() else {
            return;
        };
        let sibs = if m.kind == MenuItemKind::Radio && m.radio_group != 0 {
            reg.items
                .iter()
                .filter_map(|(&ptr, other)| {
                    (other.kind == MenuItemKind::Radio
                        && other.radio_group == m.radio_group
                        && other.parent_menu == m.parent_menu)
                        .then_some(ptr)
                })
                .collect()
        } else {
            Vec::new()
        };
        (Some(m), sibs)
    };
    let Some(meta) = meta else {
        return;
    };
    // SAFETY: `sender` and retained sibling pointers are live `NSMenuItem*` on the main thread.
    with_autorelease_pool(|| unsafe {
        match meta.kind {
            MenuItemKind::Checkbox => {
                let cur = msg_isize0(sender, sel(b"state\0"));
                msg_void_isize1(sender, sel(b"setState:\0"), if cur == 0 { 1 } else { 0 });
            }
            MenuItemKind::Radio if meta.radio_group != 0 => {
                for &ptr in &siblings {
                    let _ = retain_id(ptr as Id);
                }
                for ptr in siblings {
                    let state = if ptr == sender as usize { 1 } else { 0 };
                    msg_void_isize1(ptr as Id, sel(b"setState:\0"), state);
                    release_id(ptr as Id);
                }
            }
            _ => {}
        }
    });
    if let Some(sink) = snapshot_sink(&meta.sink) {
        let _ = emit_desktop_menu_menu_action(
            sink,
            SurfaceToken::NULL,
            meta.source,
            meta.window_id,
            meta.item_id,
        );
    }
}

unsafe extern "C" fn nve_on_tray_button(_self: Id, _cmd: Sel, sender: Id) {
    if sender.is_null() {
        return;
    }
    let sink_slot = target_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .tray_buttons
        .get(&(sender as usize))
        .cloned();
    let Some(sink) = sink_slot.as_ref().and_then(snapshot_sink) else {
        return;
    };
    // SAFETY: `sender` is a live `NSStatusBarButton*` dispatched by AppKit on the main thread.
    let (tray_id, trigger, x, y) = with_autorelease_pool(|| unsafe {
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
    });
    if tray_id != 0 {
        let _ = emit_desktop_menu_tray_activated(sink, SurfaceToken::NULL, tray_id, trigger, x, y);
    }
}

pub(super) struct OwnedMenu {
    pub(super) root: usize,
    pub(super) items: HashMap<u32, usize>,
    pub(super) item_ptrs: Vec<usize>,
}

impl OwnedMenu {
    /// Detaches item targets, unregisters from `target_registry`, and releases all ObjC handles.
    /// Must be called on the AppKit main thread inside an active autorelease pool.
    pub(super) fn release_all_on_main(&mut self) {
        {
            let mut reg = target_registry().lock().unwrap_or_else(|e| e.into_inner());
            for ptr in &self.item_ptrs {
                reg.items.remove(ptr);
            }
        }
        // SAFETY: Every pointer in `item_ptrs` and `root` was retained on creation and is released once on main.
        unsafe {
            for ptr in self.item_ptrs.drain(..) {
                msg_void_id1(ptr as Id, sel(b"setTarget:\0"), std::ptr::null_mut());
                msg_void_sel1(ptr as Id, sel(b"setAction:\0"), std::ptr::null_mut());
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

pub(super) struct OwnedTray {
    pub(super) status_item: usize,
    pub(super) button_ptr: usize,
    pub(super) menu: Option<OwnedMenu>,
}

impl OwnedTray {
    /// Detaches button target/action, removes from `NSStatusBar.systemStatusBar`, and releases.
    /// Must be called on the AppKit main thread inside an active autorelease pool.
    pub(super) fn release_all_on_main(&mut self) {
        if self.button_ptr != 0 {
            target_registry()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .tray_buttons
                .remove(&self.button_ptr);
        }
        if let Some(mut m) = self.menu.take() {
            m.release_all_on_main();
        }
        if self.status_item != 0 {
            // SAFETY: Runs on the main thread inside an autorelease pool with retained `NSStatusItem`.
            unsafe {
                let item = self.status_item as Id;
                let button = msg_id0(item, sel(b"button\0"));
                if !button.is_null() {
                    msg_void_id1(button, sel(b"setTarget:\0"), std::ptr::null_mut());
                    msg_void_sel1(button, sel(b"setAction:\0"), std::ptr::null_mut());
                }
                msg_void_id1(item, sel(b"setMenu:\0"), std::ptr::null_mut());
                let bar = msg_id0(cls(b"NSStatusBar\0"), sel(b"systemStatusBar\0"));
                if !bar.is_null() {
                    msg_void_id1(bar, sel(b"removeStatusItem:\0"), item);
                }
                release_id(item);
            }
            self.status_item = 0;
            self.button_ptr = 0;
        }
    }
}

pub(super) struct TeardownPayload {
    pub(super) app_menu: Option<OwnedMenu>,
    pub(super) trays: Vec<OwnedTray>,
}

pub(super) fn run_teardown_on_main(mut payload: TeardownPayload) {
    with_autorelease_pool(|| {
        if let Some(mut menu) = payload.app_menu.take() {
            // Detach `NSApp.mainMenu` if it still points to our menu so AppKit holds no stale ref.
            // SAFETY: Runs on the main thread inside an active autorelease pool.
            unsafe {
                let ns_app = msg_id0(cls(b"NSApplication\0"), sel(b"sharedApplication\0"));
                if !ns_app.is_null() {
                    let cur = msg_id0(ns_app, sel(b"mainMenu\0"));
                    if cur as usize == menu.root {
                        msg_void_id1(ns_app, sel(b"setMainMenu:\0"), std::ptr::null_mut());
                    }
                }
            }
            menu.release_all_on_main();
        }
        for mut tray in payload.trays.drain(..) {
            tray.release_all_on_main();
        }
    });
}

pub(super) extern "C" fn teardown_trampoline(ctx: *mut c_void) {
    // SAFETY: `ctx` came from `Box::into_raw` in `PlatformDesktopMenu::drop`.
    let payload = unsafe { *Box::from_raw(ctx.cast::<TeardownPayload>()) };
    run_teardown_on_main(payload);
}

pub(super) fn build_ns_menu(
    items: &[MenuItemSpec],
    source: MenuEventSource,
    window_id: u64,
    sink: &SinkSlot,
) -> Result<OwnedMenu, ServiceError> {
    // Caller must already be on the AppKit main thread inside an active autorelease pool.
    // SAFETY: Constructs `NSMenu` / `NSMenuItem` hierarchy on main inside an autorelease pool.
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
                owned.release_all_on_main();
                return Err(ServiceError::InvalidArg("missing parent submenu".to_owned()));
            };
            let (ns_item, sub) = create_ns_menu_item(spec, ns_item_cls, ns_menu_cls, target);
            if let Some(sub_menu) = sub {
                menus_by_parent.insert(spec.id, sub_menu);
            }
            if ns_item.is_null() {
                owned.release_all_on_main();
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
                        sink: Arc::clone(sink),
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
}
