//! Edge cases of exposed object-model addresses: fresh heap blocks exposed before retype,
//! single-field nested structs, single-element arrays, non-zero sub-arrays, straddling structs,
//! layout-compatible aggregate recasts, interior field pointers, non-zero array windows, recast
//! views, and stack array address identity.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use alloc::alloc::{Layout, alloc, alloc_zeroed, dealloc};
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
struct Single {
    v: u32,
}

#[repr(C)]
struct NestSingle {
    inner: Single,
    z: u32,
}

#[repr(C)]
struct ArrS1 {
    a: [S; 1],
    b: u32,
}

#[repr(C)]
struct Rows3 {
    a: [u32; 3],
    b: u32,
}

#[repr(C)]
struct Nest {
    inner: S,
    z: u32,
}

#[repr(C)]
struct TwoNested {
    first: S,
    second: S,
}

#[inline(never)]
fn read_u32(addr: usize) -> u32 {
    unsafe { *(addr as *const u32) }
}

#[inline(never)]
fn write_u32(addr: usize, value: u32) {
    unsafe { (addr as *mut u32).write(value) }
}

#[inline(never)]
fn read_s(addr: usize) -> S {
    unsafe { *(addr as *const S) }
}

#[inline(never)]
fn expose_u32(p: *const u32) -> usize {
    p as usize
}

#[inline(never)]
fn fresh_heap() {
    let layout = Layout::from_size_align(16, 4).unwrap();
    unsafe {
        let raw = alloc(layout);
        let addr = raw as usize;
        let p32 = raw as *mut u32;
        p32.write(0x1122_3344);
        p32.add(1).write(0x5566_7788);
        print_u32(read_u32(addr));
        print_u32(read_u32(addr + 4));
        dealloc(raw, layout);

        let zraw = alloc_zeroed(layout);
        let zaddr = zraw as usize;
        let zp32 = zraw as *mut u32;
        print_u32(read_u32(zaddr));
        print_u32(read_u32(zaddr + 4));
        zp32.add(1).write(77);
        print_u32(read_u32(zaddr + 4));
        dealloc(zraw, layout);
    }
}

#[inline(never)]
fn single_and_arr1() {
    let mut ns = NestSingle {
        inner: Single { v: 7 },
        z: 8,
    };
    let nsp = (&raw mut ns) as usize;
    let s1 = unsafe { *(nsp as *const Single) };
    print_u32(s1.v);
    unsafe { (nsp as *mut Single).write(Single { v: 123 }) };
    print_u32(ns.inner.v);
    print_u32(ns.z);

    let a1 = ArrS1 {
        a: [S { x: 1, y: 2 }],
        b: 3,
    };
    let ap = (&raw const a1) as usize;
    let sub = unsafe { &*(ap as *const [S; 1]) };
    print_u32(sub[0].x);
    print_u32(sub[0].y);
    let elem = unsafe { *(ap as *const S) };
    print_u32(elem.x);
    print_u32(elem.y);
}

#[inline(never)]
fn subarray_and_straddle() {
    let mut arr = [
        S { x: 1, y: 2 },
        S { x: 3, y: 4 },
        S { x: 5, y: 6 },
    ];
    let ap = arr.as_mut_ptr() as usize;
    let sub = unsafe { *((ap + 8) as *const [S; 2]) };
    print_u32(sub[0].x);
    print_u32(sub[0].y);
    print_u32(sub[1].x);
    print_u32(sub[1].y);
    unsafe {
        ((ap + 8) as *mut [S; 2]).write([S { x: 30, y: 40 }, S { x: 50, y: 60 }]);
    }
    print_u32(arr[1].x);
    print_u32(arr[2].y);

    let mut r = Rows3 {
        a: [10, 20, 30],
        b: 40,
    };
    let rp = (&raw mut r) as usize;
    let rs = unsafe { *((rp + 4) as *const [u32; 2]) };
    print_u32(rs[0]);
    print_u32(rs[1]);
    unsafe { ((rp + 4) as *mut [u32; 2]).write([200, 300]) };
    print_u32(r.a[0]);
    print_u32(r.a[1]);
    print_u32(r.a[2]);

    let mut n = Nest {
        inner: S { x: 10, y: 20 },
        z: 30,
    };
    let np = (&raw mut n) as usize;
    let strad = unsafe { *((np + 4) as *const S) };
    print_u32(strad.x);
    print_u32(strad.y);
    unsafe { ((np + 4) as *mut S).write(S { x: 201, y: 301 }) };
    print_u32(n.inner.x);
    print_u32(n.inner.y);
    print_u32(n.z);
}

