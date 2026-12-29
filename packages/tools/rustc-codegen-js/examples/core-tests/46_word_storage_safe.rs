//! Zero false-positive test for word-storage erasure diagnostics:
//! `Box<T>`, `Option<Box<T>>`, POD scalars/arrays/`#[repr(C)]` structs, and fresh
//! `alloc::alloc::alloc` `*mut u8` pointers must compile with zero diagnostics and run cleanly.
#![no_std]
#![no_main]

extern crate alloc;
#[path = "prelude.rs"]
mod prelude;
use prelude::*;

use alloc::{
    alloc::{Layout, alloc, dealloc},
    boxed::Box,
    rc::Rc,
    string::String,
};
use core::mem::{self, MaybeUninit};
use core::ptr::NonNull;

#[repr(C)]
#[derive(Clone, Copy)]
struct Pod {
    a: u32,
    b: f64,
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    // 1. POD struct stored in `[MaybeUninit<u64>; 4]`
    let mut pod_words = [MaybeUninit::<u64>::uninit(); 4];
    unsafe {
        (&raw mut pod_words).cast::<Pod>().write(Pod { a: 42, b: 3.5 });
        let pod = (&raw const pod_words).cast::<Pod>().read();
        print_i32(pod.a as i32);
        print_bool(pod.b == 3.5);
    }

    // 2. Plain `[u8; 16]` stored in `[MaybeUninit<u64>; 4]`
    let mut byte_words = [MaybeUninit::<u64>::uninit(); 4];
    unsafe {
        (&raw mut byte_words).cast::<[u8; 16]>().write([7u8; 16]);
        let arr = (&raw const byte_words).cast::<[u8; 16]>().read();
        print_i32(arr[0] as i32 + arr[15] as i32);
    }

    // 3. Already-boxed `Box<String>` and `Option<Box<Rc<u32>>>` handles in word storage
    let mut box_words = [MaybeUninit::<u64>::uninit(); 4];
    unsafe {
        (&raw mut box_words)
            .cast::<Box<String>>()
            .write(Box::new(String::from("boxed")));
        let recovered = (&raw const box_words).cast::<Box<String>>().read();
        print_str(&recovered);

        (&raw mut box_words)
            .cast::<Option<Box<Rc<u32>>>>()
            .write(Some(Box::new(Rc::new(99))));
        let opt_rc = (&raw const box_words).cast::<Option<Box<Rc<u32>>>>().read();
        print_i32(opt_rc.map_or(0, |b| **b as i32));
    }

    // 4. Fresh allocator `*mut u8`, `*mut MaybeUninit<u8>`, and `NonNull<[u8]>` cast to `String`
    //    must NOT trigger false positives, nor should `(&raw mut s).cast::<MaybeUninit<u8>>()`.
    let layout = Layout::new::<String>();
    unsafe {
        let raw = alloc(layout);
        let p = raw.cast::<String>();
        p.write(String::from("heap"));
        print_str(&*p);
        core::ptr::drop_in_place(p);
        dealloc(raw, layout);

        let raw2 = alloc(layout);
        let p2 = raw2.cast::<MaybeUninit<u8>>().cast::<String>();
        p2.write(String::from("mu8"));
        print_str(&*p2);
        core::ptr::drop_in_place(p2);
        dealloc(raw2, layout);

        let raw3 = alloc(layout);
        let nn_slice: NonNull<[u8]> =
            NonNull::slice_from_raw_parts(NonNull::new_unchecked(raw3), layout.size());
        let p3 = nn_slice.cast::<String>().as_ptr();
        p3.write(String::from("nnslice"));
        print_str(&*p3);
        core::ptr::drop_in_place(p3);
        dealloc(raw3, layout);

        let mut s = String::from("revmu8");
        let _raw_mu8: *mut MaybeUninit<u8> = (&raw mut s).cast::<MaybeUninit<u8>>();
        print_str(&s);
    }

    // 5. Transmuting uninitialized `MaybeUninit<u64>` to `MaybeUninit<f64>` must not throw.
    let uninit_u64 = MaybeUninit::<u64>::uninit();
    let _uninit_f64: MaybeUninit<f64> = unsafe { mem::transmute(uninit_u64) };
    print_bool(true);
}
