// Wave 11O Pass 13 end-to-end regressions (compiled and diffed against native rustc):
//   P1-1: enum variant switch (overwrite, direct assign, One->Two->One, Option<S>) invalidating stale range.others
//   P1-2: Vec<[u32; 2]> linear spare-slot write + set_len materializing real JS array
//   P1-3: direct to_linear on embedded arrays (Big66WithArr, Option<[i32; 4]>) + mem::swap
//   P1-4: ByteSet pointer offset_from, ptr::eq, ==, !=, <, <=, >, >= canonicalization
//   P1-5: linear_views Proxy views (bool) offset_from, ptr::eq, relational ops
//   P1-6: alloc_zeroed(4, 1) as *mut OneByteBool multi-element arithmetic & *raw u8 coherence
//   P1-7: toLinear on exposed embedded sub-arrays & struct fields sharing single linear block
//   P1-8: *const u8 ByteSlot expose in promoteOthers registering full promoted byte span
//   P1-9: whole-local Move(s) after &mut s -> *mut T or callee &mut T or expose without promotion
//   P1-10: Vec<WrapWithEnum> & Box<WrapWithEnum> realloc/growth past 256B with promoted range.others

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;

use alloc::alloc::{Layout, alloc_zeroed, dealloc, realloc};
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
#[derive(Clone, Copy)]
struct B {
    a: u32,
    b: u32,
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
struct Big66SubEnum {
    pad: [B; 33],
    mid: WrapWithEnum,
}

#[repr(C)]
struct Big66WithArr {
    pad: [B; 33],
    arr: [i32; 4],
}

#[repr(C)]
struct Wrap2 {
    pad: u64,
    a: [i32; 4],
    tail: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OneByteBool {
    v: bool,
}

#[inline(never)]
fn promote_ref_only(s: &mut NonCopyS) {
    let p = ((s as *mut NonCopyS) as usize) as *mut Pair;
    unsafe {
        (*p).0 = 330;
    }
}

/// P1-1: enum variant switch via overwrite, direct assign, round-trip, and Option<S>.
#[inline(never)]
fn enum_switch_stale_others() {
    let mut w = WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(1, 9) };
    let _wa = (&raw mut w) as usize;
    if let PayEnum::One(ref mut x, _) = w.e {
        let p = ((x as *mut u64) as usize) as *mut Pair;
        unsafe { (*p).0 = 101; }
    }
    // Overwrite in place via &mut
    *(&mut w.e) = PayEnum::Two(42, 43);
    if let PayEnum::Two(ref mut a, _) = w.e {
        let p = ((a as *mut u32) as usize) as *mut Pair;
        unsafe {
            print_i32((*p).0);
            (*p).0 = 200;
        }
    }
    if let PayEnum::Two(a, b) = w.e {
        print_u32(a);
        print_u32(b);
    }
    // Direct assignment replacing JS property
    w.e = PayEnum::Two(55, 56);
    if let PayEnum::Two(ref mut a, _) = w.e {
        let p = ((a as *mut u32) as usize) as *mut Pair;
        unsafe {
            print_i32((*p).0);
            (*p).0 = 333;
        }
    }
    if let PayEnum::Two(a, b) = w.e {
        print_u32(a);
        print_u32(b);
    }
    // One -> Two -> One(777, 8)
    w.e = PayEnum::One(777, 8);
    if let PayEnum::One(ref mut x, _) = w.e {
        let p = ((x as *mut u64) as usize) as *mut Pair;
        unsafe {
            print_i32((*p).0);
            (*p).0 = 778;
        }
    }
    if let PayEnum::One(v, extra) = w.e {
        print_u32((v & 0xffff_ffff) as u32);
        print_u32(extra);
    }
    // Option<S>: Some -> swap None -> Some(new)
    let mut o1 = Some(S { x: 11, y: 12 });
    let _oa = (&raw mut o1) as usize;
    if let Some(ref mut s) = o1 {
        let p = ((s as *mut S) as usize) as *mut Pair;
        unsafe { (*p).0 = 111; }
    }
    let mut none: Option<S> = None;
    mem::swap(&mut o1, &mut none);
    o1 = Some(S { x: 77, y: 78 });
    if let Some(ref mut s) = o1 {
        let p = ((s as *mut S) as usize) as *mut Pair;
        unsafe {
            print_i32((*p).0);
            print_i32((*p).1);
            (*p).0 = 88;
            (*p).1 = 89;
        }
    }
    if let Some(s) = o1 {
        print_u32(s.x);
        print_u32(s.y);
    }
}

/// P1-2 & P1-3: Vec<[u32; 2]> linear spare slot & direct toLinear embedded array swaps.
#[inline(never)]
fn vec_arr_spare_and_direct_to_linear_swap() {
    // P1-2: Vec<[u32; 2]> spare capacity written via linear pointer + set_len
    let mut va: Vec<[u32; 2]> = Vec::with_capacity(4);
    va.push([1, 2]);
    let vap = (va.as_mut_ptr() as usize) as *mut Pair;
    unsafe {
        vap.add(1).write(Pair(77, 88));
        va.set_len(2);
    }
    print_u32(va[1][0]);
    print_u32(va[1][1]);
    unsafe { (*vap.add(1)).0 = 777; }
    va[1][1] = 888;
    print_u32(va[1][0]);
    print_u32(va[1][1]);
    unsafe {
        print_i32((*vap.add(1)).0);
        print_i32((*vap.add(1)).1);
    }

    // P1-3a: Big66WithArr direct cast (not via as usize) + mem::swap
    let mut b1 = Big66WithArr { pad: [B { a: 0, b: 0 }; 33], arr: [10, 20, 30, 40] };
    let mut b2 = Big66WithArr { pad: [B { a: 1, b: 1 }; 33], arr: [90, 91, 92, 93] };
    let pa1 = b1.arr.as_mut_ptr() as *mut Pair;
    mem::swap(&mut b1, &mut b2);
    print_i32(b1.arr[0]);
    print_i32(b2.arr[0]);
    unsafe { (*pa1).0 = 555; }
    print_i32(b1.arr[0]);
    print_i32(b2.arr[0]);

    // P1-3b: Option<[i32; 4]> direct cast + mem::swap
    let mut o1 = Some([10i32, 20, 30, 40]);
    let mut o2 = Some([90i32, 91, 92, 93]);
    let po1 = match o1 {
        Some(ref mut a) => a.as_mut_ptr() as *mut Pair,
        None => core::ptr::null_mut(),
    };
    mem::swap(&mut o1, &mut o2);
    unsafe { (*po1).0 = 666; }
    if let Some(a) = o1 { print_i32(a[0]); }
    if let Some(a) = o2 { print_i32(a[0]); }
}

/// P1-4, P1-5 & P1-8: ByteSet pointer ops, bool linear views, and *const u8 ByteSlot expose span.
#[inline(never)]
fn byteset_ptr_ops_and_byteslot_span() {
    // P1-4a & P1-5: Big66SubEnum Pair & bool offset_from, ptr::eq, ==, !=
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
            print_bool(pe.offset_from(pm) == (off / 8) as isize);
            print_bool(core::ptr::eq(pe, pm.add(off / 8)));
            print_bool(pe == pm.add(off / 8));
            print_bool(!(pe != pm.add(off / 8)));
            // P1-5: bool linear Proxy view ops
            let pe_b = pe as *const bool;
            let pm_b = pm as *const bool;
            print_bool(pe_b.offset_from(pm_b) == off as isize);
            print_bool(core::ptr::eq(pe_b, pm_b.add(off)));
            print_bool(pe_b > pm_b);
        }
    }

    // P1-4b: WrapWithEnum with e._0 promoted BEFORE w (pe2 < pm2 in linear heap)
    let mut we = WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(10, 20) };
    let we_addr = (&raw mut we) as usize;
    let pe2 = if let PayEnum::One(ref mut x, _) = we.e {
        ((x as *mut u64) as usize) as *mut Pair
    } else {
        core::ptr::null_mut()
    };
    let pm2 = we_addr as *mut Pair;
    print_bool(pe2 > pm2);
    print_bool(pe2 >= pm2);
    print_bool(!(pe2 < pm2));
    print_bool(!(pe2 <= pm2));
    print_bool((pe2 as *const u8) > (pm2 as *const u8));

    // P1-8: *const u8 ByteSlot expose of bse.mid registers full 40B span
    let mut bse2 = Big66SubEnum {
        pad: [B { a: 0, b: 0 }; 33],
        mid: WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(99, 100) },
    };
    let mid_u8 = (&raw mut bse2.mid) as *const u8;
    let mid_addr2 = mid_u8 as usize;
    let pm8 = mid_addr2 as *mut Pair;
    if let PayEnum::One(ref mut x, _) = bse2.mid.e {
        let x_u8 = (x as *const u64) as *const u8;
        let off = (x_u8 as usize) - mid_addr2;
        let px8 = (x_u8 as usize) as *mut Pair;
        unsafe {
            print_bool(core::ptr::eq(x_u8, (pm8 as *const u8).add(off)));
            print_bool(core::ptr::eq(px8 as *const u8, (pm8 as *const u8).add(off)));
        }
    }
}

