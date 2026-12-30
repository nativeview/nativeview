//! Structs of numbers as arrays of those, where the array is in linear memory and the struct is not. Its
//! fields move there, so both go on to be the same.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Written on either side, and assigned.
mod structs {
    use super::*;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct V3 {
        x: f32,
        y: f32,
        z: f32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Rgba {
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    union Low {
        v: [f32; 3],
        w: [f32; 6],
        n: [u32; 6],
        b: [u8; 24],
        c: [u8; 4],
        g: [[f32; 3]; 2],
    }
    #[inline(never)]
    fn low() {
        let l = Low {
            v: bb([1.0, 2.0, 3.0]),
        };
        print_u32(unsafe { l.b[3] as u32 + l.c[2] as u32 })
    }
    #[inline(never)]
    fn three(v: &mut V3) -> &mut [f32; 3] {
        unsafe { &mut *(&raw mut *v).cast() }
    }
    #[inline(never)]
    fn assigned() {
        let mut v = bb(V3 {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        });
        let p = &raw mut v;
        let a = &raw mut *three(&mut v);
        v = V3 {
            x: 4.0,
            y: 5.0,
            z: 6.0,
        };
        unsafe {
            print_f64((*a)[1] as f64);
            (*a)[2] = 9.0;
            print_str(&format!("{v:?} {:?}", *p));
            *p = V3 { x: 0.5, ..v };
            print_str(&format!("{:?}", *a));
            mem::swap(
                &mut *p,
                &mut V3 {
                    x: 1.0,
                    y: 1.0,
                    z: 1.0,
                },
            );
            print_str(&format!("{:?}", *a))
        }
    }
    #[inline(never)]
    fn arrays() {
        unsafe {
            let mut f = bb([1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0]);
            let g = &mut *(&raw mut f).cast::<[[f32; 3]; 2]>();
            g[1][0] = 40.0;
            print_str(&format!("{f:?}"));
            f = [0.0; 6];
            let g = &mut *(&raw mut f).cast::<[[f32; 3]; 2]>();
            print_str(&format!("{g:?}"));
            let mut n = bb([1u32, 2, 3, 4, 5, 6]);
            let b = &mut *(&raw mut n).cast::<[u8; 24]>();
            b[5] = 1;
            print_str(&format!("{n:?}"));
            let mut v = bb(vec![
                V3 {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0
                };
                2
            ]);
            let w = &mut *v.as_mut_ptr().cast::<[f32; 6]>();
            w[3] = 7.0;
            print_str(&format!("{v:?}"));
            v[0].y = 8.0;
            print_f64((*v.as_ptr().cast::<[f32; 6]>())[1] as f64);
            let mut two = bb([V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }; 2]);
            let w = &mut *(&raw mut two).cast::<[f32; 6]>();
            w[5] = 0.0;
            print_str(&format!("{two:?}"))
        }
    }
    #[inline(never)]
    fn colours() {
        unsafe {
            let mut c = bb(Rgba {
                r: 1,
                g: 2,
                b: 3,
                a: 4,
            });
            let b = &mut *(&raw mut c).cast::<[u8; 4]>();
            b.reverse();
            print_str(&format!("{c:?}"));
            c.r = 9;
            print_u32((*(&raw const c).cast::<[u8; 4]>())[0] as u32);
            let all = bb(Box::new([
                Rgba {
                    r: 1,
                    g: 2,
                    b: 3,
                    a: 4,
                },
                c,
            ]));
            print_u32((*(&raw const all[1]).cast::<[u8; 4]>())[3] as u32);
            drop(all);
            let r = Rc::new(Cell::new(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }));
            let p = r.as_ptr().cast::<[f32; 3]>();
            (*p)[1] = 5.0;
            print_f64(r.get().y as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[
        ("low", low),
        ("assigned", assigned),
        ("arrays", arrays),
        ("colours", colours),
    ];
}

/// `AsRef<[f32; 3]>` and `AsMut`.
mod references {
    use super::*;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct V3 {
        x: f32,
        y: f32,
        z: f32,
    }
    impl AsRef<[f32; 3]> for V3 {
        fn as_ref(&self) -> &[f32; 3] {
            unsafe { &*(self as *const V3 as *const [f32; 3]) }
        }
    }
    impl AsMut<[f32; 3]> for V3 {
        fn as_mut(&mut self) -> &mut [f32; 3] {
            unsafe { &mut *(self as *mut V3 as *mut [f32; 3]) }
        }
    }
    #[inline(never)]
    fn arrays() {
        let mut v = bb(V3 {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        });
        print_f64(v.as_ref()[1] as f64);
        v.as_mut()[2] = -1.0;
        print_f64(v.z as f64);
        for f in v.as_mut() {
            *f *= 2.0
        }
        print_f64((v.x + v.y * 10.0 + v.z) as f64);
        let [a, b, c] = *v.as_ref();
        print_f64((a + b + c) as f64);
        *v.as_mut() = [4.0, 5.0, 6.0];
        print_f64((v.x + v.y * 10.0 + v.z) as f64);
        print_f64(v.as_ref().iter().map(|f| *f as f64).sum());
        print_bool(v.as_ref() == &[4.0, 5.0, 6.0]);
        let list = bb(vec![
            V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            V3 {
                x: 4.0,
                y: 5.0,
                z: 6.0,
            },
        ]);
        print_f64(list.iter().map(|v| v.as_ref()[2] as f64).sum());
        print_usize(v.as_ref().len());
        v.as_mut().reverse();
        print_f64(v.x as f64);
        mem::swap(v.as_mut(), &mut [1.0, 2.0, 3.0]);
        print_f64(v.y as f64);
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    union Low {
        v: [f32; 3],
        b: [u8; 12],
    }
    #[inline(never)]
    fn low() {
        let l = Low {
            v: bb([1.0, 2.0, 3.0]),
        };
        print_u32(unsafe { l.b[3] } as u32)
    }
    pub(super) const CASES: &[Case] = &[("arrays", arrays), ("low", low)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(structs::CASES);
    run(references::CASES);
}
