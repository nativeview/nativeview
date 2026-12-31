// Wave 11O Pass 12 end-to-end regressions (compiled and diffed against native rustc):
//   P1-1: dropLinAliases with interleaved aliases (b1.e._0, b2, b1 -> drop(b1))
//   P1-2: unboxing promoted Box<NonCopyS> & partial non-Copy field move without UAF/clobber
//   P1-3 & P1-6: leading+trailing guard gaps (Vec<Pair>::as_ptr_range().end) & exact lin_realloc(8->9)
//   P1-4: promoted Box::into_raw(Box::new(S)) realloc & promoted alloc(16,4) as *mut S copy/cast
//   P1-5: Box::into_raw(Box::new(i8 / bool)) recast to *mut u8 + realloc
//   P1-7: direct to_linear cast between expose and lin_from_addr recording linAlias
//   P1-8: linear write into spare capacity of promoted Vec<S> + set_len
//   P1-9: offset_from & ptr::eq across separately promoted sub-ranges of one struct
//   P1-10: enum variant switch after payload promotion & Option<S> / outer-with-bound-child swap
//   P1-11: alloc_zeroed cast to *mut OneByteBool
//   P2-1 & P2-2: freePromotedRange freeing subBufs/others alongside range.linear

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, alloc, alloc_zeroed, dealloc, realloc};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::mem::{self, offset_of};
use prelude::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct S {
    x: u32,
    y: u32,
}

#[repr(C)]
struct NonCopyS {
    x: u32,
    y: u32,
}

#[repr(C)]
struct NonCopyOuter {
    head: u32,
    inner: NonCopyS,
}

#[repr(C)]
#[allow(dead_code)]
enum PayEnum {
    One(u64, u32),
    Two(u32),
}

