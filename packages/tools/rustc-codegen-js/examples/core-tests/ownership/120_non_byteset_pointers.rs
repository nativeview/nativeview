//! Dedicated pure non-ByteSet pointer fixture (`P0-5`, `P0-6`, `P0-7`, `P0-8`, `P1-2..P1-6`, `P2-1`):
//! Contains ZERO `ByteSet` types (`rt.U8 === undefined`, `__rt.to_linear` count = 0 in all modes)
//! so `strip_unused_pin_leaves` and pre-`lin_init()` `without_provenance` paths are exercised honestly.

#![no_std]
#![no_main]

#[path = "../prelude.rs"]
mod prelude;

use core::mem::offset_of;
use prelude::{print_bool, print_u32, print_usize};

#[repr(C)]
#[derive(Clone, Copy)]
struct S {
    x: u32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PairFields {
    a: u32,
    b: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Wf32(f32);

#[repr(C)]
#[derive(Clone, Copy)]
struct Holder {
    head: u32,
    x: u32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Container {
    head: u32,
    mid: S,
    tail: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Mid2 {
    tag: u32,
    s: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Outer2 {
    head: u32,
    mid: Mid2,
}

#[inline(never)]
fn erase_const<T>(p: *const T) -> *const () {
    p as *const ()
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_entry() {
    // P0-8: without_provenance(>= 4096) through thin, unscale, and empty slice before lin_init()
    unsafe {
        let raw = core::ptr::without_provenance::<u8>(0x2000);
        let p_thin = erase_const(raw) as *const S;
        let p_unscale = raw as *const S;
        let wp: &[u32] = core::slice::from_raw_parts(core::ptr::without_provenance::<u32>(0x2000), 0);
        print_usize(p_thin.addr());
        print_usize(p_unscale.addr());
        print_usize(wp.as_ptr().addr());
    }

    // P0-7(a): offset field recast & wrap in pure non-ByteSet crate (strip_unused_pin_leaves must retain fl)
    let hf = PairFields { a: 1.0f32.to_bits(), b: 2.0f32.to_bits() };
    unsafe {
        print_u32(*((&raw const hf.a).wrapping_add(1) as *const f32) as u32);
        print_u32((*((&raw const hf.a).wrapping_add(1) as *const Wf32)).0 as u32);
    }

    // P0-7(b): 2-level nested container_of in pure non-ByteSet crate (_pin fl must be retained)
    let o2 = Outer2 { head: 77, mid: Mid2 { tag: 88, s: S { x: 11, y: 22 } } };
    unsafe {
        let py = (&raw const o2.mid.s.y) as *const u8;
        let p_o2 = py.sub(offset_of!(Outer2, mid) + offset_of!(Mid2, s) + offset_of!(S, y)) as *const Outer2;
        print_u32((*p_o2).head);
        print_u32((*p_o2).mid.tag);
        print_u32((*p_o2).mid.s.x);
    }

    // P0-6: container_of inside [Container; 2] with .add(1) / .sub(1)
    let carr = [
        Container { head: 10, mid: S { x: 1, y: 2 }, tail: 100 },
        Container { head: 20, mid: S { x: 3, y: 4 }, tail: 200 },
    ];
    unsafe {
        let c0 = ((&raw const carr[0].mid) as *const u8).sub(4) as *const Container;
        let c1 = ((&raw const carr[1].mid) as *const u8).sub(4) as *const Container;
        print_u32((*c0.add(1)).head);
        print_u32((*c1.sub(1)).tail);
    }

    // P0-5 + P1-4..P1-6: offset field window, width > 1 field window, ptr::eq & container_of via _view_home
    let mut h = Holder { head: 1, x: 10, y: 20 };
    unsafe {
        let w = (&raw mut h.x).wrapping_add(1) as *mut [u32; 1];
        *w = [999];
        print_u32(h.y);
        (*w)[0] = 777;
        print_u32((&*w)[0]);
        let w2 = (&raw mut h.x) as *mut [u32; 2];
        *w2 = [111, 222];
        (*w2)[1] = 333;
        print_u32((&*w2)[0]);
        print_u32((&*w2)[1]);
        let r1: &[u32; 1] = &*((&raw const h.x) as *const [u32; 1]);
        print_bool(core::ptr::eq(r1.as_ptr(), &raw const h.x));
    }

    let arr3 = [10u32, 20, 30];
    let Some(sl2) = arr3.get(1..3) else { loop {} };
    let Ok(sub2): Result<&[u32; 2], _> = sl2.try_into() else { loop {} };
    print_bool(core::ptr::eq(sub2.as_ptr(), &raw const arr3[1]));

    let mut ph = PairFields { a: 100, b: 200 };
    unsafe {
        let arr_ref: &mut [u32; 1] = &mut *((&raw mut ph.b) as *mut [u32; 1]);
        arr_ref[0] = 222;
        let p_h = (arr_ref.as_ptr() as *const u8).sub(offset_of!(PairFields, b)) as *const PairFields;
        print_u32((*p_h).a);
        print_u32((*p_h).b);
    }

    // P1-2: nested array past-the-end stride
    let a2 = [[1u32, 2, 3, 4], [5, 6, 7, 8]];
    let r2 = a2.as_ptr_range();
    print_usize(r2.end.addr() - r2.start.addr());
}
