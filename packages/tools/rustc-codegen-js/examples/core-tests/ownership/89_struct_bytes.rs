//! The bytes of structs that consist of numbers, by a pointer to the first, and structs that are nothing but
//! one number.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Read, written and copied.
mod bytes {
    use super::*;
    use core::hint::black_box as bb;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Rgba {
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    }
    #[inline(never)]
    fn rgba() {
        unsafe {
            let mut c = bb(Rgba {
                r: 1,
                g: 2,
                b: 3,
                a: 4,
            });
            let p = (&raw const c).cast::<u8>();
            print_u32(*p.add(1) as u32);
            print_u32((0..4).map(|i| *p.add(i) as u32 * (i as u32 + 1)).sum());
            let m = (&raw mut c).cast::<u8>();
            *m.add(3) = 255;
            print_u32(c.a as u32);
            let s = core::slice::from_raw_parts_mut(m, 4);
            s.reverse();
            print_u32(c.r as u32);
            let s = core::slice::from_raw_parts((&raw const c).cast::<u8>(), 4);
            print_u32(s.iter().map(|b| *b as u32).sum());
            print_bool(p.add(2) == &raw const c.b);
            let mut img = bb(vec![
                Rgba {
                    r: 1,
                    g: 2,
                    b: 3,
                    a: 4
                };
                3
            ]);
            let raw = core::slice::from_raw_parts_mut(img.as_mut_ptr().cast::<u8>(), 12);
            raw[5] = 77;
            print_u32(img[1].g as u32);
            let a: &[u8; 4] = &*(&raw const c).cast::<[u8; 4]>();
            print_u32(a[3] as u32);
            let out = raw.to_vec();
            print_u32(out[5] as u32);
            let mut b = Box::new(c);
            let p = (&raw mut *b).cast::<u8>();
            *p.add(1) = 9;
            print_u32(b.g as u32);
        }
    }
    fn bytes() {
        rgba()
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Pod {
        a: u32,
        b: f32,
        c: u16,
        d: i8,
        e: bool,
    }
    #[inline(never)]
    fn view() {
        unsafe {
            let mut p = bb(Pod {
                a: 0x01020304,
                b: 1.0,
                c: 0x0506,
                d: -1,
                e: true,
            });
            let s = core::slice::from_raw_parts((&raw const p).cast::<u8>(), mem::size_of::<Pod>());
            print_u32(s.iter().map(|b| *b as u32).sum());
            print_u32(s[0] as u32);
            print_u32(*(&raw const p).cast::<u8>().add(9) as u32);
            *(&raw mut p).cast::<u8>().add(1) = 0xff;
            print_u32(p.a);
        }
    }
    pub(super) const CASES: &[Case] = &[("bytes", bytes), ("view", view)];
}

/// A `Vec` of such structs as a slice of numbers.
mod sole {
    use super::*;
    use core::hint::black_box as bb;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Px {
        v: f32,
    }
    #[inline(never)]
    fn sole() {
        unsafe {
            let mut all = bb(vec![Px { v: 1.0 }, Px { v: 2.0 }, Px { v: 3.0 }]);
            let p = all.as_mut_ptr().cast::<f32>();
            print_f64(*p.add(2) as f64);
            *p.add(1) = 9.0;
            print_f64(all[1].v as f64);
            let s = core::slice::from_raw_parts(p, 3);
            print_f64(s.iter().map(|v| *v as f64).sum());
            let at: Vec<core::sync::atomic::AtomicU32> =
                bb((1..4).map(core::sync::atomic::AtomicU32::new).collect());
            print_u32(*at.as_ptr().cast::<u32>().add(2));
        }
    }
    pub(super) const CASES: &[Case] = &[("sole", sole)];
}

/// Pointers to nothing are cast like any other.
mod nulls {
    use super::*;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Sz {
        w: f32,
        h: f32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct V3 {
        x: f32,
        y: f32,
        z: f32,
    }
    #[repr(C)]
    struct One {
        p: u32,
    }
    #[inline(never)]
    fn nulls() {
        unsafe {
            let p: *const V3 = bb(ptr::null());
            print_bool(p.cast::<f32>().is_null());
            let p: *mut One = bb(ptr::null_mut());
            print_bool(p.cast::<u32>().is_null());
            print_bool(p.cast::<core::ffi::c_void>().is_null());
            print_bool(p.cast::<u8>().cast::<One>().is_null());
            let d = ptr::NonNull::<V3>::dangling().cast::<f32>();
            print_usize(d.as_ptr().addr());
            print_bool(bb(ptr::null::<V3>()).cast::<Sz>().is_null());
        }
    }
    pub(super) const CASES: &[Case] = &[("nulls", nulls)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(bytes::CASES);
    run(sole::CASES);
    run(nulls::CASES);
}
