//! Wave 11O Pass 20 end-to-end regressions (P0-1..P0-10, P1-1..P1-4, P2-1..P2-2):
//!   P0-1/P2-1/P2-2: `rt._put` skipping lazy spare-slot getters on `Vec<WithStr>::push` before/after `reserve`
//!   P0-2: `realloc` on promoted unwindowed `Box<[S; 2]>` via erased `*mut ()`
//!   P0-3: `unwrapStructView` `directSlot` for `of.key !== undefined` and 2-level nested `restruct`
//!   P0-4: `lin_addr` / `scale` unwrapping `_struct_views` (`-Copt-level=3` `container_of` after `to_linear`)
//!   P0-5: `composeFields` preserving nested sub-maps when outer `restruct` keeps nested type (`> 64` leaves)
//!   P0-6: `leavesCompatible` / `unscale` soundness on opaque `leaves::bytes` tails and `container_of` (`size > of.size`)
//!   P0-7: `rt.thin` on `[S; 0]` checking `leavesCompatible` (`SRev`, `SF32`, uninit `Vec<S>`) + linear origin
//!   P0-8: `rt.wrap` `wrap-field` cache key (`elemKind`/`elemSz`/`phase`) and unaligned offset `ByteSlot`
//!   P0-9: struct-field `window(h.x, 1)` offset round-trip write + `expose`/`from_addr`
//!   P0-10: `isOtherLive` index check + live refresh across `slice::swap` on `> 64`-leaf `restruct`
//!   P1-1..P1-4: dangling `window`/`slice`/`subslice`, past-the-end `tail_rec` stride, `_element_view` `fo`

