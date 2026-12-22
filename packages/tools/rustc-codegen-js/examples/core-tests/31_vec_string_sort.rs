//! `Vec<String>::sort()`: sorting elements that are themselves heap owning values.
//!
//! Exercises driftsort's scratch buffer (`AlignedStorage` `[const { MaybeUninit::uninit() }; 4096]`
//! reinterpreted via `__rt.unscale`) with heap-owning `String` elements.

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
