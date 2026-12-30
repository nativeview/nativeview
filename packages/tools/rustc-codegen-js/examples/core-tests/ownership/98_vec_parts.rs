//! `Vec`s and boxes that are put together from the parts of another one, whose elements are arrays or in one.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// By `from_raw_parts` and `from_raw`.
mod vecs {
    use super::*;
    use core::hint::black_box as bb;
    #[inline(never)]
    fn vecs() {
        unsafe {
            let mut v = mem::ManuallyDrop::new(bb(vec![1u32, 2, 3, 4]));
            let mut r: Vec<[u32; 2]> = Vec::from_raw_parts(v.as_mut_ptr().cast(), 2, 2);
            r[1][0] = 30;
            r.push([5, 6]);
            print_str(&format!("{r:?} {}", r.len()));
            let mut b = bb(vec![[1u8, 2], [3, 4]]);
            let p = b.as_mut_ptr();
            let (l, c) = (b.len(), b.capacity());
            mem::forget(b);
            let f: Vec<u8> = Vec::from_raw_parts(p.cast(), l * 2, c * 2);
            print_str(&format!("{f:?}"));
            let s: Box<[[u8; 2]]> = Box::from_raw(ptr::slice_from_raw_parts_mut(
                Box::into_raw(f.into_boxed_slice()).cast(),
                2,
            ));
            print_str(&format!("{s:?}"));
            let t = s.into_vec().into_flattened();
            print_str(&format!("{t:?}"));
            let a: Box<[u32; 4]> = bb(vec![1u32, 2, 3, 4]).try_into().unwrap();
            let q = Box::from_raw(Box::into_raw(a).cast::<[[u32; 2]; 2]>());
            print_str(&format!("{q:?}"));
        }
    }
    pub(super) const CASES: &[Case] = &[("vecs", vecs)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(vecs::CASES);
}
