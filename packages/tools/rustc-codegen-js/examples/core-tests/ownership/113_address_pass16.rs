//! Wave 11O Pass 16 end-to-end regressions (P0-1, P1-1, P1-3..P1-9, P2-1):
//!   P0-1: stale `_boxes` after unboxing `*Box::new(NonCopyS)` / `*Box::new([NonCopyS; 2])` and
//!         `mem::swap(&mut *b1, &mut *b2)` on heap boxes.
//!   P1-1: pre-expose `to_linear` on `Box<[S; 2]>`, `Vec<[S; 2]>`, `Box<[[i32; 4]; 2]>`, and
//!         `Box<Big66WithInner>` (>64 leaves).
//!   P1-3: `makeWrapped` nested `child` `_boxes` (`&raw mut (*po).inner.v` addr & `ptr::eq`).
//!   P1-4: 1-byte wrapped struct field shortcut preserving `fo`/`fs`/`fl` (`HolderU8`).
//!   P1-5: `to_linear` preserving `fo`/`fs`/`fl` across `ByteSlot` / `FourByteWrapper` views.
//!   P1-6: `chunk_slice` `width === 0` preserving `kind` (`[u32; 0]`) and aggregate `leaves` (`[S; 0]`).
//!   P1-7 & P2-1: `ptr::eq` on `_struct_views`/linear, `[S; 0]` bare `_boxes`, and two dangling bufs.
//!   P1-8: `unscale` scalar `ByteSlot` to same-size wrapper struct + `realloc` shrink `16 -> 4`.
//!   P1-9: `realloc` on erased promoted `Box<S>` (`as *mut () as *mut u8`).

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
struct NonCopyS {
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
struct B {
    a: u32,
    b: u32,
}

#[repr(C)]
struct Big66WithInner {
    pad: [B; 33],
    inner: S,
}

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
struct HolderU8 {
    head: u32,
    b: u8,
    c: u8,
}

#[repr(C)]
struct BigHolder {
    head: u64,
    x: u64,
    y: u64,
}

#[inline(never)]
fn u8_to_pair(p: *mut u8) -> *mut Pair {
    p as *mut Pair
}

#[inline(never)]
fn group_p0_and_p1_1() {
    // P0-1a: unboxing *Box::new(NonCopyS) clears stale _boxes
    let mut moved_s = *Box::new(NonCopyS { x: 10, y: 20 });
    let ps = (&raw mut moved_s.x) as *mut Pair;
    unsafe {
        (*ps).1 = 777;
        print_u32(moved_s.x);
        print_u32(moved_s.y);
        let p_whole = &raw const moved_s;
        print_u32((*p_whole).x);
        print_u32((*p_whole).y);
    }

    // P0-1b: unboxing *Box::new([NonCopyS; 2]) clears stale _boxes
    let mut moved_arr = *Box::new([NonCopyS { x: 1, y: 2 }, NonCopyS { x: 3, y: 4 }]);
    let pa = (&raw mut moved_arr[1].x) as *mut Pair;
    unsafe {
        (*pa).1 = 888;
        print_u32(moved_arr[1].x);
        print_u32(moved_arr[1].y);
    }

    // P0-1c: mem::swap between two Box<NonCopyS> refreshes _boxes cleanly
    let mut b1 = Box::new(NonCopyS { x: 11, y: 22 });
    let mut b2 = Box::new(NonCopyS { x: 33, y: 44 });
    core::mem::swap(&mut *b1, &mut *b2);
    print_u32(b1.x);
    print_u32(b2.x);
    let r1: &NonCopyS = &*b1;
    let r2: &NonCopyS = &*b2;
    print_bool(core::ptr::eq(r1 as *const NonCopyS, &raw const *b1));
    print_bool(core::ptr::eq(r2 as *const NonCopyS, &raw const *b2));
    drop(b1);
    drop(b2);

    // P1-1a: pre-expose to_linear on Box<[S; 2]>
    let mut bs_arr = Box::new([S { x: 1, y: 2 }, S { x: 3, y: 4 }]);
    let pbs1 = (&raw mut bs_arr[1].x) as *mut Pair;
    let bs_addr = (&raw mut *bs_arr) as usize;
    let pbs0 = bs_addr as *mut Pair;
    print_bool((pbs1 as usize) == bs_addr + size_of::<S>());
    print_bool(core::ptr::eq(pbs1, unsafe { pbs0.add(1) }));
    unsafe { (*pbs0).1 = 99; }
    print_u32(bs_arr[0].y);
    drop(bs_arr);

    // P1-1b: pre-expose to_linear on Vec<[S; 2]>
    let mut vs: Vec<[S; 2]> = vec![
        [S { x: 10, y: 20 }, S { x: 30, y: 40 }],
        [S { x: 50, y: 60 }, S { x: 70, y: 80 }],
    ];
    let pv10 = (&raw mut vs[1][0].x) as *mut Pair;
    let v_addr = vs.as_mut_ptr() as usize;
    let pv0 = v_addr as *mut Pair;
    print_bool((pv10 as usize) == v_addr + 2 * size_of::<S>());
    print_bool(core::ptr::eq(pv10, unsafe { pv0.add(2) }));
    unsafe { (*pv0.add(1)).1 = 444; }
    print_u32(vs[0][1].y);
    drop(vs);

    // P1-1c: pre-expose to_linear on Box<[[i32; 4]; 2]>
    let mut b2d = Box::new([[1i32, 2, 3, 4], [5, 6, 7, 8]]);
    let pr1 = b2d[1].as_mut_ptr() as *mut Pair;
    let b2d_addr = (&raw mut *b2d) as usize;
    let pr0 = b2d_addr as *mut Pair;
    print_bool((pr1 as usize) == b2d_addr + 16);
    print_bool(core::ptr::eq(pr1, unsafe { pr0.add(2) }));
    unsafe { (*pr0).1 = 222; }
    print_i32(b2d[0][1]);
    drop(b2d);

    // P1-1d: pre-expose to_linear on Box<Big66WithInner> (>64 leaves)
    let mut bbi = Box::new(Big66WithInner {
        pad: [B { a: 1, b: 2 }; 33],
        inner: S { x: 10, y: 20 },
    });
    let pbi = (&raw mut bbi.inner.x) as *mut Pair;
    unsafe { (*pbi).1 = 654; }
    print_u32(bbi.inner.y);
    let bbi_addr = (&raw mut *bbi) as usize;
    print_bool((pbi as usize) == bbi_addr + offset_of!(Big66WithInner, inner));
    let pbi2 = (bbi_addr + offset_of!(Big66WithInner, inner)) as *mut Pair;
    print_bool(core::ptr::eq(pbi, pbi2));
    drop(bbi);
}

#[inline(never)]
fn group_wrap_and_views() {
    // P1-3: makeWrapped nested child _boxes (&raw mut (*po).inner.v)
    let mut h = Holder { head: 1, x: 0x1122_3344, y: 0x5566_7788 };
    let px = &raw mut h.x;
    let po = px as *mut OuterW;
    unsafe {
        let p_iv = &raw mut (*po).inner.v;
        print_bool((p_iv as usize) == (px as usize));
        print_bool(core::ptr::eq(p_iv as *const (), px as *const ()));
    }
    let a32: [u32; 2] = [0x1122_3344, 0x5566_7788];
    let po_arr = a32.as_ptr() as *const OuterW;
    unsafe {
        let p_iv0 = &raw const (*po_arr).inner.v;
        print_bool((p_iv0 as usize) == (a32.as_ptr() as usize));
        print_bool(core::ptr::eq(p_iv0 as *const (), a32.as_ptr() as *const ()));
    }

    // P1-4: 1-byte wrapped struct field shortcut preserves fo/fs/fl
    let mut hu = HolderU8 { head: 1, b: 77, c: 88 };
    let pb = &raw mut hu.b;
    let pb_back = (pb as *mut OneByteU8) as *mut u8;
    print_bool((pb_back as usize) == (pb as usize));
    print_bool((pb_back as usize) == (&raw const hu as usize) + offset_of!(HolderU8, b));

    // P1-5: to_linear unwrapping ByteSlot / FourByteWrapper over struct field
    let mut bh = Box::new(BigHolder { head: 1, x: 10, y: 20 });
    let bpp = u8_to_pair((&raw mut bh.x) as *mut u8);
    unsafe { (*bpp.add(1)).0 = 777; }
    print_u32((bh.y & 0xffff_ffff) as u32);
    drop(bh);

    let mut h2 = Box::new(Holder { head: 1, x: 10, y: 20 });
    let bpp2 = u8_to_pair(((&raw mut h2.x) as *mut FourByteWrapper) as *mut u8);
    unsafe { (*bpp2).1 = 888; }
    print_u32(h2.y);
    drop(h2);

    // P1-8: unscale scalar ByteSlot to same-size wrapper struct + realloc shrink 16 -> 4
    let mut x: u32 = 0x1122_3344;
    unsafe {
        let pw = ((&raw mut x) as *mut u8) as *mut FourByteWrapper;
        print_u32((*pw).v);
        (*pw).v = 0x5566_7788;
        print_u32(x);

        let raw = Box::into_raw(Box::new(0x1122_3344u32));
        let grown = realloc(raw as *mut u8, Layout::new::<u32>(), 16);
        let shrunk = realloc(grown, Layout::from_size_align(16, 4).unwrap(), 4);
        let pws = shrunk as *mut FourByteWrapper;
        print_u32((*pws).v);
        (*pws).v = 0x2233_4455;
        print_u32(*(shrunk as *const u32));
        dealloc(shrunk, Layout::new::<u32>());
    }

    // P1-9: realloc on erased promoted Box<S> (as *mut () as *mut u8)
    unsafe {
        let mut b = Box::new(S { x: 11, y: 22 });
        let b_addr = (&raw mut *b) as usize;
        let _bp = b_addr as *mut Pair;
        let raw_erased = Box::into_raw(b) as *mut () as *mut u8;
        let grown = realloc(raw_erased, Layout::new::<S>(), 16);
        let gs = grown as *mut S;
        print_u32((*gs).x);
        print_u32((*gs).y);
        (*gs.add(1)).x = 33;
        print_u32((*gs.add(1)).x);
        dealloc(grown, Layout::from_size_align(16, 4).unwrap());
    }
}

#[inline(never)]
fn group_chunk_slice_and_ptr_eq() {
    // P1-6a: chunk_slice width=0 on [u32; 0] keeps kind for byte reads under -Copt-level=3
    let a32: [u32; 2] = [0x1122_3344, 0x5566_7788];
    unsafe {
        let p1 = a32.as_ptr().add(1);
        let s1: &[[u32; 0]] = core::slice::from_raw_parts(p1 as *const [u32; 0], 2);
        let addr = s1.as_ptr() as usize;
        print_u32(*(addr as *const u32));
        print_u32(*(addr as *const u8) as u32);
        print_u32(*((addr + 1) as *const u8) as u32);
    }

    // P1-6b & P1-7(b): chunk_slice width=0 on [S; 0] exposes S leaves BEFORE ps1 & ptr::eq
    let as_arr: [S; 2] = [S { x: 11, y: 22 }, S { x: 33, y: 44 }];
    unsafe {
        let ps1 = as_arr.as_ptr().add(1);
        let ss1: &[[S; 0]] = core::slice::from_raw_parts(ps1 as *const [S; 0], 2);
        let addr = ss1.as_ptr() as usize;
        print_u32(*(addr as *const u32));
        print_u32(*((addr + 4) as *const u32));
        print_u32(*((addr + 4) as *const u8) as u32);
        print_bool(core::ptr::eq(ss1.as_ptr() as *const (), ps1 as *const ()));
    }

    // P1-7(c): ptr::eq between two distinct dangling buffers (Vec<[u32; 0]> vs Vec<u32>)
    let vz: Vec<[u32; 0]> = Vec::new();
    let vu: Vec<u32> = Vec::new();
    let vb: Vec<u8> = Vec::new();
    print_bool(core::ptr::eq(vz.as_ptr() as *const (), vu.as_ptr() as *const ()));
    print_bool(!core::ptr::eq(vz.as_ptr() as *const (), vb.as_ptr() as *const ()));
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let _ = bytes();
    group_p0_and_p1_1();
    group_wrap_and_views();
    group_chunk_slice_and_ptr_eq();
}
