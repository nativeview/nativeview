#![no_std]
#![no_main]
#[path = "../core-tests/prelude.rs"]
mod prelude;
use prelude::*;
static HELP: &[u8] = include_bytes!("../../docs/CONTRACT.md");
static EMPTY: [u8; 65536] = [0; 65536];
#[unsafe(no_mangle)]
pub fn rust_entry() {
    print_usize(HELP.len());
    print_i32(HELP[HELP.len() / 2] as i32);
    print_i32(EMPTY[65535] as i32);
}
