// Wave 11O Pass 14 end-to-end regressions (compiled and diffed against native rustc):
//   P1-1: multi-byte rt.wrap (FourByteWrapper/EightByteWrapper/TwoByteWrapper) & 1-byte i8 wrap scale
//   P1-2: moving an exposed NonCopyS array into an outer struct detaches from old _addrs
//   P1-3: toLinear BEFORE expose on Box<S2> non-zero field & Box<Wrap2> sub-array (zero split-brain)
//   P1-4: raw-pointer deref field projection (*grown).e pinning back to grown.buf
//   P1-5: Vec<[u32; 0]> push, set_len, indexing, slice iteration, and Drop
//   P1-6: ptr::eq between erased embedded-array element and byte-offset pointer
//   P2-1: overwrite on Option<Option<S>> and struct-level WrapWithEnum
//   P2-3 & P3-1: detachRealloc _boxes re-attach & shallow_copy detaching pinned nested objects

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, dealloc, realloc};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::mem::{self, offset_of, size_of};
use prelude::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct FourByteWrapper {
    v: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EightByteWrapper {
    v: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TwoByteWrapper {
    v: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OneByteI8 {
    v: i8,
}

#[repr(C)]
struct NonCopyS {
    x: u32,
    y: u32,
}

#[repr(C)]
struct OuterNonCopyArr {
    head: u32,
    arr: [NonCopyS; 2],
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
struct Wrap2 {
    pad: u64,
    a: [i32; 4],
    tail: u32,
}

#[repr(C)]
#[allow(dead_code)]
enum PayEnum {
    One(u64, u32),
    Two(u32, u32),
}

#[repr(C)]
struct WrapWithEnum {
    a: [i32; 4],
    e: PayEnum,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Padded {
    a: u32,
    b: u8,
}

#[repr(C)]
struct OuterArr {
    head: u32,
    arr: [Padded; 2],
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

#[inline(never)]
fn expose_arr_mut(a: &mut [NonCopyS; 2]) -> usize {
    a.as_mut_ptr() as usize
}

/// P1-1 & P1-5: multi-byte rt.wrap byte views/strides, i8 wrap, and Vec<[u32; 0]>.
#[inline(never)]
fn multibyte_wrap_and_zst_vec_arrays() {
    // P1-1a: FourByteWrapper (u32)
    let a32: [u32; 2] = [0x1122_3344, 0x5566_7788];
    let p4 = a32.as_ptr() as *const FourByteWrapper;
    let p4_u8 = p4 as *const u8;
    unsafe {
        print_u32(*p4_u8 as u32);
        print_u32(*p4_u8.add(1) as u32);
        print_u32(*p4_u8.add(4) as u32);
        print_usize((p4.add(1) as usize) - (p4 as usize));
    }

    // P1-1b: EightByteWrapper (u64)
    let a64: [u64; 2] = [0x0102_0304_0506_0708, 0x1112_1314_1516_1718];
    let p8 = a64.as_ptr() as *const EightByteWrapper;
    let p8_u8 = p8 as *const u8;
    unsafe {
        print_u32(*p8_u8 as u32);
        print_u32(*p8_u8.add(8) as u32);
        print_usize((p8.add(1) as usize) - (p8 as usize));
    }

    // P1-1c: TwoByteWrapper (u16)
    let a16: [u16; 2] = [0x1234, 0x5678];
    let p2 = a16.as_ptr() as *const TwoByteWrapper;
    let p2_u8 = p2 as *const u8;
    unsafe {
        print_u32(*p2_u8 as u32);
        print_u32(*p2_u8.add(1) as u32);
        print_usize((p2.add(1) as usize) - (p2 as usize));
    }

    // P1-1d: OneByteI8 cast to *const u8 reads 239 (not -17)
    let a_i8: [i8; 2] = [-17, 5];
    let pi8 = a_i8.as_ptr() as *const OneByteI8;
    let pi8_u8 = pi8 as *const u8;
    unsafe {
        print_u32(*pi8_u8 as u32);
        print_u32(*pi8_u8.add(1) as u32);
    }

    // P1-5: Vec<[u32; 0]> push, set_len, indexing, iteration, and Drop
    let mut vz: Vec<[u32; 0]> = Vec::new();
    vz.push([]);
    unsafe { vz.set_len(4); }
    print_usize(vz.len());
    print_usize(vz[3].len());
    let mut count = 0usize;
    for row in &vz {
        count += 1 + row.len();
    }
    print_usize(count);
    drop(vz);
}

/// P1-2 & P1-6: moved exposed array detachment and erased embedded-array element ptr::eq.
#[inline(never)]
fn exposed_arr_move_and_erased_ptr_eq() {
    // P1-2: exposed [NonCopyS; 2] moved into OuterNonCopyArr
    let mut arr = [NonCopyS { x: 1, y: 2 }, NonCopyS { x: 3, y: 4 }];
    let old_a = expose_arr_mut(&mut arr);
    let mut oa = OuterNonCopyArr { head: 7, arr };
    let new_a = oa.arr.as_ptr() as usize;
    let oa_addr = (&raw const oa) as usize;
    print_bool(new_a == oa_addr + offset_of!(OuterNonCopyArr, arr));
    print_bool(new_a != old_a);
    let p_arr = (oa.arr.as_mut_ptr() as usize) as *mut Pair;
    unsafe { (*p_arr).0 = 777; }
    print_u32(oa.arr[0].x);

    // P1-6: ptr::eq between erased embedded-array element & byte-offset pointer
    let o = OuterArr {
        head: 99,
        arr: [Padded { a: 11, b: 1 }, Padded { a: 22, b: 2 }],
    };
    let p0 = &raw const o.arr[0];
    let p1 = &raw const o.arr[1];
    let p0_plus = unsafe { (p0 as *const u8).add(size_of::<Padded>()) };
    print_bool(core::ptr::eq(p1 as *const (), p0_plus as *const ()));
    print_bool(!core::ptr::eq(p0 as *const (), p0_plus as *const ()));
}

/// P1-3: toLinear BEFORE expose on Box<S2> field, Box<Wrap2> sub-array, and Big66WithArr.
#[inline(never)]
fn to_linear_before_expose() {
    // Repro A: Box<S2> non-zero field promoted via toLinear BEFORE expose
    let mut bs = Box::new(S2 { x: 11, y: 22 });
    let py = (&raw mut bs.y) as *mut Pair;
    let bs_addr = (&raw mut *bs) as usize;
    let ps = bs_addr as *mut Pair;
    print_bool((py as usize) == bs_addr + offset_of!(S2, y));
    unsafe {
        (*py).0 = 777;
        print_u32((bs.y & 0xffff_ffff) as u32);
        print_i32((*ps.add(1)).0);
    }
    drop(bs);

    // Repro B: Box<Wrap2> sub-array bw.a[2..] promoted via toLinear BEFORE expose,
    // including taking `pa2 as usize` BEFORE exposing `bw`!
    let mut bw = Box::new(Wrap2 { pad: 7, a: [10, 20, 30, 40], tail: 99 });
    let pa2 = bw.a[2..].as_mut_ptr() as *mut Pair;
    let pa2_before = pa2 as usize;
    let bw_addr = (&raw mut *bw) as usize;
    let pw = bw_addr as *mut Pair;
    let a2_off = offset_of!(Wrap2, a) + 8;
    print_bool(pa2_before == bw_addr + a2_off && (pa2 as usize) == pa2_before);
    unsafe {
        (*pa2).0 = 777;
        print_i32(bw.a[2]);
        print_i32(*(pw as *const i32).add(a2_off / 4));
    }
    drop(bw);

    // Big66WithArr swap + drop coherence
    let mut b1 = Box::new(Big66WithArr { pad: [B { a: 0, b: 0 }; 33], arr: [10, 20, 30, 40] });
    let mut b2 = Box::new(Big66WithArr { pad: [B { a: 1, b: 1 }; 33], arr: [90, 91, 92, 93] });
    let pa1 = b1.arr.as_mut_ptr() as *mut Pair;
    mem::swap(&mut *b1, &mut *b2);
    unsafe { (*pa1).0 = 555; }
    print_i32(b1.arr[0]);
    print_i32(b2.arr[0]);
    drop(b1);
    drop(b2);
}

/// P1-4, P2-1 & P2-3: raw-pointer deref field pinning (*grown).e, realloc shrink, nested/struct overwrite.
#[inline(never)]
fn raw_deref_pin_and_nested_overwrite() {
    // P1-4 + P2-3: Box<WrapWithEnum> -> realloc grow -> (*grown).e ref mut x -> shrink -> dealloc
    let mut bw = Box::new(WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(42, 7) });
    let _bwa = (&raw mut *bw) as usize;
    if let PayEnum::One(ref mut x, _) = bw.e {
        let px = ((x as *mut u64) as usize) as *mut Pair;
        unsafe { (*px).0 = 100; }
    }
    let l_bw = Layout::new::<WrapWithEnum>();
    let l_big = Layout::from_size_align(320, l_bw.align()).unwrap();
    let l_small = Layout::from_size_align(80, l_bw.align()).unwrap();
    unsafe {
        let grown = realloc(Box::into_raw(bw) as *mut u8, l_bw, 320) as *mut WrapWithEnum;
        let ga = grown as usize;
        if let PayEnum::One(ref mut x, _) = (*grown).e {
            let xa = (x as *mut u64) as usize;
            print_bool(xa == ga + offset_of!(WrapWithEnum, e) + 8);
            let px = xa as *mut Pair;
            (*px).0 = 200;
        }
        let shrunk = realloc(grown as *mut u8, l_big, 80) as *mut WrapWithEnum;
        if let PayEnum::One(v, extra) = (*shrunk).e {
            print_u32((v & 0xffff_ffff) as u32);
            print_u32(extra);
        }
        dealloc(shrunk as *mut u8, l_small);
    }

    // P2-1a: Option<Option<S>> nested enum overwrite Some(None) -> Some(Some(new))
    let mut oo: Option<Option<S>> = Some(Some(S { x: 1, y: 2 }));
    let _ooa = (&raw mut oo) as usize;
    if let Some(Some(ref mut s)) = oo {
        let p = ((s as *mut S) as usize) as *mut Pair;
        unsafe { (*p).0 = 111; }
    }
    *(&mut oo) = Some(None);
    *(&mut oo) = Some(Some(S { x: 77, y: 88 }));
    if let Some(Some(ref mut s)) = oo {
        let p = ((s as *mut S) as usize) as *mut Pair;
        unsafe {
            print_i32((*p).0);
            (*p).0 = 777;
        }
    }
    if let Some(Some(s)) = oo {
        print_u32(s.x);
        print_u32(s.y);
    }

    // P2-1b: struct-level overwrite *(&mut w) = WrapWithEnum { ... }
    let mut w = WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(5, 6) };
    let _wa = (&raw mut w) as usize;
    if let PayEnum::One(ref mut x, _) = w.e {
        let p = ((x as *mut u64) as usize) as *mut Pair;
        unsafe { (*p).0 = 55; }
    }
    *(&mut w) = WrapWithEnum { a: [9, 8, 7, 6], e: PayEnum::Two(42, 43) };
    if let PayEnum::Two(ref mut a, _) = w.e {
        let p = ((a as *mut u32) as usize) as *mut Pair;
        unsafe {
            print_i32((*p).0);
            (*p).0 = 420;
        }
    }
    if let PayEnum::Two(a, b) = w.e {
        print_u32(a);
        print_u32(b);
    }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let _ = bytes();
    multibyte_wrap_and_zst_vec_arrays();
    exposed_arr_move_and_erased_ptr_eq();
    to_linear_before_expose();
    raw_deref_pin_and_nested_overwrite();
}
