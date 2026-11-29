//! Low-level Objective-C runtime & AppKit `objc_msgSend` helpers for `native_macos.rs`.

use std::ffi::{c_char, c_void};

use nve_host_services::apple_objc::{
    cls, msg_id0, msg_id1, nsstring_from_str, objc_msgSend, sel, Id, Sel,
};

use crate::accelerator::{Accelerator, AcceleratorPlatform};
use crate::{MenuItemKind, MenuItemSpec, PredefinedMenuRole};

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "objc")]
unsafe extern "C" {
    pub(super) fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra_bytes: usize) -> Id;
    pub(super) fn objc_registerClassPair(cls: Id);
    pub(super) fn class_addMethod(cls: Id, name: Sel, imp: *const c_void, types: *const c_char) -> i8;
}

#[link(name = "System")]
unsafe extern "C" {
    pub(super) static _dispatch_main_q: c_void;
    pub(super) fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    pub(super) fn dispatch_sync_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

const NS_BITMAP_FORMAT_ALPHA_NONPREMULTIPLIED: usize = 1 << 1;

/// Returns `true` when executing on the AppKit main thread (`[NSThread isMainThread]`).
pub(super) fn is_main_thread() -> bool {
    // SAFETY: `[NSThread isMainThread]` is thread-safe and returns `BOOL`.
    unsafe {
        let ns_thread = cls(b"NSThread\0");
        !ns_thread.is_null() && msg_bool0(ns_thread, sel(b"isMainThread\0"))
    }
}

/// Runs `f` synchronously on the AppKit main thread (inline fast path when already on main,
/// zero-allocation `dispatch_sync_f` onto `_dispatch_main_q` otherwise).
pub(super) fn on_main_thread_sync<F: FnOnce() -> R + Send, R: Send>(f: F) -> R {
    if is_main_thread() {
        return f();
    }
    struct Trampoline<F, R> {
        func: Option<F>,
        result: Option<R>,
    }
    extern "C" fn run<F: FnOnce() -> R, R>(ctx: *mut c_void) {
        // SAFETY: `ctx` points to the stack-pinned `Trampoline<F, R>` valid for the duration of `dispatch_sync_f`.
        let state = unsafe { &mut *ctx.cast::<Trampoline<F, R>>() };
        if let Some(func) = state.func.take() {
            state.result = Some(func());
        }
    }
    let mut state = Trampoline {
        func: Some(f),
        result: None,
    };
    let ptr = (&raw mut state).cast::<c_void>();
    // SAFETY: `dispatch_sync_f` blocks until `run` completes on `_dispatch_main_q`, keeping `state` alive.
    unsafe {
        dispatch_sync_f(&_dispatch_main_q, ptr, run::<F, R>);
    }
    // SAFETY: `dispatch_sync_f` executed `run` synchronously before returning, populating `state.result`.
    #[expect(
        clippy::expect_used,
        reason = "dispatch_sync_f always runs its work function synchronously before returning"
    )]
    state.result.expect("dispatch_sync_f did not produce a result")
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct NsPoint {
    pub(super) x: f64,
    pub(super) y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct NsSize {
    pub(super) width: f64,
    pub(super) height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct NsRect {
    pub(super) origin: NsPoint,
    pub(super) size: NsSize,
}

pub(super) const NS_MOD_SHIFT: usize = 1 << 17;
pub(super) const NS_MOD_CONTROL: usize = 1 << 18;
pub(super) const NS_MOD_OPTION: usize = 1 << 19;
pub(super) const NS_MOD_COMMAND: usize = 1 << 20;
pub(super) const NS_EVENT_MASK_LEFT_MOUSE_UP: u64 = 1 << 2;
pub(super) const NS_EVENT_MASK_RIGHT_MOUSE_UP: u64 = 1 << 4;
pub(super) const NS_EVENT_TYPE_RIGHT_MOUSE_UP: isize = 4;

pub(super) unsafe fn resolve_item_bindings(
    spec: &MenuItemSpec,
    target: Id,
) -> (&str, &'static str, usize, Sel, Id) {
    if spec.kind == MenuItemKind::Predefined {
        let (def_title, def_key, def_mask, action_name): (&str, &'static str, usize, &[u8]) =
            match spec.role {
                PredefinedMenuRole::About => ("About", "", 0, b"orderFrontStandardAboutPanel:\0"),
                PredefinedMenuRole::Hide => ("Hide", "h", NS_MOD_COMMAND, b"hide:\0"),
                PredefinedMenuRole::HideOthers => (
                    "Hide Others",
                    "h",
                    NS_MOD_COMMAND | NS_MOD_OPTION,
                    b"hideOtherApplications:\0",
                ),
                PredefinedMenuRole::ShowAll => ("Show All", "", 0, b"unhideAllApplications:\0"),
                PredefinedMenuRole::Quit => ("Quit", "q", NS_MOD_COMMAND, b"terminate:\0"),
                PredefinedMenuRole::Undo => ("Undo", "z", NS_MOD_COMMAND, b"undo:\0"),
                PredefinedMenuRole::Redo => ("Redo", "z", NS_MOD_COMMAND | NS_MOD_SHIFT, b"redo:\0"),
                PredefinedMenuRole::Cut => ("Cut", "x", NS_MOD_COMMAND, b"cut:\0"),
                PredefinedMenuRole::Copy => ("Copy", "c", NS_MOD_COMMAND, b"copy:\0"),
                PredefinedMenuRole::Paste => ("Paste", "v", NS_MOD_COMMAND, b"paste:\0"),
                PredefinedMenuRole::SelectAll => ("Select All", "a", NS_MOD_COMMAND, b"selectAll:\0"),
                PredefinedMenuRole::Minimize => ("Minimize", "m", NS_MOD_COMMAND, b"performMiniaturize:\0"),
                PredefinedMenuRole::Zoom => ("Zoom", "", 0, b"performZoom:\0"),
                PredefinedMenuRole::FullScreen => (
                    "Toggle Full Screen",
                    "f",
                    NS_MOD_COMMAND | NS_MOD_CONTROL,
                    b"toggleFullScreen:\0",
                ),
                PredefinedMenuRole::CloseWindow => ("Close Window", "w", NS_MOD_COMMAND, b"performClose:\0"),
                PredefinedMenuRole::None => ("", "", 0, b"\0"),
            };
        let title = if spec.label.is_empty() { def_title } else { &spec.label };
        let action = if action_name.len() > 1 {
            // SAFETY: `action_name` is a static NUL-terminated AppKit selector.
            unsafe { sel(action_name) }
        } else {
            std::ptr::null_mut()
        };
        return (title, def_key, def_mask, action, std::ptr::null_mut());
    }

    let (key_eq, mod_mask) = Accelerator::parse(&spec.accelerator)
        .and_then(|acc| {
            let key = acc.key.macos_key_equivalent()?;
            let (ctrl, shift, alt, meta) = acc.modifiers.resolve(AcceleratorPlatform::MacOs);
            let mut mask = 0usize;
            if ctrl { mask |= NS_MOD_CONTROL; }
            if shift { mask |= NS_MOD_SHIFT; }
            if alt { mask |= NS_MOD_OPTION; }
            if meta { mask |= NS_MOD_COMMAND; }
            Some((key, mask))
        })
        .unwrap_or(("", 0));

    if spec.kind == MenuItemKind::Submenu {
        return (&spec.label, "", 0, std::ptr::null_mut(), std::ptr::null_mut());
    }
    // SAFETY: Static NUL-terminated selector registered on `shared_objc_target()`.
    let action = unsafe { sel(b"nveOnMenuItem:\0") };
    (&spec.label, key_eq, mod_mask, action, target)
}

pub(super) unsafe fn create_ns_image_rgba(w: u32, h: u32, rgba: &[u8], is_template: bool) -> Id {
    // SAFETY: Allocates an owned-buffer `NSBitmapImageRep`, copies RGBA pixels, wraps in autoreleased `NSImage`.
    unsafe {
        let rep_cls = cls(b"NSBitmapImageRep\0");
        let img_cls = cls(b"NSImage\0");
        if rep_cls.is_null() || img_cls.is_null() {
            return std::ptr::null_mut();
        }
        let color_space = nsstring_from_str("NSCalibratedRGBColorSpace");
        if color_space.is_null() {
            return std::ptr::null_mut();
        }
        let init_rep: unsafe extern "C" fn(
            Id, Sel, *mut *mut u8, isize, isize, isize, isize, i8, i8, Id, usize, isize, isize,
        ) -> Id = std::mem::transmute(objc_msgSend as *const ());
        let rep = init_rep(
            msg_id0(rep_cls, sel(b"alloc\0")),
            sel(b"initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bitmapFormat:bytesPerRow:bitsPerPixel:\0"),
            std::ptr::null_mut(),
            w as isize,
            h as isize,
            8,
            4,
            1,
            0,
            color_space,
            NS_BITMAP_FORMAT_ALPHA_NONPREMULTIPLIED,
            (w as isize) * 4,
            32,
        );
        if rep.is_null() {
            return std::ptr::null_mut();
        }
        let data_fn: unsafe extern "C" fn(Id, Sel) -> *mut u8 =
            std::mem::transmute(objc_msgSend as *const ());
        let dst = data_fn(rep, sel(b"bitmapData\0"));
        if !dst.is_null() {
            std::ptr::copy_nonoverlapping(rgba.as_ptr(), dst, rgba.len());
        }
        // Size Retina icons (> 22 px) proportionally to 18 pt so HiDPI 32x32/36x36 icons fit cleanly
        // inside the macOS menu bar while preserving full backing-store resolution.
        let max_dim = f64::from(w.max(h));
        let scale = if max_dim > 22.0 { max_dim / 18.0 } else { 1.0 };
        let init_img: unsafe extern "C" fn(Id, Sel, NsSize) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let img = init_img(
            msg_id0(img_cls, sel(b"alloc\0")),
            sel(b"initWithSize:\0"),
            NsSize {
                width: f64::from(w) / scale,
                height: f64::from(h) / scale,
            },
        );
        if img.is_null() {
            release_id(rep);
            return std::ptr::null_mut();
        }
        msg_void_id1(img, sel(b"addRepresentation:\0"), rep);
        release_id(rep);
        msg_void_bool1(img, sel(b"setTemplate:\0"), is_template);
        msg_id0(img, sel(b"autorelease\0"))
    }
}

pub(super) unsafe fn retain_id(obj: Id) -> Id {
    if obj.is_null() { return obj; }
    // SAFETY: Caller passes a valid Objective-C object pointer.
    unsafe { msg_id0(obj, sel(b"retain\0")) }
}

pub(super) unsafe fn release_id(obj: Id) {
    if obj.is_null() { return; }
    // SAFETY: Caller transfers one retain count to release.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(b"release\0"));
    }
}

pub(super) unsafe fn msg_void_id1(obj: Id, s: Sel, a1: Id) {
    // SAFETY: Selector matches `void (*)(id, SEL, id)`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, a1);
    }
}

pub(super) unsafe fn msg_void_sel1(obj: Id, s: Sel, a1: Sel) {
    // SAFETY: Selector matches `void (*)(id, SEL, SEL)`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, Sel) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, a1);
    }
}