#[repr(C)]
struct WrapWithEnum {
    a: [i32; 4],
    e: PayEnum,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct B {
    a: u32,
    b: u32,
}

#[repr(C)]
struct Big66SubEnum {
    pad: [B; 33],
    mid: WrapWithEnum,
}

#[repr(C)]
struct Big66WithS {
    pad: [B; 33],
    mid: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OneByteBool {
    v: bool,
}

#[inline(never)]
fn unbox_noncopy(b: Box<NonCopyS>) -> NonCopyS {
    *b
}

/// P1-1 & P1-2: interleaved alias drop, unboxing promoted Box<NonCopyS>, and partial field move.
#[inline(never)]
fn interleaved_drop_and_noncopy_moves() {
    // P1-1: promote b1.e._0 (R1), promote b2 (R2), promote b1 (R1.linear), drop(b1)
    let mut b1 = Box::new(WrapWithEnum {
        a: [1, 2, 3, 4],
        e: PayEnum::One(0x0000_0002_0000_0001, 9),
    });
    let b1_addr = (&raw mut *b1) as usize;
    if let PayEnum::One(ref mut x, _) = b1.e {
        let pe = ((x as *mut u64) as usize) as *mut Pair;
        unsafe { (*pe).0 = 101; }
    }
    let mut b2 = Box::new(S { x: 10, y: 20 });
    let b2_addr = (&raw mut *b2) as usize;
    let p2 = b2_addr as *mut Pair;
    let p1 = b1_addr as *mut Pair;
    unsafe { print_i32((*p1).0); }
    drop(b1);
    unsafe {
        print_i32((*p2).0);
        print_bool((p2 as usize) == b2_addr);
    }
    drop(b2);

    // P1-2a: unbox promoted Box<NonCopyS> (inline and via Pass 1 helper) then reuse memory
    let unboxed = {
        let mut bx = Box::new(NonCopyS { x: 111, y: 222 });
        let _p = ((&raw mut *bx) as usize) as *mut Pair;
        *bx
    };
    let mut reuse = Box::new(NonCopyS { x: 9999, y: 8888 });
    let _pr = ((&raw mut *reuse) as usize) as *mut Pair;
    print_u32(unboxed.x);
    print_u32(unboxed.y);

    let unboxed2 = {
        let mut bx2 = Box::new(NonCopyS { x: 333, y: 444 });
        let _p = ((&raw mut *bx2) as usize) as *mut Pair;
        unbox_noncopy(bx2)
    };
    let mut reuse2 = Box::new(NonCopyS { x: 7777, y: 6666 });
    let _pr2 = ((&raw mut *reuse2) as usize) as *mut Pair;
    print_u32(unboxed2.x);
    print_u32(unboxed2.y);

    // P1-2b: partial move out of promoted NonCopyOuter
    let mut o = NonCopyOuter { head: 7, inner: NonCopyS { x: 12, y: 34 } };
    let _po = ((&raw mut o) as usize) as *mut Pair;
    let moved = o.inner;
    o.inner = NonCopyS { x: 555, y: 666 };
    print_u32(moved.x);
    print_u32(moved.y);
    print_u32(o.inner.x);
}

/// P1-3, P1-6, P1-7: leading+trailing guard gaps, exact lin_realloc(8->9), to_linear alias sync.
#[inline(never)]
fn guard_gaps_realloc9_and_to_linear() {
    // P1-3: Vec<Pair>::as_ptr_range().end must not collide with next promoted allocation
    let mut v: Vec<Pair> = Vec::with_capacity(2);
    v.push(Pair(1, 2));
    v.push(Pair(3, 4));
    let mut s = S { x: 10, y: 20 };
    let s_addr = (&raw mut s) as usize;
    let ps = s_addr as *mut Pair;
    let rng = v.as_ptr_range();
    let vs = rng.start as usize;
    let ve = rng.end as usize;
    print_bool(ve > vs && ve - vs == 16);
    print_bool((ps as usize) == s_addr);

    // P1-6: realloc(lin1, l8, 9) drops stale linAliases
    let l8 = Layout::from_size_align(8, 4).unwrap();
    let l9 = Layout::from_size_align(9, 4).unwrap();
    unsafe {
        let r = alloc(l8);
        let p32 = r as *mut u32;
        *p32 = 11;
        *p32.add(1) = 22;
        let lin1 = (p32 as usize) as *mut Pair;
        let g9 = realloc(lin1 as *mut u8, l8, 9);
        print_bool((g9.add(8) as usize).wrapping_sub(g9 as usize) == 8);
        dealloc(g9, l9);
    }

    // P1-7: direct to_linear cast between expose and lin_from_addr
    let mut a = [10i32, 20, 30, 40];
    let a_addr = a.as_mut_ptr() as usize;
    let p_direct = a.as_mut_ptr() as *mut Pair;
    let p_from_addr = a_addr as *mut Pair;
    print_bool((p_direct as usize) == a_addr);
    print_bool((p_from_addr as usize) == a_addr);
    print_bool(core::ptr::eq(p_direct, p_from_addr));
}

/// P1-4, P1-5, P1-8, P1-11: promoted Box/alloc realloc+copy, Box(i8/bool) realloc, Vec<S> set_len, OneByteBool.
#[inline(never)]
fn realloc_copy_spare_vec_and_zeroed_bool() {
    // P1-4a: promoted Box::into_raw(Box::new(S)) -> realloc -> *mut S
    unsafe {
        let raw = Box::into_raw(Box::new(S { x: 1, y: 2 }));
        let p = (raw as usize) as *mut Pair;
        (*p).0 = 111;
        let g = realloc(raw as *mut u8, Layout::new::<S>(), 16);
        let sp = g as *mut S;
        print_u32((*sp).x);
        print_u32((*sp).y);
        dealloc(g, Layout::from_size_align(16, 4).unwrap());
    }

    // P1-4b: promoted alloc(16, 4) as *mut S -> ptr::copy & (raw as *mut u8) as *mut S
    let l16 = Layout::from_size_align(16, 4).unwrap();
    unsafe {
        let raw = alloc(l16) as *mut S;
        raw.write(S { x: 11, y: 22 });
        let p = (raw as usize) as *mut Pair;
        (*p).1 = 222;
        let mut dst = S { x: 0, y: 0 };
        core::ptr::copy(raw, &raw mut dst, 1);
        print_u32(dst.x);
        print_u32(dst.y);
        let back = (raw as *mut u8) as *mut S;
        print_u32((*back).x);
        print_u32((*back).y);
        dealloc(raw as *mut u8, l16);
    }

    // P1-5: Box::into_raw(Box::new(i8 / bool)) recast to *mut u8 + realloc
    let l8b = Layout::from_size_align(8, 1).unwrap();
    unsafe {
        let g_i8 = realloc(Box::into_raw(Box::new(-17i8)) as *mut u8, Layout::new::<i8>(), 8);
        print_u32(*g_i8 as u32);
        dealloc(g_i8, l8b);

        let g_b = realloc(Box::into_raw(Box::new(true)) as *mut u8, Layout::new::<bool>(), 8);
        print_u32(*g_b as u32);
        dealloc(g_b, l8b);
    }

    // P1-8: linear write into spare capacity of promoted Vec<S> + set_len
    let mut v: Vec<S> = Vec::with_capacity(4);
    v.push(S { x: 1, y: 2 });
    let vp = (v.as_mut_ptr() as usize) as *mut Pair;
    unsafe {
        vp.add(1).write(Pair(77, 88));
        v.set_len(2);
    }
    print_u32(v[1].x);
    print_u32(v[1].y);
    unsafe { (*vp.add(1)).0 = 777; }
    print_u32(v[1].x);

    // P1-11: alloc_zeroed cast to *mut OneByteBool
    let l4 = Layout::from_size_align(4, 1).unwrap();
    unsafe {
        let p = alloc_zeroed(l4) as *mut OneByteBool;
        print_bool((*p).v);
        (*p).v = true;
        print_bool((*p).v);
        dealloc(p as *mut u8, l4);
    }
}

/// P1-9 & P1-10: sub-range offset_from/ptr::eq, enum variant switch, Option<S> & bound-child swap.
#[inline(never)]
fn subrange_relations_and_enum_swaps() {
    // P1-9: offset_from & ptr::eq across separately promoted sub-ranges of Big66SubEnum
    let mut bse = Big66SubEnum {
        pad: [B { a: 0, b: 0 }; 33],
        mid: WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(0x0000_0002_0000_0001, 9) },
    };
    let mid_addr = (&raw mut bse.mid) as usize;
    let pm = mid_addr as *mut Pair;
    if let PayEnum::One(ref mut x, _) = bse.mid.e {
        let e0_addr = (x as *mut u64) as usize;
        let off = e0_addr - mid_addr;
        let pe = e0_addr as *mut Pair;
        unsafe {
            let diff = (pe as *const u8).offset_from(pm as *const u8);
            print_bool(diff == off as isize);
            print_bool(core::ptr::eq(pe as *const u8, (pm as *const u8).add(off)));
        }
    }

