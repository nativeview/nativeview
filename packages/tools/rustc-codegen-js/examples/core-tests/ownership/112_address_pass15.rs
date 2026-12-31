//! Wave 11O Pass 15 end-to-end regressions (all 11 findings across 3 universal roots):
//!   Group A: P1-1 (Box<u32> -> FourByteWrapper -> *mut u8 -> realloc -> expose -> *const u32),
//!            P1-6 (OneByteU8 -> *const i8 / *const bool / *mut i8),
//!            P1-7 (rt.wrap over ByteSlot step=1 and ptr::eq),
//!            P2-1 (rt.wrap on struct & tuple field pointers: addr, ptr::eq, nested write).
//!   Group B: P1-3 (rt.made/_pin_slot preserving parent fs/fl on (*p_inner).y),
//!            P1-4 (pre-expose to_linear on Box<OuterArrS>, Vec<[i32; 4]>, Box<[i32; 4]>),
//!            P2-3 (Box<Big66WithArr> pre-expose to_linear address & alias coherence),
//!            P1-8 ((*p_arr)[1].y on Box::into_raw([S; 2]) and field *mut [S; 2]),
//!            P2-2 (ptr::eq(&raw const b0.arr[0], &raw const *b0) on Box<Outer0Arr>).
//!   Group C: P1-5 (chunk_slice width=0 on non-zero-offset u32 origin & linear address ptr::eq).