/// P1-6, P1-7, P1-9 & P1-10: OneByteBool, coherent toLinear, ref-promoted Move, and Vec/Box growth.
#[inline(never)]
fn wrap_tolinear_move_and_growth() {
    // P1-6: alloc_zeroed(4, 1) as *mut OneByteBool multi-element + *raw u8
    unsafe {
        let l4 = Layout::from_size_align(4, 1).unwrap();
        let raw = alloc_zeroed(l4);
        let pb = raw as *mut OneByteBool;
        print_bool((*pb).v);
        print_bool((*pb.add(1)).v);
        print_bool((*pb.add(2)).v);
        (*pb).v = true;
        (*pb.add(1)).v = true;
        print_bool((*pb).v);
        print_bool((*pb.add(1)).v);
        print_bool((*pb.add(2)).v);
        print_u32(*raw as u32);
        print_u32(*raw.add(1) as u32);
        print_u32(*raw.add(2) as u32);
        dealloc(raw, l4);
    }

    // P1-7a: exposed Wrap2 -> direct w.a.as_mut_ptr() as *mut Pair -> w_addr as *mut Pair
    let mut w = Wrap2 { pad: 7, a: [10, 20, 30, 40], tail: 99 };
    let w_addr = (&raw mut w) as usize;
    let p_direct = w.a.as_mut_ptr() as *mut Pair;
    let p_from_addr = w_addr as *mut Pair;
    let a_off = offset_of!(Wrap2, a);
    print_bool((p_direct as usize) == w_addr + a_off);
    unsafe {
        (*p_direct).0 = 777;
        print_i32(w.a[0]);
        print_i32((*p_from_addr.add(a_off / 8)).0);
    }

    // P1-7b: exposed struct -> direct (&raw mut s.x) as *mut Pair -> s_addr as *mut Pair
    let mut s = S { x: 11, y: 22 };
    let s_addr = (&raw mut s) as usize;
    let px_direct = (&raw mut s.x) as *mut Pair;
    print_bool((px_direct as usize) == s_addr);
    let ps = s_addr as *mut Pair;
    unsafe {
        (*px_direct).0 = 888;
        print_u32(s.x);
        print_i32((*ps).0);
    }

    // P1-9: whole-local Move(s) after &mut s -> *mut T, callee &mut T, and expose-only
    let mut s1 = NonCopyS { x: 11, y: 22 };
    let r1 = &mut s1;
    let p1 = ((r1 as *mut NonCopyS) as usize) as *mut Pair;
    let o1 = NonCopyOuter { head: 5, inner: s1 };
    print_bool((&o1.inner as *const NonCopyS) as usize == (&raw const o1) as usize + offset_of!(NonCopyOuter, inner));
    unsafe { (*p1).0 = 999; }
    print_u32(o1.inner.x);

    let mut s2 = NonCopyS { x: 33, y: 44 };
    promote_ref_only(&mut s2);
    let o2 = NonCopyOuter { head: 6, inner: s2 };
    print_bool((&o2.inner as *const NonCopyS) as usize == (&raw const o2) as usize + offset_of!(NonCopyOuter, inner));
    print_u32(o2.inner.x);

    let s3 = NonCopyS { x: 55, y: 66 };
    let _a3 = (&s3 as *const NonCopyS) as usize;
    let o3 = NonCopyOuter { head: 7, inner: s3 };
    print_bool((&o3.inner as *const NonCopyS) as usize == (&raw const o3) as usize + offset_of!(NonCopyOuter, inner));

    // P1-10: Vec<WrapWithEnum> & Box<WrapWithEnum> growth past 256B with promoted range.others
    let mut vw: Vec<WrapWithEnum> = Vec::with_capacity(2);
    vw.push(WrapWithEnum { a: [1, 2, 3, 4], e: PayEnum::One(42, 7) });
    let _vwa = vw.as_mut_ptr() as usize;
    if let PayEnum::One(ref mut x, _) = vw[0].e {
        let px = ((x as *mut u64) as usize) as *mut Pair;
        unsafe { (*px).0 = 4242; }
    }
    for i in 1..8 {
        vw.push(WrapWithEnum { a: [i, i + 1, i + 2, i + 3], e: PayEnum::Two(i as u32, 0) });
    }
    if let PayEnum::One(v, extra) = vw[0].e {
        print_u32((v & 0xffff_ffff) as u32);
        print_u32(extra);
    }

    let mut bw = Box::new(WrapWithEnum { a: [5, 6, 7, 8], e: PayEnum::One(99, 3) });
    let bwa = (&raw mut *bw) as usize;
    let _ = bwa;
    if let PayEnum::One(ref mut x, _) = bw.e {
        let px = ((x as *mut u64) as usize) as *mut Pair;
        unsafe { (*px).0 = 9999; }
    }
    let raw_bw = Box::into_raw(bw) as *mut u8;
    let l_bw = Layout::new::<WrapWithEnum>();
    let l_big = Layout::from_size_align(320, l_bw.align()).unwrap();
    unsafe {
        let grown = realloc(raw_bw, l_bw, 320) as *mut WrapWithEnum;
        if let PayEnum::One(v, extra) = (*grown).e {
            print_u32((v & 0xffff_ffff) as u32);
            print_u32(extra);
        }
        dealloc(grown as *mut u8, l_big);
    }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let _ = bytes();
    enum_switch_stale_others();
    vec_arr_spare_and_direct_to_linear_swap();
    byteset_ptr_ops_and_byteslot_span();
    wrap_tolinear_move_and_growth();
}