#![no_std]
#![no_main]
extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, dealloc, realloc};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::mem::{offset_of, size_of};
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
struct HolderOuter {
    head: u32,
    outer: OuterA,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MidA {
    pad: u32,
    s: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MidB {
    pad: u32,
    sub: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Outer2A {
    tag: u32,
    mid_a: MidA,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Outer2B {
    tag: u32,
    mid: MidB,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Big66OuterA {
    pad: [S; 33],
    mid: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Big66OuterB {
    pad: [S; 33],
    mid_b: AltS,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Big66OuterC {
    pad: [S; 33],
    mid_c: AltS,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Big66A {
    pad: [S; 33],
    q: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Big66B {
    pad: [S; 33],
    bq: u32,
}

#[repr(C)]
struct WithStr {
    tag: u32,
    text: &'static str,
}

#[repr(C)]
struct WithByteF32Src {
    a: u8,
    x: u32,
    tail: &'static str,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WithByteF32Dst {
    a: u8,
    x: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterFirst {
    inner: S,
    tail: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterFirstF32 {
    inner: S,
    tail: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterSwapped {
    a: u32,
    b: u32,
    c: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Wu8(u8);

#[repr(C)]
#[derive(Clone, Copy)]
struct Wu32(u32);

#[repr(C)]
#[derive(Clone, Copy)]
struct Wf32(f32);

#[repr(C)]
struct Holder {
    head: u32,
    x: u32,
    y: u32,
}

#[repr(C)]
struct PairFields {
    a: u32,
    b: u32,
}

#[inline(never)]
fn expose_u32_ref(r: &u32) -> usize {
    (r as *const u32) as usize
}

#[inline(never)]
fn erase_ptr<T>(p: *mut T) -> *mut () {
    p as *mut ()
}

#[inline(never)]
fn group_p0_1_to_5() {
    // P0-1: Vec<WithStr> truly promoted to linear memory + garbage spare capacity -> push before/after reserve(8)
    let mut vw: Vec<WithStr> = Vec::with_capacity(4);
    vw.push(WithStr { tag: 7, text: "hello" });
    let vp = (vw.as_mut_ptr() as usize) as *mut Pair;
    unsafe {
        let s1 = (vp as *mut u8).add(size_of::<WithStr>()) as *mut u32;
        *s1 = 0xdead_beef;
        *s1.add(1) = 0x7fff_fff0;
        *s1.add(2) = 0x1000;
        let s2 = (vp as *mut u8).add(size_of::<WithStr>() * 2) as *mut u32;
        *s2 = 0xdead_beef;
        *s2.add(1) = 0x7fff_fff0;
        *s2.add(2) = 0x1000;
    }
    vw.push(WithStr { tag: 99, text: "world" });
    vw.reserve(8);
    vw.push(WithStr { tag: 42, text: "fresh" });
    print_u32(vw[0].tag);
    print_u32(vw[1].tag);
    print_usize(vw[1].text.len());
    print_u32(vw[2].tag);
    print_usize(vw[2].text.len());
    drop(vw);

    // P0-2: promoted unwindowed Box<[S; 2]> -> erased *mut () -> realloc -> read
    let mut ba = Box::new([S { x: 1, y: 2 }, S { x: 3, y: 4 }]);
    let pba = ba.as_mut_ptr() as *mut AltS;
    unsafe {
        let lq = (&raw mut (*pba).q) as *mut Pair;
        (*lq).0 = 20;
    }
    let raw = erase_ptr(Box::into_raw(ba));
    let l16 = Layout::from_size_align(size_of::<S>() * 2, core::mem::align_of::<S>()).unwrap();
    let l32 = Layout::from_size_align(size_of::<S>() * 4, core::mem::align_of::<S>()).unwrap();
    unsafe {
        let grown = realloc(raw as *mut u8, l16, size_of::<S>() * 4) as *mut S;
        print_u32((*grown).x);
        print_u32((*grown).y);
        print_u32((*grown.add(1)).x);
        dealloc(grown as *mut u8, l32);
    }

    // P0-3 Case A: Box<HolderOuter>.outer -> OuterBSame (of.key !== undefined) -> container_of
    let mut b1 = Box::new(HolderOuter {
        head: 99,
        outer: OuterA { head: 10, inner: S { x: 1, y: 2 } },
    });
    let pb1 = (&raw mut b1.outer) as *mut OuterBSame;
    unsafe {
        let ly = (&raw mut (*pb1).sub.y) as *mut Pair;
        print_u32(*((ly as *const u8).sub(12) as *const u32));
        (*ly).0 = 555;
    }
    print_u32(b1.outer.inner.y);
    drop(b1);

    // P0-3 Case B: 2-level nested restruct (Outer2A -> Outer2B, renamed mid with same-named sub: S)
    let mut b2 = Box::new(Outer2A {
        tag: 10,
        mid_a: MidA { pad: 7, s: S { x: 11, y: 22 } },
    });
    let pb2 = (&raw mut *b2) as *mut Outer2B;
    unsafe {
        let ly = (&raw mut (*pb2).mid.sub.y) as *mut Pair;
        let tag_ptr = (ly as *const u8).sub(12) as *const u32;
        print_bool((&raw const b2.tag) as usize == tag_ptr as usize);
        print_u32(*tag_ptr);
        (*ly).0 = 666;
    }
    print_u32(b2.mid_a.s.y);
    drop(b2);

    // P0-4: lin_addr / scale unwrapping _struct_views (-Copt-level=3 container_of after to_linear)
    let mut b3 = Box::new(HolderOuter {
        head: 77,
        outer: OuterA { head: 10, inner: S { x: 1, y: 2 } },
    });
    let pb3 = (&raw mut b3.outer) as *mut OuterB;
    unsafe {
        let lq = (&raw mut (*pb3).sub.q) as *mut Pair;
        print_u32(*((lq as *const u8).sub(12) as *const u32));
    }
    drop(b3);

    // P0-5: composeFields preserves nested sub-map when outer restruct keeps nested struct type (true >64 leaves)
    let z = S { x: 0, y: 0 };
    let big = Big66OuterA { pad: [z; 33], mid: S { x: 111, y: 222 } };
    let pc = ((&raw const big) as *const Big66OuterB) as *const Big66OuterC;
    unsafe {
        let qa = (&raw const (*pc).mid_c.q) as usize;
        print_u32(*(qa as *const u32));
    }
}

#[inline(never)]
fn group_p0_6_to_10_and_p1() {
    // P0-6(a): leavesCompatible rejects opaque leaves::bytes tail overlap
    let wb = WithByteF32Src { a: 7, x: 1.0f32.to_bits(), tail: "tail" };
    unsafe {
        let pd = ((&raw const wb) as *const u8) as *const WithByteF32Dst;
        print_u32((*pd).a as u32);
        print_u32((*pd).x as u32);
    }

    // P0-6(b): unscale container_of (size > of.size) rejects incompatible OuterFirstF32 / OuterSwapped
    let oa = OuterFirst { inner: S { x: 1, y: 2 }, tail: 1.0f32.to_bits() };
    unsafe {
        let pf = ((&raw const oa.inner) as *const u8) as *const OuterFirstF32;
        let ps = ((&raw const oa.inner) as *const u8) as *const OuterSwapped;
        print_u32((*pf).tail as u32);
        print_u32((*ps).a);
        print_u32((*ps).b);
    }

    // P0-7: rt.thin on [S; 0] checks leavesCompatible (SRev / SF32 / uninit Vec<S>)
    let s1 = S { x: 1.0f32.to_bits(), y: 222 };
    unsafe {
        let cs: &[[S; 0]] = core::slice::from_raw_parts((&raw const s1) as *const [S; 0], 1);
        let pr = cs.as_ptr() as *const SRev;
        let pf = cs.as_ptr() as *const SF32;
        print_u32((*pr).y);
        print_u32((*pr).x);
        print_u32((*pf).x as u32);
        print_u32((*pf).y);
    }
    let mut vs: Vec<S> = Vec::with_capacity(2);
    unsafe {
        let cs: &mut [[S; 0]] = core::slice::from_raw_parts_mut(vs.as_mut_ptr() as *mut [S; 0], 1);
        let pa = cs.as_mut_ptr() as *mut AltS;
        pa.write(AltS { p: 111, q: 222 });
        vs.set_len(1);
    }
    print_u32(vs[0].x);
    print_u32(vs[0].y);

    // P0-8: rt.wrap wrap-field cache distinguishes elemKind/elemSz and handles unaligned byte offset
    let pf = PairFields { a: 0x1122_3344, b: 0x5566_7788 };
    unsafe {
        let base = (&raw const pf.a) as *const u8;
        let w8 = base as *const Wu8;
        let w32 = base as *const Wu32;
        let wf = ((&raw const pf.a).wrapping_byte_add(1) as *const Wu32).wrapping_byte_sub(1);
        let pf32 = PairFields { a: 1.0f32.to_bits(), b: 0 };
        let wflt = ((&raw const pf32.a) as *const u8) as *const Wf32;
        print_u32((*w8).0 as u32);
        print_u32((*w32).0);
        print_u32((*wf).0);
        print_u32((*wflt).0 as u32);
    }

    // P0-9: struct-field window(h.x, 1) expose + from_addr and offset round-trip write
    let mut h = Holder { head: 1, x: 0x1122_3344, y: 0x5566_7788 };
    unsafe {
        let wa = ((&raw const h.x) as *const [u32; 1]) as usize;
        print_u32(*(wa as *const u32));
        let pm = ((&raw mut h.x) as *mut [u32; 1]).wrapping_add(1).wrapping_sub(1);
        *pm = [0x9988_7766];
        print_u32(h.x);
    }

    // P0-10: isOtherLive tracks element index across slice::swap on true >64-leaf restruct
    let z = S { x: 0, y: 0 };
    let mut a5 = [Big66A { pad: [z; 33], q: 222 }, Big66A { pad: [z; 33], q: 444 }];
    let pb5 = a5.as_ptr() as *const Big66B;
    let addr0 = unsafe { expose_u32_ref(&(*pb5).bq) };
    a5.swap(0, 1);
    unsafe {
        print_u32(*(addr0 as *const u32));
    }

    // P1-1..P1-4: dangling window/slice/subslice, past-the-end tail_rec, _element_view fo
    let vu32: Vec<u32> = Vec::new();
    let p1 = vu32.as_ptr().wrapping_add(1);
    print_bool(((&raw const h.x) as *const [u32; 1]).addr() == (&raw const h.x).addr());
    print_bool((p1 as *const [u32; 1]).addr() == p1.addr());
    unsafe {
        let sl: &[u32] = core::slice::from_raw_parts(p1, 0);
        print_bool(sl.as_ptr().addr() == p1.addr());
        print_bool((&sl[0..0]).as_ptr().addr() == p1.addr());
    }
    let a_s = [S { x: 1, y: 2 }, S { x: 3, y: 4 }];
    let r_s = a_s.as_ptr_range();
    print_usize(r_s.end.addr() - r_s.start.addr());
    print_usize((a_s.as_ptr().wrapping_add(2) as *const [S; 0]).addr() - a_s.as_ptr().addr());
    let h4 = Holder { head: 1, x: 2, y: 3 };
    unsafe {
        let r1: &[u32; 1] = &*((&raw const h4.x) as *const [u32; 1]);
        print_bool(r1.as_ptr().addr() - (&raw const h4).addr() == offset_of!(Holder, x));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_entry() {
    group_p0_1_to_5();
    group_p0_6_to_10_and_p1();
}
