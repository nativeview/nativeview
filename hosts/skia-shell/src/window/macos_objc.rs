//! Minimal private macOS Objective-C runtime helpers for `hosts/skia-shell` windowing
//! (`IOSurface` presenter, `CVDisplayLink` vsync, drag cursor query, workspace wake observers).

use std::ffi::{c_char, c_void};
use std::sync::OnceLock;

pub(super) type Id = *mut c_void;
pub(super) type Sel = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra_bytes: usize) -> Id;
    fn objc_registerClassPair(cls: Id);
    fn class_addMethod(cls: Id, name: Sel, imp: *const c_void, types: *const c_char) -> i8;
    pub(super) fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

struct AutoreleasePoolGuard(*mut c_void);
impl Drop for AutoreleasePoolGuard {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: `self.0` was returned by `objc_autoreleasePoolPush` on this thread.
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

pub(super) fn with_autorelease_pool<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: `objc_autoreleasePoolPush` pairs with `objc_autoreleasePoolPop` on drop.
    let _guard = AutoreleasePoolGuard(unsafe { objc_autoreleasePoolPush() });
    f()
}

pub(super) unsafe fn cls(name: &[u8]) -> Id {
    debug_assert_eq!(name.last(), Some(&0));
    // SAFETY: Caller guarantees `name` is NUL-terminated ASCII.
    unsafe { objc_getClass(name.as_ptr().cast()) }
}

pub(super) unsafe fn sel(name: &[u8]) -> Sel {
    debug_assert_eq!(name.last(), Some(&0));
    // SAFETY: Caller guarantees `name` is NUL-terminated ASCII.
    unsafe { sel_registerName(name.as_ptr().cast()) }
}

#[inline]
pub(super) unsafe fn msg_id0(obj: Id, s: Sel) -> Id {
    // SAFETY: Caller guarantees `obj` and `s` match an `id ()` Objective-C selector.
    unsafe { std::mem::transmute::<*const (), unsafe extern "C" fn(Id, Sel) -> Id>(objc_msgSend as *const ())(obj, s) }
}

#[inline]
pub(super) unsafe fn msg_void0(obj: Id, s: Sel) {
    // SAFETY: Caller guarantees `obj` and `s` match a `void ()` Objective-C selector.
    unsafe { std::mem::transmute::<*const (), unsafe extern "C" fn(Id, Sel)>(objc_msgSend as *const ())(obj, s); }
}

#[inline]
pub(super) unsafe fn msg_void_bool(obj: Id, s: Sel, v: bool) {
    // SAFETY: Caller guarantees `obj` and `s` match a `void (BOOL)` Objective-C selector.
    unsafe { std::mem::transmute::<*const (), unsafe extern "C" fn(Id, Sel, i8)>(objc_msgSend as *const ())(obj, s, i8::from(v)); }
}

#[inline]
pub(super) unsafe fn msg_void_id(obj: Id, s: Sel, a1: Id) {
    // SAFETY: Caller guarantees `obj` and `s` match a `void (id)` Objective-C selector.
    unsafe { std::mem::transmute::<*const (), unsafe extern "C" fn(Id, Sel, Id)>(objc_msgSend as *const ())(obj, s, a1); }
}

/// Allocates and registers a unique `NSObject` subclass with one `v@:@` method once per process.
pub(super) unsafe fn register_nsobject_subclass(
    slot: &OnceLock<usize>,
    name: &[u8],
    method_sel: &[u8],
    imp: *const c_void,
) -> Id {
    let raw = *slot.get_or_init(|| {
        // SAFETY: Caller passes NUL-terminated class/selector names and a `v@:@` C function pointer.
        unsafe {
            let existing = cls(name);
            if !existing.is_null() { return existing as usize; }
            let super_cls = cls(b"NSObject\0");
            if super_cls.is_null() { return 0; }
            let sub = objc_allocateClassPair(super_cls, name.as_ptr().cast(), 0);
            if sub.is_null() { return 0; }
            class_addMethod(sub, sel(method_sel), imp, c"v@:@".as_ptr());
            objc_registerClassPair(sub);
            sub as usize
        }
    });
    raw as Id
}

pub(super) unsafe fn nsstring_from_str(s: &str) -> Id {
    // SAFETY: Valid UTF-8 slice and static NUL-terminated selectors inside an autorelease pool.
    unsafe {
        let ns_string = cls(b"NSString\0");
        if ns_string.is_null() { return std::ptr::null_mut(); }
        let alloc = msg_id0(ns_string, sel(b"alloc\0"));
        if alloc.is_null() { return std::ptr::null_mut(); }
        let init_fn: unsafe extern "C" fn(Id, Sel, *const u8, usize, usize) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        let obj = init_fn(alloc, sel(b"initWithBytes:length:encoding:\0"), s.as_ptr(), s.len(), 4);
        if obj.is_null() { std::ptr::null_mut() } else { msg_id0(obj, sel(b"autorelease\0")) }
    }
}

#[cfg(test)]
pub(super) unsafe fn nsstring_to_string(obj: Id) -> Option<String> {
    if obj.is_null() {
        return None;
    }
    // SAFETY: Caller guarantees `obj` is a valid `NSString*`.
    unsafe {
        let utf8_fn: unsafe extern "C" fn(Id, Sel) -> *const c_char =
            std::mem::transmute(objc_msgSend as *const ());
        let ptr = utf8_fn(obj, sel(b"UTF8String\0"));
        if ptr.is_null() {
            return None;
        }
        Some(std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned())
    }
}
