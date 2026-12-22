//! A reachable zombie fails the link.
//!
//! `poison()` calls a foreign symbol whose `link_name` is not a valid JS identifier and
//! `rust_entry` calls `poison()`. Linking must fail with a diagnostic naming the unsupported
//! foreign symbol and `poison`.

#![feature(no_core, lang_items, intrinsics, rustc_attrs, decl_macro)]
#![feature(auto_traits, freeze_impls, unboxed_closures)]
#![allow(internal_features, dead_code, unused_variables)]
#![no_core]
#![no_main]

#[path = "../mini_core.rs"]
mod mini_core;

unsafe extern "C" {
    #[link_name = "bad.symbol.name"]
    fn unsupported_foreign();
}

#[inline(never)]
fn poison() {
    unsafe { unsupported_foreign() };
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    poison();
}
