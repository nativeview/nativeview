//! A pointer, a slice or a range of a zero sized place is a dangling alignment: not null, aligned,
//! and `start == end`, under both `addr` and `as usize`.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

#[repr(align(16))]
struct A16;

#[repr(C)]
struct Holder {
    n: u32,
    z: (),
}

#[inline(never)]
fn check<T>(p: *const T, align: usize) {
    let start = p as usize;
    print_bool(start != 0);
    print_bool(start % align == 0);
    print_bool(p.addr() == start);
    print_bool(!p.is_null());
    let back = start as *const T;
    print_bool(back.addr() == start);
}

#[inline(never)]
fn units() {
    let z = [(); 4];
    let zr = z.as_ptr_range();
    print_bool(zr.start as usize == zr.end as usize);
    print_bool(zr.start.addr() == zr.end.addr());
    check(zr.start, 1);
    check(z.as_ptr(), 1);
    check(&raw const z, mem::align_of::<[(); 4]>());
    check(&raw const z[1], 1);
    check((&z[2]) as *const (), 1);
}

#[inline(never)]
fn aligned() {
    let a = [A16, A16, A16];
    let ar = a.as_ptr_range();
    print_bool(ar.start as usize == ar.end as usize);
    check(ar.start, 16);
    check(a.as_ptr(), 16);
    check(&raw const a, 16);
}

#[inline(never)]
fn unit() {
    let u = ();
    check(&raw const u, 1);
    check((&u) as *const (), 1);
}

#[inline(never)]
fn heap() {
    let v = vec![(); 5];
    check(v.as_ptr(), 1);
    let r = v.as_ptr_range();
    print_bool(r.start as usize == r.end as usize);
    let b = Box::new([(); 4]);
    check(b.as_ptr(), 1);
    let empty: &[()] = &[];
    check(empty.as_ptr(), 1);
    let cap = Vec::<()>::with_capacity(8);
    check(cap.as_ptr(), 1);
}

#[inline(never)]
fn field() {
    let h = Holder { n: 1, z: () };
    check(&raw const h.z, 1);
    print_u32(h.n);
}

type Case = (&'static str, fn());

fn run(cases: &[Case]) {
    for (name, case) in cases {
        print_str(name);
        case();
    }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(&[
        ("units", units),
        ("aligned", aligned),
        ("unit", unit),
        ("heap", heap),
        ("field", field),
    ]);
}
