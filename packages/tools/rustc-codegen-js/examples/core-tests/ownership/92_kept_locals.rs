//! Locals that are assigned while a raw pointer to them is around. The optimizer makes such an assignment out
//! of a write through the pointer.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// By every kind of pointer, to every kind of local.
mod assigned {
    use super::*;
    use core::hint::black_box as bb;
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
    #[derive(Clone, Debug, PartialEq)]
    enum E {
        A,
        B(u32),
        C { s: String },
    }
    const N: V3 = V3 {
        x: 7.0,
        y: 8.0,
        z: 9.0,
    };
    #[inline(never)]
    fn reference() {
        unsafe {
            let mut v = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            let m = &mut v as *mut V3;
            v = bb(N);
            print_f64((*m).y as f64);
            (*m).y = 5.0;
            print_str(&format!("{v:?}"));
            let f = m.cast::<f32>();
            v = N;
            print_f64(*f.add(2) as f64);
            *m = V3 {
                x: 0.0,
                y: 0.5,
                z: 1.0,
            };
            print_f64(*f.add(1) as f64);
            m.write(N);
            print_f64(*f as f64);
            let old = ptr::replace(m, V3 { x: 1.0, ..N });
            print_str(&format!("{old:?} {v:?}"));
        }
    }
    #[inline(never)]
    fn param(mut v: V3, w: &V3) -> V3 {
        unsafe {
            let m = &raw mut v;
            let y = &raw const v.y;
            v = *w;
            print_f64(*y as f64);
            (*m).z = 70.0;
            if v.x > 0.0 {
                v = V3 { x: v.z, ..v }
            }
            print_f64((*m).x as f64);
            v
        }
    }
    fn run_param() {
        let w = bb(N);
        let r = param(
            V3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            &w,
        );
        print_str(&format!("{r:?} {w:?}"))
    }

    #[inline(never)]
    fn moved() {
        unsafe {
            let mut kept = Vec::new();
            let mut last: *mut Nm = ptr::null_mut();
            let mut v = Nm {
                s: String::from(bb("a")),
                n: 0,
            };
            for i in 0..3 {
                let m = &raw mut v;
                (*m).n += 1;
                if i == 1 {
                    (*m).s.push('!')
                }
                kept.push(v);
                v = Nm {
                    s: format!("{i}"),
                    n: i * 10,
                };
                last = &raw mut v;
                (*last).s.push('?')
            }
            print_str(&format!("{kept:?} {v:?} {}", (*last).n));
        }
    }
    #[inline(never)]
    fn fresh() {
        unsafe {
            let mut all = Vec::new();
            for i in 0..3u32 {
                let mut v = bb(Nm {
                    s: format!("{i}"),
                    n: i,
                });
                let m = &raw mut v;
                if i > 0 {
                    v = Nm {
                        s: format!("{}", i * 2),
                        n: 5,
                    }
                }
                (*m).n += 1;
                all.push(v)
            }
            print_str(&format!("{all:?}"));
            let mut copies = Vec::new();
            let mut v = N;
            let m = &raw mut v;
            for i in 0..3 {
                v = V3 { x: i as f32, ..v };
                (*m).y += 1.0;
                copies.push(v)
            }
            print_str(&format!("{copies:?} {v:?}"));
        }
    }
    #[inline(never)]
    fn enums() {
        unsafe {
            let mut e = bb(E::A);
            let m = &raw mut e;
            e = E::B(3);
            if let E::B(n) = &mut *m {
                *n += 1
            }
            print_str(&format!("{e:?}"));
            e = E::C {
                s: String::from("x"),
            };
            if let E::C { s } = &mut *m {
                s.push('y')
            }
            print_str(&format!("{e:?} {}", matches!(*m, E::C { .. })));
            *m = E::A;
            print_str(&format!("{e:?}"));
            let mut o: Option<V3> = bb(None);
            let m = &raw mut o;
            o = Some(N);
            (*m).as_mut().unwrap().x = 1.0;
            print_str(&format!("{o:?}"));
            m.write(None);
            print_bool(o.is_none());
            let mut t = bb((1u32, V3 { ..N }));
            let m = &raw mut t;
            t = (2, V3 { x: 0.0, ..N });
            (*m).1.x += 0.5;
            print_str(&format!("{t:?} {}", (*m).0));
        }
    }
    #[inline(never)]
    fn arrays() {
        unsafe {
            let mut a = bb([1u32, 2, 3]);
            let m = &raw mut a;
            let p = m.cast::<u32>();
            a = [4, 5, 6];
            *p.add(1) += 10;
            print_str(&format!("{a:?} {}", (*m)[2]));
            *m = [0; 3];
            print_str(&format!("{a:?} {}", *p));
            let mut b = bb([1u8; 4]);
            let m = &raw mut b;
            b = *b"wxyz";
            (*m)[0] = b'a';
            print_str(core::str::from_utf8(&b).unwrap());
            print_u32(m.cast::<u32>().read_unaligned());
            b = [0; 4];
            print_u32(m.cast::<u32>().read_unaligned());
            let mut n = bb([[1u16; 2]; 2]);
            let m = &raw mut n;
            n = [[3, 4], [5, 6]];
            (*m)[1][0] = 9;
            print_str(&format!("{n:?}"));
        }
    }
    #[inline(never)]
    fn uninit() {
        unsafe {
            let mut u: MaybeUninit<V3> = MaybeUninit::uninit();
            let m = u.as_mut_ptr();
            m.write(N);
            print_f64(u.assume_init().y as f64);
            let r = &raw mut u;
            u = MaybeUninit::new(V3 { x: 0.0, ..N });
            (*(*r).as_mut_ptr()).y = 1.0;
            print_str(&format!("{:?}", u.assume_init()));
            let mut late: V3;
            let p;
            if bb(true) {
                late = N;
                p = &raw mut late;
                late = V3 { x: 2.0, ..N };
                print_f64((*p).x as f64)
            }
            let (mut a, mut b) = (bb(N), bb(V3 { x: 0.0, ..N }));
            let (pa, pb) = (&raw mut a, &raw mut b);
            mem::swap(&mut a, &mut b);
            print_f64(((*pa).x * 10.0 + (*pb).x) as f64);
            ptr::swap(pa, pb);
            print_f64((a.x * 10.0 + b.x) as f64);
            a = b;
            (*pb).x = 3.0;
            print_f64((*pa).x as f64);
            print_f64(a.x as f64 + b.x as f64)
        }
    }
    pub(super) const CASES: &[Case] = &[
        ("reference", reference),
        ("param", run_param),
        ("moved", moved),
        ("fresh", fresh),
        ("enums", enums),
        ("arrays", arrays),
        ("uninit", uninit),
    ];
}

