//! Regression test for `slice::as_chunks` in the Object model (formerly an abort guard before
//! `__rt.chunk_slice` supported cached Proxy chunk views over flat buffers).

#![no_std]
#![no_main]

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let values = [1i32, 2, 3, 4, 5];
    print_usize(values.len());

    let (chunks, rest) = values.as_chunks::<2>();

    print_usize(chunks.len());
    print_usize(rest.len());
    print_i32(chunks[0][0]);
}
