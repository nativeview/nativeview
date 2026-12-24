//! The allocator shim, which is the one thing in a program that no crate has a body for.
//!
//! Compiled against the real `core` and `alloc` (`17_alloc_shim.core`), and filtered down to the
//! shim alone (`17_alloc_shim.skip`): what is pinned is the four `__rust_*` functions the backend
//! synthesizes, the marker beside them, and the shape of the `Alignment` unwrap in each. See
//! `CONTRACT.md`, "Allocation".

#![no_std]
#![no_main]

extern crate alloc;

#[path = "../core-tests/prelude.rs"]
mod prelude;
use prelude::*;

use alloc::alloc::{Layout, alloc, alloc_zeroed, dealloc, handle_alloc_error, realloc};

/// Calls the global allocator itself: `Box` and `Vec` allocate JavaScript values and would leave
/// the shim unreachable.
#[unsafe(no_mangle)]
pub fn rust_entry() {
    let layout = Layout::new::<[u8; 4]>();
    // SAFETY: the layout is not zero sized, every access is inside the block that is live at the
    // time, and each block is freed once with the layout it was last given.
    unsafe {
        let block = alloc(layout);
        if block.is_null() {
            handle_alloc_error(layout);
        }
        block.add(3).write(41);
        let grown = realloc(block, layout, 8);
        print_i32(i32::from(grown.add(3).read()) + 1);
        dealloc(grown, Layout::new::<[u8; 8]>());

        let zeroed = alloc_zeroed(layout);
        print_i32(i32::from(zeroed.add(3).read()));
        dealloc(zeroed, layout);
    }
}
