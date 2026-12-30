//! What fixtures 83 to 93 are about, in functions that are compiled again when the program is linked,
//! because they touch a union that is in linear memory.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Each reads a byte of the union first.
mod linked {
    use super::*;
    use alloc::alloc::{alloc, dealloc};
    use core::alloc::Layout;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy)]
    union Words {
        w: [u32; 2],
        b: [u8; 8],
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    #[repr(C)]
    struct V3 {
        x: f32,
        y: f32,
        z: f32,
    }
    #[derive(Clone, Debug, PartialEq)]
    struct Nm {
        s: String,
        n: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Hd {
        a: u32,
        b: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Pt {
        x: u32,
        y: u32,
    }
    const N: V3 = V3 {
        x: 7.0,
        y: 8.0,
        z: 9.0,
    };
    #[inline(always)]
    unsafe fn low(n: u32) -> u32 {
        let w = Words { w: [bb(n), 2] };
        unsafe { w.b[0] as u32 + w.b[4] as u32 }
    }
    #[inline(never)]
    fn kept(u: &Words) {
        unsafe {
            print_u32(u.b[0] as u32);
            let w = Words { w: [bb(258), 1] };
            print_u32(w.b[1] as u32);
            let mut v = bb(N);
            let m = &raw mut v;
            v = V3 { x: 1.0, ..N };
            (*m).y += 1.0;
            print_str(&format!("{v:?}"));
            let f = m.cast::<f32>();
            v = N;
            *f.add(2) = 0.5;
            print_f64((*m).z as f64 + v.x as f64);
            let mut n = Nm {
                s: String::from(bb("a")),
                n: 1,
            };
            let p = &raw mut n;
            let mut all = Vec::new();
            for i in 0..2 {
                (*p).n += 1;
                all.push(n);
                n = Nm {
                    s: format!("{i}"),
                    n: 10,
                };
                (*p).s.push('!')
            }
            print_str(&format!("{all:?} {n:?}"));
            let mut a = bb([1u32, 2]);
            let q = (&raw mut a).cast::<u32>();
            a = [3, 4];
            *q += 5;
            print_str(&format!("{a:?}"));
        }
    }
    fn run_kept() {
        kept(&Words { w: [bb(7), 0] })
    }

    #[inline(never)]
    fn typed(u: &Words) {
        unsafe {
            print_u32(u.b[4] as u32);
            let w = Words { w: [bb(258), 1] };
            print_u32(w.b[1] as u32);
            let l = Layout::from_size_align(16, 8).unwrap();
            let p = alloc(l);
            let w = p.cast::<u32>();
            w.write(bb(0x01020304));
            w.add(1).write(5);
            *p = 9;
            *p.add(4) = 7;
            print_u32(*w + *w.add(1));
            dealloc(p, l);
            let p = alloc(l);
            let w = p as *mut u64;
            *w = 1 << 40;
            *w.add(1) = 2;
            let b = w as *mut u8;
            print_u32(*b.add(5) as u32);
            *b.add(8) = 3;
            print_u64(*w.add(1));
            dealloc(p, l);
            let p = alloc(l);
            let h = p as *mut Hd;
            *h = Hd { a: 1, b: 2 };
            *p.add(4) = 6;
            print_u32((*h).b);
            dealloc(p, l)
        }
    }
    fn run_typed() {
        typed(&Words { w: [0, bb(8)] })
    }

    #[inline(never)]
    fn arrays(u: &Words) {
        unsafe {
            print_u32(u.b[4] as u32 + low(3));
            let b = bb(Box::new([1u32, 2, 3])).clone();
            print_str(&format!("{b:?}"));
            let mut x = bb([1u32, 2]);
            let mut h = bb(Box::new([8u32, 9]));
            mem::swap(&mut x, &mut *h);
            print_str(&format!("{x:?} {h:?}"));
            let mut v = bb(vec![1u32, 2, 3, 4]);
            ptr::swap(v.as_mut_ptr().cast::<[u32; 2]>(), &raw mut x);
            ptr::copy_nonoverlapping(&raw const *h, v.as_mut_ptr().add(2).cast(), 1);
            print_str(&format!("{v:?} {x:?}"));
            let n = bb(Box::new([[1u8; 2]; 2]));
            drop(n);
            let r: Rc<[[u8; 2]]> = bb(vec![[1u8, 2], [3, 4]]).into();
            print_str(&format!("{r:?}"));
            let g: Arc<[[u32; 2]]> =
                Arc::from(bb(Box::new([[1u32, 2], [3, 4]])) as Box<[[u32; 2]]>);
            print_str(&format!("{g:?}"))
        }
    }
    fn run_arrays() {
        arrays(&Words { w: [0, bb(8)] })
    }

    #[inline(never)]
    fn structs(u: &Words) {
        unsafe {
            print_u32(u.b[4] as u32 + low(3));
            let mut h = bb(Hd { a: 1, b: 2 });
            let p: &mut Pt = mem::transmute(&mut h);
            p.y = 5;
            print_u32(h.b);
            let v = bb(N);
            let f = &raw const v as *const f32;
            print_f64((0..3).map(|i| *f.add(i) as f64).sum());
            let mut m = MaybeUninit::<Hd>::uninit();
            let q = m.as_mut_ptr();
            (&raw mut (*q).a).write(3);
            (&raw mut (*q).b).write(4);
            print_str(&format!("{:?}", m.assume_init()));
            let s = Box::into_raw(Box::new((bb(6u32),))).cast::<core::ffi::c_void>();
            print_u32((*s.cast::<(u32,)>()).0);
            drop(Box::from_raw(s.cast::<(u32,)>()));
            let f: fn(u32) -> u32 = bb(twice);
            print_bool(f as usize == twice as *const () as usize)
        }
    }
    fn twice(n: u32) -> u32 {
        n * 2
    }
    fn run_structs() {
        structs(&Words { w: [0, bb(8)] })
    }

    pub(super) const CASES: &[Case] = &[
        ("kept", run_kept),
        ("typed", run_typed),
        ("arrays", run_arrays),
        ("structs", run_structs),
    ];
}

/// A whole value through a raw pointer to a local.
mod written {
    use super::*;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy)]
    union Words {
        w: [u32; 2],
        b: [u8; 8],
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct V3 {
        x: f32,
        y: f32,
        z: f32,
    }
    #[derive(Clone, Debug, PartialEq)]
    enum E {
        A,
        B(u32),
        C { s: String },
    }
    #[derive(Clone, Debug, PartialEq)]
    struct Nm {
        s: String,
        n: u32,
    }
    #[inline(never)]
    fn local<T>(v: &mut T) -> *mut T {
        v
    }
    #[inline(never)]
    fn written(u: &Words) {
        unsafe {
            print_u32(u.b[4] as u32);
            let w = Words { w: [bb(258), 1] };
            print_u32(w.b[1] as u32);
            let mut v = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            let p = local(&mut v);
            *p = V3 { x: 0.5, ..v };
            print_str(&format!("{v:?}"));
            p.write(V3 { y: 0.5, ..v });
            print_str(&format!("{v:?}"));
            let mut e = bb(E::A);
            let p = local(&mut e);
            *p = E::B(bb(3));
            print_str(&format!("{e:?}"));
            *p = E::C {
                s: String::from(bb("c")),
            };
            print_str(&format!("{e:?}"));
            *p = E::A;
            print_str(&format!("{e:?}"));
            let mut o = bb(Some(4u32));
            let p = local(&mut o);
            *p = None;
            print_str(&format!("{o:?}"));
            *p = Some(5);
            print_str(&format!("{o:?}"));
            let mut t = bb((1u32, 2.5f64));
            let p = local(&mut t);
            *p = (2, bb(3.5));
            print_str(&format!("{t:?}"));
            let mut n = bb(Nm {
                s: String::from("a"),
                n: 1,
            });
            let p = local(&mut n);
            *p = Nm {
                s: String::from("b"),
                n: bb(2),
            };
            print_str(&format!("{n:?}"));
            let mut a = bb([1u8, 2]);
            let p = local(&mut a);
            *p = [bb(3), 4];
            print_str(&format!("{a:?}"));
            let mut r: Result<V3, String> = bb(Err(String::from("no")));
            let p = local(&mut r);
            *p = Ok(v);
            print_str(&format!("{r:?}"));
            let mut g = bb([[1u16; 2]; 2]);
            let p = local(&mut g);
            (*p)[1] = [bb(7), 8];
            *p.cast::<[u16; 2]>() = [5, 6];
            print_str(&format!("{g:?}"));
        }
    }
    fn run_written() {
        written(&Words { w: [0, bb(8)] })
    }

    pub(super) const CASES: &[Case] = &[("written", run_written)];
}

/// Arrays of arrays by a pointer to a row, or to one element.
mod rows {
    use super::*;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy)]
    union Words {
        w: [u32; 2],
        b: [u8; 8],
    }
    #[inline(never)]
    fn casts(u: &Words) {
        unsafe {
            print_u32(u.b[4] as u32);
            let w = Words { w: [bb(258), 1] };
            print_u32(w.b[1] as u32);
            let mut g = bb([[1u16, 2], [3, 4], [5, 6]]);
            let p = &raw mut g;
            *(p as *mut [u16; 2]) = [7, 8];
            *(p as *mut [u16; 2]).add(2) = [9, 10];
            print_str(&format!("{g:?}"));
            print_str(&format!("{:?}", *(p as *mut [u16; 6])));
            (*(p as *mut [u16; 6]))[3] = 40;
            print_str(&format!(
                "{:?}",
                *(p as *mut [u16; 4]).cast::<[[u16; 2]; 2]>()
            ));
            print_str(&format!("{:?}", *(p as *mut [[u16; 2]; 1]).add(1)));
            let f = p as *mut u16;
            *f.add(5) = 60;
            print_str(&format!("{g:?}"));
            let mut l = bb([1u16, 2, 3, 4, 5, 6]);
            let q = &raw mut l;
            *(q as *mut [u16; 3]).add(1) = [0; 3];
            print_str(&format!("{l:?}"));
            let r: &[MaybeUninit<u16>; 6] = mem::transmute(&l);
            print_u32(r[1].assume_init() as u32);
            let m = q as *mut [MaybeUninit<u16>; 6];
            (*m)[0].write(11);
            print_str(&format!("{l:?}"));
            let b = &*(q as *const [u8; 4]);
            print_str(&format!("{b:?}"));
            let mut s = bb([["a", "b"], ["c", "d"]]);
            let p = &raw mut s;
            *(p as *mut [&str; 2]).add(1) = ["x", "y"];
            *(p as *mut &str).add(1) = "z";
            print_str(&format!("{s:?}"));
        }
    }
    fn run_casts() {
        casts(&Words { w: [0, bb(8)] })
    }

    #[inline(never)]
    fn arrays(u: &Words) {
        unsafe {
            print_u32(u.b[4] as u32);
            let w = Words { w: [bb(258), 1] };
            print_u32(w.b[1] as u32);
            let r: Rc<[[u8; 2]]> = bb(vec![[1u8, 2], [3, 4]]).into();
            print_str(&format!("{r:?}"));
        }
    }
    fn run_arrays() {
        arrays(&Words { w: [0, bb(8)] })
    }

    pub(super) const CASES: &[Case] = &[("casts", run_casts), ("arrays", run_arrays)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(linked::CASES);
    run(written::CASES);
    run(rows::CASES);
}
