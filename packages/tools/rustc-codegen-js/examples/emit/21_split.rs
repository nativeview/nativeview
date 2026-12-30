#![feature(no_core, lang_items, intrinsics, rustc_attrs, decl_macro)]
#![feature(auto_traits, freeze_impls, unboxed_closures)]
#![allow(internal_features, dead_code, unused_variables)]
#![no_core]
#![no_main]

#[path = "../mini_core.rs"]
mod mini_core;
use mini_core::*;

// Lazy chunks (`-Cllvm-args=js-split-prefix=..`, see 21_split.args).
//
// Every `__split_<id>` function moves into a file of its own, and the program calls
// it through a stub that looks it up in `__rt.__nv_split_table`, where the chunk puts
// it when it is loaded. What the goldens hold:
//
//   21_split.js.expected          the program: what it reaches without the two
//                                 functions, and a stub for each
//   21_split.chunk_a.js.expected  `__split_a` and what only it reaches
//   21_split.chunk_b.js.expected  the same for `__split_b`
//   21_split.shared.js.expected   what both reach and the program does not
//
// The statics refer to one another, so that an initializer crosses every kind of boundary
// there is: A's refers to the program's, the shared one to the program's too, and B's to
// the shared one. Each has to be declared in one file and imported by the others. Declared
// twice it would be two objects, and a file that also imports it does not even parse.

static PROGRAM: i32 = 1;
static BOTH: &i32 = &PROGRAM;
static ONLY_A: &i32 = &PROGRAM;
static ONLY_B: &&i32 = &BOTH;

/// The program and both chunks call this, so it stays in the program.
fn sum(a: &i32, b: &i32) -> i32 {
    *a + *b
}

#[no_mangle]
fn __split_a() -> i32 {
    sum(ONLY_A, BOTH) + 20
}

#[no_mangle]
fn __split_b() -> i32 {
    // One chunk calls the other through the program's stub.
    sum(*ONLY_B, BOTH) + __split_a() + 300
}

#[no_mangle]
fn rust_entry() {
    print_i32(sum(&PROGRAM, &PROGRAM));
    print_i32(__split_a());
    print_i32(__split_b());
}
