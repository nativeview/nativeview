//! The same as `76_struct_casts` with the structs in linear memory, where a pointer to one is an address and
//! a cast is nothing at all. What puts them there is [`in_memory`], which nothing calls.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "76_struct_casts.rs"]
mod objects;

use objects::casts::*;

/// A type that is cast to bytes has to have some.
#[unsafe(no_mangle)]
pub fn in_memory() -> u32 {
    fn word<T: Default>() -> u32 {
        // SAFETY: Each of the types is longer than a word, and starts with one that is not a pointer.
        u32::from_le_bytes(unsafe { *(&raw const *&T::default()).cast::<[u8; 4]>() })
    }
    word::<Size>()
        + word::<CtxPrefix>()
        + word::<TearPrefix>()
        + word::<Perhaps>()
        + word::<Refers>()
}
