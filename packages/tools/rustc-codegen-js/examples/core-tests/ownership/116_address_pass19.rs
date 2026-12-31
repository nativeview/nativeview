//! Wave 11O Pass 19 end-to-end regressions (P0-1..P0-7, P1-1..P1-5, P2-1..P2-2):
//!   P0-1: `vec_realloc` / `detachRealloc` preserving live linear-written spare slots (`Vec<S>`, `alloc`+`realloc`, `Vec<WithStr>`)
//!   P0-2: stacked/direct `restruct` views (`aggregateView`, `wrap`, `restruct(restruct)`, direct `expose`, `ByteSlot` -> `to_linear`)
//!   P0-3: nested structs inside `restruct` (both renamed `OuterA -> OuterB` and same-named `Inner`)
//!   P0-4: `restruct` field references without `fl` (`&(*pb).q`, `&mut (*pb).q` -> `expose` & `to_linear`)
//!   P0-5: `promoteAggregate` honoring unpinned `Box<HolderS>.inner` `of.buf`/`of.fo`/`of.fs`/`of.fl`
//!   P0-6: `rt.unscale` typed layout check (`SRev`, `SF32`, `Outer(inner: S) -> SF32`, uninit `Vec<S>`)
//!   P0-7: `rt.window` preserving struct-field string keys (`(&raw const h.x) as *const [u32; 1]`)
//!   P1-1 & P2-1: dangling `u32 -> u8 -> u32`, `is_null()`, and `offset_from`
//!   P1-2: `chunk_slice(width=0)` over offset dangling pointer
//!   P1-3: `rt.thin` on `*const [u32; 0]` -> `*const TwoU16`
//!   P1-4: `OuterMuS` `MaybeUninit<[S; 2]>::assume_init_ref()` typed `ptr::eq`
//!   P1-5: `rt.wrap` over offset struct-field `ByteSlot` (`((&raw const h.a).wrapping_add(1) as *const WrapU32).wrapping_sub(1)`)
//!   P2-2: zero-width aggregate array window at non-zero index

