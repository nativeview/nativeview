//! Wave 11O Pass 8 regressions: unified `is_rc_inner` for `Arc<Zst>`/`Rc<Zst>` and user
//! `FakeRcCell`, ref-derived interior struct expose, tuple `container_of` after `ptr_cmp`,
//! multi-level nested struct/tuple `container_of`, `offset_from`/`byte_offset_from` on struct
//! and reordered tuple fields, `ptr::eq` on interior fields of `aggregateView`/sub-arrays,
//! hybrid `lin_from_addr` on embedded array fields (`subBufs`), `HasPtr2 as *const u8` + `realloc`,
//! and `aggregateView` cache invalidation across retype + O(1) inline-leaf caching.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use alloc::alloc::{Layout, alloc, alloc_zeroed, dealloc, realloc};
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
struct Outer3 {
    pad: u32,
    mid: Nest,
    tail: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Pad {
    a: u8,
    b: u32,
    c: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PairS {
    a: S,
    b: S,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WrapTup {
    head: u32,
    t: (u8, u32),
}

#[repr(C)]
struct WrapArr {
    a: [i32; 4],
}

#[repr(C)]
struct WrapArr2 {
    pad: u64,
    a: [i32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HasPtr2 {
    x: u32,
    p: *const u32,
}

#[repr(C)]
struct FakeRcCell {
    strong: Cell<usize>,
    weak: Cell<usize>,
    value: (),
}

#[repr(align(16))]
#[derive(Clone, Copy)]
struct A16;

#[inline(never)]
fn take_s_addr(s: &S) -> usize {
    (s as *const S) as usize
}

#[inline(never)]
fn read_u8(addr: usize) -> u8 {
    unsafe { *(addr as *const u8) }
}

#[inline(never)]
fn read_u32(addr: usize) -> u32 {
    unsafe { *(addr as *const u32) }
}

#[inline(never)]
fn read_s(addr: usize) -> S {
    unsafe { *(addr as *const S) }
}

#[inline(never)]
fn arc_rc_zst_and_fake_cell_mir() {
    let a = Arc::new(());
    let ra = Arc::into_raw(a);
    let back_a = unsafe { Arc::from_raw(ra) };
    print_usize(Arc::strong_count(&back_a));

    let a16 = Arc::new(A16);
    let ra16 = Arc::into_raw(a16);
    let back_a16 = unsafe { Arc::from_raw(ra16) };
    print_usize(Arc::strong_count(&back_a16));

    let r = Rc::new(());
    let rr = Rc::into_raw(r);
    let back_r = unsafe { Rc::from_raw(rr) };
    print_usize(Rc::strong_count(&back_r));

    let fc = FakeRcCell {
        strong: Cell::new(1),
        weak: Cell::new(1),
        value: (),
    };
    let p_raw = &raw const fc.value;
    let p_ref = (&fc.value) as *const ();
    print_bool(ptr::eq(p_raw, p_ref));
    print_bool(p_raw as usize == p_ref as usize);
    print_bool(ptr::eq(p_raw, (p_raw as usize) as *const ()));
    print_usize(fc.strong.get() + fc.weak.get());
}

#[inline(never)]
fn ref_derived_interior_expose() {
    // Ordering 1: expose inner (&o.inner) BEFORE outer (&raw mut o)
    let mut o1 = Outer { head: 10, inner: S { x: 20, y: 30 } };
    let ia1 = take_s_addr(&o1.inner);
    print_u32(read_u32(ia1));
    print_u32(read_u32(ia1 + 4));
    let s1 = read_s(ia1);
    print_u32(s1.x);
    print_u32(s1.y);
    let oa1 = (&raw mut o1) as usize;
    print_bool(ia1 == oa1 + 4);
    print_u32(read_u32(oa1));
    unsafe { (ia1 as *mut S).write(S { x: 200, y: 300 }) };
    print_u32(o1.head);
    print_u32(o1.inner.x);
    print_u32(o1.inner.y);
    o1.inner.y = 333;
    print_u32(read_u32(ia1 + 4));

    // Ordering 2: expose outer BEFORE inner
    let mut o2 = Outer { head: 11, inner: S { x: 21, y: 31 } };
    let oa2 = (&raw mut o2) as usize;
    let ia2 = take_s_addr(&o2.inner);
    print_bool(ia2 == oa2 + 4);
    print_u32(read_u32(oa2));
    print_u32(read_u32(ia2));
    print_u32(read_u32(ia2 + 4));
    unsafe { ((ia2 + 4) as *mut u32).write(444) };
    print_u32(o2.inner.y);
}

#[inline(never)]
fn tuple_and_nested_container_of() {
    // P1-1: ptr_cmp before expose on heterogeneous tuple
    let mut tup: (u8, u32, u8) = (0x11, 0x2233_4455, 0x66);
    let q0 = &raw const tup.0;
    let q2 = &raw mut tup.2;
    print_bool((q0 < q2) == (mem::offset_of!((u8, u32, u8), 0) < mem::offset_of!((u8, u32, u8), 2)));
    let p2 = q2 as usize;
    let pt = p2 - mem::offset_of!((u8, u32, u8), 2);
    let back = unsafe { *(pt as *const (u8, u32, u8)) };
    print_u32(back.0 as u32);
    print_u32(back.1);
    print_u32(back.2 as u32);
    unsafe { ((pt + mem::offset_of!((u8, u32, u8), 1)) as *mut u32).write(0x7788_99AA) };
    print_u32(tup.1);

    // P1-2: 2-level nested struct container_of
    let mut n = Nest { inner: S { x: 7, y: 8 }, z: 9 };
    let ny = (&raw mut n.inner.y) as usize;
    let np = ny - mem::offset_of!(Nest, inner.y);
    let bn = unsafe { *(np as *const Nest) };
    print_u32(bn.inner.x);
    print_u32(bn.z);
    unsafe { ((np + mem::offset_of!(Nest, z)) as *mut u32).write(99) };
    print_u32(n.z);

    // P1-2: 3-level nested struct container_of
    let mut o3 = Outer3 { pad: 1, mid: Nest { inner: S { x: 2, y: 3 }, z: 4 }, tail: 5 };
    let o3y = (&raw mut o3.mid.inner.y) as usize;
    let o3p = o3y - mem::offset_of!(Outer3, mid.inner.y);
    let bo3 = unsafe { *(o3p as *const Outer3) };
    print_u32(bo3.pad);
    print_u32(bo3.mid.z);
    print_u32(bo3.tail);
    unsafe { ((o3p + mem::offset_of!(Outer3, tail)) as *mut u32).write(55) };
    print_u32(o3.tail);

    // P1-2: nested tuple ((u8, u32), u16) container_of
    let mut t3: ((u8, u32), u16) = ((0xAA, 0x1122_3344), 0xBBCC);
    let t3_01 = (&raw mut t3.0.1) as usize;
    let t3p = t3_01 - mem::offset_of!(((u8, u32), u16), 0.1);
    let bt3 = unsafe { *(t3p as *const ((u8, u32), u16)) };
    print_u32(bt3.0.0 as u32);
    print_u32(bt3.0.1);
    print_u32(bt3.1 as u32);
    unsafe { ((t3p + mem::offset_of!(((u8, u32), u16), 1)) as *mut u16).write(0x1234) };
    print_u32(t3.1 as u32);

    // P1-2: struct-in-tuple and tuple-in-struct container_of
    let mut st: (u32, S) = (9, S { x: 10, y: 11 });
    let sty = (&raw mut st.1.y) as usize;
    let stp = sty - mem::offset_of!((u32, S), 1.y);
    let bst = unsafe { *(stp as *const (u32, S)) };
    print_u32(bst.0);
    print_u32(bst.1.x);
    unsafe { ((stp + mem::offset_of!((u32, S), 0)) as *mut u32).write(90) };
    print_u32(st.0);

    let mut wt = WrapTup { head: 42, t: (0xCC, 0xDEAD_BEEF) };
    let wt1 = (&raw mut wt.t.1) as usize;
    let wtp = wt1 - mem::offset_of!(WrapTup, t.1);
    let bwt = unsafe { *(wtp as *const WrapTup) };
    print_u32(bwt.head);
    print_u32(bwt.t.0 as u32);
    unsafe { ((wtp + mem::offset_of!(WrapTup, head)) as *mut u32).write(420) };
    print_u32(wt.head);
}

#[inline(never)]
fn field_offset_from_and_view_eq() {
    // P1-3: offset_from & byte_offset_from on struct & reordered tuple fields (MIR)
    let s = S { x: 1, y: 2 };
    unsafe {
        print_i32((&raw const s.y).offset_from(&raw const s.x) as i32);
        print_i32((&raw const s.y).byte_offset_from(&raw const s.x) as i32);
        print_i32((&raw const s.x).offset_from(&raw const s.y) as i32);
    }
    let pad = Pad { a: 1, b: 2, c: 3 };
    unsafe {
        print_i32((&raw const pad.c).offset_from(&raw const pad.a) as i32);
        print_i32((&raw const pad.b).byte_offset_from(&raw const pad.a) as i32);
    }
    let tup: (u8, u32, u8) = (1, 2, 3);
    let exp_20 = (mem::offset_of!((u8, u32, u8), 2) as isize) - (mem::offset_of!((u8, u32, u8), 0) as isize);
    let exp_10 = (mem::offset_of!((u8, u32, u8), 1) as isize) - (mem::offset_of!((u8, u32, u8), 0) as isize);
    unsafe {
        print_bool((&raw const tup.2).offset_from(&raw const tup.0) == exp_20);
        print_bool((&raw const tup.2).byte_offset_from(&raw const tup.0) == exp_20);
        print_bool((&raw const tup.1).byte_offset_from(&raw const tup.0) == exp_10);
    }
    let ps = PairS { a: S { x: 1, y: 2 }, b: S { x: 3, y: 4 } };
    unsafe {
        print_i32((&raw const ps.b).offset_from(&raw const ps.a) as i32);
        print_i32((&raw const ps.b).byte_offset_from(&raw const ps.a) as i32);
    }

    // P1-4: ptr::eq & offset_from on interior fields of aggregateView and sub-array views
    let arr = [S { x: 1, y: 2 }, S { x: 3, y: 4 }, S { x: 5, y: 6 }];
    let base = arr.as_ptr() as usize;
    let b1_ref = unsafe { &*((base as *const B).add(1)) };
    let sub_ref = unsafe { &*((base + 8) as *const [S; 2]) };
    print_bool(ptr::eq(&raw const arr[1].x, &raw const b1_ref.a));
    print_bool(ptr::eq(&raw const arr[1].y, &raw const b1_ref.b));
    print_bool(ptr::eq(&raw const sub_ref[1].y, &raw const arr[2].y));
    print_bool(ptr::eq(&raw const arr[1].x, &raw const b1_ref.b));
    print_bool(ptr::eq(&raw const arr[0].y, &raw const b1_ref.b));
    print_i32(unsafe { (&raw const b1_ref.b).offset_from(&raw const arr[0].x) } as i32);
}

#[inline(never)]
fn byteslot_struct_with_ptr() {
    // P1-6: stack HasPtr2 as *const u8 -> expose -> read u8, u32, HasPtr2.p
    let target: u32 = 777;
    let h = HasPtr2 { x: 0x1122_3344, p: &raw const target };
    let a2 = ((&raw const h) as *const u8) as usize;
    print_u32(read_u8(a2) as u32);
    print_u32(read_u32(a2));
    let h_back = unsafe { *(a2 as *const HasPtr2) };
    print_u32(unsafe { *h_back.p });

    // P1-6: heap alloc -> write HasPtr2 -> realloc(p as *mut u8, 16, 512) -> expose -> read u8, u32, HasPtr2.p
    let layout = Layout::from_size_align(16, 4).unwrap();
    let big_layout = Layout::from_size_align(512, 4).unwrap();
    unsafe {
        let raw = alloc(layout);
        let p = raw as *mut HasPtr2;
        p.write(HasPtr2 { x: 0x5566_7788, p: &raw const target });
        let big = realloc(p as *mut u8, layout, 512);
        let big_a = big as usize;
        print_u32(read_u8(big_a) as u32);
        print_u32(read_u32(big_a));
        let hb = *(big_a as *const HasPtr2);
        print_u32(*hb.p);
        dealloc(big, big_layout);
    }
}

#[inline(never)]
fn hybrid_arc_subbufs_and_cache() {
    let _seed = bytes();
    // P0-1 + P2-2 in hybrid function
    let a = Arc::new(());
    let ra = Arc::into_raw(a);
    let back_a = unsafe { Arc::from_raw(ra) };
    print_usize(Arc::strong_count(&back_a));

    let a16 = Arc::new(A16);
    let ra16 = Arc::into_raw(a16);
    let back_a16 = unsafe { Arc::from_raw(ra16) };
    print_usize(Arc::strong_count(&back_a16));

    let r16 = Rc::new(A16);
    let rr16 = Rc::into_raw(r16);
    let back_r16 = unsafe { Rc::from_raw(rr16) };
    print_usize(Rc::strong_count(&back_r16));

    let fc = FakeRcCell {
        strong: Cell::new(2),
        weak: Cell::new(3),
        value: (),
    };
    let p_raw = &raw const fc.value;
    let p_ref = (&fc.value) as *const ();
    print_bool(ptr::eq(p_raw, p_ref));
    print_bool(p_raw as usize == p_ref as usize);
    print_usize(fc.strong.get() + fc.weak.get());

    // P1-3 in hybrid function
    let s = S { x: 10, y: 20 };
    unsafe {
        print_i32((&raw const s.y).offset_from(&raw const s.x) as i32);
        print_i32((&raw const s.y).byte_offset_from(&raw const s.x) as i32);
    }

    // P1-5: lin_from_addr on embedded array subBufs (offset 0 and non-zero offset)
    let mut wa = WrapArr { a: [10, 20, 30, 40] };
    let pa = (wa.a.as_mut_ptr() as usize) as *mut Pair;
    unsafe {
        print_i32((*pa).0);
        print_i32((*pa).1);
        print_i32((*pa.add(1)).0);
        print_i32((*pa.add(1)).1);
        (*pa.add(1)).1 = 999;
    }
    print_i32(wa.a[3]);

    let mut wa2 = WrapArr2 { pad: 0x1122_3344_5566_7788, a: [11, 22, 33, 44] };
    let pa2 = (wa2.a.as_mut_ptr() as usize) as *mut Pair;
    unsafe {
        print_i32((*pa2).0);
        print_i32((*pa2.add(1)).1);
        (*pa2.add(1)).1 = 888;
    }
    print_i32(wa2.a[3]);
    print_bool(wa2.pad == 0x1122_3344_5566_7788);

    // P2-1: alloc_zeroed read-as-S -> retype *mut u32 -> write -> read-as-S in hybrid mode
    let layout = Layout::from_size_align(16, 4).unwrap();
    unsafe {
        let zraw = alloc_zeroed(layout);
        let zaddr = zraw as usize;
        let z0 = *(zaddr as *const S);
        print_u32(z0.x);
        print_u32(z0.y);
        let zp32 = zraw as *mut u32;
        zp32.write(0x1122_3344);
        zp32.add(1).write(0x5566_7788);
        let z1 = *(zaddr as *const S);
        print_u32(z1.x);
        print_u32(z1.y);
        dealloc(zraw, layout);
    }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(&[
        ("arc_rc_zst_and_fake_cell_mir", arc_rc_zst_and_fake_cell_mir),
        ("ref_derived_interior_expose", ref_derived_interior_expose),
        ("tuple_and_nested_container_of", tuple_and_nested_container_of),
        ("field_offset_from_and_view_eq", field_offset_from_and_view_eq),
        ("byteslot_struct_with_ptr", byteslot_struct_with_ptr),
        ("hybrid_arc_subbufs_and_cache", hybrid_arc_subbufs_and_cache),
    ]);
}
