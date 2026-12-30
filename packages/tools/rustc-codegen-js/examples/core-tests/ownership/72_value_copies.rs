//! A `Copy` value has a life of its own: what is written into the original does not show in the copy, at
//! any depth, in functions that touch linear memory and in ones that do not.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `Wd` is read through a union, so whoever takes one touches linear memory.
mod copies {
    use super::*;
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Inn {
        a: [u32; 2],
        n: u32,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Outr {
        x: u32,
        i: Inn,
        t: (u32, [u8; 2]),
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Sh {
        P(Inn),
        Q { v: [u32; 2] },
        E,
    }
    #[derive(Clone, Copy)]
    struct Rfs<'a> {
        r: &'a Cell<u32>,
        a: [u32; 2],
        s: &'a [u32],
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Wd {
        b: u32,
        c: u32,
    }
    union Uw {
        w: Wd,
        by: [u8; 8],
    }
    #[inline(never)]
    fn sum(w: &Wd) -> u32 {
        let u = Uw { w: *w };
        unsafe { u.by.iter().map(|b| *b as u32).sum() }
    }
    #[inline(never)]
    fn f1(w: &Wd, o: Outr) -> u32 {
        let mut p = o;
        let q = p;
        p.i.a[0] += sum(w);
        p.x += 1;
        p.t.1[1] = 9;
        print_u32(q.i.a[0]);
        print_u32(q.x);
        print_u32(q.t.1[1] as u32);
        print_u32(p.i.a[0]);
        p.i.a[1] + q.i.a[1]
    }
    fn local() {
        let w = Wd { b: 1, c: 2 };
        let o = Outr {
            x: 5,
            i: Inn { a: [10, 20], n: 1 },
            t: (3, [4, 5]),
        };
        print_u32(f1(&w, o));
        print_u32(o.i.a[0]);
        print_u32(o.x)
    }

    #[inline(never)]
    fn f2(w: &Wd, o: &mut Outr) -> u32 {
        let keep = *o;
        o.i.a[0] += sum(w);
        o.t.1[0] = 77;
        let k2 = o.i;
        o.i.a[1] = 1000;
        print_u32(keep.i.a[0]);
        print_u32(keep.t.1[0] as u32);
        print_u32(k2.a[1]);
        keep.x + o.i.a[0]
    }
    fn deref() {
        let w = Wd { b: 1, c: 2 };
        let mut o = Outr {
            x: 5,
            i: Inn { a: [10, 20], n: 1 },
            t: (3, [4, 5]),
        };
        print_u32(f2(&w, &mut o));
        print_u32(o.t.1[0] as u32);
        print_u32(o.i.a[1])
    }

    #[inline(never)]
    fn f3(w: &Wd, s: Sh) -> u32 {
        let mut t = s;
        let k = t;
        match &mut t {
            Sh::P(i) => i.a[0] += sum(w),
            Sh::Q { v } => v[1] = sum(w),
            Sh::E => {}
        }
        print_bool(t == k);
        print_bool(s == k);
        match k {
            Sh::P(i) => i.a[0],
            Sh::Q { v } => v[1],
            Sh::E => 7,
        }
    }
    fn enums() {
        let w = Wd { b: 1, c: 2 };
        print_u32(f3(&w, Sh::P(Inn { a: [1, 2], n: 3 })));
        print_u32(f3(&w, Sh::Q { v: [4, 5] }));
        print_u32(f3(&w, Sh::E));
    }

    #[inline(never)]
    fn f4<'a>(w: &Wd, r: Rfs<'a>) -> Rfs<'a> {
        let mut s = r;
        s.a[0] = sum(w);
        s.r.set(s.r.get() + 1);
        print_u32(r.a[0]);
        print_u32(r.r.get());
        print_u32(r.s[0] + s.s[1]);
        s
    }
    fn refs() {
        let w = Wd { b: 1, c: 2 };
        let c = Cell::new(40);
        let d = [7, 8];
        let r = Rfs {
            r: &c,
            a: [1, 2],
            s: &d,
        };
        let s = f4(&w, r);
        print_u32(s.a[0]);
        print_u32(r.a[0]);
        print_u32(c.get());
        print_bool(core::ptr::eq(s.r, r.r))
    }

