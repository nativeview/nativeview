// A zombie the program can reach is an error, reported where it was recorded.
//
// `rust_entry` calls `read_tls`, so link-time reachability keeps the item, and the zombie its
// `#[thread_local]` access recorded turns into a diagnostic naming this file — plus the chain
// of items that made it reachable.
//
// Earlier versions of this fixture used `i64` (implemented in stage 1), `arith_offset`
// (implemented in stage 1.5), and `ptr_mask` / size-changing pointer casts (implemented by the
// hybrid memory model). `#[thread_local]` remains genuinely unsupported.
//
// This test is expected to FAIL to compile: `zombie_reachable.expect_fail` lists the substrings
// the compiler output has to contain.

#![feature(no_core, lang_items, intrinsics, rustc_attrs, decl_macro, thread_local)]
#![feature(auto_traits, freeze_impls, unboxed_closures)]
#![allow(internal_features, dead_code, unused_variables)]
#![no_core]
#![no_main]

#[path = "../mini_core.rs"]
mod mini_core;
use mini_core::*;

#[thread_local]
static TLS_VAL: i32 = 7;

#[inline(never)]
fn read_tls() -> i32 {
    TLS_VAL
}

#[no_mangle]
fn rust_entry() {
    print_i32(read_tls());
}
