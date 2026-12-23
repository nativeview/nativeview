//! Regression test for `Rc<str>` in the Object model (formerly an expected-failure guard before
//! `str` unsized tails and `rcgjs.rc.from_raw` supported `Rc<str>` / `Arc<str>`).

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

use alloc::rc::Rc;

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let shared: Rc<str> = Rc::from("statue");
    print_usize(shared.len());
}
