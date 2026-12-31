//! Wave 11O Pass 22 end-to-end regressions (`P0-1..P0-6`, `P0-9..P0-11`, `P1-1..P1-4`):
//!   P0-1: `Box::into_raw` / `Box::leak` linear pointers remain live until explicit `dealloc`
//!   P0-2: `>64`-leaf direct field overwrite (`arr[0].inner = ...`) syncs linear & avoids UAF
//!   P0-3 & P1-2: stacked `>64`-leaf flattened `restruct` (same-type & scalar recast) exact offsets
//!   P0-4: `rt.thin` on unexposed bare stack struct (`erase_const(&raw const s)`) -> `SF32` / `SRev`
//!   P0-5: `window` over offset field `ByteSlot` & width `> 1` field windows
//!   P0-6: `liftFieldOf` `container_of` inside `[Container; 2]` with `.add(1)` / `.sub(1)`
//!   P0-9: `copy_nonoverlapping` from promoted `Vec<MaybeUninit<WithStr>>` to unpromoted `Vec`
//!   P0-10: `Vec<[&str; 2]>` & `Vec<WrapStrArr>` promoted + `reserve` + partial slot init
//!   P0-11: non-`&str` pointer fields (`*const u32`) in `aggregateView` (`SrcMidPtr -> DstMidPtr` & prefix)
//!   P1-1: all 5 deterministic `_free_locals` leak paths (loop, by-val param, obj caller, stack `unscale`, `ownedLin`)
//!   P1-3: `>64`-leaf `slice::swap` with embedded sub-array `ByteSlot`
//!   P1-4: promoted `Vec<MixedEnum>` raw byte/word writes & reads through opaque enum bytes

