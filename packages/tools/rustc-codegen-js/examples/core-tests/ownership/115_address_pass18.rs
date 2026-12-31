//! Wave 11O Pass 18 end-to-end regressions (P0-1..P0-3, P1-1..P1-4, P2-1, P3-1):
//!   P0-1: `toLinear` + `_unwrap_struct_view` on `[S; 2]` via `restruct` (`*mut AltS`) & `aggregateView` (`*mut TwoU16`)
//!   P0-2: `_unwrap_struct_view` array-element offsets for `_struct_views` arrays (`ArrWrap.arr[1].y`, `FourU8.b[2]`)
//!   P0-3: `rt.expose` preserving `delta`/`of` on `TwoU16.b` over struct field & `restruct` over `[S; 2]`
//!   P1-1: zero-width `chunk_slice` cast to scalar (`*const u32`, `*const u8`) over `[u32; 2]`, `ByteSlot`, `[S; 2]`
//!   P1-2: zero-width `chunk_slice` `expose` over non-zero `ByteSlot` of struct field & nested `chunk_slice`
//!   P1-3: dangling pointer `ptr_eq`, `ptr_cmp`, chained `wrapping_add`/`wrapping_sub`, `ByteSlot`, 32-bit wrap
//!   P1-4: `pin_field` numeric `aes` on `#[repr(transparent)]` wrapped `[T; N]` (`WrapS`, `ManuallyDrop`, `MaybeUninit`, `UnsafeCell`, `Cell`)
//!   P2-1: `vec_realloc` & `realloc` on promoted `Vec<WithStr>` / `alloc` with garbage spare slots
//!   P3-1: stacked `wrap(aggregateView)` expose

