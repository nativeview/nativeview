//! Wave 11O Pass 17 end-to-end regressions (P0-1, P0-2, P1-1..P1-6, P2-1):
//!   P0-1: `_retire` on promoted `Vec<&'static str>` / `Vec<WithStr>` with spare capacity & garbage bytes
//!   P0-2 & P1-6: unified `_unwrap_struct_view` in `toLinear` (`TripleW`/`OuterW` over `Box<Holder>` and
//!                `[u32; 3]`) and `rt.expose` (`&raw const (*po).inner.v` over `[u32; 2]`)
//!   P1-1: `aggregateView` exported on `rt._addr_views` (`TwoU16`, `F32Wrap`, `FourU8`, `[u32; 2]` unscale)
//!   P1-2: `chunk_slice` `width === 0` `expose` on `Box<[S; 2]>`, `Box<[u32; 4]>`, and `ByteSlot` origins
//!   P1-3: `chunk_slice` `width === 0` `[S; 0]` cast to `*const S` (`ptr::eq` & deref at offset 0 and 1)
//!   P1-5: `ptr::eq` on offset dangling pointers (`vu32.as_ptr().wrapping_add(1)` vs `vu64.as_ptr()` and `5`)

#![no_std]
#![no_main]
extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::mem::size_of;
use prelude::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct S {
    x: u32,
    y: u32,
}

