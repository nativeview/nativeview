//! `Vec<String>::sort()`: sorting elements that are themselves heap owning values.
//!
//! Known defect, listed in `PENDING` in `scripts/test.sh`. Slices of integers and structs sort
//! (`13_sort`), but a `Vec<String>` aborts at run time: the stable sort (driftsort) takes a scratch
//! buffer of `MaybeUninit<String>`, and the runtime refuses it with "pointer is not a byte view of
//! 12-byte elements". Remove the name from `PENDING` in the change that fixes it.

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// 100 strings in a fixed pseudo-random order: past the small-sort cutoff, so the sort takes its
/// general path (a scratch buffer for the stable sort, partitioning for the unstable one).
fn words() -> Vec<String> {
    let mut words = Vec::new();
    let mut x: u32 = 12345;
    for _ in 0..100 {
        x = x.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fff_ffff;
        words.push(format!("w{}", x % 1000));
    }
    words
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let mut words = words();
    words.sort();
    for word in &words {
        print_str(word);
    }
    print_usize(words.len());
}