pub(super) unsafe fn msg_void_bool1(obj: Id, s: Sel, a1: bool) {
    // SAFETY: Selector matches `void (*)(id, SEL, BOOL)`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, i8) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, i8::from(a1));
    }
}

pub(super) unsafe fn msg_void_isize1(obj: Id, s: Sel, a1: isize) {
    // SAFETY: Selector matches `void (*)(id, SEL, NSInteger)`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, isize) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, a1);
    }
}

pub(super) unsafe fn msg_void_usize1(obj: Id, s: Sel, a1: usize) {
    // SAFETY: Selector matches `void (*)(id, SEL, NSUInteger)`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, usize) = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, a1);
    }
}

pub(super) unsafe fn msg_id_f64(obj: Id, s: Sel, a1: f64) -> Id {
    // SAFETY: Selector matches `id (*)(id, SEL, CGFloat)`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, f64) -> Id = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, a1)
    }
}

pub(super) unsafe fn msg_isize_u64(obj: Id, s: Sel, a1: u64) -> isize {
    // SAFETY: Selector matches `NSInteger (*)(id, SEL, NSEventMask)`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, u64) -> isize = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, a1)
    }
}

pub(super) unsafe fn msg_bool0(obj: Id, s: Sel) -> bool {
    // SAFETY: Selector matches `BOOL (*)(id, SEL)`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel) -> i8 = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s) != 0
    }
}

