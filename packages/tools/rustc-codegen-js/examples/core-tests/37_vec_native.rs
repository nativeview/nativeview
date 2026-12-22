//! Slice 2C: JS-native per-type `RawVec<T, Global>` / `Vec<T>` verification.
//!
//! Tests:
//! 1. `Vec::with_capacity` + `spare_capacity_mut` + `set_len`
//! 2. `into_raw_parts` / `from_raw_parts` (slot + exposed-provenance address round-trip)
//! 3. `Vec<Zst>` (zero allocation, `capacity() == usize::MAX`, `into_iter`, `into_boxed_slice`)
//! 4. `Vec<ByteBacked>` (`T ∈ ByteSet` via `transmute`) alongside `Vec<ObjectModel>`
//! 5. `.into_iter().map(...).collect()` (same-size/align type change without `in_place_collect` punning)
//! 6. `Vec::pop`, `shrink_to_fit`, `into_boxed_slice`, and `VecDeque`

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::mem::transmute;

#[derive(Clone, Copy, PartialEq)]
struct ZstMarker;

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct BytePair {
    lo: u32,
    hi: u32,
}

#[derive(Clone, PartialEq)]
struct ObjNode {
    id: i32,
    name: &'static str,
}

#[inline(never)]
fn test_spare_capacity_and_set_len() {
    let mut v: Vec<i32> = Vec::with_capacity(8);
    assert!(v.capacity() >= 8);
    assert_eq!(v.len(), 0);
    {
        let spare = v.spare_capacity_mut();
        assert!(spare.len() >= 8);
        for i in 0..5 {
            spare[i].write((i as i32 + 1) * 10);
        }
    }
    unsafe { v.set_len(5) };
    assert_eq!(v.len(), 5);
    assert_eq!(v.as_slice(), &[10, 20, 30, 40, 50]);
    assert_eq!(v.pop(), Some(50));
    assert_eq!(v.len(), 4);
    print_i32(v.iter().sum());
}

#[inline(never)]
fn test_raw_parts_and_box() {
    let mut v: Vec<u32> = Vec::with_capacity(6);
    v.extend_from_slice(&[3, 1, 4, 1, 5]);
    let (ptr, len, cap) = v.into_raw_parts();
    // Slot round-trip.
    let mut v2 = unsafe { Vec::from_raw_parts(ptr, len, cap) };
    assert_eq!(v2.as_slice(), &[3, 1, 4, 1, 5]);
    v2.push(9);
    // Exposed-provenance address round-trip (`ptr as usize as *mut u32`).
    let (ptr2, len2, cap2) = v2.into_raw_parts();
    let addr = ptr2 as usize;
    let mut v3 = unsafe { Vec::from_raw_parts(addr as *mut u32, len2, cap2) };
    assert_eq!(v3.as_slice(), &[3, 1, 4, 1, 5, 9]);
    v3.shrink_to_fit();
    assert_eq!(v3.capacity(), 6);
    let boxed = v3.into_boxed_slice();
    assert_eq!(&*boxed, &[3, 1, 4, 1, 5, 9]);
    print_u32(boxed.iter().sum());
}

#[inline(never)]
fn test_zst_vec() {
    let mut z: Vec<ZstMarker> = Vec::with_capacity(100);
    assert_eq!(z.capacity(), usize::MAX);
    for _ in 0..7 {
        z.push(ZstMarker);
    }
    assert_eq!(z.len(), 7);
    assert!(z.pop().is_some());
    assert_eq!(z.len(), 6);
    let count = z.iter().count();
    assert_eq!(count, 6);
    let boxed = z.into_boxed_slice();
    assert_eq!(boxed.len(), 6);
    let mut empty_z: Vec<()> = Vec::new();
    empty_z.push(());
    empty_z.push(());
    assert_eq!(empty_z.into_iter().count(), 2);
    print_usize(count);
}

#[inline(never)]
fn test_byte_backed_vec() {
    let sample = BytePair { lo: 0x0102_0304, hi: 0x0506_0708 };
    let bits: u64 = unsafe { transmute(sample) };
    let round: BytePair = unsafe { transmute(bits) };
    assert_eq!(round.lo, sample.lo);
    assert_eq!(round.hi, sample.hi);

    let mut v: Vec<BytePair> = Vec::with_capacity(2);
    for i in 0..10u32 {
        v.push(BytePair { lo: i, hi: i * 100 });
    }
    {
        let spare = v.spare_capacity_mut();
        if !spare.is_empty() {
            spare[0].write(BytePair { lo: 10, hi: 1000 });
            unsafe { v.set_len(11) };
        } else {
            v.push(BytePair { lo: 10, hi: 1000 });
        }
    }
    assert_eq!(v.len(), 11);
    let popped = v.pop().unwrap();
    assert_eq!(popped.lo, 10);
    assert_eq!(popped.hi, 1000);

    let (p, l, c) = v.into_raw_parts();
    let mut v2 = unsafe { Vec::from_raw_parts(p, l, c) };
    v2.shrink_to_fit();
    let mut sum = 0u32;
    for pair in &v2 {
        sum += pair.lo + pair.hi;
    }
    let boxed = v2.into_boxed_slice();
    assert_eq!(boxed.len(), 10);
    print_u32(sum);
}

#[inline(never)]
fn test_object_vec_and_map_collect() {
    let mut nodes: Vec<ObjNode> = Vec::new();
    nodes.push(ObjNode { id: 1, name: "alpha" });
    nodes.push(ObjNode { id: 2, name: "beta" });
    nodes.push(ObjNode { id: 3, name: "gamma" });
    // Same-size/align map+collect (previously triggered `in_place_collect` buffer punning).
    let ids: Vec<u32> = nodes.into_iter().map(|n| n.id as u32).collect();
    let shifted: Vec<i32> = ids.into_iter().map(|x| (x as i32) * 10).collect();
    assert_eq!(shifted.as_slice(), &[10, 20, 30]);
    print_i32(shifted.iter().sum());

    // VecDeque also uses `RawVec<T, Global>`.
    let mut dq: VecDeque<i32> = VecDeque::with_capacity(4);
    dq.push_back(1);
    dq.push_back(2);
    dq.push_front(0);
    dq.push_back(3);
    dq.push_back(4);
    assert_eq!(dq.pop_front(), Some(0));
    assert_eq!(dq.pop_back(), Some(4));
    print_i32(dq.iter().sum());
}

static WORDS_ARR: [u32; 4] = [10, 20, 30, 40];

struct StaticWords {
    words: &'static [u32],
    flag: bool,
}

static STATIC_WORDS: StaticWords = StaticWords { words: &WORDS_ARR, flag: true };

#[inline(never)]
fn sum_words_via_hybrid(s: &[u32], _pair: BytePair) -> u32 {
    assert_eq!(s.len(), 4);
    s[0] + s[1] + s[2] + s[3]
}

#[inline(never)]
fn test_static_slice_in_static_struct() {
    assert!(STATIC_WORDS.flag);
    assert_eq!(STATIC_WORDS.words.len(), 4);
    let total = sum_words_via_hybrid(STATIC_WORDS.words, BytePair { lo: 1, hi: 2 });
    assert_eq!(total, 100);
    print_u32(total);
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    test_spare_capacity_and_set_len();
    test_raw_parts_and_box();
    test_zst_vec();
    test_byte_backed_vec();
    test_object_vec_and_map_collect();
    test_static_slice_in_static_struct();
    print_str("vec_native ok");
}
