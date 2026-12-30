//! Structs in a row as all that is in them in a row, structs of structs, and what cannot be walked through
//! because the fields are different.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// In a `Vec`, a slice, and one in another.
mod runs {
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
    struct Mat {
        a: V3,
        b: V3,
    }
    #[inline(never)]
    fn runs() {
        unsafe {
            let mut all = bb(vec![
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
            let p = all.as_ptr().cast::<f32>();
            print_f64((0..6).map(|i| *p.add(i) as f64 * (i + 1) as f64).sum());
            let flat = core::slice::from_raw_parts_mut(all.as_mut_ptr().cast::<f32>(), 6);
            flat[3] = 40.0;
            print_f64(all[1].x as f64);
            print_f64(*all.as_ptr().add(1).cast::<f32>().add(1) as f64);
            let mut out = [0f32; 6];
            ptr::copy_nonoverlapping(all.as_ptr().cast::<f32>(), out.as_mut_ptr(), 6);
            print_f64(out[5] as f64);
            ptr::copy_nonoverlapping(
                [9.0f32, 8.0].as_ptr(),
                all.as_mut_ptr().cast::<f32>().add(2),
                2,
            );
            print_f64((all[0].z + all[1].x) as f64);
            print_bool(all.as_ptr().cast::<f32>().add(3) == all.as_ptr().add(1).cast::<f32>());
            print_usize(
                all.as_ptr()
                    .add(1)
                    .cast::<f32>()
                    .offset_from(all.as_ptr().cast::<f32>()) as usize,
            );
            let mut t = bb(Mat {
                a: V3 {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                },
                b: V3 {
                    x: 4.0,
                    y: 5.0,
                    z: 6.0,
                },
            });
            let p = (&raw mut t).cast::<f32>();
            print_f64((0..6).map(|i| *p.add(i) as f64 * (i + 1) as f64).sum());
            *p.add(4) = 50.0;
            print_f64(t.b.y as f64);
            let vs = (&raw mut t).cast::<V3>();
            print_f64((*vs.add(1)).z as f64);
            (*vs.add(1)).z = 60.0;
            *vs = V3 {
                x: 0.0,
                y: 1.0,
                z: 2.0,
            };
            print_f64((t.a.y + t.b.z) as f64);
            let inner = (&raw const t.b).cast::<f32>();
            print_f64(*inner.add(2) as f64);
            print_bool(inner.add(1) == p.add(4));
            let nested = bb([[V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }; 2]; 2]);
            let q = nested.as_ptr().cast::<f32>();
            print_f64(*q.add(10) as f64);
        }
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Ff {
        m: f32,
        n: f32,
        k: f32,
    }
    #[inline(never)]
    fn inside() {
        unsafe {
            #[repr(C)]
            struct Holder {
                id: u64,
                at: V3,
                arr: [V3; 2],
            }
            let mut h = bb(Holder {
                id: 3,
                at: V3 {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                },
                arr: [V3 {
                    x: 4.0,
                    y: 5.0,
                    z: 6.0,
                }; 2],
            });
            let p = (&raw mut h.at).cast::<f32>();
            *p.add(2) *= 2.0;
            print_f64(h.at.z as f64);
            let q = h.arr.as_mut_ptr().cast::<f32>();
            *q.add(4) = 1.5;
            print_f64(h.arr[1].y as f64);
            print_u64(h.id);
            let b = Box::new(bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }));
            let raw = Box::into_raw(b);
            print_f64(*raw.cast::<f32>().add(1) as f64);
            drop(Box::from_raw(raw));
            let rc = Rc::new(bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }));
            let p = Rc::as_ptr(&rc).cast::<f32>();
            print_f64(*p.add(2) as f64);
            let c = RefCell::new(bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }));
            {
                let mut m = c.borrow_mut();
                let p = (&raw mut *m).cast::<f32>();
                *p.add(1) = 22.0;
            }
            print_f64(c.borrow().y as f64);
            let v: V3 = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            let k: &Ff = &*(&raw const v).cast();
            let p = (k as *const Ff).cast::<f32>();
            print_f64(*p.add(1) as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[("runs", runs), ("inside", inside)];
}

/// Fields that are no numbers, or different ones.
mod others {
    use super::*;
    use core::hint::black_box as bb;

    #[repr(C)]
    #[derive(Clone, PartialEq, Debug)]
    struct Two {
        a: String,
        b: String,
    }
    #[repr(C)]
    struct Refs<'a> {
        a: &'a u32,
        b: &'a u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Big {
        a: u64,
        b: u64,
    }
    #[repr(C)]
    struct Mixed {
        a: u32,
        b: u32,
        c: f32,
    }
    #[inline(never)]
    fn others() {
        unsafe {
            let t = bb(Two {
                a: "one".to_owned(),
                b: "two".to_owned(),
            });
            let p = (&raw const t).cast::<String>();
            print_str(&*p.add(1));
            let s = core::slice::from_raw_parts(p, 2);
            print_str(&s.concat());
            let (one, two) = (1, 2);
            let r = bb(Refs { a: &one, b: &two });
            let p = (&raw const r).cast::<&u32>();
            print_u32(**p.add(1));
            let mut b = bb(Big { a: 1, b: 2 });
            let p = (&raw mut b).cast::<u64>();
            *p.add(1) = 1 << 50;
            print_u64(b.b);
            let mut tup = bb((1u32, 2u32, 3u32));
            let p = (&raw mut tup).cast::<u32>();
            print_u32(*p.add(2) + *p);
            let m = bb(Mixed { a: 1, b: 2, c: 3.0 });
            let p = (&raw const m).cast::<u32>();
            print_u32(*p.add(1));
            print_f64(m.c as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[("others", others)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(runs::CASES);
    run(others::CASES);
}
