// Wave 11O Pass 9 end-to-end regressions (compiled and diffed against native rustc):
//   P1-1: held pre-_retype non-zero-index aggregateView ptr::eq / cmp / offset_from vs post-_retype
//   P1-2: fieldPlace unwrapping boxed pinned elements (take_s_addr(&arr[1]) before ptr::eq)
//   P1-3: fieldPlace walking through range.others keyed aggregateView (take_s_addr(&o.inner))
//   P1-4: lin_from_addr coherent single linear allocation for embedded array + enclosing struct
//   P1-5: lin_from_addr on >64-leaf struct scalar field & opaque enum payload across all opt modes
//   P1-6: buildNode relative child offsets in Outer3 and [OuterB; 2] aggregateViews
//   P3-1: realloc opaque ByteSlot over typed heap block

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, alloc, alloc_zeroed, dealloc, realloc};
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
struct OuterB {
    head: u32,
    inn: B,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Nest {
    inner: S,
    z: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Outer3 {
    pad: u32,
    mid: Nest,
    tail: u32,
}

#[repr(C)]
struct Wrap2 {
    pad: u64,
    a: [i32; 4],
    tail: u32,
}

#[repr(C)]
struct Big66Scalar {
    arr: [B; 33],
    val: u64,
}

#[repr(C)]
#[allow(dead_code)]
enum PayEnum {
    One(u64, u32),
    Two(u32),
}

#[inline(never)]
fn take_s_addr(s: &S) -> usize {
    (s as *const S) as usize
}

#[inline(never)]
fn take_u32_addr(v: &u32) -> usize {
    (v as *const u32) as usize
}

/// P1-1: Pre-_retype held aggregateView at non-zero index matches post-_retype views under ptr::eq.
#[inline(never)]
fn pre_post_retype_view_eq() {
    let layout = Layout::from_size_align(24, 4).unwrap();
    unsafe {
        let zraw = alloc_zeroed(layout);
        let zaddr = zraw as usize;
        let p_pre = zaddr as *const B;
        let p1_pre = p_pre.add(1);
        print_u32((*p1_pre).a);
        print_u32((*p1_pre).b);

        let zp32 = zraw as *mut u32;
        zp32.add(2).write(0x1122_3344);
        zp32.add(3).write(0x5566_7788);

        let p_post = zaddr as *const B;
        let p1_post_add = p_post.add(1);
        let p1_post_direct = (zaddr + 8) as *const B;
        print_u32((*p1_pre).a);
        print_u32((*p1_pre).b);
        print_bool(ptr::eq(p1_pre, p1_post_add));
        print_bool(ptr::eq(p1_pre, p1_post_direct));
        print_bool(ptr::eq(&*p1_pre as *const B, &*p1_post_direct as *const B));
        print_bool(p1_pre == p1_post_direct);
        print_i32(p1_pre.offset_from(p1_post_direct) as i32);
        print_i32(p1_pre.offset_from(p_pre) as i32);
        print_i32(p1_pre.byte_offset_from(p_pre) as i32);
        dealloc(zraw, layout);
    }
}

/// P1-2 & P1-3: fieldPlace unwraps boxed pinned elements and range.others keyed views.
#[inline(never)]
fn field_place_boxed_and_keyed_views() {
    // P1-2: take_s_addr(&arr[1]) boxes arr[1] before ptr::eq against aggregateView field
    let arr = [S { x: 1, y: 2 }, S { x: 3, y: 4 }];
    let a1 = take_s_addr(&arr[1]);
    let base = arr.as_ptr() as usize;
    print_bool(a1 == base + 8);
    unsafe {
        let b1_ref = &*((base as *const B).add(1));
        print_bool(ptr::eq(&raw const arr[1].x, &raw const b1_ref.a));
        print_bool(ptr::eq(&raw const arr[1].y, &raw const b1_ref.b));
        print_bool(!ptr::eq(&raw const arr[1].x, &raw const b1_ref.b));
        print_i32((&raw const b1_ref.b).offset_from(&raw const arr[1].x) as i32);
        print_bool((&raw const arr[1].x) < (&raw const b1_ref.b));
    }

    // P1-3: expose &raw const o.inner (recorded in range.others) then recover as B view
    let o = Outer { head: 10, inner: S { x: 20, y: 30 } };
    let ia = (&raw const o.inner) as usize;
    unsafe {
        let b_ref = &*(ia as *const B);
        print_bool(ptr::eq(&raw const o.inner.x, &raw const b_ref.a));
        print_bool(ptr::eq(&raw const o.inner.y, &raw const b_ref.b));
        print_bool(!ptr::eq(&raw const o.inner.x, &raw const b_ref.b));
        print_i32((&raw const b_ref.b).offset_from(&raw const o.inner.x) as i32);
        print_i32((&raw const b_ref.b).byte_offset_from(&raw const o.inner.x) as i32);
    }

    // P1-3 variant: ref-derived take_s_addr(&o2.inner) without prior &raw const o2
    let o2 = Outer { head: 11, inner: S { x: 21, y: 31 } };
    let ia2 = take_s_addr(&o2.inner);
    unsafe {
        let b2_ref = &*(ia2 as *const B);
        print_bool(ptr::eq(&raw const o2.inner.x, &raw const b2_ref.a));
        print_bool(ptr::eq(&raw const o2.inner.y, &raw const b2_ref.b));
        print_i32((&raw const b2_ref.b).offset_from(&raw const o2.inner.x) as i32);
    }
}

/// P1-6: Nested struct (Outer3) & sub-array ([OuterB; 2]) inside aggregateViews keep exact relative fo.
#[inline(never)]
fn nested_view_relative_offsets() {
    let words: [u32; 5] = [10, 20, 30, 40, 50];
    let wbase = words.as_ptr() as usize;
    unsafe {
        let o3 = &*(wbase as *const Outer3);
        let p_mid_inner_y = &raw const o3.mid.inner.y;
        let p_w2 = words.as_ptr().add(2);
        print_u32(*p_mid_inner_y);
        print_bool((p_mid_inner_y as usize) == wbase + offset_of!(Outer3, mid.inner.y));
        print_bool(take_s_addr(&o3.mid.inner) == wbase + offset_of!(Outer3, mid.inner));
        print_bool(take_u32_addr(&o3.mid.inner.y) == wbase + offset_of!(Outer3, mid.inner.y));
        print_bool(ptr::eq(p_mid_inner_y, p_w2));
        print_i32(p_mid_inner_y.offset_from(words.as_ptr()) as i32);
        print_i32(p_mid_inner_y.byte_offset_from(words.as_ptr()) as i32);
        print_bool(words.as_ptr().add(1) < p_mid_inner_y);
        print_bool(p_mid_inner_y < words.as_ptr().add(3));
    }

    let outers = [
        Outer { head: 10, inner: S { x: 20, y: 30 } },
        Outer { head: 40, inner: S { x: 50, y: 60 } },
    ];
    let obase = outers.as_ptr() as usize;
    unsafe {
        let sub_ob = &*(obase as *const [OuterB; 2]);
        let p_sub1_b = &raw const sub_ob[1].inn.b;
        let expected_off = core::mem::size_of::<Outer>() + offset_of!(Outer, inner.y);
        print_u32(*p_sub1_b);
        print_bool((p_sub1_b as usize) == obase + expected_off);
        print_bool(ptr::eq(p_sub1_b, &raw const outers[1].inner.y));
        print_i32(p_sub1_b.offset_from(&raw const sub_ob[0].inn.a) as i32);
        print_i32(p_sub1_b.byte_offset_from(&raw const sub_ob[0].inn.a) as i32);
        print_bool((&raw const sub_ob[0].inn.b) < p_sub1_b);
    }
}

/// P1-4, P1-5, P3-1 in hybrid ByteSet function.
#[inline(never)]
fn hybrid_subbuf_others_and_realloc() {
    let seed = bytes();
    print_i32(seed.0 + seed.1);

    // P1-4: embedded array promoted before outer struct must stay coherent in ONE linear allocation
    let mut wa = Wrap2 {
        pad: 0x1122_3344_5566_7788,
        a: [10, 20, 30, 40],
        tail: 77,
    };
    let a_addr = wa.a.as_mut_ptr() as usize;
    let pa = a_addr as *mut Pair;
    unsafe {
        (*pa).0 = 11;
    }
    print_i32(wa.a[0]);
    let wa_addr = (&raw mut wa) as usize;
    print_bool(a_addr == wa_addr + offset_of!(Wrap2, a));
    let pa_via_outer = (wa_addr + offset_of!(Wrap2, a)) as *mut Pair;
    unsafe {
        let head = *(wa_addr as *const Pair);
        print_u32(head.0 as u32);
        print_u32(head.1 as u32);
        (*pa_via_outer).1 = 222;
        print_i32((*pa).1);
        print_i32(wa.a[1]);
        (*pa).0 = 111;
        print_i32((*pa_via_outer).0);
        print_i32(wa.a[0]);
    }
    print_u32(wa.tail);

    // P1-5a: >64-leaf struct scalar field via lin_from_addr (range.others)
    let mut big = Big66Scalar {
        arr: [B { a: 1, b: 2 }; 33],
        val: 0x0000_0002_0000_0001,
    };
    let big_addr = (&raw mut big.val) as usize;
    let pbig = big_addr as *mut Pair;
    unsafe {
        print_i32((*pbig).0);
        print_i32((*pbig).1);
        (*pbig).0 = 333;
        (*pbig).1 = 444;
    }
    print_u32((big.val & 0xffff_ffff) as u32);
    print_u32((big.val >> 32) as u32);
    print_u32(big.arr[0].a);

    // P1-5b: opaque enum payload field via lin_from_addr (including -Copt-level=3 opaque leaf)
    let mut en = PayEnum::One(0x0000_0004_0000_0003, 99);
    if let PayEnum::One(ref mut x, _) = en {
        let ea = (x as *mut u64) as usize;
        let pe = ea as *mut Pair;
        unsafe {
            print_i32((*pe).0);
            print_i32((*pe).1);
            (*pe).0 = 555;
            (*pe).1 = 666;
        }
    }
    match en {
        PayEnum::One(v, tag_extra) => {
            print_u32((v & 0xffff_ffff) as u32);
            print_u32((v >> 32) as u32);
            print_u32(tag_extra);
        }
        PayEnum::Two(n) => print_u32(n),
    }

    // P3-1: realloc on typed u32 heap block via *mut u8 preserves element kind and bytes
    let old_layout = Layout::from_size_align(16, 4).unwrap();
    let new_layout = Layout::from_size_align(512, 4).unwrap();
    unsafe {
        let raw = alloc(old_layout);
        let p32 = raw as *mut u32;
        p32.write(0x1122_3344);
        p32.add(1).write(0x5566_7788);
        let grown = realloc(p32 as *mut u8, old_layout, new_layout.size());
        print_u32(*grown as u32);
        print_u32(*grown.add(4) as u32);
        let g32 = grown as *const u32;
        print_u32(*g32);
        print_u32(*g32.add(1));
        dealloc(grown, new_layout);
    }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(&[
        ("pre_post_retype_view_eq", pre_post_retype_view_eq),
        ("field_place_boxed_and_keyed_views", field_place_boxed_and_keyed_views),
        ("nested_view_relative_offsets", nested_view_relative_offsets),
        ("hybrid_subbuf_others_and_realloc", hybrid_subbuf_others_and_realloc),
    ]);
}
