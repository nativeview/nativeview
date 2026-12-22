#![feature(no_core, lang_items, intrinsics, rustc_attrs, decl_macro)]
#![feature(auto_traits, freeze_impls, unboxed_closures)]
#![allow(internal_features, dead_code, unused_variables)]
#![no_core]
#![no_main]

#[path = "../mini_core.rs"]
mod mini_core;
use mini_core::*;
use mini_core::intrinsics::transmute;

#[rustc_intrinsic]
unsafe fn offset<Ptr, Delta>(dst: Ptr, offset: Delta) -> Ptr;

#[repr(C)]
struct Pair {
    lo: u32,
    hi: u32,
}

union FloatBits {
    f: f32,
    u: u32,
    bytes: [u8; 4],
}

// Pure Object-model struct (never byte-observed itself).
struct Widget {
    id: i32,
    tag: i32,
}

// Byte-backed struct holding a reference to an Object-model `Widget` (stored via handle table).
#[repr(C)]
struct Entry<'a> {
    key: u32,
    widget: &'a Widget,
}

#[unsafe(no_mangle)]
fn rust_entry() {
    // 1. Arbitrary struct <-> u64 transmute.
    let p = Pair { lo: 0x0403_0201, hi: 0x0807_0605 };
    let raw: u64 = unsafe { transmute(p) };
    print_i64(raw as i64);

    let p2: Pair = unsafe { transmute(raw) };
    print_i32(p2.lo as i32);
    print_i32(p2.hi as i32);

    // 2. Multi-field union.
    let mut fb = FloatBits { f: 1.5 };
    let bits = unsafe { fb.u };
    print_i32(bits as i32);
    let b3 = unsafe { fb.bytes[3] };
    print_i32(b3 as i32);
    unsafe {
        fb.bytes[0] = 0x78;
        fb.bytes[1] = 0x56;
        fb.bytes[2] = 0x34;
        fb.bytes[3] = 0x12;
    }
    print_i32(unsafe { fb.u } as i32);

    // 3. Pointer cast across incompatible types (*const Pair -> *const u8).
    let p3 = Pair { lo: 0x1122_3344, hi: 0x5566_7788 };
    let byte_ptr = (&p3 as *const Pair) as *const u8;
    unsafe {
        print_i32(*byte_ptr as i32);
        print_i32(*offset(byte_ptr, 1isize) as i32);
        print_i32(*offset(byte_ptr, 4isize) as i32);
    }

    // 4. Object-model `&Widget` stored inside a byte-backed struct that is transmuted to `[u8; 8]`.
    let w = Widget { id: 77, tag: 99 };
    let e = Entry { key: 42, widget: &w };
    let e_bytes: [u8; 8] = unsafe { transmute(e) };
    let e2: Entry<'_> = unsafe { transmute(e_bytes) };
    print_i32(e2.key as i32);
    print_i32(e2.widget.id);
    print_i32(e2.widget.tag);
}
