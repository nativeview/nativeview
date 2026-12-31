// Wave 11O Pass 11 end-to-end regressions (compiled and diffed against native rustc):
//   P1 #1: mem::swap on promoted bound containers ([S; 2], o.inner, d.mid, wb.a) without aliasing
//   P1 #2 + P3 #13: lin_dealloc/lin_realloc linAliases cleanup & Box::new drop linear free
//   P1 #3: no root re-promotion on padding bytes, unexposed opaque holes, or repeated opaque casts
//   P1 #4 + P2 #10: Big66SubEnum (Order 1 & 2), Big66ArrEnum, and Big66WithMid
//   P1 #5: as_ptr_range one-past-the-end & ByteSet `pwb as usize == (pwb as *const u8) as usize == wb_addr`
//   P1 #6 + P2 #12: [Packed; 1], [Padded; 1], [Align16; 1] stride inside aggregateView
//   P1 #7: ptr::eq across promoted linear aliases & aggregateView vs linear pointer
//   P1 #8: realloc ByteSlot on retyped 1-byte non-u8 (i8/bool/OneByte) & Box::into_raw realloc
//   P2 #9: ptr::eq on unindexed embedded 1D/2D struct arrays via .as_ptr().add(1)
//   P2 #11: Vec<S> push/vec_realloc after promoteToLinear

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, alloc, dealloc, realloc};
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
struct Deep {
    tag: u32,
    mid: Outer,
}

#[repr(C)]
struct WrapEnd {
    pad: u64,
    a: [i32; 4],
}

#[repr(C)]
struct Wrap2 {
    pad: u64,
    a: [i32; 4],
    tail: u32,
}

