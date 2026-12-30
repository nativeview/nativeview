//! References to a struct as references to one whose fields have other names, by a `transmute`.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Read and written through either.
mod references {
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
    fn read(v: &V2) -> f32 {
        v.x * 100.0 + v.y
    }
    #[inline(never)]
    fn write(v: &mut V2) {
        v.y -= 1.0;
        mem::swap(&mut v.x, &mut v.y)
    }
    #[inline(never)]
    fn refs() {
        unsafe {
            let s = bb(Sz { w: 1.0, h: 2.0 });
            let v: &V2 = mem::transmute(&s);
            print_f64(v.x as f64 + v.y as f64);
            let mut s = s;
            let v: &mut V2 = mem::transmute(&mut s);
            v.x = 5.0;
            *v = V2 {
                x: v.x + 1.0,
                y: 9.0,
            };
            print_f64(s.w as f64);
            print_f64(s.h as f64);
            let v: &V2 = mem::transmute::<&Sz, &V2>(bb(&s));
            print_bool(*v == V2 { x: 6.0, y: 9.0 });
            let copy = *v;
            print_f64(copy.y as f64);
            print_f64(read(mem::transmute(&s)) as f64);
            write(mem::transmute(&mut s));
            print_f64(s.w as f64);
            print_f64(s.h as f64);
            let back: &Sz = mem::transmute(mem::transmute::<&Sz, &V2>(&s));
            print_bool(ptr::eq(back, &s));
            let v: &mut V2 = mem::transmute(&mut s);
            let old = mem::replace(v, V2 { x: 0.5, y: 0.25 });
            print_f64(old.x as f64 + s.w as f64);
            let rr: &&V2 = &mem::transmute::<&Sz, &V2>(&s);
            print_f64(rr.y as f64);
            let k: &'static V2 =
                mem::transmute::<&'static Sz, &'static V2>(&Sz { w: 11.0, h: 12.0 });
            print_f64(k.y as f64);
        }
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Rc4 {
        at: V2,
        size: Sz,
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Fr {
        lo: Sz,
        hi: V2,
    }
    #[inline(never)]
    fn nested() {
        unsafe {
            let mut r = bb(Rc4 {
                at: V2 { x: 1.0, y: 2.0 },
                size: Sz { w: 3.0, h: 4.0 },
            });
            let f: &Fr = mem::transmute(&r);
            print_f64((f.lo.w * 10.0 + f.hi.y) as f64);
            let f: &mut Fr = mem::transmute(&mut r);
            f.hi.x = 30.0;
            f.lo = Sz { w: 7.0, h: 8.0 };
            print_f64((r.at.x + r.at.y + r.size.w + r.size.h) as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[("refs", refs), ("nested", nested)];
}

/// To, from and between raw pointers.
mod pointers {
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
    #[repr(transparent)]
    struct Tr(Sz);
    #[inline(never)]
    fn mixed() {
        unsafe {
            let s = bb(Sz { w: 6.0, h: 9.0 });
            let t: &Tr = mem::transmute(&s);
            print_f64(t.0.w as f64);
            let p: *const V2 = mem::transmute(&s);
            print_f64((*p).y as f64);
            let p: &V2 = mem::transmute(&raw const s);
            print_f64(p.x as f64);
            let nn: ptr::NonNull<V2> = mem::transmute(&s);
            print_f64(nn.as_ref().y as f64);
            let r: &V2 = mem::transmute(nn);
            print_f64(r.x as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[("mixed", mixed)];
}

/// What owns the struct.
mod owned {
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
    fn owned() {
        unsafe {
            let b: Box<V2> = mem::transmute(Box::new(bb(Sz { w: 7.0, h: 8.0 })));
            print_f64(b.y as f64);
            drop(b);
            let c = Cell::new(bb(Sz { w: 1.0, h: 1.0 }));
            let cv: &Cell<V2> = mem::transmute(&c);
            cv.set(V2 { x: 2.0, y: 3.0 });
            print_f64(c.get().h as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[("owned", owned)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(references::CASES);
    run(pointers::CASES);
    run(owned::CASES);
}