    // P1-10a: switching enum variants after payload promotion via overwrite & swap
    let mut w = WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(0x0000_0002_0000_0001, 9) };
    let _wa = (&raw mut w) as usize;
    if let PayEnum::One(ref mut x, _) = w.e {
        let _pe = ((x as *mut u64) as usize) as *mut Pair;
    }
    *(&mut w.e) = PayEnum::Two(42);
    if let PayEnum::Two(v) = w.e {
        print_u32(v);
    }

    // P1-10b: promote S inside Option::Some(S) then mem::swap(&mut o1, &mut o2)
    let mut o1 = Some(S { x: 11, y: 12 });
    let mut o2 = Some(S { x: 99, y: 100 });
    let mut ps_saved: *mut Pair = core::ptr::null_mut();
    if let Some(ref mut s) = o1 {
        ps_saved = ((s as *mut S) as usize) as *mut Pair;
        unsafe { (*ps_saved).0 = 111; }
    }
    mem::swap(&mut o1, &mut o2);
    if let Some(ref s) = o1 { print_u32(s.x); }
    if let Some(ref s) = o2 { print_u32(s.x); }
    unsafe { (*ps_saved).0 = 999; }
    if let Some(ref s) = o1 { print_u32(s.x); }
    if let Some(ref s) = o2 { print_u32(s.x); }

    // P1-10c: swap unpromoted outer Big66WithS containing promoted mid
    let mut big1 = Big66WithS { pad: [B { a: 1, b: 2 }; 33], mid: S { x: 11, y: 12 } };
    let mut big2 = Big66WithS { pad: [B { a: 3, b: 4 }; 33], mid: S { x: 91, y: 92 } };
    let pm1 = ((&raw mut big1.mid) as usize) as *mut Pair;
    mem::swap(&mut big1, &mut big2);
    print_u32(big1.mid.x);
    print_u32(big2.mid.x);
    unsafe { (*pm1).0 = 555; }
    print_u32(big1.mid.x);
    print_u32(big2.mid.x);
    let _ = offset_of!(WrapWithEnum, e);
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let _ = bytes();
    run(&[
        ("interleaved_drop_and_noncopy_moves", interleaved_drop_and_noncopy_moves),
        ("guard_gaps_realloc9_and_to_linear", guard_gaps_realloc9_and_to_linear),
        ("realloc_copy_spare_vec_and_zeroed_bool", realloc_copy_spare_vec_and_zeroed_bool),
        ("subrange_relations_and_enum_swaps", subrange_relations_and_enum_swaps),
    ]);
}
