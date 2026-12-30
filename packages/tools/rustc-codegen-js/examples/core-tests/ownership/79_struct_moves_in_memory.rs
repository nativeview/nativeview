//! The same as `78_struct_moves` with the structs in linear memory, where a pointer to one is an address and
//! a cast is nothing at all. What puts them there is [`in_memory`], which nothing calls.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "78_struct_moves.rs"]
mod objects;

use objects::moves::*;

/// A slice of small structs is rotated a word at a time.
#[unsafe(no_mangle)]
pub fn in_memory(by: usize) -> u32 {
    let mut people = <[Person; 3]>::default();
    people.rotate_left(by);
    let mut sizes = <[Size; 3]>::default();
    sizes.rotate_left(by);
    u32::from(people[0] == people[1] && sizes[0] == sizes[1])
}
