//! Structs whose fields are walked through from the first one, or indexed like an array, as every vector
//! type of a math library does it.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `Index`, `AsRef<[f32; 3]>`, slices and pointer arithmetic.
mod fields {
    use super::*;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct V3 {
        x: f32,
        y: f32,
        z: f32,
    }
    #[inline(never)]
    fn walk() {
        unsafe {
            let v = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            let p = &v as *const V3 as *const f32;
            print_f64(*p as f64);
            print_f64(*p.add(1) as f64);
            print_f64(*p.add(2) as f64);
            print_f64((0..3).map(|i| *p.add(i) as f64).sum());
            print_f64(*p.add(2).sub(1) as f64);
            let end = p.add(3);
            let mut at = p;
            let mut sum = 0.0f32;
            while at != end {
                sum = sum * 10.0 + *at;
                at = at.add(1)
            }
            print_f64(sum as f64);
            print_bool(p.add(1) == &raw const v.y);
            print_bool(&raw const v.z == p.add(2));
            print_bool(p == &raw const v.x);
            print_bool(p.add(1) == &raw const v.x);
            print_usize(p.add(2).offset_from(p) as usize);
            print_usize(p.add(1).addr() - (&raw const v).addr());
            print_usize(p.wrapping_add(2).addr() - p.addr());
        }
    }
    impl core::ops::Index<usize> for V3 {
        type Output = f32;
        fn index(&self, i: usize) -> &f32 {
            assert!(i < 3);
            unsafe { &*(self as *const V3 as *const f32).add(i) }
        }
    }
    impl core::ops::IndexMut<usize> for V3 {
        fn index_mut(&mut self, i: usize) -> &mut f32 {
            assert!(i < 3);
            unsafe { &mut *(self as *mut V3 as *mut f32).add(i) }
        }
    }
    #[inline(never)]
    fn index() {
        unsafe {
            let mut v = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            v[0] = 0.25;
            v[1] += v[0];
            v[2] = v[1] * 2.0;
            print_f64((0..3).map(|i| v[i] as f64 * (i + 1) as f64).sum());
            print_f64(v.z as f64);
            let m = (&raw mut v).cast::<f32>();
            mem::swap(&mut *m, &mut *m.add(2));
            print_f64(v.x as f64);
            ptr::swap(m, m.add(1));
            print_f64(v.x as f64);
            *m.offset(2) += 0.5;
            print_f64(v.z as f64);
            let r = &mut *m.add(1);
            *r += 1.0;
            print_f64(v.y as f64);
            v.y = 50.0;
            print_f64(*m.add(1) as f64);
            *(&raw mut v) = V3 {
                x: 7.0,
                y: 8.0,
                z: 9.0,
            };
            print_f64(v[2] as f64);
            m.add(1).write(80.0);
            print_f64(m.add(1).read() as f64 + v.y as f64);
            m.write_bytes(0, 3);
            print_f64((v.x + v.y + v.z) as f64);
        }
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
    #[inline(never)]
    fn slices() {
        unsafe {
            let mut v = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            let s = core::slice::from_raw_parts(&raw const v as *const f32, 3);
            print_usize(s.len());
            print_f64(s.iter().map(|f| *f as f64).sum());
            let sm = core::slice::from_raw_parts_mut((&raw mut v).cast::<f32>(), 3);
            sm[0] = 7.0;
            sm.reverse();
            print_f64((v.x + v.y * 10.0 + v.z * 100.0) as f64);
            let sm = core::slice::from_raw_parts_mut((&raw mut v).cast::<f32>(), 3);
            for f in sm.iter_mut() {
                *f *= 2.0
            }
            sm.swap(0, 1);
            print_f64((v.x + v.y * 10.0 + v.z * 100.0) as f64);
            sm[1..].fill(4.0);
            print_f64((v.x + v.y * 10.0 + v.z * 100.0) as f64);
            sm.copy_from_slice(&[7.0, 8.0, 9.0]);
            print_f64((v.x + v.y * 10.0 + v.z * 100.0) as f64);
            print_bool(sm == [7.0, 8.0, 9.0]);
            let own = sm.to_vec();
            print_f64(own[2] as f64);
            sm.sort_by(|a, b| b.total_cmp(a));
            print_f64(v.x as f64);
        }
    }
    pub(super) const CASES: &[Case] = &[
        ("walk", walk),
        ("index", index),
        ("arrays", arrays),
        ("slices", slices),
    ];
}

/// From a matrix down to its elements.
mod nested {
    use super::*;
    use core::hint::black_box as bb;
    #[derive(Clone, PartialEq, Debug)]
    struct Nm {
        s: String,
        n: u32,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct P {
        x: i32,
        y: i32,
    }
    struct Loud(u32);
    impl Drop for Loud {
        fn drop(&mut self) {
            print_u32(self.0)
        }
    }
    // Boxes of arrays of arrays.
    #[inline(never)]
    fn nested() {
        let b = bb(Box::new([[1u32, 2], [3, 4], [5, 6]]));
        print_str(&format!("{b:?}"));
        drop(b);
        let b = bb(Box::new([[[1u8; 2]; 3]; 4]));
        print_u32(b[3][2][1] as u32);
        drop(b);
        let b = bb(Box::new([[[[7u64; 2]; 2]; 2]; 2]));
        print_u64(b[1][1][1][1]);
        drop(b);
        let b = bb(Box::new([[P { x: 1, y: 2 }; 2]; 2]));
        print_i32(b[1][1].y);
        drop(b);
        let b = bb(Box::new([
            [
                Nm {
                    s: "a".to_owned(),
                    n: 1,
                },
                Nm {
                    s: "b".to_owned(),
                    n: 2,
                },
            ],
            [
                Nm {
                    s: "c".to_owned(),
                    n: 3,
                },
                Nm {
                    s: "d".to_owned(),
                    n: 4,
                },
            ],
        ]));
        print_str(&b[1][0].s);
        drop(b);
        drop(bb(Box::new([[Loud(1), Loud(2)], [Loud(3), Loud(4)]])));
        drop(bb(Box::new([[[Loud(5)], [Loud(6)]]])));
        let mut b = bb(Box::new([[0f32; 4]; 4]));
        b[2][3] = 1.5;
        for r in b.iter_mut() {
            r[0] += 1.0
        }
        print_f64(b.iter().flatten().map(|v| *v as f64).sum());
        drop(b);
        let v = bb(vec![[[1u16; 2]; 2]; 3]);
        let s: Box<[[[u16; 2]; 2]]> = v.into_boxed_slice();
        print_usize(s.as_flattened().as_flattened().len());
        drop(s);
        let b = bb(Box::new([[1u32, 2], [3, 4]]));
        let r = Box::into_raw(b);
        unsafe {
            print_u32((*r)[1][0]);
            let f = r.cast::<u32>();
            *f.add(3) = 40;
            print_u32((*r)[1][1]);
            drop(Box::from_raw(r));
        }
        let o = bb(Some(Box::new([[0u8; 3]; 3])));
        print_bool(o.is_some());
        drop(o);
        let b: Box<dyn core::any::Any> = Box::new([[5u32; 2]; 2]);
        print_u32(b.downcast_ref::<[[u32; 2]; 2]>().unwrap()[1][1]);
        drop(b);
        let v: Vec<Box<[[u8; 2]; 2]>> = bb((0..3).map(|i| Box::new([[i; 2]; 2])).collect());
        print_u32(v.iter().map(|b| b[1][1] as u32).sum());
        drop(v);
        let b: Box<[[u32; 2]]> = Box::new([[1, 2], [3, 4], [5, 6]]);
        print_u32(b.iter().map(|r| r[1]).sum());
        drop(b);
        let v = bb(vec![[[1u8, 2], [3, 4]], [[5, 6], [7, 8]]])
            .into_flattened()
            .into_flattened();
        print_str(&format!("{v:?}"));
        drop(v);
        let r = Rc::new([[1u32, 2], [3, 4]]);
        print_u32(r[1][1]);
        drop(r);
        let b = bb(Box::new([[1u32, 2], [3, 4]]));
        let c = *b;
        print_u32(c[0][1]);
        let b = Box::new([[[1u32; 2]; 2]; 2]);
        let t = *bb(b);
        print_u32(t[1][1][1]);
        let e = bb(Box::new([[0u32; 0]; 3]));
        drop(e);
        let e = bb(Box::new([[0u32; 3]; 0]));
        drop(e);
        let e = bb(Box::new([[(); 3]; 2]));
        drop(e);
    }
    // References that are transmuted.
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
    #[repr(transparent)]
    struct Tr(Sz);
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
            print_str(&format!("{s:?}"));
            let v: &V2 = mem::transmute::<&Sz, &V2>(bb(&s));
            print_bool(*v == V2 { x: 6.0, y: 9.0 });
            let r = bb(Rc4 {
                at: V2 { x: 1.0, y: 2.0 },
                size: Sz { w: 3.0, h: 4.0 },
            });
            let f: &Fr = mem::transmute(&r);
            print_f64((f.lo.w * 10.0 + f.hi.y) as f64);
            let v: &V2 = mem::transmute(&r.size);
            print_f64(v.y as f64);
            let t: &Tr = mem::transmute(&s);
            print_f64(t.0.w as f64);
            let back: &Sz = mem::transmute(t);
            print_f64(back.h as f64);
            let list = bb(vec![Sz { w: 1.0, h: 2.0 }, Sz { w: 3.0, h: 4.0 }]);
            let vs: &[V2] = mem::transmute::<&[Sz], &[V2]>(&list);
            print_f64(vs.iter().map(|v| (v.x * v.y) as f64).sum());
            let arr = bb([Sz { w: 1.0, h: 2.0 }; 2]);
            let va: &[V2; 2] = mem::transmute(&arr);
            print_f64(va[1].y as f64);
            let p: *const V2 = mem::transmute(&s);
            print_f64((*p).y as f64);
            let p: &V2 = mem::transmute(&raw const s);
            print_f64(p.x as f64);
            let b: Box<V2> = mem::transmute(Box::new(Sz { w: 7.0, h: 8.0 }));
            print_f64(b.y as f64);
            let o: Option<&V2> = mem::transmute(Some(&s));
            print_f64(o.unwrap().x as f64);
            let c = Cell::new(Sz { w: 1.0, h: 1.0 });
            let cv: &Cell<V2> = mem::transmute(&c);
            cv.set(V2 { x: 2.0, y: 3.0 });
            print_f64(c.get().h as f64);
            let v: V2 = mem::transmute(s);
            print_f64(v.x as f64);
            let n: &[f32; 2] = mem::transmute(&s);
            print_f64(n[1] as f64);
            let u: &u32 = mem::transmute(&1.0f32);
            print_u32(*u);
            #[inline(never)]
            fn read(v: &V2) -> f32 {
                v.x * 100.0 + v.y
            }
            print_f64(read(mem::transmute(&s)) as f64);
            #[inline(never)]
            fn write(v: &mut V2) {
                v.y -= 1.0;
                mem::swap(&mut v.x, &mut v.y)
            }
            write(mem::transmute(&mut s));
            print_str(&format!("{s:?}"));
            let m = bb(MaybeUninit::<Sz>::new(s));
            let r: &V2 = mem::transmute(m.assume_init_ref());
            print_f64(r.x as f64);
        }
    }
    // A struct of equal fields, walked from the first of them.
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
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Rgba {
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    }
    #[repr(C)]
    struct Ptrs<'a> {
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
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Mix {
        head: [f32; 2],
        tail: V3,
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
    impl core::ops::Index<usize> for V3 {
        type Output = f32;
        fn index(&self, i: usize) -> &f32 {
            assert!(i < 3);
            unsafe { &*(self as *const V3 as *const f32).add(i) }
        }
    }
    impl core::ops::IndexMut<usize> for V3 {
        fn index_mut(&mut self, i: usize) -> &mut f32 {
            assert!(i < 3);
            unsafe { &mut *(self as *mut V3 as *mut f32).add(i) }
        }
    }
    #[inline(never)]
    fn walk() {
        unsafe {
            let mut v = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            let p = &raw const v as *const f32;
            print_f64(*p as f64);
            print_f64(*p.add(1) as f64);
            print_f64(*p.add(2) as f64);
            let s = core::slice::from_raw_parts(p, 3);
            print_usize(s.len());
            print_f64(s.iter().map(|f| *f as f64).sum());
            print_str(&format!("{s:?}"));
            let m = (&raw mut v).cast::<f32>();
            *m.add(1) = 20.0;
            *m.offset(2) += 0.5;
            print_str(&format!("{v:?}"));
            print_f64(*m.add(2).sub(1) as f64);
            print_bool(m.add(1) == &raw mut v.y);
            print_usize(m.add(2).offset_from(m) as usize);
            let sm = core::slice::from_raw_parts_mut(m, 3);
            sm[0] = 7.0;
            sm.reverse();
            print_str(&format!("{v:?}"));
            sm.sort_by(|a, b| a.total_cmp(b));
            print_str(&format!("{v:?}"));
            print_f64(v.as_ref()[1] as f64);
            v.as_mut()[2] = -1.0;
            print_f64(v[2] as f64);
            v[0] = 0.25;
            v[1] += v[0];
            print_str(&format!("{v:?}"));
            for f in v.as_mut() {
                *f *= 2.0
            }
            print_str(&format!("{v:?}"));
            let [a, b, c] = *v.as_ref();
            print_f64((a + b + c) as f64);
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
            let rows = &*(&raw const t).cast::<[[f32; 3]; 2]>();
            print_f64(rows[1][1] as f64);
            let vs = core::slice::from_raw_parts((&raw const t).cast::<V3>(), 2);
            print_f64(vs[1].z as f64);
            print_f64((*(&raw const t.b).cast::<f32>().sub(1)) as f64);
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
            let flat = core::slice::from_raw_parts_mut(all.as_mut_ptr().cast::<f32>(), 6);
            flat[3] = 40.0;
            flat.rotate_left(1);
            print_str(&format!("{all:?}"));
            let mut out = [0f32; 6];
            ptr::copy_nonoverlapping(all.as_ptr().cast::<f32>(), out.as_mut_ptr(), 6);
            print_str(&format!("{out:?}"));
            ptr::copy_nonoverlapping([9f32; 4].as_ptr(), all.as_mut_ptr().cast::<f32>().add(1), 4);
            print_str(&format!("{all:?}"));
        }
    }
    #[inline(never)]
    fn kinds() {
        unsafe {
            let mut c = bb(Rgba {
                r: 1,
                g: 2,
                b: 3,
                a: 4,
            });
            let p = (&raw mut c).cast::<u8>();
            print_u32((0..4).fold(0, |n, i| n * 10 + *p.add(i) as u32));
            *p.add(3) = 255;
            print_str(&format!("{c:?}"));
            let s = core::slice::from_raw_parts_mut(p, 4);
            s[1..3].fill(9);
            print_str(&format!("{c:?}"));
            print_u32(*(&raw const c).cast::<u32>());
            let w: u32 = mem::transmute(c);
            print_u32(w);
            *(&raw mut c).cast::<u32>() = 0x01020304;
            print_str(&format!("{c:?}"));
            let mut px = bb(vec![
                Rgba {
                    r: 1,
                    g: 2,
                    b: 3,
                    a: 4
                };
                3
            ]);
            let flat = core::slice::from_raw_parts_mut(px.as_mut_ptr().cast::<u8>(), 12);
            for (i, b) in flat.iter_mut().enumerate() {
                *b = i as u8
            }
            print_str(&format!("{px:?}"));
            let (one, two) = (1, 2);
            let r = bb(Ptrs { a: &one, b: &two });
            let p = (&raw const r).cast::<&u32>();
            print_u32(**p.add(1));
            let mut b = bb(Big { a: 1, b: 2 });
            let p = (&raw mut b).cast::<u64>();
            *p.add(1) = 1 << 50;
            print_u64(b.b);
            print_u64(core::slice::from_raw_parts(p, 2).iter().sum());
            let mut m = bb(Mix {
                head: [1.0, 2.0],
                tail: V3 {
                    x: 3.0,
                    y: 4.0,
                    z: 5.0,
                },
            });
            let p = (&raw mut m).cast::<f32>();
            print_f64((0..5).map(|i| *p.add(i) as f64 * (i * i + 1) as f64).sum());
            *p.add(3) = 44.0;
            print_f64(m.tail.y as f64);
            let f = &raw mut m.head[1];
            *f = 22.0;
            print_f64(*p.add(1) as f64);
            let mut tup = bb((1u32, 2u32, 3u32));
            let p = (&raw mut tup).cast::<u32>();
            print_u32(*p.add(2) + *p);
            let i = bb(V3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            });
            print_u32(*(&raw const i).cast::<u32>().add(1));
            let it = core::slice::from_raw_parts((&raw const i).cast::<u8>(), 12);
            print_u32(it[7] as u32);
        }
    }
    pub(super) const CASES: &[Case] = &[("walk", walk)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(fields::CASES);
    run(nested::CASES);
}