#[repr(C)]
struct WithStr {
    tag: u32,
    text: &'static str,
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
#[derive(Clone, Copy)]
struct TripleW {
    out: OuterW,
}

#[repr(C)]
struct Holder {
    head: u32,
    x: u32,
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
struct F32Wrap {
    v: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FourU8 {
    b: [u8; 4],
}

#[inline(never)]
fn group_p0_retire_and_unwrap() {
    // P0-1a: promoted Vec<&'static str> with spare capacity + garbage bytes + drop
    let mut vs: Vec<&'static str> = Vec::with_capacity(4);
    vs.push("hello");
    let p_str = vs.as_mut_ptr() as *mut Pair;
    unsafe {
        let spare = (p_str as *mut u8).add(size_of::<&'static str>()) as *mut Pair;
        (*spare).0 = 0x7fff_fff0u32 as i32;
        (*spare).1 = 0x1000;
    }
    print_usize(vs[0].len());
    drop(vs);

    // P0-1b: promoted Vec<WithStr> with spare capacity + garbage bytes + drop
    let mut vw: Vec<WithStr> = Vec::with_capacity(4);
    vw.push(WithStr { tag: 7, text: "world" });
    let vw_addr = vw.as_mut_ptr() as usize;
    let p_vw = vw_addr as *mut Pair;
    unsafe {
        let spare = (p_vw as *mut u8).add(size_of::<WithStr>()) as *mut Pair;
        (*spare).0 = 0x7fff_fff0u32 as i32;
        (*spare).1 = 0x1000;
    }
    print_u32(vw[0].tag);
    print_usize(vw[0].text.len());
    drop(vw);

    // P0-2a: TripleW over Box<Holder> -> to_linear via Pair promotes enclosing Box<Holder>
    let mut bh = Box::new(Holder { head: 1, x: 10, y: 20 });
    let pt = (&raw mut bh.x) as *mut TripleW;
    unsafe {
        let pv = (&raw mut (*pt).out.inner.v) as *mut Pair;
        (*pv).1 = 777;
    }
    print_u32(bh.head);
    print_u32(bh.x);
    print_u32(bh.y);
    drop(bh);

    // P0-2b: OuterW over [u32; 3] at index 1 -> to_linear promotes backing array
    let mut a3: [u32; 3] = [10, 20, 30];
    let po = unsafe { a3.as_mut_ptr().add(1) as *mut OuterW };
    unsafe {
        let pv = (&raw mut (*po).inner.v) as *mut Pair;
        (*pv).1 = 999;
    }
    print_u32(a3[0]);
    print_u32(a3[1]);
    print_u32(a3[2]);

    // P1-6: exposing &raw const (*po).inner.v over a32 remembers a32 layout
    let a32: [u32; 2] = [0x1122_3344, 0x5566_7788];
    let po2 = a32.as_ptr() as *const OuterW;
    unsafe {
        let addr = (&raw const (*po2).inner.v) as usize;
        print_u32(*(addr as *const u32));
        print_u32(*((addr + 4) as *const u32));
        print_u32(*((addr + 1) as *const u8) as u32);
    }
}

#[inline(never)]
fn group_p1_unscale_chunks_and_dangling() {
    // P1-1: scalar-to-aggregate unscale (TwoU16, F32Wrap, FourU8, [u32; 2] -> S)
    let mut x: u32 = 0x1122_3344;
    unsafe {
        let p2 = ((&raw mut x) as *mut u8) as *mut TwoU16;
        print_u32((*p2).a as u32);
        print_u32((*p2).b as u32);
        (*p2).a = 0x7788;
        print_u32(x);

        let fbits: u32 = 0x3f80_0000;
        let pf = ((&raw const fbits) as *const u8) as *const F32Wrap;
        print_u32((*pf).v.to_bits());

        let p4 = ((&raw const x) as *const u8) as *const FourU8;
        print_u32((*p4).b[0] as u32);
        print_u32((*p4).b[3] as u32);

        let mut pair_u32: [u32; 2] = [111, 222];
        let ps = (pair_u32.as_mut_ptr() as *mut u8) as *mut S;
        print_u32((*ps).x);
        print_u32((*ps).y);
        (*ps).y = 333;
        print_u32(pair_u32[1]);
    }

    // P1-2: chunk_slice width=0 expose on ByteSlot, Box<[S; 2]>, and Box<[u32; 4]>
    let a32: [u32; 2] = [0x1122_3344, 0x5566_7788];
    unsafe {
        let pu8_1 = (a32.as_ptr() as *const u8).add(1);
        let s_bs: &[[u8; 0]] = core::slice::from_raw_parts(pu8_1 as *const [u8; 0], 2);
        let bs_addr = s_bs.as_ptr() as usize;
        print_u32(*(bs_addr as *const u8) as u32);
        print_u32(*((bs_addr - 1) as *const u32));
    }

    let b_s = Box::new([S { x: 11, y: 22 }, S { x: 33, y: 44 }]);
    unsafe {
        let ps1 = b_s.as_ptr().add(1);
        let ss: &[[S; 0]] = core::slice::from_raw_parts(ps1 as *const [S; 0], 2);
        let addr = ss.as_ptr() as usize;
        print_u32(*(addr as *const u32));
        print_u32(*((addr + 4) as *const u8) as u32);
        print_u32(*((addr - 8) as *const u32));
    }
    drop(b_s);

    let b_u = Box::new([10u32, 20, 30, 40]);
    unsafe {
        let pu2 = b_u.as_ptr().add(2);
        let su: &[[u32; 0]] = core::slice::from_raw_parts(pu2 as *const [u32; 0], 2);
        let addr = su.as_ptr() as usize;
        print_u32(*(addr as *const u32));
        print_u32(*((addr + 4) as *const u32));
    }
    drop(b_u);

    // P1-3: chunk_slice width=0 [S; 0] cast to *const S at offset 0 and offset 1
    let a_s = [S { x: 1, y: 2 }, S { x: 3, y: 4 }];
    unsafe {
        let ss0: &[[S; 0]] = core::slice::from_raw_parts(a_s.as_ptr() as *const [S; 0], 2);
        let p0 = ss0.as_ptr() as *const S;
        let p1 = p0.add(1);
        print_bool(core::ptr::eq(p0, a_s.as_ptr()));
        print_bool(core::ptr::eq(p1, a_s.as_ptr().add(1)));
        print_bool(core::ptr::eq(p0 as *const (), a_s.as_ptr() as *const ()));
        print_bool(core::ptr::eq(p1 as *const (), a_s.as_ptr().add(1) as *const ()));
        print_u32((*p0).x);
        print_u32((*p1).x);
    }

    // P1-5: dangling pointer offset scaling by es
    let vu32: Vec<u32> = Vec::new();
    let vu64: Vec<u64> = Vec::new();
    let p_plus = vu32.as_ptr().wrapping_add(1);
    print_bool(core::ptr::eq(p_plus as *const (), vu64.as_ptr() as *const ()));
    print_bool(!core::ptr::eq(p_plus as *const (), core::ptr::without_provenance::<()>(5)));
    print_bool(core::ptr::eq(p_plus, core::ptr::without_provenance::<u32>(8)));
    print_bool(!core::ptr::eq(p_plus, core::ptr::without_provenance::<u32>(5)));
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let _ = bytes();
    group_p0_retire_and_unwrap();
    group_p1_unscale_chunks_and_dangling();
}