    #[inline(never)]
    fn f5(w: &Wd, g: [[u32; 2]; 2]) -> u32 {
        let mut h = g;
        let k = h;
        h[1][0] = sum(w);
        let row = h[0];
        h[0][0] = 99;
        let grid = [row; 2];
        let mut g2 = grid;
        g2[0][1] = 5;
        print_u32(k[1][0]);
        print_u32(row[0]);
        print_u32(grid[0][1]);
        g2[1][1] + h[1][0]
    }
    fn arrays() {
        let w = Wd { b: 1, c: 2 };
        print_u32(f5(&w, [[1, 2], [3, 4]]))
    }

    #[inline(never)]
    fn f6(w: &Wd, t: (Inn, u32)) -> (Inn, Inn) {
        let (mut a, n) = t;
        let b = t.0;
        a.a[0] = n + sum(w);
        let pair = (a, a);
        let mut p2 = pair;
        p2.0.a[1] = 50;
        print_u32(p2.1.a[1]);
        print_u32(pair.0.a[1]);
        print_u32(b.a[0]);
        (p2.0, b)
    }
    fn tuple() {
        let w = Wd { b: 1, c: 2 };
        let (a, b) = f6(&w, (Inn { a: [1, 2], n: 3 }, 9));
        print_u32(a.a[0]);
        print_u32(a.a[1]);
        print_u32(b.a[0])
    }

    #[inline(never)]
    fn f7(w: &Wd, o: Outr) -> u32 {
        let mut n = sum(w);
        let mut f = move |k: u32| {
            let mut c = o;
            c.i.a[0] += k;
            n += c.i.a[0];
            n + o.i.a[0]
        };
        let a = f(1);
        let mut g = f;
        let b = g(1);
        print_u32(b);
        print_u32(f(1));
        a
    }
    fn closure() {
        let w = Wd { b: 1, c: 2 };
        print_u32(f7(
            &w,
            Outr {
                x: 5,
                i: Inn { a: [10, 20], n: 1 },
                t: (3, [4, 5]),
            },
        ))
    }

    #[inline(never)]
    fn take(mut o: Outr) -> u32 {
        o.i.a[0] = 0;
        o.x = 0;
        o.t.1[0] = 0;
        o.i.n
    }
    #[inline(never)]
    fn f8(w: &Wd, o: Outr) -> u32 {
        let n = take(o) + take(o);
        print_u32(o.i.a[0]);
        print_u32(o.x);
        n + sum(w) + o.t.1[0] as u32
    }
    fn args() {
        let w = Wd { b: 1, c: 2 };
        print_u32(f8(
            &w,
            Outr {
                x: 5,
                i: Inn { a: [10, 20], n: 1 },
                t: (3, [4, 5]),
            },
        ))
    }

    #[inline(never)]
    fn f9(w: &Wd, n: [bool; 2], c: [u32; 3]) -> u32 {
        let mut s = sum(w);
        for a in n {
            for b in n {
                s = s * 3 + (a & b) as u32 + 2 * (a | b) as u32
            }
        }
        for x in c {
            for y in c {
                s = s.wrapping_mul(5).wrapping_add(x ^ y)
            }
        }
        s
    }
    fn iter() {
        let w = Wd { b: 1, c: 2 };
        print_u32(f9(&w, [false, true], [1, 2, 3]))
    }

