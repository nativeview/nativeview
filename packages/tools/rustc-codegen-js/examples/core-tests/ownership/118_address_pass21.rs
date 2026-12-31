//! Wave 11O Pass 21 end-to-end regressions (P0-1..P0-12, P1-1..P1-6, P2-1..P2-2):
//!   P0-1: nested `>64`-leaf `restruct` `directSlot` no cross-object UAF in `isOtherLive`/`pruneStaleOthers`
//!   P0-2: `_unwrap_struct_view` no inner `fl` leak onto `>64`-leaf outer `restruct` + stacked `>64`-leaf `show()` `fo`
//!   P0-3: promoted `Vec<WithStr>` garbage spare slot (`tail_rec`, `realloc`, field-by-field `made` init)
//!   P0-4: `copy_nonoverlapping` over aligned byte pointers on promoted `Vec<WithStr>` without aliasing
//!   P0-5: `rt.thin` on numeric exposed/linear addresses and linear `U8` slots outside `_origin`
//!   P0-6: field `ByteSlot` non-zero `of.at` in `unscale`/`typedSlot`/`recast`/`wrap`
//!   P0-7: `rt.unscale` `container_of` (`size > of.size`) with non-zero `of.fo`
//!   P0-8: promoted + erased `Box<[[S; 2]; 2]>` `realloc` without crashing on `#` placeholder leaves
//!   P0-9: `resolveDirectSlot` exact hop offsets on flattened `restruct` (`OuterMidA -> FlatMid`)
//!   P0-10: `linAddr` preserving `of.fo` on `ByteSlot` over `_struct_views`
//!   P0-11: `leavesCompatible` rejecting plain fields behind non-plain fields (`SrcMid -> DstMid`)
//!   P0-12: plain `>64`-leaf `[TrueBig66A; 2]` (`slice::swap`) & `Vec<TrueBig66A>` (`swap_remove`, `mem::replace`)
//!   P1-1..P1-6 & P2-2: stack-local linear reclamation, `[[u32; 4]; 2]` past-the-end stride,
//!   `without_provenance` slice, `window` over offset field `ByteSlot`, `ptr::eq` & `container_of` via `_view_home`,
//!   and unpromoted `Box<[S; 2]>` `realloc` retirement.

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
struct SF32 {
    x: f32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InnerBigA {
    pad: [S; 33],
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InnerBigB {
    pad: [S; 33],
    q: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterBigA {
    head: u32,
    inner: InnerBigA,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterBigB {
    h: u32,
    sub: InnerBigB,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TrueBig66OuterA {
    pad: [S; 33],
    mid: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TrueBig66OuterB {
    pad: [S; 33],
    mid_b: AltS,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TrueBig66OuterC {
    pad: [S; 33],
    mid_c: AltS,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TrueBig66A {
    pad: [S; 33],
    q: u32,
}

#[repr(C)]
struct WithStr {
    tag: u32,
    text: &'static str,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PairFields {
    a: u32,
    b: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Wu32(u32);

#[repr(C)]
#[derive(Clone, Copy)]
struct Wf32(f32);

#[repr(C)]
#[derive(Clone, Copy)]
struct Triple {
    a: u32,
    b: u32,
    c: u32,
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
struct Sub12 {
    x: u32,
    y: u32,
    tail: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MidA {
    pad: u32,
    s: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterMidA {
    head: u32,
    mid: MidA,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FlatMid {
    h: u32,
    pad: u32,
    sub: S,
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
struct HolderOuter {
    head: u32,
    outer: OuterA,
}

#[repr(C)]
struct SrcMid {
    a: u8,
    mid: &'static str,
    x: u32,
}

#[repr(C)]
struct DstMid {
    a: u8,
    mid: &'static str,
    x: f32,
}

#[repr(C)]
struct Holder {
    head: u32,
    x: u32,
    y: u32,
}

#[inline(never)]
fn erase_ptr<T>(p: *mut T) -> *mut () {
    p as *mut ()
}

#[inline(never)]
fn expose_u32_ref(r: &u32) -> usize {
    (r as *const u32) as usize
}

#[inline(never)]
fn mk_outer(x: u32, y: u32) -> TrueBig66OuterA {
    TrueBig66OuterA { pad: [S { x: 0, y: 0 }; 33], mid: S { x, y } }
}

#[inline(never)]
fn mk_big(q: u32) -> TrueBig66A {
    TrueBig66A { pad: [S { x: 0, y: 0 }; 33], q }
}

#[inline(never)]
fn group_p0_1_to_4() {
    let z = S { x: 0, y: 0 };

    // P0-1: nested >64-leaf restruct directSlot no cross-object UAF
    let mut b1 = Box::new(OuterBigA { head: 1, inner: InnerBigA { pad: [z; 33], y: 777 } });
    let pb1 = (&raw mut *b1) as *mut OuterBigB;
    unsafe {
        let a1 = (&raw mut (*pb1).sub.q) as usize;
        let _lp = a1 as *mut Pair;
        let _r1 = *(a1 as *const u32);
        let probe = Box::new(Pair(999, 888));
        print_u32(*(a1 as *const u32));
        print_u32(b1.inner.y);
        drop(probe);
    }
    drop(b1);

    // P0-2(a): Box<TrueBig66OuterA> -> B write 777 via *mut Pair (no inner fl leak)
    let mut b2 = Box::new(mk_outer(111, 222));
    let pb2 = (&raw mut *b2) as *mut TrueBig66OuterB;
    unsafe {
        let lq = (&raw mut (*pb2).mid_b.q) as *mut Pair;
        (*lq).0 = 777;
    }
    print_u32(b2.mid.y);
    drop(b2);

    // P0-2(a) array swap: [TrueBig66OuterA; 2] -> B + a.swap(0, 1)
    let mut arr2 = [mk_outer(111, 222), mk_outer(333, 444)];
    let pa2 = arr2.as_mut_ptr() as *mut TrueBig66OuterB;
    unsafe {
        let lq = (&raw mut (*pa2).mid_b.q) as *mut Pair;
        arr2.swap(0, 1);
        print_u32((*lq).0 as u32);
        print_u32(arr2[0].mid.y);
        (*lq).0 = 777;
        print_u32(arr2[0].mid.y);
        print_u32(arr2[1].mid.y);
    }

    // P0-2(b): stacked >64-leaf restruct (A -> B -> C) expose + read + write 333
    let mut b3 = Box::new(mk_outer(111, 222));
    let pc3 = ((&raw mut *b3) as *mut TrueBig66OuterB) as *mut TrueBig66OuterC;
    unsafe {
        let a3 = (&raw mut (*pc3).mid_c.q) as usize;
        print_u32(*(a3 as *const u32));
        *(a3 as *mut u32) = 333;
    }
    print_u32(b3.mid.y);
    drop(b3);

    // P0-3: promoted Vec<WithStr> garbage spare slot (tail_rec, realloc, field-by-field init)
    let mut vw: Vec<WithStr> = Vec::with_capacity(4);
    unsafe {
        vw.as_mut_ptr().write(WithStr { tag: 7, text: "hello" });
        vw.set_len(1);
    }
    let vp = (vw.as_mut_ptr() as usize) as *mut Pair;
    unsafe {
        let s1 = (vp as *mut u8).add(size_of::<WithStr>()) as *mut u32;
        *s1 = 0xdead_beef;
        *s1.add(1) = 0x10000;
        *s1.add(2) = 0x3fff_ffff;
        let rng = vw.as_slice().as_ptr_range();
        print_bool(rng.end.addr() - rng.start.addr() == size_of::<WithStr>());
        let p1 = vw.as_mut_ptr().add(1);
        (&raw mut (*p1).tag).write(88);
        (&raw mut (*p1).text).write("ok");
        vw.set_len(2);
    }
    print_u32(vw[1].tag);
    print_usize(vw[1].text.len());
    drop(vw);

    // P0-3(b): alloc::alloc::realloc on promoted len-0 Vec<WithStr> with garbage slot 0
    unsafe {
        let l_ws2 = Layout::from_size_align_unchecked(size_of::<WithStr>() * 2, core::mem::align_of::<WithStr>());
        let l_ws4 = Layout::from_size_align_unchecked(size_of::<WithStr>() * 4, core::mem::align_of::<WithStr>());
        let mut v0: Vec<WithStr> = Vec::with_capacity(2);
        let v0p = (v0.as_mut_ptr() as usize) as *mut Pair;
        let s0 = v0p as *mut u32;
        *s0 = 0xdead_beef;
        *s0.add(1) = 0x10000;
        *s0.add(2) = 0x3fff_ffff;
        let raw0 = v0.as_mut_ptr() as *mut u8;
        core::mem::forget(v0);
        let grown0 = realloc(raw0, l_ws2, l_ws4.size()) as *mut WithStr;
        grown0.write(WithStr { tag: 55, text: "clean" });
        print_u32((*grown0).tag);
        print_usize((&(*grown0).text).len());
        dealloc(grown0 as *mut u8, l_ws4);
    }

    // P0-4: copy_nonoverlapping over aligned byte pointers on promoted Vec<WithStr>
    let mut vc: Vec<WithStr> = Vec::with_capacity(2);
    unsafe {
        vc.as_mut_ptr().write(WithStr { tag: 12, text: "hello" });
        vc.set_len(1);
    }
    let _vcp = (vc.as_mut_ptr() as usize) as *mut Pair;
    unsafe {
        core::ptr::copy_nonoverlapping(
            vc.as_ptr() as *const u8,
            vc.as_mut_ptr().add(1) as *mut u8,
            size_of::<WithStr>(),
        );
        vc.set_len(2);
        vc[1].tag = 44;
    }
    print_u32(vc[0].tag);
    print_usize(vc[0].text.len());
    print_u32(vc[1].tag);
    print_usize(vc[1].text.len());
    drop(vc);
}

#[inline(never)]
fn group_p0_5_to_12_and_p1() {
    // P0-5: rt.thin on numeric exposed & linear addresses and linear U8 slots
    let s = S { x: 1.0f32.to_bits(), y: 222 };
    unsafe {
        let sa = (&raw const s) as usize;
        let p_s = (sa as *const ()) as *const S;
        let p_alt = (sa as *const ()) as *const AltS;
        let p_f32 = (sa as *const ()) as *const SF32;
        print_u32((*p_s).y);
        print_u32((*p_alt).q);
        print_u32((*p_f32).x as u32);
    }
    let bp = Box::new(Pair(111, 222));
    unsafe {
        let lp = (&raw const *bp) as *const Pair;
        let p1 = (lp as *const ()) as *const S;
        let p2 = ((lp as *const u8) as *const ()) as *const S;
        print_u32((*p1).x);
        print_u32((*p2).y);
    }
    drop(bp);
    let mut bpf = Box::new(PairFields { a: 0x1122_3344, b: 0x5566_7788 });
    let _lp = (&raw mut bpf.a) as *mut Pair;
    unsafe {
        let w = ((&raw const bpf.a).wrapping_byte_add(1) as *const Wu32).wrapping_byte_sub(1);
        print_u32((*w).0);
    }
    drop(bpf);

    // P0-6: field ByteSlot non-zero of.at in unscale/recast/wrap
    let pf = PairFields { a: 0x1122_3344, b: 0x5566_7788 };
    let hf = PairFields { a: 1.0f32.to_bits(), b: 2.0f32.to_bits() };
    unsafe {
        print_u32(*(((&raw const pf.a) as *const u8).wrapping_add(4) as *const u32));
        print_u32(*(((&raw const pf.b) as *const u8).wrapping_sub(4) as *const u32));
        print_u32(*(((&raw const hf.a).wrapping_add(1) as *const f32).wrapping_sub(1)) as u32);
        print_u32(*((&raw const hf.a).wrapping_add(1) as *const f32) as u32);
        print_u32((*(((&raw const hf.a).wrapping_add(1) as *const Wf32).wrapping_sub(1))).0 as u32);
    }

    // P0-7: unscale container_of with non-zero of.fo
    let tri = Triple { a: 10, b: 20, c: 30 };
    let cont = Container { head: 99, mid: S { x: 1, y: 2 }, tail: 42 };
    unsafe {
        let ps = ((&raw const tri.b) as *const u8) as *const S;
        print_u32((*ps).x);
        print_u32((*ps).y);
        let psub = ((&raw const cont.mid) as *const u8) as *const Sub12;
        print_u32((*psub).x);
        print_u32((*psub).y);
        print_u32((*psub).tail);
    }

    // P0-8: promoted + erased Box<[[S; 2]; 2]> realloc
    let mut b2d = Box::new([[S { x: 1, y: 2 }, S { x: 3, y: 4 }], [S { x: 5, y: 6 }, S { x: 7, y: 8 }]]);
    let lp2d = ((&raw mut *b2d) as usize) as *mut Pair;
    unsafe { (*lp2d).1 = 22; }
    let raw2d = erase_ptr(Box::into_raw(b2d));
    unsafe {
        let l32 = Layout::from_size_align_unchecked(32, 4);
        let l64 = Layout::from_size_align_unchecked(64, 4);
        let grown2d = realloc(raw2d as *mut u8, l32, 64) as *mut [S; 2];
        print_u32((*grown2d)[0].y);
        print_u32((*grown2d.add(1))[1].y);
        dealloc(grown2d as *mut u8, l64);
    }

    // P0-9: resolveDirectSlot exact hop offsets on flattened restruct (OuterMidA -> FlatMid)
    let om = Box::new(OuterMidA { head: 77, mid: MidA { pad: 9, s: S { x: 11, y: 22 } } });
    let pflat = (&raw const *om) as *const FlatMid;
    unsafe {
        print_usize((&raw const (*pflat).sub.y) as usize - (&raw const *om) as usize);
    }
    drop(om);

    // P0-10: linAddr preserving of.fo on ByteSlot over _struct_views
    let mut ho = Box::new(HolderOuter { head: 77, outer: OuterA { head: 10, inner: S { x: 1, y: 2 } } });
    let pho = (&raw mut ho.outer) as *mut OuterB;
    unsafe {
        let qptr = &raw mut (*pho).sub.q;
        let _lq = qptr as *mut Pair;
        let bptr = (qptr as *const u8).sub(12);
        print_u32(*(bptr as *const u32));
    }
    drop(ho);

    // P0-11: leavesCompatible rejecting plain fields behind non-plain fields (SrcMid -> DstMid)
    let sm = SrcMid { a: 7, mid: "hi", x: 1.0f32.to_bits() };
    unsafe {
        let dm = ((&raw const sm) as *const u8) as *const DstMid;
        print_u32((*dm).a as u32);
        print_usize((&(*dm).mid).len());
        print_u32((*dm).x as u32);
    }

    // P0-12: plain >64-leaf [TrueBig66A; 2] swap and Vec<TrueBig66A> swap_remove/replace
    let mut abig = [mk_big(222), mk_big(444)];
    let abig_addr = expose_u32_ref(&abig[0].q);
    abig.swap(0, 1);
    unsafe { print_u32(*(abig_addr as *const u32)); }
    let mut vbig: Vec<TrueBig66A> = Vec::with_capacity(2);
    unsafe {
        vbig.as_mut_ptr().write(mk_big(101));
        vbig.as_mut_ptr().add(1).write(mk_big(202));
        vbig.set_len(2);
    }
    let vbig_addr = expose_u32_ref(&vbig[0].q);
    let _removed = vbig.swap_remove(0);
    unsafe { print_u32(*(vbig_addr as *const u32)); }
    let _old = core::mem::replace(&mut vbig[0], mk_big(303));
    unsafe { print_u32(*(vbig_addr as *const u32)); }
    drop(vbig);

    // P1-2: past-the-end as_ptr_range().end.addr() on nested [[u32; 4]; 2]
    let a2 = [[1u32, 2, 3, 4], [5, 6, 7, 8]];
    let r2 = a2.as_ptr_range();
    print_usize(r2.end.addr() - r2.start.addr());

    // P1-3: without_provenance(0x2000) empty slice
    unsafe {
        let wp: &[u32] = core::slice::from_raw_parts(core::ptr::without_provenance::<u32>(0x2000), 0);
        print_usize(wp.as_ptr().addr());
    }

    // P1-4, P1-5, P1-6: window over offset field ByteSlot, ptr::eq & container_of via _view_home
    let h = Holder { head: 1, x: 0x1122_3344, y: 0x5566_7788 };
    unsafe {
        let w = ((&raw const h.x).wrapping_add(1) as *const [u32; 1]).wrapping_sub(1);
        print_bool(w.addr() == (&raw const h.x).addr());
        print_u32((*w)[0]);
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

    // P2-2: unpromoted Box<[S; 2]> realloc retires outerBuf
    let bu = Box::new([S { x: 1, y: 2 }, S { x: 3, y: 4 }]);
    let rawu = Box::into_raw(bu) as *mut u8;
    unsafe {
        let l16 = Layout::from_size_align_unchecked(16, 4);
        let l32 = Layout::from_size_align_unchecked(32, 4);
        let gu = realloc(rawu, l16, 32) as *mut S;
        print_u32((*gu).x + (*gu.add(1)).y);
        dealloc(gu as *mut u8, l32);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_entry() {
    group_p0_1_to_4();
    group_p0_5_to_12_and_p1();
}
