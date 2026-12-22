//! `Vec<String>::sort_unstable()`: sorting elements that are themselves heap owning values.
//!
//! Exercises ipnsort's stack scratch array (`MaybeUninit<[String; 48]>` passed through
//! `slice::from_raw_parts_mut` and `copy_nonoverlapping`).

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
    words.sort_unstable();
    for word in &words {
        print_str(word);
    }
    print_usize(words.len());
}