    struct Holdr {
        w: Wd,
        k: u32,
    }
    #[inline(never)]
    fn hold(w: Wd, k: u32) -> Holdr {
        print_u32(sum(&w));
        Holdr { w, k }
    }
    #[inline(never)]
    fn f10(h: &mut Holdr) -> Wd {
        let old = h.w;
        h.w.b = 90;
        let mut o2 = old;
        o2.c = 5;
        print_u32(h.w.c);
        print_u32(old.c);
        print_u32(sum(&h.w));
        o2
    }
    fn hold_case() {
        let mut h = hold(Wd { b: 1, c: 2 }, 3);
        let mut h2 = hold(Wd { b: 6, c: 7 }, 8);
        let o = f10(&mut h);
        print_u32(o.b);
        print_u32(o.c);
        h2.w.c = h.w.b + h.k;
        print_u32(h2.w.b + h2.w.c + h2.k);
        print_u32(h.w.b);
        let mut v = vec![hold(o, 1), h, h2];
        v[1].w.c += 1;
        let l = v.pop().unwrap();
        print_u32(l.w.c);
        print_u32(v[1].w.c);
        print_u32(sum(&v[0].w))
    }

    #[inline(never)]
    fn f11(w: &Wd, o: Option<Outr>, r: Result<Inn, [u32; 2]>) -> u32 {
        let mut a = o;
        let b = a;
        if let Some(x) = a.as_mut() {
            x.i.a[0] = sum(w);
            x.t.1[0] = 1
        }
        let mut q = r;
        let q0 = q;
        if let Err(e) = &mut q {
            e[0] = 70
        }
        print_u32(b.map_or(0, |b| b.i.a[0] + b.t.1[0] as u32));
        print_u32(q0.map_or_else(|e| e[0], |i| i.a[0]));
        a.unwrap().i.a[0]
    }
    fn option() {
        let w = Wd { b: 1, c: 2 };
        print_u32(f11(
            &w,
            Some(Outr {
                x: 5,
                i: Inn { a: [10, 20], n: 1 },
                t: (3, [4, 5]),
            }),
            Err([6, 7]),
        ))
    }

    struct Mv {
        a: [u32; 2],
        n: u32,
    }
    #[inline(never)]
    fn m1(k: u32, b: &mut Box<Mv>, s: &mut Mv, r: &mut Box<[Mv; 2]>) -> (Mv, Mv, [Mv; 2]) {
        let old = core::mem::replace(&mut **b, Mv { a: [k, 1], n: 2 });
        b.a[1] = 7;
        let o2 = core::mem::replace(s, Mv { a: [k, 3], n: 4 });
        s.a[1] = 8;
        let o3 = core::mem::replace(&mut **r, [Mv { a: [k, 5], n: 6 }, Mv { a: [k, 6], n: 7 }]);
        r[0].a[1] = 9;
        (old, o2, o3)
    }
    #[inline(never)]
    fn m2(k: u32, mut b: Box<Mv>, mut r: Box<[Mv; 2]>) -> (Mv, [Mv; 2], u32) {
        let old = *b;
        *b = Mv { a: [k, 1], n: 2 };
        b.a[0] += 1;
        let o3 = *r;
        *r = [Mv { a: [k, 5], n: 6 }, Mv { a: [k, 6], n: 7 }];
        r[1].a[0] += 2;
        (old, o3, b.a[0] + r[1].a[0] + b.n + r[0].n)
    }
    fn show_mv(m: &Mv) {
        print_u32(m.a[0]);
        print_u32(m.a[1]);
        print_u32(m.n)
    }
    fn moves(k: u32) {
        let mv = |i| Mv {
            a: [i, i + 1],
            n: i + 2,
        };
        let mut b = Box::new(mv(10));
        let mut s = mv(20);
        let mut r = Box::new([mv(30), mv(40)]);
        let (x, y, z) = m1(k, &mut b, &mut s, &mut r);
        for m in [&x, &y, &z[0], &z[1], &*b, &s, &r[0], &r[1]] {
            show_mv(m)
        }
        let (x, z, n) = m2(k, b, r);
        for m in [&x, &z[0], &z[1]] {
            show_mv(m)
        }
        print_u32(n)
    }
    fn moves_case() {
        moves(sum(&Wd { b: 1, c: 2 }))
    }

    fn moves_of_objects() {
        moves(3)
    }