#![no_std]
#![no_main]
extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, alloc, dealloc, realloc};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::mem::{MaybeUninit, offset_of, size_of};
use prelude::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct S {
    x: u32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AltS {
    p: u32,
    q: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AltS2 {
    u: u32,
    v: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SRev {
    y: u32,
    x: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SF32 {
    x: f32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TwoU16 {
    a: u16,
    b: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WrapU32 {
    v: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterA {
    head: u32,
    inner: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterB {
    h: u32,
    sub: AltS,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterBSame {
    h: u32,
    sub: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterZ {
    inner: S,
    z: u32,
}

#[repr(C)]
struct Holder {
    head: u32,
    x: u32,
    y: u32,
}

#[repr(C)]
struct HolderS {
    head: u32,
    inner: S,
}

#[repr(C)]
struct PairFields {
    a: u32,
    b: u32,
}

#[repr(C)]
struct WithStr {
    tag: u32,
    text: &'static str,
}

#[repr(C)]
struct OuterMuS {
    head: u32,
    arr: MaybeUninit<[S; 2]>,
}

#[inline(never)]
fn expose_u32_ref(r: &u32) -> usize {
    (r as *const u32) as usize
}

#[inline(never)]
fn to_lin_u32_ref(r: &mut u32) -> *mut Pair {
    (r as *mut u32) as *mut Pair
}

#[inline(never)]
fn group_p0_1_realloc_linear_writes() {
    // 1. Vec<S>: linear write into spare capacity + set_len + reserve
    let mut v: Vec<S> = Vec::with_capacity(4);
    v.push(S { x: 1, y: 2 });
    let vp = (v.as_mut_ptr() as usize) as *mut Pair;
    unsafe {
        (*vp.add(1)).0 = 111;
        (*vp.add(1)).1 = 222;
        v.set_len(2);
    }
    v.push(S { x: 3, y: 4 });
    v.reserve(8);
    print_u32(v[0].x);
    print_u32(v[1].x);
    print_u32(v[1].y);
    print_u32(v[2].x);

    // 2. alloc + linear write into slot 1 + realloc
    let stride = size_of::<S>();
    let l1 = Layout::from_size_align(stride * 2, core::mem::align_of::<S>()).unwrap();
    let l2 = Layout::from_size_align(stride * 4, core::mem::align_of::<S>()).unwrap();
    unsafe {
        let raw = alloc(l1) as *mut S;
        raw.write(S { x: 10, y: 20 });
        let lp = (raw as usize) as *mut Pair;
        (*lp.add(1)).0 = 30;
        (*lp.add(1)).1 = 40;
        let grown = realloc(raw as *mut u8, l1, stride * 4) as *mut S;
        print_u32((*grown).x);
        print_u32((*grown.add(1)).x);
        print_u32((*grown.add(1)).y);
        dealloc(grown as *mut u8, l2);
    }

    // 3. Vec<WithStr>: copy valid WithStr words into spare slot 1 + set_len(2) + reserve(8)
    let mut vw: Vec<WithStr> = Vec::with_capacity(4);
    vw.push(WithStr { tag: 7, text: "hello" });
    let vwp = (vw.as_mut_ptr() as usize) as *mut Pair;
    unsafe {
        let src = vwp as *const u8;
        let dst = (vwp as *mut u8).add(size_of::<WithStr>());
        core::ptr::copy_nonoverlapping(src, dst, size_of::<WithStr>());
        *(dst as *mut u32) = 88;
        vw.set_len(2);
    }
    vw.reserve(8);
    print_u32(vw[0].tag);
    print_u32(vw[1].tag);
    print_usize(vw[1].text.len());
}

#[inline(never)]
fn group_p0_2_stacked_restruct() {
    // (a) aggregateView over restruct
    let mut a1 = [S { x: 0x1122_3344, y: 0x5566_7788 }, S { x: 1, y: 2 }];
    let pb1 = a1.as_mut_ptr() as *mut AltS;
    let p2 = (pb1 as *mut u8) as *mut TwoU16;
    unsafe {
        let lb = (&raw mut (*p2).b) as *mut Pair;
        print_u32(*(lb as *const u16) as u32);
        *(lb as *mut u16) = 0x9999;
    }
    print_u32(a1[0].x);

    // (b) wrap over restruct field
    let a2 = [S { x: 111, y: 222 }, S { x: 333, y: 444 }];
    let pb2 = a2.as_ptr() as *const AltS;
    unsafe {
        let pw = (&raw const (*pb2).q) as *const WrapU32;
        let wa = (&raw const (*pw).v) as usize;
        print_u32(*(wa as *const u32));
        print_u32(*((wa + 4) as *const u32));
    }

    // (c) stacked restruct(restruct([S; 2]))
    let a3 = [S { x: 111, y: 222 }, S { x: 333, y: 444 }];
    let pb3 = (a3.as_ptr() as *const AltS) as *const AltS2;
    unsafe {
        let va = (&raw const (*pb3).v) as usize;
        print_u32(*(va as *const u32));
        print_u32(*((va + 4) as *const u32));
    }

    // (d) direct restruct expose
    let a4 = [S { x: 111, y: 222 }, S { x: 333, y: 444 }];
    let da = (a4.as_ptr() as *const AltS) as usize;
    unsafe {
        print_u32(*(da as *const u32));
        print_u32(*((da + 4) as *const u32));
    }

    // (e) ByteSlot over restruct -> to_linear
    let mut a5 = [S { x: 111, y: 222 }, S { x: 333, y: 444 }];
    let bs5 = ((a5.as_mut_ptr() as *mut AltS) as *mut u8) as *mut Pair;
    unsafe {
        print_i32((*bs5).0);
        print_i32((*bs5).1);
        (*bs5).1 = 999;
    }
    print_u32(a5[0].y);
}

#[inline(never)]
fn group_p0_3_4_5_nested_ref_and_field() {
    // P0-3(a): renamed nested struct inside restruct
    let mut a1 = [
        OuterA { head: 10, inner: S { x: 111, y: 222 } },
        OuterA { head: 20, inner: S { x: 333, y: 444 } },
    ];
    let pb1 = a1.as_mut_ptr() as *mut OuterB;
    unsafe {
        let qa = (&raw const (*pb1).sub.q) as usize;
        let ba = a1.as_ptr() as usize;
        print_bool(qa == ba + 8);
        print_u32(*(qa as *const u32));
        print_u32(*((qa - 8) as *const u32));
        let lq = (&raw mut (*pb1).sub.q) as *mut Pair;
        print_i32((*lq).0);
        print_i32((*lq).1);
        (*lq).0 = 999;
    }
    print_u32(a1[0].inner.y);

    // P0-3(b): same-named nested struct inside restruct
    let mut a2 = [
        OuterA { head: 10, inner: S { x: 111, y: 222 } },
        OuterA { head: 20, inner: S { x: 333, y: 444 } },
    ];
    let pb2 = a2.as_mut_ptr() as *mut OuterBSame;
    unsafe {
        let ly = (&raw mut (*pb2).sub.y) as *mut Pair;
        print_i32((*ly).0);
        print_i32((*ly).1);
        (*ly).0 = 777;
    }
    print_u32(a2[0].inner.y);

    // P0-4: restruct field reference without fl
    let mut a3 = [S { x: 111, y: 222 }, S { x: 333, y: 444 }];
    let pb3 = a3.as_mut_ptr() as *mut AltS;
    unsafe {
        let qa = expose_u32_ref(&(*pb3).q);
        print_u32(*(qa as *const u32));
        print_u32(*((qa + 4) as *const u32));
        let lq = to_lin_u32_ref(&mut (*pb3).q);
        print_i32((*lq).0);
        print_i32((*lq).1);
        (*lq).1 = 888;
    }
    print_u32(a3[1].x);

    // P0-5: promoteAggregate on unpinned Box<HolderS>.inner
    let mut b = Box::new(HolderS { head: 99, inner: S { x: 10, y: 20 } });
    let pb5 = (&raw mut b.inner) as *mut AltS;
    unsafe {
        let lq = (&raw mut (*pb5).q) as *mut Pair;
        print_u32(*((lq as *const u8).sub(8) as *const u32));
        (*lq).0 = 555;
    }
    print_u32(b.inner.y);
    drop(b);
}

#[inline(never)]
fn group_p0_6_7_and_p1_p2() {
    // P0-6(a): S -> SRev, S -> SF32, OuterZ(inner: S) -> SF32
    let s1 = S { x: 1.0f32.to_bits(), y: 222 };
    unsafe {
        let pr = ((&raw const s1) as *const u8) as *const SRev;
        print_u32((*pr).y);
        print_u32((*pr).x);
        let pf = ((&raw const s1) as *const u8) as *const SF32;
        print_u32((*pf).x as u32);
        print_u32((*pf).y);
    }
    let oz = OuterZ { inner: S { x: 1.0f32.to_bits(), y: 222 }, z: 7 };
    unsafe {
        let pf = ((&raw const oz) as *const u8) as *const SF32;
        print_u32((*pf).x as u32);
        print_u32((*pf).y);
    }

    // P0-6(b): uninitialized Vec<S> written through AltS view
    let mut vs: Vec<S> = Vec::with_capacity(2);
    unsafe {
        let pa = (vs.as_mut_ptr() as *mut u8) as *mut AltS;
        pa.write(AltS { p: 111, q: 222 });
        vs.set_len(1);
    }
    print_u32(vs[0].x);
    print_u32(vs[0].y);

    // P0-7: rt.window over struct field string key
    let h = Holder { head: 1, x: 0x1122_3344, y: 0x5566_7788 };
    unsafe {
        let p1 = (&raw const h.x) as *const [u32; 1];
        print_u32((*p1)[0]);
    }

    // P1-1 & P2-1: dangling u32 -> u8 -> u32 + is_null + offset_from
    let vu32: Vec<u32> = Vec::new();
    let p1 = vu32.as_ptr().wrapping_add(1);
    let back = (p1 as *const u8) as *const u32;
    print_bool(back.addr() == p1.addr());
    let p0 = (p1 as *const u8).wrapping_sub(8) as *const u32;
    print_bool(p0.is_null());
    unsafe {
        print_i32(p1.offset_from(vu32.as_ptr()) as i32);
    }

    // P1-2: chunk_slice(width=0) over offset dangling pointer
    unsafe {
        let sd: &[[u32; 0]] = core::slice::from_raw_parts(p1 as *const [u32; 0], 2);
        print_bool(sd.as_ptr().addr() == p1.addr());
    }

    // P1-3: rt.thin on *const [u32; 0] -> *const TwoU16
    let a32: [u32; 2] = [0x1122_3344, 0x5566_7788];
    unsafe {
        let s32: &[[u32; 0]] = core::slice::from_raw_parts(a32.as_ptr() as *const [u32; 0], 2);
        let p2 = s32.as_ptr() as *const TwoU16;
        print_u32((*p2).a as u32);
        print_u32((*p2).b as u32);
    }

    // P1-4: OuterMuS MaybeUninit<[S; 2]>::assume_init_ref() typed ptr::eq
    let omu = OuterMuS { head: 3, arr: MaybeUninit::new([S { x: 11, y: 22 }, S { x: 33, y: 44 }]) };
    unsafe {
        let r = omu.arr.assume_init_ref();
        print_bool(core::ptr::eq(
            (&raw const r[1]) as *const u8,
            ((&raw const omu) as *const u8).add(offset_of!(OuterMuS, arr) + size_of::<S>()),
        ));
    }

    // P1-5: rt.wrap over offset struct-field ByteSlot
    let pf = PairFields { a: 10, b: 20 };
    unsafe {
        let p = ((&raw const pf.a).wrapping_add(1) as *const WrapU32).wrapping_sub(1);
        print_u32((*p).v);
    }

    // P2-2: zero-width aggregate array window at non-zero index
    let a_s = [S { x: 1, y: 2 }, S { x: 3, y: 4 }];
    let pw = a_s.as_ptr().wrapping_add(1) as *const [S; 0];
    print_usize(pw.addr() - a_s.as_ptr().addr());
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_entry() {
    group_p0_1_realloc_linear_writes();
    group_p0_2_stacked_restruct();
    group_p0_3_4_5_nested_ref_and_field();
    group_p0_6_7_and_p1_p2();
}
