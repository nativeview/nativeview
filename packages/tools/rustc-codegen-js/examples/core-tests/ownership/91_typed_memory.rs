//! Memory from the allocator that is written as one type and read as bytes, by the pointer that it came
//! with, or one that was cast back. To the optimizer those two are the same.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Words, structs and arrays in one.
mod blocks {
    use super::*;
    use alloc::alloc::{alloc, alloc_zeroed, dealloc, realloc};
    use core::alloc::Layout;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Hd {
        a: u32,
        b: u32,
    }
    fn l16() -> Layout {
        Layout::from_size_align(16, 8).unwrap()
    }
    #[inline(never)]
    fn first() {
        unsafe {
            let p = alloc(l16());
            let w = p.cast::<u32>();
            w.write(bb(0x01020304));
            w.add(1).write(5);
            *p = 9;
            *p.add(4) = 7;
            print_u32(*w);
            print_u32(*w.add(1));
            print_u32(*p.add(1) as u32);
            print_u32(p.read() as u32);
            p.add(8).write_bytes(0xff, 4);
            print_u32(*w.add(2));
            dealloc(p, l16())
        }
    }
    #[inline(never)]
    fn wide() {
        unsafe {
            let p = alloc(l16());
            let w = p.cast::<u64>();
            w.write(bb(1 << 40));
            w.add(1).write(2);
            print_u32(*p.add(5) as u32);
            *p.add(8) = 3;
            print_u64(*w.add(1));
            print_u32(
                core::slice::from_raw_parts(p, 16)
                    .iter()
                    .map(|b| *b as u32)
                    .sum(),
            );
            let p = realloc(p, l16(), 32);
            print_u32(*p.add(8) as u32);
            let w = p.cast::<u64>();
            w.add(3).write(7);
            print_u32(*p.add(24) as u32);
            print_u64(*w);
            dealloc(p, Layout::from_size_align(32, 8).unwrap())
        }
    }
    #[inline(never)]
    fn structs() {
        unsafe {
            let p = alloc_zeroed(l16());
            let w = p as *mut Hd;
            print_u32((*w).a);
            print_u32(*p.add(9) as u32);
            w.write(Hd { a: bb(1), b: 2 });
            w.add(1).write(Hd { a: 3, b: 4 });
            *p.add(12) = 9;
            print_str(&format!("{:?}", *w.add(1)));
            let h = p.add(8) as *const Hd;
            print_u32((*h).a);
            let n = p.add(4) as *mut u32;
            *n += 10;
            print_u32((*w).b);
            dealloc(p, l16())
        }
    }
    #[inline(never)]
    fn looped() {
        unsafe {
            let mut sum = 0u32;
            for i in 0..3u32 {
                let p = alloc(l16());
                if p.is_null() {
                    continue;
                }
                let w = p as *mut u32;
                for k in 0..4 {
                    *w.add(k) = i + k as u32
                }
                for k in 0..16 {
                    sum = sum * 3 + *p.add(k) as u32;
                    sum %= 100_003
                }
                sum += *p as u32;
                dealloc(p, l16())
            }
            print_u32(sum)
        }
    }
    #[inline(never)]
    fn given(p: *mut u8, n: u32) -> u32 {
        unsafe {
            let w = p as *mut u32;
            *w = n;
            *p.add(1) = 1;
            let q: *const u8 = p;
            *q.add(2) as u32 + *w
        }
    }
    fn run_given() {
        let mut n = bb(0x00ff_0000u32);
        print_u32(given((&raw mut n).cast(), 0x0002_0000));
        print_u32(n);
        let mut b = bb([0u8; 8]);
        print_u32(given(&raw mut b[0], 5));
        print_str(&format!("{b:?}"));
        let mut h = bb(Hd { a: 1, b: 2 });
        print_u32(given((&raw mut h).cast(), 6));
        print_str(&format!("{h:?}"))
    }

    #[inline(never)]
    fn typed() {
        unsafe {
            let p = alloc(l16());
            let s = p.cast::<[u16; 4]>();
            s.write([1, 2, 3, bb(4)]);
            *p.add(2) = 9;
            print_str(&format!("{:?}", *s));
            let c = p.cast::<char>();
            c.write('é');
            print_u32(*p as u32);
            let f = p as *mut f32;
            *f = 1.0;
            print_u32(*p.add(3) as u32);
            dealloc(p, l16())
        }
    }
    pub(super) const CASES: &[Case] = &[
        ("first", first),
        ("wide", wide),
        ("structs", structs),
        ("looped", looped),
        ("given", run_given),
        ("typed", typed),
    ];
}

/// Back to bytes.
mod casts {
    use super::*;
    use alloc::alloc::{alloc, dealloc};
    use core::alloc::Layout;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Hd {
        a: u32,
        b: u32,
    }
    #[inline(never)]
    fn casts() {
        unsafe {
            let l = Layout::from_size_align(16, 8).unwrap();
            let p = alloc(l);
            let w = p.cast::<u32>();
            w.write(bb(0x01020304));
            w.add(1).write(5);
            let b = w.cast::<u8>();
            *b = 9;
            *b.add(4) = 7;
            print_u32(*w);
            print_u32(*w.add(1));
            print_u32(*b.add(1) as u32);
            print_u32(b.read() as u32);
            b.add(8).write_bytes(0xff, 4);
            print_u32(*w.add(2));
            dealloc(b, l);
        }
    }
    #[inline(never)]
    fn words() {
        unsafe {
            let l = Layout::from_size_align(16, 8).unwrap();
            let p = alloc(l);
            let w = p as *mut u64;
            *w = bb(1 << 40);
            *w.add(1) = 2;
            let b = w as *mut u8;
            print_u32(*b.add(5) as u32);
            *b.add(8) = 3;
            print_u64(*w.add(1));
            print_u32(
                core::slice::from_raw_parts(b, 16)
                    .iter()
                    .map(|b| *b as u32)
                    .sum(),
            );
            dealloc(p, l);
        }
    }
    #[inline(never)]
    fn structs() {
        unsafe {
            let l = Layout::from_size_align(16, 8).unwrap();
            let p = alloc(l);
            let w = p as *mut Hd;
            *w = Hd { a: bb(1), b: 2 };
            *w.add(1) = Hd { a: 3, b: 4 };
            let b = w as *mut u8;
            *b.add(12) = 9;
            let h = b.add(8) as *mut Hd;
            print_u32((*h).a * 10 + (*h).b);
            print_u32(*b.add(4) as u32);
            dealloc(p, l);
        }
    }
    pub(super) const CASES: &[Case] = &[("casts", casts), ("words", words), ("structs", structs)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(blocks::CASES);
    run(casts::CASES);
}