    #[inline(never)]
    fn b1(k: u32, w: &Wd) -> (Mv, Mv, u32) {
        let k = k + sum(w);
        let mut b = Box::new(Mv { a: [k, 1], n: 2 });
        let old = *b;
        b = Box::new(Mv { a: [k, 4], n: 5 });
        let mut v = [Some(Mv { a: [k, 9], n: 1 }), None];
        let t = v[0].take();
        v[1] = t;
        v.swap(0, 1);
        let mut q = v[0].take().unwrap();
        q.a[1] += 1;
        let l = b.a[1];
        (old, q, l + v.iter().flatten().count() as u32)
    }
    fn boxes() {
        let (a, b, n) = b1(1, &Wd { b: 1, c: 2 });
        show_mv(&a);
        show_mv(&b);
        print_u32(n)
    }

    #[inline(never)]
    fn wc(mut w: Wd) -> u32 {
        w.b += 1;
        w.c += 1;
        sum(&w)
    }
    #[inline(never)]
    fn b2(w: Wd, v: [Wd; 2]) -> u32 {
        let n = wc(w) + wc(w);
        let mut u = v;
        let k = u;
        u[0].b = 50;
        let g = (u, w);
        let mut h = g;
        h.0[1].c = 60;
        h.1.b = 70;
        print_u32(sum(&k[0]));
        print_u32(sum(&g.0[1]));
        print_u32(sum(&h.0[1]));
        print_u32(sum(&g.1));
        n + sum(&v[0]) + sum(&w)
    }
    fn linear() {
        print_u32(b2(
            Wd { b: 1, c: 2 },
            [Wd { b: 3, c: 4 }, Wd { b: 5, c: 6 }],
        ))
    }

    #[derive(Clone, Copy)]
    enum Many<'a> {
        A,
        B,
        C,
        D,
        E,
        F,
        G,
        H,
        I,
        Deep([[u32; 2]; 2], &'a Cell<u32>),
        J(u32),
    }
    #[inline(never)]
    fn many<'a>(k: u32, m: Many<'a>) -> u32 {
        let mut a = m;
        let b = a;
        if let Many::Deep(g, c) = &mut a {
            g[1][0] = k;
            c.set(k)
        }
        match b {
            Many::Deep(g, c) => g[1][0] + 100 * c.get(),
            Many::J(n) => n,
            Many::A | Many::B | Many::C => 1,
            _ => 2,
        }
    }
    fn manies(k: u32) {
        let c = Cell::new(9);
        for m in [
            Many::A,
            Many::D,
            Many::E,
            Many::F,
            Many::G,
            Many::H,
            Many::I,
            Many::B,
            Many::C,
            Many::J(5),
            Many::Deep([[1, 2], [3, 4]], &c),
        ] {
            print_u32(many(k, m))
        }
    }
    #[inline(never)]
    fn lmany<'a>(w: &Wd, m: Many<'a>) -> u32 {
        let k = sum(w);
        let mut a = m;
        let b = a;
        if let Many::Deep(g, c) = &mut a {
            g[1][0] = k + 1;
            c.set(k)
        }
        match b {
            Many::Deep(g, c) => g[1][0] + 100 * c.get(),
            _ => 0,
        }
    }
    fn many_case() {
        manies(3);
        let c = Cell::new(9);
        print_u32(lmany(&Wd { b: 1, c: 2 }, Many::Deep([[1, 2], [3, 4]], &c)))
    }

    pub(super) const CASES: &[Case] = &[
        ("local", local),
        ("deref", deref),
        ("enums", enums),
        ("refs", refs),
        ("arrays", arrays),
        ("tuple", tuple),
        ("closure", closure),
        ("args", args),
        ("iter", iter),
        ("hold_case", hold_case),
        ("option", option),
        ("moves_case", moves_case),
        ("moves_of_objects", moves_of_objects),
        ("boxes", boxes),
        ("linear", linear),
        ("many_case", many_case),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(copies::CASES);
}