#![no_std]
#![no_main]
extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, dealloc};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::mem::{MaybeUninit, size_of};
use prelude::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct S {
    x: u32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SF32 {
    x: f32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SRev {
    y: u32,
    x: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InnerBigA {
    pad: [S; 33],
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OuterBigA {
    head: u32,
    inner: InnerBigA,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct L3 {
    pad: u32,
    s: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct L2 {
    pad: u32,
    l3: L3,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct L1 {
    pad: u32,
    l2: L2,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DeepBigA {
    pad: [S; 33],
    l1: L1,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DeepBigB {
    pad: [S; 33],
    pad1: u32,
    l2: L2,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DeepBigC {
    pad: [S; 33],
    pad1: u32,
    pad2: u32,
    pad3: u32,
    sub: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DeepBigRec {
    pad: [S; 33],
    pad1: u32,
    pad2: u32,
    pad3: u32,
    sub: f32,
}

#[repr(C)]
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
struct WithStr {
    tag: u32,
    text: &'static str,
}

#[repr(C)]
struct WrapStrArr {
    arr: [&'static str; 2],
}

#[repr(C)]
struct SrcMidPtr {
    a: u8,
    mid: *const u32,
    x: u32,
}

#[repr(C)]
struct DstMidPtr {
    a: u8,
    mid: *const u32,
    x: f32,
}

#[repr(C)]
struct SrcOuterPtr {
    a: u8,
    mid: *const u32,
    x: u32,
    tail: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BigWithArr {
    pad: [S; 33],
    sub: [u32; 2],
}

#[repr(C)]
struct MixedEnum {
    tag: u32,
    opt: Option<u32>,
    text: &'static str,
}

#[inline(never)]
fn erase_const<T>(p: *const T) -> *const () {
    p as *const ()
}

#[inline(never)]
fn mk_inner(y: u32) -> InnerBigA {
    InnerBigA { pad: [S { x: 0, y: 0 }; 33], y }
}

#[inline(never)]
fn promote_s_ref(r: &mut S) -> u32 {
    let p = (&raw mut r.x) as *mut Pair;
    unsafe {
        (*p).0 += 10;
        (*p).0 as u32
    }
}

#[inline(never)]
fn take_by_val(mut s: S) -> u32 {
    let p = (&raw mut s.x) as *mut Pair;
    unsafe {
        (*p).1 = 77;
        s.x + s.y
    }
}

// Pure Object-model caller (mentions zero `ByteSet` types) that passes `&mut S` to a promoting helper (`P1-1` #3).
#[inline(never)]
fn obj_caller() -> u32 {
    let mut s = S { x: 5, y: 6 };
    promote_s_ref(&mut s)
}

#[inline(never)]
fn group_a() {
    let _ = bytes();

    // P0-1: Box::into_raw promoted linear pointer stays live until dealloc
    unsafe {
        let b = Box::new(S { x: 11, y: 22 });
        let raw = Box::into_raw(b);
        let lp = (&raw mut (*raw).x) as *mut Pair;
        (*lp).1 = 33;
        print_u32((*lp).0 as u32);
        print_u32((*lp).1 as u32);
        dealloc(raw as *mut u8, Layout::from_size_align_unchecked(8, 4));
    }

    // P0-2: >64-leaf direct inner struct overwrite syncs linear & avoids pruneStaleOthers UAF
    let mut arr = [
        OuterBigA { head: 1, inner: mk_inner(111) },
        OuterBigA { head: 2, inner: mk_inner(222) },
    ];
    unsafe {
        let a = (&raw mut arr[0].inner.y) as usize;
        let lp = a as *mut Pair;
        arr[0].inner = mk_inner(555);
        print_u32((*lp).0 as u32);
        print_u32(*(a as *const u32));
        print_u32(arr[0].inner.y);
    }

    // P0-3 & P1-2: stacked >64-leaf flattened restruct (same-type & scalar u32 -> f32 recast)
    let mut db = Box::new(DeepBigA {
        pad: [S { x: 0, y: 0 }; 33],
        l1: L1 { pad: 1, l2: L2 { pad: 2, l3: L3 { pad: 3, s: 1.0f32.to_bits() } } },
    });
    unsafe {
        let pb = (&raw mut *db) as *mut DeepBigB;
        let pc = pb as *mut DeepBigC;
        let ac = (&raw mut (*pc).sub) as usize;
        print_u32(*(ac as *const u32));
        let prec = pb as *mut DeepBigRec;
        print_u32((*prec).sub as u32);
        (*prec).sub = 2.0f32;
        print_bool(db.l1.l2.l3.s == 2.0f32.to_bits());
    }
    drop(db);

    // P0-4: rt.thin on unexposed bare stack struct (no expose!)
    let s = S { x: 1.0f32.to_bits(), y: 222 };
    unsafe {
        let e = erase_const(&raw const s);
        let pf = e as *const SF32;
        let pr = e as *const SRev;
        print_u32((*pf).x as u32);
        print_u32((*pf).y);
        print_u32((*pr).y);
        print_u32((*pr).x);
    }

    // P0-5: window over offset field ByteSlot & width > 1 field windows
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
    }

    // P0-6: liftFieldOf container_of inside [Container; 2]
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
}

#[inline(never)]
fn group_b() {
    // P0-9: copy_nonoverlapping from promoted Vec<MaybeUninit<WithStr>> to unpromoted Vec
    let mut src: Vec<MaybeUninit<WithStr>> = Vec::with_capacity(2);
    unsafe {
        src.as_mut_ptr().write(MaybeUninit::new(WithStr { tag: 7, text: "hello" }));
        src.set_len(2);
        let sp = (src.as_mut_ptr() as usize) as *mut Pair;
        let g = (sp as *mut u8).add(size_of::<WithStr>()) as *mut u32;
        *g = 0xdead_beef;
        *g.add(1) = 0x10000;
        *g.add(2) = 0x3fff_ffff;
        let mut dst: Vec<MaybeUninit<WithStr>> = Vec::with_capacity(2);
        core::ptr::copy_nonoverlapping(src.as_ptr(), dst.as_mut_ptr(), 2);
        dst.set_len(2);
        print_u32((*dst[0].as_ptr()).tag);
        print_usize((&(*dst[0].as_ptr()).text).len());
        let p1 = dst[1].as_mut_ptr();
        (&raw mut (*p1).tag).write(88);
        (&raw mut (*p1).text).write("ok");
        print_u32((*p1).tag);
        print_usize((&(*p1).text).len());
        drop(dst);
    }
    drop(src);

    // P0-10: Vec<[&str; 2]> & Vec<WrapStrArr> promoted + reserve + partial init
    let mut va: Vec<[&'static str; 2]> = Vec::with_capacity(2);
    unsafe {
        va.as_mut_ptr().write(["aa", "bbb"]);
        va.set_len(1);
        let vp = (va.as_mut_ptr() as usize) as *mut Pair;
        let g = (vp as *mut u8).add(size_of::<[&'static str; 2]>()) as *mut u32;
        *g = 0x10000;
        *g.add(1) = 0x3fff_ffff;
        *g.add(2) = 0x10000;
        *g.add(3) = 0x3fff_ffff;
        va.reserve(4);
        let p1 = va.as_mut_ptr().add(1) as *mut &'static str;
        p1.write("ok");
        print_usize((&*p1).len());
    }
    drop(va);

    let mut vw: Vec<WrapStrArr> = Vec::with_capacity(2);
    unsafe {
        vw.as_mut_ptr().write(WrapStrArr { arr: ["x", "yy"] });
        vw.set_len(1);
        let vp = (vw.as_mut_ptr() as usize) as *mut Pair;
        let g = (vp as *mut u8).add(size_of::<WrapStrArr>()) as *mut u32;
        *g = 0x10000;
        *g.add(1) = 0x3fff_ffff;
        *g.add(2) = 0x10000;
        *g.add(3) = 0x3fff_ffff;
        vw.reserve(4);
        let p1 = vw.as_mut_ptr().add(1);
        (&raw mut (*p1).arr[0]).write("hi");
        print_usize((&(*p1).arr[0]).len());
    }
    drop(vw);

    // P0-11: non-&str pointer fields (*const u32) in aggregateView (SrcMidPtr -> DstMidPtr & prefix)
    let target = 42u32;
    let sm = SrcMidPtr { a: 7, mid: &raw const target, x: 1.0f32.to_bits() };
    let so = SrcOuterPtr { a: 9, mid: &raw const target, x: 123, tail: 456 };
    unsafe {
        let dm = ((&raw const sm) as *const u8) as *const DstMidPtr;
        print_u32((*dm).a as u32);
        print_u32(*(*dm).mid);
        print_u32((*dm).x as u32);
        let pm = ((&raw const so) as *const u8) as *const SrcMidPtr;
        print_u32((*pm).a as u32);
        print_u32(*(*pm).mid);
        print_u32((*pm).x);
    }

    // P1-1: all 5 deterministic _free_locals paths (0 linear leaks!)
    let mut sum = 0u32;
    for i in 0..10u32 {
        let mut s = S { x: i, y: i + 1 };
        let p = (&raw mut s.x) as *mut Pair;
        unsafe { sum += (*p).0 as u32; }
    }
    print_u32(sum);
    print_u32(take_by_val(S { x: 3, y: 4 }));
    print_u32(obj_caller());
    let mut raw_stack: [MaybeUninit<u8>; 16] = [MaybeUninit::uninit(); 16];
    unsafe {
        let p32 = raw_stack.as_mut_ptr() as *mut u32;
        p32.write(55);
        let lp = p32 as *mut Pair;
        print_u32((*lp).0 as u32);
    }

    // P1-3: >64-leaf slice::swap with embedded sub-array
    let mut ba = [
        BigWithArr { pad: [S { x: 0, y: 0 }; 33], sub: [10, 20] },
        BigWithArr { pad: [S { x: 0, y: 0 }; 33], sub: [30, 40] },
    ];
    unsafe {
        let a_sub = ba[0].sub.as_ptr() as usize;
        ba.swap(0, 1);
        print_u32(*(a_sub as *const u32));
        print_u32(*((a_sub + 4) as *const u32));
    }

    // P1-4: promoted Vec<MixedEnum> raw byte/word writes & reads through opaque enum bytes
    let mut vm: Vec<MixedEnum> = Vec::with_capacity(4);
    unsafe {
        vm.as_mut_ptr().write(MixedEnum { tag: 1, opt: Some(1), text: "test" });
        vm.set_len(1);
        let vp = (vm.as_mut_ptr() as usize) as *mut Pair;
        let dst = (vp as *mut u8).add(size_of::<MixedEnum>());
        core::ptr::copy_nonoverlapping(vm.as_ptr() as *const u8, dst, size_of::<MixedEnum>());
        *(dst as *mut u32) = 99;
        let p1 = vm.as_mut_ptr().add(1);
        (&raw mut (*p1).opt).write(Some(1));
        vm.set_len(2);
    }
    print_u32(vm[0].tag);
    print_u32(match vm[1].opt { Some(v) => v, None => 0 });
    print_u32(vm[1].tag);
    print_usize(vm[1].text.len());
    drop(vm);
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_entry() {
    group_a();
    group_b();
}
