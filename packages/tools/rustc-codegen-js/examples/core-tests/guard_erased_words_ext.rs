//! Extended coverage for compile-time word-storage erasure diagnostics:
//! NonNull::cast, transmute, transmute_copy, capturing closures, BTreeMap/Vec,
//! aligned wrapper buffers, offset byte chains, and reverse pointer casts.
#![no_std]
#![no_main]

extern crate alloc;
#[path = "prelude.rs"]
mod prelude;

use alloc::{collections::BTreeMap, rc::Rc, string::String, vec::Vec};
use core::mem::{self, MaybeUninit};
use core::ptr::NonNull;

#[repr(C, align(8))]
struct AlignedBuf([MaybeUninit<u8>; 64]);

unsafe fn erase_closure<F>(words: &mut [MaybeUninit<u64>; 8], f: F) {
    unsafe { words.as_mut_ptr().cast::<F>().write(f) };
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let mut words = [MaybeUninit::<u64>::uninit(); 8];
    // 1. NonNull::cast from word storage to Vec<i32>
    let nn = NonNull::from(&mut words).cast::<Vec<i32>>();
    unsafe { nn.as_ptr().write(Vec::new()) };

    // 2. Pointer byte_add chain originating in word storage -> String
    let offset_bytes = unsafe { words.as_mut_ptr().cast::<u8>().byte_add(8) };
    unsafe { offset_bytes.cast::<String>().write(String::new()) };

    // 3. Aligned wrapper struct around `[MaybeUninit<u8>; 64]` -> BTreeMap
    let mut aligned = AlignedBuf([MaybeUninit::uninit(); 64]);
    let map_ptr = (&raw mut aligned).cast::<BTreeMap<u32, u32>>();
    unsafe { map_ptr.write(BTreeMap::new()) };

    // 4. Capturing closure holding a `String` erased into words
    let owned = String::from("captured");
    unsafe { erase_closure(&mut words, move || owned.len()) };

    // 5. mem::transmute pointer cast & mem::transmute_copy from words to Rc<u32>
    let transmuted: *mut Rc<u32> = unsafe { mem::transmute(words.as_mut_ptr()) };
    unsafe { transmuted.write(Rc::new(7)) };
    let _copied: String = unsafe { mem::transmute_copy(&words) };

    // 6. Reverse pointer cast from JS-resident `&mut String` to word storage
    let mut s = String::from("rev");
    let _raw_words = (&raw mut s).cast::<[MaybeUninit<u64>; 4]>();
}
