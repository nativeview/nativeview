// Wave 11O Pass 10 end-to-end regressions (compiled and diffed against native rustc):
//   P1-1: realloc unconditionally returning ByteSlot on retyped blocks (fresh realloc, from_addr, wrapping_add)
//   P1-2: rt.erase preserving fo/fs/fl (erased field address + ptr::eq / addr_eq)
//   P1-3: fieldPlace walking embedded arrays & ptr_eq checking _boxed stand-ins
//   P1-4: stable synthetic addresses across promoteToLinear (Wrap2 Order A & B, stack & Box)
//   P1-5: whole nested struct/array reassignment staying coherent with linear memory
//   P1-6: Big66Struct64 child-before-parent promotion & shared range with opaque enum hole (both orders)
//   P2-1: 1-element padded struct array stride inside aggregateView

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, alloc, dealloc, realloc};
use core::mem::offset_of;
use prelude::*;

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
#[derive(Clone, Copy)]
struct Outer {
    head: u32,
    inner: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Nest {
    inner: S,
    z: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WrapArr {
    head: u32,
    arr: [S; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WrapArrB {
    head: u32,
    arr: [B; 2],
}

#[repr(C)]
struct Wrap2 {
    pad: u64,
    a: [i32; 4],
    tail: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct S64 {
    x: u64,
    y: u64,
}

#[repr(C)]
struct Big66Struct64 {
    arr: [B; 33],
    s: S64,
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
struct Padded {
    a: u32,
    b: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WithPaddedArr1 {
    head: u32,
    arr: [Padded; 1],
    tail: u32,
}

#[inline(never)]
fn take_s_ptr(s: &S) -> *const S {
    s as *const S
}

/// P1-1: realloc on retyped blocks across fresh-realloc, from_addr, and wrapping_add(0).
#[inline(never)]
fn realloc_retyped_variants() {
    let l16 = Layout::from_size_align(16, 4).unwrap();
    let l32 = Layout::from_size_align(32, 4).unwrap();
    let l64 = Layout::from_size_align(64, 4).unwrap();
    let l128 = Layout::from_size_align(128, 4).unwrap();
    unsafe {
        // 1) fresh realloc -> retype -> realloc
        let r0 = alloc(l16);
        let r1 = realloc(r0, l16, l32.size());
        let p32 = r1 as *mut u32;
        p32.write(0x1122_3344);
        p32.add(1).write(0x5566_7788);
        let g1 = realloc(r1, l32, l64.size());
        print_u32(*g1 as u32);
        print_u32(*g1.add(4) as u32);

        // 2) (g1 as *mut u32 as usize) as *mut u8 -> realloc
        let g1_32 = g1 as *mut u32;
        let addr = g1_32 as usize;
        let as_u8 = addr as *mut u8;
        let g2 = realloc(as_u8, l64, l128.size());
        print_u32(*g2 as u32);
        print_u32(*g2.add(4) as u32);
        print_u32(*(g2 as *const u32));
        print_u32(*(g2 as *const u32).add(1));
        dealloc(g2, l128);

        // 3) raw.wrapping_add(0) -> realloc
        let r2 = alloc(l16);
        let r2w = r2.wrapping_add(0);
        let p2 = r2 as *mut u32;
        p2.write(0xaabb_ccdd);
        p2.add(1).write(0x1234_5678);
        let g3 = realloc(r2w, l16, l64.size());
        print_u32(*g3 as u32);
        print_u32(*g3.add(4) as u32);
        dealloc(g3, l64);
    }
}

/// P1-2, P1-3, P2-1: erased field fo, embedded array fieldPlace, _boxed stand-ins, 1-elem padded stride.
#[inline(never)]
fn erase_embedded_boxed_and_padded() {
    // P1-2: erased field pointer keeps fo
    let s = S { x: 10, y: 20 };
    let s_addr = (&raw const s) as usize;
    let sx_erased = (&raw const s.x) as *const ();
    let sy_erased = (&raw const s.y) as *const ();
    print_bool((sy_erased as usize) == s_addr + 4);
    unsafe {
        let b_ref = &*(s_addr as *const B);
        let bb_erased = (&raw const b_ref.b) as *const ();
        print_bool(!ptr::eq(sx_erased, bb_erased));
        print_bool(ptr::eq(sy_erased, bb_erased));
        print_bool(!ptr::addr_eq(sx_erased, bb_erased));
        print_bool(ptr::addr_eq(sy_erased, bb_erased));
    }

    // P1-3a: WrapArr vs WrapArrB embedded array field ptr::eq
    let wa = WrapArr {
        head: 1,
        arr: [S { x: 10, y: 20 }, S { x: 30, y: 40 }],
    };
    let wa_addr = (&raw const wa) as usize;
    unsafe {
        let wv = &*(wa_addr as *const WrapArrB);
        print_bool(ptr::eq(&raw const wa.arr[0].x, &raw const wv.arr[0].a));
        print_bool(ptr::eq(&raw const wa.arr[1].x, &raw const wv.arr[1].a));
        print_bool(ptr::eq(&raw const wa.arr[1].y, &raw const wv.arr[1].b));
        print_bool(!ptr::eq(&raw const wa.arr[1].x, &raw const wv.arr[1].b));
    }

    // P1-3b: _boxed stand-in from take_s_ptr(&arr[1]) vs arr.as_ptr().add(1) and &raw const arr[1]
    let arr = [S { x: 1, y: 2 }, S { x: 3, y: 4 }];
    let p1 = take_s_ptr(&arr[1]);
    unsafe {
        print_bool(ptr::eq(p1, arr.as_ptr().add(1)));
        print_bool(ptr::eq(p1, &raw const arr[1]));
        print_bool(!ptr::eq(p1, arr.as_ptr()));
    }

    // P2-1: 1-element array of struct with trailing padding inside aggregateView
    let words: [u32; 4] = [10, 20, 0x0000_0033, 40];
    let wbase = words.as_ptr() as usize;
    unsafe {
        let wp = &*(wbase as *const WithPaddedArr1);
        let p0 = wp.arr.as_ptr();
        let p1 = p0.add(1);
        print_u32(((p1 as usize) - (p0 as usize)) as u32);
        print_bool((p1 as usize) == ((&raw const wp.tail) as usize));
        print_bool(ptr::eq(p1 as *const u32, &raw const wp.tail));
        print_u32(wp.arr[0].a);
        print_u32(wp.arr[0].b as u32);
        print_u32(wp.tail);
    }
}

/// P1-4, P1-5, P1-6 in hybrid ByteSet function.
#[inline(never)]
fn hybrid_stable_addr_write_through_and_holes() {
    let seed = bytes();
    print_i32(seed.0 + seed.1);

    // P1-4 Order B (stack): expose wb -> promote -> settled field addrs stay anchored to wb_addr
    let mut wb = Wrap2 {
        pad: 0x1122_3344_5566_7788,
        a: [10, 20, 30, 40],
        tail: 77,
    };
    let wb_addr = (&raw mut wb) as usize;
    let pwb = wb_addr as *mut Pair;
    unsafe {
        print_u32((*pwb).0 as u32);
    }
    let b_addr = wb.a.as_mut_ptr() as usize;
    print_bool(b_addr == wb_addr + offset_of!(Wrap2, a));
    print_bool(((&raw const wb) as usize) == ((&raw const wb.pad) as usize));
    print_bool(((&raw const wb.tail) as usize) == wb_addr + offset_of!(Wrap2, tail));
    let pb = b_addr as *mut Pair;
    unsafe {
        (*pb).1 = 222;
    }
    print_i32(wb.a[1]);

    // P1-4 Box<Wrap2> Order B
    let mut boxed = Box::new(Wrap2 {
        pad: 99,
        a: [1, 2, 3, 4],
        tail: 55,
    });
    let bx_addr = (&raw mut *boxed) as usize;
    let pbx = bx_addr as *mut Pair;
    unsafe {
        print_i32((*pbx).0);
    }
    print_bool((boxed.a.as_ptr() as usize) == bx_addr + offset_of!(Wrap2, a));
    print_bool(((&raw const boxed.tail) as usize) == bx_addr + offset_of!(Wrap2, tail));

    // P1-5: whole nested struct / recursive struct / array reassignment after promoteToLinear
    let mut o = Outer { head: 1, inner: S { x: 2, y: 3 } };
    let o_addr = (&raw mut o) as usize;
    let po_in = (o_addr + offset_of!(Outer, inner)) as *mut Pair;
    o.inner = S { x: 20, y: 30 };
    unsafe {
        print_i32((*po_in).0);
        print_i32((*po_in).1);
        (*po_in).0 = 200;
    }
    print_u32(o.inner.x);

    let mut nest = Nest { inner: S { x: 5, y: 6 }, z: 7 };
    let n_addr = (&raw mut nest) as usize;
    let pn = n_addr as *mut Pair;
    nest.inner = S { x: 50, y: 60 };
    unsafe {
        print_i32((*pn).0);
        print_i32((*pn).1);
        (*pn).0 = 500;
    }
    print_u32(nest.inner.x);

    wb.a = [100, 200, 300, 400];
    unsafe {
        print_i32((*pb).0);
        print_i32((*pb).1);
        (*pb).0 = 1000;
    }
    print_i32(wb.a[0]);

    // P1-6a + P1-5: Big66Struct64 child-before-parent promotion & whole big.s write-through
    let mut big = Big66Struct64 {
        arr: [B { a: 1, b: 2 }; 33],
        s: S64 { x: 11, y: 22 },
    };
    let psy_addr = (&raw mut big.s.y) as usize;
    let psy = psy_addr as *mut Pair;
    unsafe {
        (*psy).0 = 330;
    }
    print_u32(big.s.y as u32);
    let ps_addr = (&raw mut big.s) as usize;
    print_bool(psy_addr == ps_addr + 8);
    let ps = ps_addr as *mut Pair;
    unsafe {
        let ps_y = ps.add(1);
        (*ps_y).0 = 440;
        print_i32((*psy).0);
        print_i32((*ps_y).0);
    }
    print_u32(big.s.y as u32);
    big.s = S64 { x: 555, y: 666 };
    unsafe {
        print_i32((*ps).0);
        print_i32((*psy).0);
    }
    print_u32(big.arr[0].a);

    // P1-6b Order 1: range.linear populated on opaque PayEnum BEFORE range.others payload field
    let mut en1 = PayEnum::One(0x0000_0002_0000_0001, 9);
    let en1_addr = (&raw mut en1) as usize;
    let _en1_lin = en1_addr as *mut Pair;
    if let PayEnum::One(ref mut x, _) = en1 {
        let ea1 = (x as *mut u64) as usize;
        let pe1 = ea1 as *mut Pair;
        unsafe {
            print_i32((*pe1).0);
            print_i32((*pe1).1);
            (*pe1).0 = 777;
            (*pe1).1 = 888;
        }
    }
    if let PayEnum::One(v, extra) = en1 {
        print_u32((v & 0xffff_ffff) as u32);
        print_u32((v >> 32) as u32);
        print_u32(extra);
    }

    // P1-6b Order 2: covered array + opaque enum field in WrapWithEnum
    let mut we2 = WrapWithEnum {
        a: [5, 6, 7, 8],
        e: PayEnum::One(0x0000_0004_0000_0003, 12),
    };
    let we2_addr = (&raw mut we2) as usize;
    let pa2 = we2_addr as *mut Pair;
    unsafe {
        print_i32((*pa2).0);
        (*pa2).1 = 60;
    }
    print_i32(we2.a[1]);
    if let PayEnum::One(ref mut x, _) = we2.e {
        let pe2 = ((x as *mut u64) as usize) as *mut Pair;
        unsafe {
            (*pe2).0 = 901;
            (*pe2).1 = 902;
        }
    }
    if let PayEnum::One(v, extra) = we2.e {
        print_u32((v & 0xffff_ffff) as u32);
        print_u32((v >> 32) as u32);
        print_u32(extra);
    }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(&[
        ("realloc_retyped_variants", realloc_retyped_variants),
        ("erase_embedded_boxed_and_padded", erase_embedded_boxed_and_padded),
        ("hybrid_stable_addr_write_through_and_holes", hybrid_stable_addr_write_through_and_holes),
    ]);
}
