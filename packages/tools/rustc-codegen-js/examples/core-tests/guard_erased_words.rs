//! Raw storage is not a slot for a JavaScript value. Diagnose the application cast,
//! even when the actual pointer conversion is in the generic core::ptr::cast method.
#![no_std]
#![no_main]

extern crate alloc;
#[path = "prelude.rs"]
mod prelude;

use alloc::{rc::Rc, string::String};
use core::mem::MaybeUninit;

pub struct Payload(pub Option<Rc<u32>>);

unsafe fn insert<T>(words: &mut [MaybeUninit<u64>; 8], value: T) {
    unsafe { words.as_mut_ptr().cast::<T>().write(value) };
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let mut words = [MaybeUninit::<u64>::uninit(); 8];
    unsafe { insert(&mut words, String::new()) };
    let bytes = &raw mut words as *mut [MaybeUninit<u64>; 8] as *mut u8;
    unsafe { bytes.cast::<Payload>().write(Payload(None)) };
    let erased = &raw mut words as *mut [MaybeUninit<u64>; 8] as *mut Rc<u32>;
    unsafe { erased.write(Rc::new(1)) };
}