#![no_std]
#![no_main]
extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, dealloc, realloc};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::mem::{offset_of, size_of};
use prelude::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct OneByteU8 {
    v: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FourByteWrapper {
    v: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InnerW {
    v: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterW {
    inner: InnerW,
}

#[repr(C)]
struct Holder {
    head: u32,
    x: u32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct S {
    x: u32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct S2 {
    x: u64,
    y: u64,
}

#[repr(C)]
struct OuterInner {
    head: u32,
    inner: S2,
}

#[repr(C)]
struct OuterArrS {
    head: u32,
    arr: [S; 2],
}

#[repr(C)]
struct Outer0Arr {
    arr: [S; 2],
    tail: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct B {
    a: u32,
    b: u32,
}

#[repr(C)]
struct Big66WithArr {
    pad: [B; 33],
    arr: [i32; 4],
}

/// Group A: P1-1, P1-6, P1-7, P2-1.
#[inline(never)]
fn group_a_wrap_scale_realloc() {
    // P1-1: Box::new(u32) -> FourByteWrapper -> *mut u8 -> realloc -> expose -> *const u32
    unsafe {
        let raw = Box::into_raw(Box::new(0x1122_3344u32));
        let pw4 = raw as *mut FourByteWrapper;
        let grown = realloc(pw4 as *mut u8, Layout::new::<u32>(), 16);
        let addr = grown as usize;
        print_u32(*(addr as *const u32));
        *(addr as *mut u32) = 0x5566_7788;
        print_u32(*(grown as *const u32));
        dealloc(grown, Layout::from_size_align(16, 4).unwrap());
    }

    // P1-6: OneByteU8 over [239u8, 1] cast to *const i8 / *const bool / *mut i8
    let mut a_u8: [u8; 2] = [239, 1];
    let pw = a_u8.as_mut_ptr() as *mut OneByteU8;
    unsafe {
        print_i32(*(pw as *const i8) as i32);
        print_bool(*(pw.add(1) as *const bool));
        *(pw as *mut i8) = -17;
        print_u32(a_u8[0] as u32);
        *(pw as *mut i8) = -5;
        print_u32(a_u8[0] as u32);
        print_u32(*(pw as *const u8) as u32);
    }

    // P1-7: rt.wrap over ByteSlot uses step=1 and ptr::eq matches ByteSlot
    let a32: [u32; 2] = [0x1122_3344, 0x5566_7788];
    let pu8 = a32.as_ptr() as *const u8;
    let pw1 = pu8 as *const OneByteU8;
    unsafe {
        print_usize((pw1.add(1) as usize) - (pw1 as usize));
        print_bool(core::ptr::eq(pw1.add(1) as *const (), pu8.add(1) as *const ()));
        print_u32((*pw1.add(1)).v as u32);
        print_u32((*pw1.add(4)).v as u32);
        let pu8_1 = pu8.add(1);
        let pw1_1 = pu8_1 as *const OneByteU8;
        print_u32((*pw1_1).v as u32);
        print_u32((*pw1_1.add(1)).v as u32);
        print_bool(core::ptr::eq(pw1_1.add(1) as *const (), pu8.add(2) as *const ()));
    }

    // P2-1: rt.wrap on struct field pointer preserves addr, ptr::eq, and nested writes
    let mut h = Holder { head: 1, x: 0x1122_3344, y: 0x5566_7788 };
    let px = &raw mut h.x;
    let pw4 = px as *mut FourByteWrapper;
    let po = px as *mut OuterW;
    print_bool((pw4 as usize) == (px as usize));
    print_bool(core::ptr::eq(pw4 as *const (), px as *const ()));
    unsafe {
        (*po).inner = InnerW { v: 0x1234_5678 };
        print_u32(h.x);
        *po = OuterW { inner: InnerW { v: 0x9abc_def0 } };
        print_u32(h.x);
        print_u32(h.head);
        print_u32(h.y);
    }

    // P2-1b: tuple field pointer wrap
    let mut tup: (u32, u32) = (10, 20);
    let pt1 = &raw mut tup.1;
    let ptw = pt1 as *mut OuterW;
    print_bool((ptw as usize) == (pt1 as usize));
    unsafe {
        (*ptw).inner = InnerW { v: 42 };
        print_u32(tup.0);
        print_u32(tup.1);
    }
}

/// Group B: P1-3, P1-4, P2-3, P1-8, P2-2.
#[inline(never)]
fn group_b_enclosing_root_and_pinning() {
    // P1-3: (*p_inner).y preserves parent fs/fl from p_inner
    let mut b = Box::new(OuterInner { head: 1, inner: S2 { x: 10, y: 20 } });
    let p_inner = &raw mut b.inner;
    let py = unsafe { (&raw mut (*p_inner).y) as *mut Pair };
    let b_addr = (&raw mut *b) as usize;
    let y_off = offset_of!(OuterInner, inner) + offset_of!(S2, y);
    print_bool((py as usize) == b_addr + y_off);
    unsafe {
        (*py).0 = 777;
        print_u32((b.inner.y & 0xffff_ffff) as u32);
        let pb = (b_addr + y_off) as *mut Pair;
        print_i32((*pb).0);
    }
    drop(b);

    // P1-4a: Box<OuterArrS> pre-expose to_linear walks through array-element home
    let mut ba = Box::new(OuterArrS { head: 1, arr: [S { x: 10, y: 20 }, S { x: 30, y: 40 }] });
    let px1 = (&raw mut ba.arr[1].x) as *mut Pair;
    let ba_addr = (&raw mut *ba) as usize;
    let s1_off = offset_of!(OuterArrS, arr) + size_of::<S>();
    print_bool((px1 as usize) == ba_addr + s1_off);
    unsafe {
        (*px1).1 = 888;
        print_u32(ba.arr[1].y);
        let pba = (ba_addr + s1_off) as *mut Pair;
        print_i32((*pba).1);
    }
    drop(ba);

    // P1-4b: Vec<[i32; 4]> pre-expose to_linear promotes full Vec coherently
    let mut v: Vec<[i32; 4]> = vec![[1, 2, 3, 4], [5, 6, 7, 8]];
    let p1 = v[1].as_mut_ptr() as *mut Pair;
    let v_addr = v.as_mut_ptr() as usize;
    print_bool((p1 as usize) == v_addr + 16);
    unsafe {
        (*p1).0 = 999;
        print_i32(v[1][0]);
        let pv = (v_addr + 16) as *mut Pair;
        print_i32((*pv).0);
    }
    drop(v);

    // P1-4c: Box<[i32; 4]> pre-expose to_linear promotes through _boxes heap block
    let mut barr: Box<[i32; 4]> = Box::new([10, 20, 30, 40]);
    let pa = barr.as_mut_ptr() as *mut Pair;
    let barr_addr = (&raw mut *barr) as usize;
    print_bool((pa as usize) == barr_addr);
    unsafe {
        (*pa).1 = 555;
        print_i32(barr[1]);
        let pbarr = barr_addr as *mut Pair;
        print_i32((*pbarr).1);
    }
    drop(barr);

    // P2-3: Box<Big66WithArr> (>64 leaves, no fl) pre-expose to_linear keeps canonical addr
    let mut bb = Box::new(Big66WithArr { pad: [B { a: 0, b: 0 }; 33], arr: [10, 20, 30, 40] });
    let pbb = bb.arr.as_mut_ptr() as *mut Pair;
    let bb_addr = (&raw mut *bb) as usize;
    let arr_off = offset_of!(Big66WithArr, arr);
    print_bool((pbb as usize) == bb_addr + arr_off);
    unsafe {
        (*pbb).0 = 321;
        print_i32(bb.arr[0]);
        let pbb2 = (bb_addr + arr_off) as *mut Pair;
        print_i32((*pbb2).0);
    }
    drop(bb);

    // P1-8: (*p_arr)[1].y on Box::into_raw([S; 2]) and field *mut [S; 2]
    unsafe {
        let p_arr = Box::into_raw(Box::new([S { x: 1, y: 2 }, S { x: 3, y: 4 }]));
        let py = (&raw mut (*p_arr)[1].y) as usize;
        print_bool(py == (p_arr as usize) + size_of::<S>() + offset_of!(S, y));
        drop(Box::from_raw(p_arr));
    }
    let mut oa = OuterArrS { head: 7, arr: [S { x: 1, y: 2 }, S { x: 3, y: 4 }] };
    let p_oarr: *mut [S; 2] = &raw mut oa.arr;
    unsafe {
        let py = (&raw mut (*p_oarr)[1].y) as usize;
        print_bool(py == (&raw const oa as usize) + offset_of!(OuterArrS, arr) + size_of::<S>() + offset_of!(S, y));
    }

    // P2-2: ptr::eq(&raw const b0.arr[0], &raw const *b0) on Box<Outer0Arr>
    let b0 = Box::new(Outer0Arr { arr: [S { x: 1, y: 2 }, S { x: 3, y: 4 }], tail: 9 });
    print_bool(core::ptr::eq(&raw const b0.arr[0] as *const (), &raw const *b0 as *const ()));
    print_bool(!core::ptr::eq(&raw const b0.arr[1] as *const (), &raw const *b0 as *const ()));
    print_bool(core::ptr::eq(b0.arr.as_ptr() as *const (), &raw const *b0 as *const ()));
    drop(b0);
}

/// Group C: P1-5 (chunk_slice width=0 on non-zero-offset u32 origin & linear address).
#[inline(never)]
fn group_c_chunk_slice_zero_width() {
    let a32: [u32; 2] = [10, 20];
    unsafe {
        let p1 = a32.as_ptr().add(1);
        let s1: &[[u32; 0]] = core::slice::from_raw_parts(p1 as *const [u32; 0], 3);
        print_bool((s1.as_ptr() as usize) == (p1 as usize));
        print_bool(core::ptr::eq(s1.as_ptr() as *const (), p1 as *const ()));
        print_bool(core::ptr::eq(s1.as_ptr() as *const u8, p1 as *const u8));

        let p_lin = core::ptr::without_provenance::<[u32; 0]>(0x10000);
        let s_lin: &[[u32; 0]] = core::slice::from_raw_parts(p_lin, 3);
        print_usize(s_lin.as_ptr() as usize);
        print_bool(core::ptr::eq(s_lin.as_ptr(), p_lin));
        print_bool(core::ptr::eq(s_lin.as_ptr() as *const (), p_lin as *const ()));
    }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let _ = bytes();
    group_a_wrap_scale_realloc();
    group_b_enclosing_root_and_pinning();
    group_c_chunk_slice_zero_width();
}
