//! The same `transmute` where the references are in something: slices, `Option`s, and structs of references.
//! Those are converted by their bytes.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// With their length.
mod slices {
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
    struct V2 {
        x: f32,
        y: f32,
    }
    #[inline(never)]
    fn slices() {
        unsafe {
            let mut list = bb(vec![Sz { w: 1.0, h: 2.0 }, Sz { w: 3.0, h: 4.0 }]);
            let vs: &[V2] = mem::transmute::<&[Sz], &[V2]>(&list);
            print_f64(vs.iter().map(|v| (v.x * v.y) as f64).sum());
            let vm: &mut [V2] = mem::transmute(&mut list[..]);
            vm[1].y = 40.0;
            vm.reverse();
            print_f64(list[0].h as f64);
            let e: &[V2] = mem::transmute::<&[Sz], &[V2]>(&[]);
            print_usize(e.len());
            let arr = bb([Sz { w: 1.0, h: 2.0 }; 2]);
            let va: &[V2; 2] = mem::transmute(&arr);
            print_f64(va[1].y as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[("slices", slices)];
}

/// `None` is null.
mod maybe {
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
    struct V2 {
        x: f32,
        y: f32,
    }
    #[inline(never)]
    fn maybe() {
        unsafe {
            let s = bb(Sz { w: 6.0, h: 9.0 });
            let o: Option<&V2> = mem::transmute(Some(&s));
            print_f64(o.unwrap().x as f64);
            let o: Option<&V2> = mem::transmute(None::<&Sz>);
            print_bool(o.is_none());
            let v: V2 = mem::transmute(s);
            print_f64(v.y as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[("maybe", maybe)];
}

/// Structs that are taken as another by value.
mod values {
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
    struct V2 {
        x: f32,
        y: f32,
    }
    #[inline(never)]
    fn value() {
        unsafe {
            let v: V2 = mem::transmute(bb(Sz { w: 6.0, h: 9.0 }));
            print_f64(v.y as f64);
            let a: [V2; 2] = mem::transmute(bb([Sz { w: 1.0, h: 2.0 }, Sz { w: 3.0, h: 4.0 }]));
            print_f64(a[1].x as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[("value", value)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(slices::CASES);
    run(maybe::CASES);
    run(values::CASES);
}
