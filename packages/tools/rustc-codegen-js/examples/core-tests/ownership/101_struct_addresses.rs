//! An exposed address of a `#[repr(C)]` struct, plus a byte offset, recovered as a field, the next
//! element, or the struct again. The same for a `Box` and a `Vec` of them, nested structs, padding,
//! an array inside a struct, and a write through the recovered pointer.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct S {
    x: u32,
    y: u32,
}

#[repr(C)]
struct Pad {
    a: u8,
    b: u32,
}

#[repr(C)]
struct Inner {
    x: u32,
    y: u32,
}

#[repr(C)]
struct Nest {
    inner: Inner,
    z: u32,
}

#[repr(C)]
struct Rows {
    a: [u32; 2],
    b: u32,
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
fn local() {
    let s = S { x: 1, y: 2 };
    let sx = (&raw const s) as usize;
    print_u32(unsafe { *(sx as *const u32) });
    print_u32(unsafe { *((sx + 4) as *const u32) });
    print_u32(read_u32(sx));
    print_u32(read_u32(sx + 4));
    print_u32(read_s(sx).x);
    print_u32(read_s(sx).y);
}

#[inline(never)]
fn boxed() {
    let b = Box::new(S { x: 3, y: 4 });
    let bx = (&raw const *b) as usize;
    print_u32(read_u32(bx));
    print_u32(read_u32(bx + 4));
    print_u32(read_s(bx).y);
}

#[inline(never)]
fn vector() {
    let v = vec![S { x: 5, y: 6 }, S { x: 7, y: 8 }];
    let vx = v.as_ptr() as usize;
    print_u32(read_u32(vx));
    print_u32(read_u32(vx + 4));
    print_u32(read_u32(vx + 8));
    print_u32(read_u32(vx + 12));
    print_u32(read_s(vx + 8).x);
}

#[inline(never)]
fn written() {
    let mut s = S { x: 1, y: 2 };
    let sx = (&raw mut s) as usize;
    write_u32(sx + 4, 99);
    print_u32(s.y);
    print_u32(read_s(sx).y);
}

#[inline(never)]
fn padded() {
    let p = Pad { a: 1, b: 2 };
    let px = (&raw const p) as usize;
    print_u32(unsafe { *(px as *const u8) } as u32);
    print_u32(read_u32(px + 4));
}

#[inline(never)]
fn nested() {
    let mut n = Nest {
        inner: Inner { x: 9, y: 10 },
        z: 11,
    };
    let nx = (&raw mut n) as usize;
    print_u32(read_u32(nx));
    print_u32(read_u32(nx + 4));
    print_u32(read_u32(nx + 8));
    let inner = unsafe { &mut *(nx as *mut Inner) };
    print_u32(inner.y);
    inner.y = 42;
    print_u32(n.inner.y);
}

#[inline(never)]
fn rows() {
    let r = Rows { a: [1, 2], b: 3 };
    let rx = (&raw const r) as usize;
    print_u32(read_u32(rx));
    print_u32(read_u32(rx + 4));
    print_u32(read_u32(rx + 8));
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
        ("local", local),
        ("boxed", boxed),
        ("vector", vector),
        ("written", written),
        ("padded", padded),
        ("nested", nested),
        ("rows", rows),
    ]);
}