#![no_std]
#![no_main]
extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, alloc, dealloc, realloc};
use alloc::vec::Vec;
use core::cell::{Cell, UnsafeCell};
use core::mem::{ManuallyDrop, MaybeUninit, offset_of, size_of};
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
struct TwoU16 {
    a: u16,
    b: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TwoByteWrapper {
    v: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FourU8 {
    b: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ArrWrap {
    arr: [S; 2],
}

#[repr(C)]
struct Holder {
    head: u32,
    x: u32,
    y: u32,
}

#[repr(C)]
struct WithStr {
    tag: u32,
    text: &'static str,
}

#[repr(transparent)]
#[derive(Clone, Copy)]
struct WrapS([S; 2]);

#[repr(C)]
struct OuterTransS {
    head: u32,
    arr: WrapS,
}

#[repr(C)]
struct OuterMdS {
    head: u32,
    arr: ManuallyDrop<[S; 2]>,
}

#[repr(C)]
struct OuterMuS {
    head: u32,
    arr: MaybeUninit<[S; 2]>,
}

#[repr(C)]
struct OuterUcU32 {
    head: u32,
    arr: UnsafeCell<[u32; 2]>,
}

#[repr(C)]
struct OuterCellU32 {
    head: u32,
    arr: Cell<[u32; 2]>,
}

#[inline(never)]
fn group_p0_1_restruct_and_agg_to_linear() {
    // P0-1a: restruct (*mut AltS) over [S; 2] -> to_linear via .p and .q
    let mut a = [S { x: 111, y: 222 }, S { x: 333, y: 444 }];
    let pb = a.as_mut_ptr() as *mut AltS;
    unsafe {
        let pp = (&raw mut (*pb).p) as *mut Pair;
        let pq = (&raw mut (*pb).q) as *mut Pair;
        print_i32((*pp).0);
        print_i32((*pp).1);
        print_i32((*pq).0);
        print_i32((*pq).1);
        (*pq).0 = 777;
        (*pq).1 = 888;
    }
    print_u32(a[0].x);
    print_u32(a[0].y);
    print_u32(a[1].x);
    print_u32(a[1].y);

    // P0-1b: aggregateView (*mut TwoU16) over [S; 2] -> to_linear via .a and .b
    let mut a2 = [S { x: 0x1122_3344, y: 0x5566_7788 }, S { x: 0x99aa_bbcc, y: 0xddee_ff00 }];
    let p2 = (a2.as_mut_ptr() as *mut u8) as *mut TwoU16;
    unsafe {
        let pa = (&raw mut (*p2).a) as *mut Pair;
        let pb2 = (&raw mut (*p2).b) as *mut Pair;
        print_u32((*pa).0 as u32);
        let b_u16 = pb2 as *mut u16;
        print_u32(*b_u16 as u32);
        *b_u16 = 0x9999;
    }
    print_u32(a2[0].x);
    print_u32(a2[0].y);
}

#[inline(never)]
fn group_p0_2_array_element_offsets() {
    // P0-2a: ArrWrap { arr: [S; 2] } over [u32; 6] -> &raw mut (*paw).arr[1].y
    let mut raw6: [u32; 6] = [10, 20, 30, 40, 50, 60];
    let paw = (raw6.as_mut_ptr() as *mut u8) as *mut ArrWrap;
    unsafe {
        let py = (&raw mut (*paw).arr[1].y) as *mut Pair;
        print_i32((*py).0);
        print_i32((*py).1);
        (*py).0 = 4040;
    }
    print_u32(raw6[1]);
    print_u32(raw6[3]);

    // P0-2b: FourU8 { b: [u8; 4] } over [u32; 3] -> &raw mut (*p4).b[2] (expose + to_linear)
    let mut a3: [u32; 3] = [0x1122_3344, 0x5566_7788, 0x99aa_bbcc];
    let p4 = (a3.as_mut_ptr() as *mut u8) as *mut FourU8;
    unsafe {
        let b2_addr = (&raw mut (*p4).b[2]) as usize;
        print_u32(*(b2_addr as *const u8) as u32);
        let pb2 = (&raw mut (*p4).b[2]) as *mut Pair;
        *(pb2 as *mut u8) = 0xee;
    }
    print_u32(a3[0]);
}

#[inline(never)]
fn group_p0_3_and_p3_1_expose() {
    // P0-3a: TwoU16.b over Holder.x
    let mut h = Holder { head: 0xdead_beef, x: 0x1122_3344, y: 0x5566_7788 };
    let p2 = ((&raw mut h.x) as *mut u8) as *mut TwoU16;
    unsafe {
        let addr = (&raw mut (*p2).b) as usize;
        print_u32(*(addr as *const u16) as u32);
        *(addr as *mut u16) = 0x9999;
        print_u32(h.x);
        print_u32(*((addr - 2) as *const u32));
        print_u32(*((addr - 2 - offset_of!(Holder, x)) as *const u32));
    }

    // P0-3b: restruct over [S; 2] exposing (*pb).q and (*pb).p
    let a = [S { x: 111, y: 222 }, S { x: 333, y: 444 }];
    let pb = a.as_ptr() as *const AltS;
    unsafe {
        let q_addr = (&raw const (*pb).q) as usize;
        print_u32(*(q_addr as *const u32));
        print_u32(*((q_addr + 4) as *const u32));
        print_u32(*((q_addr - 4) as *const u32));
    }
    let a2 = [S { x: 111, y: 222 }, S { x: 333, y: 444 }];
    let pb2 = a2.as_ptr() as *const AltS;
    unsafe {
        let p_addr = (&raw const (*pb2).p) as usize;
        print_u32(*(p_addr as *const u32));
        print_u32(*((p_addr + 4) as *const u32));
    }

    // P3-1: stacked wrap(aggregateView)
    let a32: [u32; 2] = [0x1122_3344, 0x5566_7788];
    let agg = (a32.as_ptr() as *const u8) as *const TwoU16;
    unsafe {
        let pw = (&raw const (*agg).b) as *const TwoByteWrapper;
        let w_addr = (&raw const (*pw).v) as usize;
        print_u32(*(w_addr as *const u16) as u32);
    }
}

#[inline(never)]
fn group_p1_1_and_p1_2_chunk_slice() {
    let a32: [u32; 2] = [0x1122_3344, 0x5566_7788];
    unsafe {
        let s32: &[[u32; 0]] = core::slice::from_raw_parts(a32.as_ptr() as *const [u32; 0], 2);
        print_u32(*(s32.as_ptr() as *const u32));
        print_u32(*(s32.as_ptr() as *const u8) as u32);
        print_u32(*((s32.as_ptr() as *const u8).add(1)) as u32);

        let pu8_1 = (a32.as_ptr() as *const u8).add(1);
        let sbs: &[[u8; 0]] = core::slice::from_raw_parts(pu8_1 as *const [u8; 0], 2);
        print_u32(*(sbs.as_ptr() as *const u8) as u32);

        // Nested zero-width chunk_slice
        let snest: &[[u8; 0]] = core::slice::from_raw_parts(s32.as_ptr() as *const [u8; 0], 2);
        let n_addr = snest.as_ptr() as usize;
        print_u32(*(n_addr as *const u8) as u32);
        print_u32(*((n_addr + 1) as *const u8) as u32);
    }

    let a_s = [S { x: 111, y: 222 }, S { x: 333, y: 444 }];
    unsafe {
        let ss: &[[S; 0]] = core::slice::from_raw_parts(a_s.as_ptr() as *const [S; 0], 2);
        print_u32(*(ss.as_ptr() as *const u32));
        print_u32(*((ss.as_ptr() as *const u32).add(1)));
    }

    // P1-2: expose of zero-width chunk_slice over non-zero ByteSlot of struct field
    let h = Holder { head: 0xdead_beef, x: 0x1122_3344, y: 0x5566_7788 };
    unsafe {
        let pu8_1 = ((&raw const h.x) as *const u8).add(1);
        let sf: &[[u8; 0]] = core::slice::from_raw_parts(pu8_1 as *const [u8; 0], 2);
        let f_addr = sf.as_ptr() as usize;
        print_u32(*(f_addr as *const u8) as u32);
        print_u32(*((f_addr - 1) as *const u32));
    }
}

#[inline(never)]
fn group_p1_3_dangling() {
    let vu32: Vec<u32> = Vec::new();
    let vs: Vec<S> = Vec::new();
    let p_u32_1 = vu32.as_ptr().wrapping_add(1) as *const ();
    let p_u32_2 = vu32.as_ptr().wrapping_add(2) as *const ();
    let p_s_1 = vs.as_ptr().wrapping_add(1) as *const ();
    print_bool(core::ptr::eq(p_u32_1, p_s_1));
    print_bool(core::ptr::eq(p_u32_2, p_s_1));
    print_bool(p_u32_1 < p_s_1);

    // Chained offset with different element sizes: align(4) + 1*8 + 2*1 = 14
    let p_chain = (vs.as_ptr().wrapping_add(1) as *const u8).wrapping_add(2);
    print_bool(core::ptr::eq(p_chain, core::ptr::without_provenance(14)));

    // ByteSlot over dang4: align(4) + 6 = 10
    let p_bs = (vu32.as_ptr() as *const u8).wrapping_add(6);
    print_bool(core::ptr::eq(p_bs, core::ptr::without_provenance(10)));

    // Wrapping subtraction underflow -> usize::MAX - 3
    let p_wrap = vu32.as_ptr().wrapping_sub(2) as *const ();
    let expected_wrap = core::ptr::without_provenance::<()>(usize::MAX - 3);
    print_bool(core::ptr::eq(p_wrap, expected_wrap));
}

#[inline(never)]
fn group_p1_4_transparent_arrays() {
    let os = OuterTransS { head: 1, arr: WrapS([S { x: 11, y: 22 }, S { x: 33, y: 44 }]) };
    let om = OuterMdS { head: 2, arr: ManuallyDrop::new([S { x: 11, y: 22 }, S { x: 33, y: 44 }]) };
    let omu = OuterMuS { head: 3, arr: MaybeUninit::new([S { x: 11, y: 22 }, S { x: 33, y: 44 }]) };
    let ouc = OuterUcU32 { head: 4, arr: UnsafeCell::new([10, 20]) };
    let oc = OuterCellU32 { head: 5, arr: Cell::new([30, 40]) };
    unsafe {
        print_bool(core::ptr::eq(
            (&raw const os.arr.0[1]) as *const u8,
            ((&raw const os) as *const u8).add(offset_of!(OuterTransS, arr) + size_of::<S>()),
        ));
        print_bool(core::ptr::eq(
            (&raw const (*om.arr)[1]) as *const u8,
            ((&raw const om) as *const u8).add(offset_of!(OuterMdS, arr) + size_of::<S>()),
        ));
        print_bool(core::ptr::eq(
            (omu.arr.as_ptr() as *const S).add(1) as *const u8,
            ((&raw const omu) as *const u8).add(offset_of!(OuterMuS, arr) + size_of::<S>()),
        ));
        print_bool(core::ptr::eq(
            (ouc.arr.get() as *const u32).add(1) as *const u8,
            ((&raw const ouc) as *const u8).add(offset_of!(OuterUcU32, arr) + 4),
        ));
        print_bool(core::ptr::eq(
            (oc.arr.as_ptr() as *const u32).add(1) as *const u8,
            ((&raw const oc) as *const u8).add(offset_of!(OuterCellU32, arr) + 4),
        ));
    }
}

#[inline(never)]
fn group_p2_1_realloc_spare_slots() {
    // Promoted Vec<WithStr> with garbage spare slots -> reserve/realloc must not crash
    let mut vw: Vec<WithStr> = Vec::with_capacity(4);
    vw.push(WithStr { tag: 7, text: "hello" });
    let vw_addr = vw.as_mut_ptr() as usize;
    let p_vw = vw_addr as *mut Pair;
    unsafe {
        let spare = (p_vw as *mut u8).add(size_of::<WithStr>()) as *mut Pair;
        (*spare).0 = 0x7fff_fff0u32 as i32;
        (*spare).1 = 0x7fff_fff0u32 as i32;
        (*spare.add(1)).0 = 0x1000;
        (*spare.add(1)).1 = 0x1000;
    }
    vw.reserve(8);
    print_u32(vw[0].tag);
    print_usize(vw[0].text.len());
    drop(vw);

    // Promoted alloc(4 * size_of::<WithStr>()) with garbage spare slots -> realloc must not crash
    let stride = size_of::<WithStr>();
    let layout = Layout::from_size_align(stride * 4, core::mem::align_of::<WithStr>()).unwrap();
    unsafe {
        let raw = alloc(layout);
        let typed = raw as *mut WithStr;
        typed.write(WithStr { tag: 9, text: "world" });
        let t_addr = typed as usize;
        let p_t = t_addr as *mut Pair;
        let spare = (p_t as *mut u8).add(stride) as *mut Pair;
        (*spare).0 = 0x7fff_fff0u32 as i32;
        (*spare).1 = 0x7fff_fff0u32 as i32;
        (*spare.add(1)).0 = 0x1000;
        (*spare.add(1)).1 = 0x1000;
        let grown = realloc(typed as *mut u8, layout, stride * 8) as *mut WithStr;
        print_u32((*grown).tag);
        print_usize((&*grown).text.len());
        let grown_layout = Layout::from_size_align(stride * 8, core::mem::align_of::<WithStr>()).unwrap();
        dealloc(grown as *mut u8, grown_layout);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_entry() {
    group_p0_1_restruct_and_agg_to_linear();
    group_p0_2_array_element_offsets();
    group_p0_3_and_p3_1_expose();
    group_p1_1_and_p1_2_chunk_slice();
    group_p1_3_dangling();
    group_p1_4_transparent_arrays();
    group_p2_1_realloc_spare_slots();
}