#[repr(C)]
struct Pad16 {
    a: u32,
    b: u8,
    c: u64,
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
struct Big66SubEnum {
    pad: [B; 33],
    mid: WrapWithEnum,
}

#[repr(C)]
struct Big66ArrEnum {
    pad: [B; 33],
    arr: [WrapWithEnum; 2],
}

#[repr(C)]
struct Mid20 {
    arr: [i32; 4],
    tail: u32,
}

#[repr(C)]
struct Big66WithMid {
    pad: [B; 33],
    mid: Mid20,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Packed {
    a: u32,
    b: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WithPackedArr1 {
    head: u32,
    arr: [Packed; 1],
    tail: u32,
}

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Align16 {
    a: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WithAlign16Arr1 {
    head: u32,
    arr: [Align16; 1],
    tail: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OneByte {
    v: u8,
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
#[derive(Clone, Copy)]
struct W2 {
    head: u32,
    m: [[S; 2]; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct W2B {
    head: u32,
    m: [[B; 2]; 2],
}

/// P1 #1: mem::swap on promoted bound containers without clobbering or aliasing.
#[inline(never)]
fn swap_bound_containers() {
    // [S; 2]
    let mut arr = [S { x: 1, y: 2 }, S { x: 3, y: 4 }];
    let arr_addr = arr.as_mut_ptr() as usize;
    let p_arr = arr_addr as *mut Pair;
    let (left, right) = arr.split_at_mut(1);
    mem::swap(&mut left[0], &mut right[0]);
    print_u32(arr[0].x);
    print_u32(arr[0].y);
    print_u32(arr[1].x);
    print_u32(arr[1].y);
    unsafe {
        print_i32((*p_arr).0);
        print_i32((*p_arr.add(1)).0);
    }

    // o.inner
    let mut o = Outer { head: 9, inner: S { x: 10, y: 20 } };
    let o_addr = (&raw mut o) as usize;
    let po = (o_addr + offset_of!(Outer, inner)) as *mut Pair;
    let mut tmp_s = S { x: 30, y: 40 };
    mem::swap(&mut o.inner, &mut tmp_s);
    print_u32(o.inner.x);
    print_u32(tmp_s.x);
    unsafe { (*po).0 = 300; }
    print_u32(o.inner.x);
    print_u32(tmp_s.x);

    // d.mid (nested bound container must not alias tmp_o.inner)
    let mut d = Deep { tag: 7, mid: Outer { head: 10, inner: S { x: 11, y: 12 } } };
    let d_addr = (&raw mut d) as usize;
    let pd = (d_addr + offset_of!(Deep, mid) + offset_of!(Outer, inner)) as *mut Pair;
    let mut tmp_o = Outer { head: 90, inner: S { x: 91, y: 92 } };
    mem::swap(&mut d.mid, &mut tmp_o);
    print_u32(d.mid.inner.x);
    print_u32(tmp_o.inner.x);
    unsafe { (*pd).0 = 777; }
    print_u32(d.mid.inner.x);
    print_u32(tmp_o.inner.x);

    // wb.a (settled array)
    let mut wb = Wrap2 { pad: 1, a: [10, 20, 30, 40], tail: 5 };
    let wb_addr = (&raw mut wb) as usize;
    let pwa = (wb_addr + offset_of!(Wrap2, a)) as *mut Pair;
    let mut tmp_a = [50, 60, 70, 80];
    mem::swap(&mut wb.a, &mut tmp_a);
    print_i32(wb.a[0]);
    print_i32(tmp_a[0]);
    unsafe { (*pwa).0 = 555; }
    print_i32(wb.a[0]);
    print_i32(tmp_a[0]);
}

/// P1 #2 + P3 #13 + P1 #5: linAliases lifecycle on dealloc/realloc, one-past-end, ByteSet `as usize`.
#[inline(never)]
fn linear_aliases_and_one_past_end() {
    // P1 #2 Case A: dealloc promoted block -> fresh Vec<Pair> reuses address cleanly
    let l8 = Layout::from_size_align(8, 4).unwrap();
    unsafe {
        let r = alloc(l8);
        let p32 = r as *mut u32;
        *p32 = 11;
        *p32.add(1) = 22;
        let a = p32 as usize;
        let lin1 = a as *mut Pair;
        print_i32((*lin1).0);
        dealloc(lin1 as *mut u8, l8);
        let mut v: Vec<Pair> = Vec::with_capacity(2);
        v.push(Pair(1, 2));
        v.push(Pair(3, 4));
        let a0 = v.as_ptr() as usize;
        let a1 = v.as_ptr().add(1) as usize;
        print_bool(a1.wrapping_sub(a0) == mem::size_of::<Pair>());
    }

    // P1 #2 Case B: realloc promoted block keeps contiguous addresses
    unsafe {
        let r = alloc(l8);
        let p32 = r as *mut u32;
        *p32 = 33;
        *p32.add(1) = 44;
        let a = p32 as usize;
        let lin1 = a as *mut Pair;
        let g = realloc(lin1 as *mut u8, l8, 32);
        print_bool((g.add(8) as usize).wrapping_sub(g as usize) == 8);
        dealloc(g, Layout::from_size_align(32, 4).unwrap());
    }

    // P1 #5a: as_ptr_range on promoted [i32; 4] and WrapEnd
    let mut a4 = [10i32, 20, 30, 40];
    let a4_addr = a4.as_mut_ptr() as usize;
    let _p4 = a4_addr as *mut Pair;
    let rng = a4.as_ptr_range();
    let s4 = rng.start as usize;
    let e4 = rng.end as usize;
    print_bool(e4 > s4 && e4 - s4 == 16);

    let mut we = WrapEnd { pad: 7, a: [1, 2, 3, 4] };
    let we_addr = (&raw mut we) as usize;
    let pwe = we_addr as *mut Pair;
    let wrng = we.a.as_ptr_range();
    let ws = wrng.start as usize;
    let wend = wrng.end as usize;
    print_bool(wend > ws && wend - ws == 16);

    // P1 #5b: ByteSet `pwb as usize == (pwb as *const u8) as usize == pwb.addr() == we_addr`
    let u_direct = pwe as usize;
    let u_byte = (pwe as *const u8) as usize;
    let u_addr = pwe.addr();
    print_bool(u_direct == we_addr);
    print_bool(u_byte == we_addr);
    print_bool(u_addr == we_addr);
}

/// P1 #3, P1 #4, P2 #10: padding/opaque no re-promote, Big66SubEnum, Big66ArrEnum, Big66WithMid.
#[inline(never)]
fn holes_and_big_enclosing() {
    // P1 #3a: Pad16 padding byte +5 does not detach pa
    let mut pad = Pad16 { a: 1, b: 2, c: 3 };
    let p_addr = (&raw mut pad) as usize;
    let pa = p_addr as *mut Pair;
    let _pad_b = (p_addr + 5) as *mut Pair;
    unsafe { (*pa).0 = 99; }
    print_u32(pad.a);

    // P1 #3b: WrapWithEnum unexposed hole +16 does not detach pwe
    let mut we = WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(5, 6) };
    let we_addr = (&raw mut we) as usize;
    let pwe = we_addr as *mut Pair;
    let _hole = (we_addr + offset_of!(WrapWithEnum, e)) as *mut Pair;
    unsafe { (*pwe).0 = 42; }
    print_i32(we.a[0]);

    // P1 #3c: repeated cast on opaque PayEnum returns identical pointer
    let mut en = PayEnum::One(7, 8);
    let en_addr = (&raw mut en) as usize;
    let l1 = en_addr as *mut Pair;
    let l2 = en_addr as *mut Pair;
    print_bool(core::ptr::eq(l1, l2));

    // P1 #4: Big66SubEnum Order 2 (expose mid before mid.e._0, promote e._0 first, then mid.a)
    let mut bse = Big66SubEnum {
        pad: [B { a: 0, b: 0 }; 33],
        mid: WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(0x0000_0002_0000_0001, 9) },
    };
    let mid_addr = (&raw mut bse.mid) as usize;
    if let PayEnum::One(ref mut x, _) = bse.mid.e {
        let e0_addr = (x as *mut u64) as usize;
        let pe = e0_addr as *mut Pair;
        unsafe {
            print_i32((*pe).0);
            print_i32((*pe).1);
            (*pe).0 = 888;
        }
        let pm = mid_addr as *mut Pair;
        unsafe {
            print_i32((*pm).0);
            let pe2 = e0_addr as *mut Pair;
            print_bool(core::ptr::eq(pe, pe2));
        }
    }
    if let PayEnum::One(v, extra) = bse.mid.e {
        print_u32((v & 0xffff_ffff) as u32);
        print_u32(extra);
    }

    // P1 #4: Big66ArrEnum (subBuf array of WrapWithEnum, promote arr[0].a then access arr[0].e._0)
    let mut bae = Big66ArrEnum {
        pad: [B { a: 0, b: 0 }; 33],
        arr: [
            WrapWithEnum { a: [11, 22, 33, 44], e: PayEnum::One(0x0000_0004_0000_0003, 15) },
            WrapWithEnum { a: [55, 66, 77, 88], e: PayEnum::Two(16) },
        ],
    };
    let bae_arr_addr = bae.arr.as_mut_ptr() as usize;
    let pa0 = bae_arr_addr as *mut Pair;
    unsafe { print_i32((*pa0).0); }
    if let PayEnum::One(ref mut x, _) = bae.arr[0].e {
        let pe = ((x as *mut u64) as usize) as *mut Pair;
        unsafe {
            print_i32((*pe).0);
            (*pe).0 = 333;
        }
    }
    if let PayEnum::One(v, _) = bae.arr[0].e {
        print_u32((v & 0xffff_ffff) as u32);
    }

    // P1 #4 + P2 #10: Big66WithMid (subBuf arr promoted before enclosing mid -> tail = 99)
    let mut bwm = Big66WithMid {
        pad: [B { a: 0, b: 0 }; 33],
        mid: Mid20 { arr: [10, 20, 30, 40], tail: 99 },
    };
    let a_addr = bwm.mid.arr.as_mut_ptr() as usize;
    let pa = a_addr as *mut Pair;
    let m_addr = (&raw mut bwm.mid) as usize;
    let pm = m_addr as *mut Pair;
    unsafe {
        print_i32((*pa).0);
        print_bool(core::ptr::eq(pa, pm));
        print_u32(*((pm as *const u8).add(offset_of!(Mid20, tail)) as *const u32));
    }
}

#[repr(C, align(16))]
struct AlignedWords([u32; 16]);

/// P1 #6, P1 #7, P1 #8, P2 #9, P2 #11, P2 #12.
#[inline(never)]
fn strides_eq_realloc_embedded_and_vec() {
    // P1 #6 + P2 #12: [Packed; 1] stride 5 & [Align16; 1] stride 16
    let words = AlignedWords([0u32; 16]);
    let wb = (&raw const words) as usize;
    unsafe {
        let wp = &*(wb as *const WithPackedArr1);
        let p0 = wp.arr.as_ptr();
        let p1 = p0.add(1);
        print_u32(((p1 as usize) - (p0 as usize)) as u32);

        let wa16 = &*(wb as *const WithAlign16Arr1);
        let q0 = wa16.arr.as_ptr();
        let q1 = q0.add(1);
        print_u32(((q1 as usize) - (q0 as usize)) as u32);
    }

    // P1 #7: ptr::eq aggregateView vs linear pointer
    let mut s = S { x: 10, y: 20 };
    let sa = (&raw mut s) as usize;
    let p_lin = sa as *mut Pair;
    unsafe {
        let b_ref = &*(sa as *const B);
        let b_byte_y = (b_ref as *const B as *const u8).add(4);
        let lin_y = (p_lin as *const u8).add(4);
        print_bool(core::ptr::eq(b_byte_y, lin_y));
        print_bool(core::ptr::eq(b_ref as *const B as *const (), (&raw const (*p_lin).0) as *const ()));
    }

    // P1 #8: realloc on retyped 1-byte non-u8 (i8, bool, OneByte) & Box::into_raw realloc
    let l4 = Layout::from_size_align(4, 1).unwrap();
    let l8b = Layout::from_size_align(8, 1).unwrap();
    unsafe {
        let r = alloc(l4);
        let pb = r as *mut bool;
        *pb = true;
        *pb.add(1) = false;
        let gb = realloc(r, l4, 8);
        print_u32(*gb as u32);
        print_u32(*gb.add(1) as u32);
        dealloc(gb, l8b);

        let r2 = alloc(l4);
        let pi = r2 as *mut i8;
        *pi = -17;
        let gi = realloc(r2, l4, 8);
        print_u32(*gi as u32);
        dealloc(gi, l8b);

        let r3 = alloc(l4);
        let po = r3 as *mut OneByte;
        *po = OneByte { v: 73 };
        let go = realloc(r3, l4, 8);
        print_u32(*go as u32);
        dealloc(go, l8b);

        let bs = Box::into_raw(Box::new(S { x: 0x1122_3344, y: 0x5566_7788 })) as *mut u8;
        let gs = realloc(bs, Layout::new::<S>(), 16);
        print_u32(*gs as u32);
        print_u32(*gs.add(4) as u32);
        let sp = gs as *mut S;
        print_u32((*sp).x);
        sp.add(1).write(S { x: 9, y: 10 });
        print_u32((*sp.add(1)).y);
        dealloc(gs, Layout::from_size_align(16, 4).unwrap());
    }

    // P2 #9: unindexed embedded 1D & 2D struct arrays via .as_ptr().add(1)
    let wa = WrapArr { head: 1, arr: [S { x: 1, y: 2 }, S { x: 3, y: 4 }] };
    let wa_addr = (&raw const wa) as usize;
    unsafe {
        let wv = &*(wa_addr as *const WrapArrB);
        print_bool(core::ptr::eq(wa.arr.as_ptr().add(1) as *const (), wv.arr.as_ptr().add(1) as *const ()));
    }
    let w2 = W2 {
        head: 1,
        m: [[S { x: 1, y: 2 }, S { x: 3, y: 4 }], [S { x: 5, y: 6 }, S { x: 7, y: 8 }]],
    };
    let w2_addr = (&raw const w2) as usize;
    unsafe {
        let wv2 = &*(w2_addr as *const W2B);
        print_bool(core::ptr::eq(w2.m[1].as_ptr().add(1) as *const (), wv2.m[1].as_ptr().add(1) as *const ()));
    }

    // P2 #11: Vec<S> push/vec_realloc after promoteToLinear
    let mut v: Vec<S> = Vec::with_capacity(2);
    v.push(S { x: 1, y: 2 });
    v.push(S { x: 3, y: 4 });
    let va = v.as_mut_ptr() as usize;
    let vp = va as *mut Pair;
    unsafe { (*vp).0 = 111; }
    v.push(S { x: 5, y: 6 });
    unsafe {
        let vp2 = (v.as_mut_ptr().add(2) as usize) as *mut Pair;
        print_i32((*vp2).0);
        print_i32((*vp2).1);
        (*vp2).0 = 555;
    }
    print_u32(v[0].x);
    print_u32(v[2].x);
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let _ = bytes();
    run(&[
        ("swap_bound_containers", swap_bound_containers),
        ("linear_aliases_and_one_past_end", linear_aliases_and_one_past_end),
        ("holes_and_big_enclosing", holes_and_big_enclosing),
        ("strides_eq_realloc_embedded_and_vec", strides_eq_realloc_embedded_and_vec),
    ]);
}