pub(super) unsafe fn msg_point0(obj: Id, s: Sel) -> NsPoint {
    // SAFETY: Selector returns `NSPoint` (2 `f64`s).
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel) -> NsPoint = std::mem::transmute(objc_msgSend as *const ());
        f(obj, s)
    }
}

pub(super) unsafe fn msg_rect0(obj: Id, s: Sel) -> NsRect {
    #[cfg(target_arch = "x86_64")]
    {
        unsafe extern "C" { fn objc_msgSend_stret(); }
        // SAFETY: `bounds` returns `NSRect` via `objc_msgSend_stret` on x86_64.
        unsafe {
            let f: unsafe extern "C" fn(Id, Sel) -> NsRect =
                std::mem::transmute(objc_msgSend_stret as *const ());
            f(obj, s)
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        // SAFETY: `bounds` returns `NSRect` via standard `objc_msgSend` on arm64.
        unsafe {
            let f: unsafe extern "C" fn(Id, Sel) -> NsRect =
                std::mem::transmute(objc_msgSend as *const ());
            f(obj, s)
        }
    }
}

pub(super) unsafe fn msg_init_menu_item(obj: Id, s: Sel, title: Id, action: Sel, key: Id) -> Id {
    // SAFETY: Selector matches `initWithTitle:action:keyEquivalent:`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, Id, Sel, Id) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, title, action, key)
    }
}

