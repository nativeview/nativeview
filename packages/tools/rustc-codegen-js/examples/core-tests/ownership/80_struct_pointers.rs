//! Structs with other names that a cast reaches through a pointer: a list whose links are taken for ones
//! of another list, and pointers to pointers. No view leads there, so these are in linear memory.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

mod lists {
    use super::*;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Size {
        width: f32,
        height: f32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Vector {
        x: f32,
        y: f32,
    }
    #[repr(C)]
    struct ToSize<'a> {
        size: *mut Size,
        next: Option<&'a ToSize<'a>>,
        n: u32,
    }
    #[repr(C)]
    struct ToVector<'a> {
        at: *mut Vector,
        link: Option<&'a ToVector<'a>>,
        count: u32,
    }
    #[inline(never)]
    fn chained() {
        unsafe {
            let (mut a, mut b) = bb((
                Size {
                    width: 1.0,
                    height: 2.0,
                },
                Size {
                    width: 3.0,
                    height: 4.0,
                },
            ));
            let last = ToSize {
                size: &raw mut b,
                next: None,
                n: 2,
            };
            let first = bb(ToSize {
                size: &raw mut a,
                next: Some(&last),
                n: 1,
            });
            let p: *const ToVector = (&raw const first).cast();
            print_f64((*(*p).at).y as f64);
            (*(*p).at).x = 10.0;
            print_u32((*p).count);
            let l = (*p).link.unwrap();
            print_f64((*l.at).x as f64);
            (*l.at).y = 40.0;
            print_u32(l.count);
            print_bool(l.link.is_none());
            print_f64((a.width + b.height) as f64);
        }
    }
    #[inline(never)]
    fn pointers() {
        unsafe {
            let (mut a, mut b) = bb((
                Size {
                    width: 1.0,
                    height: 2.0,
                },
                Size {
                    width: 3.0,
                    height: 4.0,
                },
            ));
            let mut all = bb([&raw mut a, &raw mut b]);
            let p: *mut *mut Vector = all.as_mut_ptr().cast();
            print_f64((**p).x as f64);
            (**p.add(1)).y = 7.0;
            p.swap(p.add(1));
            print_f64((*all[0]).height as f64);
            let refs = bb([&a, &b]);
            let q: *const &Vector = refs.as_ptr().cast();
            print_f64(((*q).y + (*q.add(1)).y) as f64);
            let s: &[&Vector] = core::slice::from_raw_parts(refs.as_ptr().cast(), 2);
            print_f64(s.iter().map(|v| v.x as f64).sum());
        }
    }
    // A struct by value, whose pointers lead to others.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Pinned {
        of: *const Size,
        n: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Placed {
        of: *const Vector,
        n: u32,
    }
    #[inline(never)]
    fn by_value() {
        unsafe {
            let mut size = bb(Size {
                width: 5.0,
                height: 6.0,
            });
            let pinned = bb(Pinned {
                of: &raw const size,
                n: 3,
            });
            let placed: Placed = mem::transmute(pinned);
            print_f64(((*placed.of).x + (*placed.of).y) as f64);
            size.width = 50.0;
            print_f64((*placed.of).x as f64);
            print_u32(placed.n);
            let boxed = Box::new(Pinned {
                of: &raw const size,
                n: 4,
            });
            let boxed: Box<Placed> = Box::from_raw(Box::into_raw(boxed).cast());
            print_f64((*boxed.of).x as f64);
            print_u32(boxed.n);
            let all = bb(vec![&raw const size; 2]);
            let all: Vec<*const Vector> = {
                let mut all = mem::ManuallyDrop::new(all);
                Vec::from_raw_parts(all.as_mut_ptr().cast(), all.len(), all.capacity())
            };
            print_f64(all.iter().map(|p| (**p).y as f64).sum());
        }
    }
    pub(super) const CASES: &[Case] = &[
        ("chained", chained),
        ("pointers", pointers),
        ("by_value", by_value),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(lists::CASES);
}
