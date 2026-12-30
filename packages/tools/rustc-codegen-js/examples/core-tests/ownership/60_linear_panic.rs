//! A failed bounds check in a function that is lowered at link time, because it touches byte-backed
//! memory. It panics like any other: the `#[panic_handler]` runs, and the location it prints is the
//! one of the index expression.

#![no_std]
#![no_main]

extern crate alloc;

mod prelude;
use prelude::*;

#[inline(never)]
fn pick(pairs: &[Pair], index: usize) -> i32 {
    pairs[index].0
}

#[inline(never)]
fn divide(pair: &Pair, by: i32) -> i32 {
    pair.0 / by
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let pairs = [bytes(), bytes()];
    print_i32(divide(&pairs[0], 2));
    print_i32(pick(&pairs, 1));

    // The handler prints this file and the line inside of `pick`, and then aborts.
    print_i32(pick(&pairs, 2));
    print_i32(999);
}