#[inline(never)]
fn aggregate_recast() {
    let mut s = S { x: 111, y: 222 };
    let sx = (&raw mut s) as usize;
    let b = unsafe { *(sx as *const B) };
    print_u32(b.a);
    print_u32(b.b);
    let tup = unsafe { *(sx as *const (u32, u32)) };
    print_u32(tup.0);
    print_u32(tup.1);
    let arr = unsafe { *(sx as *const [u32; 2]) };
    print_u32(arr[0]);
    print_u32(arr[1]);

    unsafe { (sx as *mut B).write(B { a: 333, b: 444 }) };
    print_u32(s.x);
    print_u32(s.y);
    unsafe { (sx as *mut (u32, u32)).write((555, 666)) };
    print_u32(s.x);
    print_u32(s.y);
    unsafe { (sx as *mut [u32; 2]).write([777, 888]) };
    print_u32(s.x);
    print_u32(s.y);
}

#[inline(never)]
fn interior_fields() {
    let s = S { x: 11, y: 22 };
    let px = expose_u32(&raw const s.x);
    let py = expose_u32(&raw const s.y);
    let ps = (&raw const s) as usize;
    print_bool(px == ps);
    print_bool(py == ps + 4);
    print_bool(px != py);
    print_u32(read_u32(px));
    print_u32(read_u32(py));

    let mut tn = TwoNested {
        first: S { x: 1, y: 2 },
        second: S { x: 3, y: 4 },
    };
    let p2 = (&raw mut tn.second) as usize;
    print_u32(read_u32(p2));
    print_u32(read_u32(p2 + 4));
    print_u32(read_s(p2).x);
    write_u32(p2 + 4, 99);
    print_u32(tn.second.y);
    print_u32(tn.first.x);

    let rc = Rc::new(S { x: 51, y: 62 });
    let raw = Rc::into_raw(rc);
    let rca = raw as usize;
    print_u32(read_u32(rca));
    print_u32(read_u32(rca + 4));
    let recovered = unsafe { Rc::from_raw(rca as *const S) };
    print_u32(recovered.x);
    print_u32(recovered.y);
}

#[inline(never)]
fn array_window() {
    let flat = [
        S { x: 1, y: 2 },
        S { x: 3, y: 4 },
        S { x: 5, y: 6 },
        S { x: 7, y: 8 },
    ];
    let pw1 = unsafe { (flat.as_ptr() as *const [S; 2]).add(1) };
    let a1 = pw1 as usize;
    let expected = unsafe { flat.as_ptr().add(2) } as usize;
    print_bool(a1 == expected);
    print_u32(read_u32(a1));
    print_u32(read_s(a1).x);
    print_u32(read_s(a1).y);

    let uflat = [10u32, 20, 30, 40];
    let upw1 = unsafe { (uflat.as_ptr() as *const [u32; 2]).add(1) };
    let ua1 = upw1 as usize;
    let uexp = unsafe { uflat.as_ptr().add(2) } as usize;
    print_bool(ua1 == uexp);
    print_u32(read_u32(ua1));
    print_u32(read_u32(ua1 + 4));
}

#[inline(never)]
fn recast_kind_and_stack_array() {
    let f: f32 = 1.5;
    let addr = ((&raw const f) as *const u32) as usize;
    let got_f = unsafe { *(addr as *const f32) };
    let got_u = unsafe { *(addr as *const u32) };
    print_f64(got_f as f64);
    print_u32(got_u);

    let arr1 = [10u32, 20, 30];
    let a_raw1 = (&raw const arr1) as usize;
    let a_ptr1 = arr1.as_ptr() as usize;
    print_bool(a_raw1 == a_ptr1);
    print_u32(read_u32(a_raw1 + 4));

    let arr2 = [40u32, 50, 60];
    let a_ptr2 = arr2.as_ptr() as usize;
    let a_raw2 = (&raw const arr2) as usize;
    print_bool(a_raw2 == a_ptr2);
    print_u32(read_u32(a_raw2 + 8));
}

#[inline(never)]
fn hybrid_addresses() {
    let _p = bytes();
    let mut s = S { x: 101, y: 202 };
    let px = (&raw const s.x) as usize;
    let py = (&raw const s.y) as usize;
    let ps = (&raw mut s) as usize;
    print_bool(px == ps);
    print_bool(py == ps + 4);
    let b = unsafe { *(ps as *const B) };
    print_u32(b.a);
    print_u32(b.b);
    unsafe { (ps as *mut B).write(B { a: 303, b: 404 }) };
    print_u32(s.x);
    print_u32(s.y);
    let arr_ref = unsafe { &*(ps as *const [u32; 2]) };
    print_bool(arr_ref.as_ptr() as usize == ps);
    print_u32(arr_ref[0]);
    print_u32(arr_ref[1]);
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(&[
        ("fresh_heap", fresh_heap),
        ("single_and_arr1", single_and_arr1),
        ("subarray_and_straddle", subarray_and_straddle),
        ("aggregate_recast", aggregate_recast),
        ("interior_fields", interior_fields),
        ("array_window", array_window),
        ("recast_kind_and_stack_array", recast_kind_and_stack_array),
        ("hybrid_addresses", hybrid_addresses),
    ]);
}
