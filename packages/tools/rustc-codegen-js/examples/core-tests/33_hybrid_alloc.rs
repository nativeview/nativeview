//! Hybrid memory model against real `core` and `alloc`.
//!
//! Exercises:
//! 1. `core::mem::transmute` between a `#[repr(C)]` struct and `u64` / `[u8; 8]`.
//! 2. Heterogeneous `hashbrown`-style raw allocations via `alloc::alloc::{alloc, realloc, dealloc}`
//!    combining control bytes and `#[repr(C)]` bucket structs in one linear-memory block.
//! 3. Object-model `&String` stored inside a byte-backed struct and round-tripped through a
//!    `[u8; 8]` transmute via the 32-bit handle table.
//! 4. `Vec<Entry>` of a byte-backed element type across growth, indexing and drop.

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

use alloc::alloc::{Layout, alloc, dealloc, realloc};
use alloc::string::String;
use alloc::vec::Vec;
use core::mem::transmute;

#[repr(C)]
#[derive(Copy, Clone)]
struct Entry {
    key: u32,
    val: u32,
}

#[repr(C)]
struct TaggedRef<'a> {
    tag: u32,
    label: &'a String,
}

#[inline(never)]
fn test_transmute() {
    let e = Entry { key: 0x1122_3344, val: 0x5566_7788 };
    let bits: u64 = unsafe { transmute(e) };
    let back: Entry = unsafe { transmute(bits) };
    print_u32(back.key);
    print_u32(back.val);

    let bytes: [u8; 8] = unsafe { transmute(e) };
    print_u32(bytes[0] as u32);
    print_u32(bytes[7] as u32);
}

#[inline(never)]
fn test_raw_block() {
    unsafe {
        let layout16 = Layout::from_size_align(16, 4).unwrap();
        let p = alloc(layout16);
        *p.add(0) = 0x80;
        *p.add(1) = 0x05;
        *p.add(2) = 0x80;
        *p.add(3) = 0x11;
        let slot0 = p.add(8) as *mut Entry;
        slot0.write(Entry { key: 42, val: 99 });

        let p2 = realloc(p, layout16, 32);
        let slot1 = p2.add(16) as *mut Entry;
        slot1.write(Entry { key: 7, val: 123 });

        print_u32(*p2.add(1) as u32);
        print_u32(*p2.add(3) as u32);
        let e0 = (p2.add(8) as *const Entry).read();
        let e1 = (p2.add(16) as *const Entry).read();
        print_u32(e0.key);
        print_u32(e0.val);
        print_u32(e1.key);
        print_u32(e1.val);

        let layout32 = Layout::from_size_align(32, 4).unwrap();
        dealloc(p2, layout32);
    }
}

#[inline(never)]
fn test_handle_roundtrip() {
    let name = String::from("hybrid-handle");
    let tr = TaggedRef { tag: 77, label: &name };
    let raw: [u8; 8] = unsafe { transmute(tr) };
    let tr2: TaggedRef<'_> = unsafe { transmute(raw) };
    print_u32(tr2.tag);
    print_str(tr2.label);
}

#[inline(never)]
fn test_vec_of_byte_backed() {
    let mut v: Vec<Entry> = Vec::new();
    for i in 0..12u32 {
        v.push(Entry { key: i, val: i * 10 });
    }
    let mut sum = 0u32;
    for e in &v {
        sum += e.key + e.val;
    }
    print_usize(v.len());
    print_u32(sum);
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    test_transmute();
    test_raw_block();
    test_handle_roundtrip();
    test_vec_of_byte_backed();
}