/// And to what is in one.
mod fields {
    use super::*;
    use core::hint::black_box as bb;
    #[derive(Clone, Copy, Debug)]
    #[repr(C)]
    struct V3 {
        x: f32,
        y: f32,
        z: f32,
    }
    #[inline(never)]
    fn raw() {
        unsafe {
            let mut v = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            let m = &raw mut v;
            v = V3 {
                x: 7.0,
                y: 8.0,
                z: 9.0,
            };
            print_f64((*m).y as f64);
            (*m).y = 5.0;
            print_f64(v.y as f64);
        }
    }
    #[inline(never)]
    fn cast() {
        unsafe {
            let mut v = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            let m = (&raw mut v).cast::<V3>();
            v = V3 {
                x: 7.0,
                y: 8.0,
                z: 9.0,
            };
            print_f64((*m).y as f64);
            (*m).y = 5.0;
            print_f64(v.y as f64);
        }
    }
    #[inline(never)]
    fn array() {
        unsafe {
            let mut v = bb([1.0f32, 2.0, 3.0]);
            let m = (&raw mut v).cast::<f32>();
            v = [7.0, 8.0, 9.0];
            print_f64(*m.add(1) as f64);
            *m.add(1) = 5.0;
            print_f64(v[1] as f64);
        }
    }
    #[inline(never)]
    fn field() {
        unsafe {
            let mut v = bb((
                V3 {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                },
                4u32,
            ));
            let m = (&raw mut v.0).cast::<f32>();
            v.0 = V3 {
                x: 7.0,
                y: 8.0,
                z: 9.0,
            };
            print_f64(*m.add(1) as f64);
            *m.add(1) = 5.0;
            print_f64(v.0.y as f64);
            let m = (&raw mut v).cast::<f32>();
            v = (
                V3 {
                    x: 70.0,
                    y: 80.0,
                    z: 90.0,
                },
                5,
            );
            print_f64(*m.add(1) as f64);
            *m.add(1) = 6.0;
            print_f64(v.0.y as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[
        ("raw", raw),
        ("cast", cast),
        ("array", array),
        ("field", field),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(assigned::CASES);
    run(fields::CASES);
}