pub(super) unsafe fn msg_popup_menu(obj: Id, s: Sel, item: Id, loc: NsPoint, view: Id) -> bool {
    // SAFETY: Selector matches `popUpMenuPositioningItem:atLocation:inView:`.
    unsafe {
        let f: unsafe extern "C" fn(Id, Sel, Id, NsPoint, Id) -> i8 =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, s, item, loc, view) != 0
    }
}

/// Allocates and configures one `NSMenuItem` (plus attached `NSMenu` for submenus).
/// Returns `(ns_item, optional_submenu)` where `ns_item` is retained (+1) and `optional_submenu`
/// is borrowed from `ns_item.submenu`.
pub(super) unsafe fn create_ns_menu_item(
    spec: &MenuItemSpec,
    ns_item_cls: Id,
    ns_menu_cls: Id,
    target: Id,
) -> (Id, Option<Id>) {
    // SAFETY: Caller invokes inside an autorelease pool with valid AppKit class/target pointers.
    unsafe {
        if spec.kind == MenuItemKind::Separator {
            return (retain_id(msg_id0(ns_item_cls, sel(b"separatorItem\0"))), None);
        }
        let (title_str, key_eq, mod_mask, action_sel, item_target) =
            resolve_item_bindings(spec, target);
        let ns_title = nsstring_from_str(title_str);
        let ns_key = nsstring_from_str(key_eq);
        let item = msg_init_menu_item(
            msg_id0(ns_item_cls, sel(b"alloc\0")),
            sel(b"initWithTitle:action:keyEquivalent:\0"),
            ns_title,
            action_sel,
            ns_key,
        );
        if item.is_null() {
            return (std::ptr::null_mut(), None);
        }
        if !key_eq.is_empty() {
            msg_void_usize1(item, sel(b"setKeyEquivalentModifierMask:\0"), mod_mask);
        }
        msg_void_id1(item, sel(b"setTarget:\0"), item_target);
        msg_void_isize1(item, sel(b"setTag:\0"), spec.id as isize);
        msg_void_bool1(item, sel(b"setEnabled:\0"), spec.enabled);
        if matches!(spec.kind, MenuItemKind::Checkbox | MenuItemKind::Radio) {
            msg_void_isize1(item, sel(b"setState:\0"), if spec.checked { 1 } else { 0 });
        }
        let mut sub_out = None;
        if spec.kind == MenuItemKind::Submenu {
            let sub = msg_id1(
                msg_id0(ns_menu_cls, sel(b"alloc\0")),
                sel(b"initWithTitle:\0"),
                ns_title,
            );
            if !sub.is_null() {
                msg_void_bool1(sub, sel(b"setAutoenablesItems:\0"), false);
                msg_void_id1(item, sel(b"setSubmenu:\0"), sub);
                sub_out = Some(sub);
                release_id(sub);
            }
        }
        (item, sub_out)
    }
}
