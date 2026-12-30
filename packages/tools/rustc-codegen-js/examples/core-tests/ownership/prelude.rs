//! What the fixtures about byte-backed memory share: the print shim, the types that make a program
//! need linear memory, and a runner that names every case in the output.

#![allow(dead_code, unused_imports)]

#[path = "../prelude.rs"]
mod print;

pub use alloc::{
    borrow::ToOwned,
    boxed::Box,
    format,
    rc::{Rc, Weak},
    string::String,
    sync::Arc,
    vec,
    vec::Vec,
};
pub use core::{
    cell::{Cell, RefCell},
    fmt::Write as _,
    mem::{self, ManuallyDrop, MaybeUninit},
    num::NonZeroU32,
    ptr,
};
pub use print::*;

/// Lives in linear memory, because [`bytes`] makes one out of an integer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pair(pub i32, pub i32);

#[inline(never)]
pub fn bytes() -> Pair {
    // SAFETY: two consecutive `i32`s occupy all eight bytes.
    unsafe { mem::transmute::<u64, Pair>((40_u64 << 32) | 2) }
}

/// A tail that lives in linear memory, because the `Pair` in front of it does.
#[repr(C)]
pub struct Lin<T: ?Sized> {
    pub pair: Pair,
    pub tail: T,
}

/// The same with padding between the two.
#[repr(C)]
pub struct Lin1<T: ?Sized> {
    pub pair: Pair,
    pub b: u8,
    pub tail: T,
}

#[repr(transparent)]
pub struct Wrap<T: ?Sized>(pub T);

/// An array that lives in linear memory.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Nums<T, const N: usize> {
    pub pair: Pair,
    pub nums: [T; N],
}

#[inline(never)]
pub fn nums<T, const N: usize>(nums: [T; N]) -> Nums<T, N> {
    Nums { pair: bytes(), nums }
}

/// A case and the name it has in the output.
pub type Case = (&'static str, fn());

pub fn run(cases: &[Case]) {
    for (name, case) in cases {
        print_str(name);
        case();
    }
}
