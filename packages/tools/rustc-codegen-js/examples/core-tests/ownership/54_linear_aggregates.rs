//! Structs in linear memory with fields of every sort: atomics, closures, boxes, strings, nested
//! enums, and elements with a `Drop`.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// See the file header.
mod aggregates {
    use super::*;

    use core::sync::atomic::{AtomicBool, AtomicI64, AtomicPtr, AtomicU32, Ordering::SeqCst};
    #[repr(C)]
    struct At {
        pair: Pair,
        a: AtomicU32,
        b: AtomicBool,
        c: AtomicI64,
        p: AtomicPtr<u32>,
    }
    #[inline(never)]
    fn at(x: &At, y: &mut u32) {
        x.a.fetch_add(5, SeqCst);
        print_bool(x.b.swap(false, SeqCst));
        print_i64(x.c.fetch_sub(9, SeqCst));
        x.p.store(y, SeqCst);
        unsafe {
            *x.p.load(SeqCst) += 1;
        }
    }
    fn atomics() {
        let x = At {
            pair: bytes(),
            a: AtomicU32::new(1),
            b: AtomicBool::new(true),
            c: AtomicI64::new(1 << 40),
            p: AtomicPtr::new(ptr::null_mut()),
        };
        let mut y = 7;
        print_bool(x.p.load(SeqCst).is_null());
        at(&x, &mut y);
        print_u32(y);
        print_u32(x.a.load(SeqCst));
        print_bool(x.b.load(SeqCst));
        print_i64(x.c.into_inner());
    }

    fn from_ptr() {
        let mut l = nums([1u32, 2]);
        unsafe {
            AtomicU32::from_ptr(&raw mut l.nums[1]).fetch_add(40, SeqCst);
        }
        print_u32(l.nums[1]);
        let mut j = [1u32, 2];
        unsafe {
            AtomicU32::from_ptr(&raw mut j[0]).fetch_add(40, SeqCst);
        }
        print_u32(j[0]);
    }

    #[inline(never)]
    fn pairs(p: &mut [Pair]) -> i32 {
        p.reverse();
        p[0].1 += 100;
        if let [a, .., z] = p {
            mem::swap(a, z);
        }
        if let Some(l) = p.last_mut() {
            l.0 = -5;
        }
        p.iter().map(|x| x.0 + x.1).sum()
    }
    fn pairs_case() {
        let mut v = vec![bytes(), Pair(1, 2), Pair(3, 4)];
        print_i32(pairs(&mut v));
        print_i32(v[2].0);
        print_i32(v[0].1);
        let mut a = [Pair(9, 9), bytes()];
        print_i32(pairs(&mut a));
        let b: Box<[Pair]> = v.into();
        print_i32(b.iter().map(|p| p.1).max().unwrap());
        let mut w = b.into_vec();
        w.retain(|p| p.0 != -5);
        w.insert(1, Pair(8, 8));
        w.truncate(2);
        print_usize(w.len());
        print_i32(w[1].0);
        w.sort_by_key(|p| -p.0);
        print_i32(w[0].0);
    }

    #[inline(never)]
    fn pun(p: &[Pair]) -> &[i32] {
        unsafe { core::slice::from_raw_parts(p.as_ptr() as *const i32, p.len() * 2) }
    }
    #[inline(never)]
    fn pun_mut(p: &mut [Pair]) -> &mut [i32] {
        unsafe { core::slice::from_raw_parts_mut(p.as_mut_ptr().cast(), p.len() * 2) }
    }
    fn pun_case() {
        let mut v = vec![Pair(1, 2), bytes()];
        print_i32(pun(&v).iter().sum());
        {
            let s = pun_mut(&mut v);
            s[1] = 50;
            s.swap(0, 3);
            s[2..].fill(6);
        }
        print_i32(v[0].0 * 100 + v[0].1);
        print_i32(v[1].0 * 10 + v[1].1);
        let f = unsafe { &*(pun(&v) as *const [i32] as *const [f32]) };
        print_u32(f[0].to_bits());
    }

    struct D(u32);
    impl Drop for D {
        fn drop(&mut self) {
            print_u32(self.0)
        }
    }
    #[repr(C)]
    struct Dd<T: ?Sized> {
        pair: Pair,
        d: D,
        tail: T,
    }
    fn drops() {
        {
            let _b: Box<Dd<[D]>> = Box::new(Dd {
                pair: bytes(),
                d: D(1),
                tail: [D(2), D(3)],
            });
        }
        print_u32(0);
        {
            let r: Rc<Dd<[D]>> = Rc::new(Dd {
                pair: bytes(),
                d: D(4),
                tail: [D(5)],
            });
            let s = r.clone();
            drop(r);
            print_u32(9);
            drop(s);
        }
        let l = nums([const { ManuallyDrop::new(D(7)) }; 2]);
        mem::forget(l);
        let v: Vec<D> = vec![D(10), D(11)];
        let mut it = v.into_iter();
        drop(it.next());
        print_u32(99);
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    #[repr(C)]
    struct Mix {
        a: u8,
        b: u16,
        c: Option<bool>,
        d: f32,
        e: [i16; 2],
        f: char,
        g: u64,
    }
    #[repr(C)]
    struct MixLin {
        pair: Pair,
        m: Mix,
        n: [Mix; 2],
    }
    #[inline(never)]
    fn mix(x: &mut MixLin) {
        x.m.e[1] = -7;
        x.n[1] = x.m;
        x.n[0].c = None;
        mem::swap(&mut x.m.d, &mut x.n[0].d);
        let r = &mut x.n[1].e;
        r.swap(0, 1);
        let p = &raw mut x.m.b;
        unsafe {
            p.write(p.read() + 1);
        }
        let q = &raw const x.m.c;
        print_bool(unsafe { (*q).is_some() });
    }
    fn mix_case() {
        let m = Mix {
            a: 1,
            b: 2,
            c: Some(true),
            d: 1.5,
            e: [3, 4],
            f: 'é',
            g: 1 << 50,
        };
        let mut x = MixLin {
            pair: bytes(),
            m,
            n: [m, m],
        };
        x.n[0].d = 2.5;
        mix(&mut x);
        print_str(&format!("{:?}", x.m));
        print_str(&format!("{:?}", x.n));
        print_bool(x.m == x.n[1]);
    }

    #[inline(never)]
    fn strs<'a>(l: &mut Nums<&'a str, 3>, o: &'a String) {
        l.nums[0] = o;
        l.nums[1] = &o[1..];
        l.nums[2] = &l.nums[1][..2];
        let r: &mut &'a str = &mut l.nums[0];
        *r = r.trim_end_matches('!');
    }
    fn strs_case() {
        let o = String::from("héllo!");
        let mut l = nums(["", "", ""]);
        strs(&mut l, &o);
        for s in &l.nums {
            print_str(s);
            print_usize(s.len());
        }
        let j: String = l.nums.concat();
        print_usize(j.chars().count());
        print_bool(l.nums.contains(&"h\u{e9}llo"));
        let mut s = l.nums;
        s.sort_by_key(|x| x.len());
        print_str(s[0]);
    }

    #[repr(C)]
    struct Fns<'a> {
        pair: Pair,
        f: fn(i32) -> i32,
        g: &'a dyn Fn(i32) -> i32,
        h: Box<dyn FnMut() -> i32 + 'a>,
        o: Option<fn(i32) -> i32>,
        b: Box<[i32]>,
        s: String,
        v: Vec<Pair>,
    }
    #[inline(never)]
    fn fns(x: &mut Fns) -> i32 {
        x.v.push(Pair(1, 1));
        x.s.push('z');
        x.b[1] += 3;
        (x.f)(1)
            + (x.g)(2)
            + (x.h)()
            + (x.h)()
            + x.o.map_or(0, |f| f(5))
            + x.b[1]
            + x.v.len() as i32
            + x.s.len() as i32
    }
    fn fns_case() {
        let k = 10;
        let mut n = 0;
        {
            let mut x = Fns {
                pair: bytes(),
                f: |x| x + 1,
                g: &move |x| x * k,
                h: Box::new(|| {
                    n += 1;
                    n
                }),
                o: Some(|x| x - 1),
                b: vec![1, 2].into(),
                s: "a".into(),
                v: vec![],
            };
            print_i32(fns(&mut x));
            print_i32(fns(&mut x));
            let Fns { s, v, b, .. } = x;
            print_str(&s);
            print_usize(v.len());
            print_i32(b[1]);
        }
        print_i32(n);
    }

    #[repr(u16)]
    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
    enum Wide16 {
        A = 300,
        B = 2,
        C = 65535,
    }
    #[repr(i64)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Wide64 {
        A = -1,
        B = 1 << 40,
    }
    fn enums() {
        let mut l = nums([Wide16::A, Wide16::C]);
        l.nums.swap(0, 1);
        print_i32(l.nums[0] as i32);
        print_bool(l.nums.contains(&Wide16::A));
        let r = &mut l.nums[1];
        *r = Wide16::B;
        print_str(&format!("{:?}", l.nums));
        print_u32(unsafe { *(&raw const l.nums[0] as *const u16) } as u32);
        let mut l = nums([Wide64::A, Wide64::B]);
        l.nums.reverse();
        print_i64(l.nums[0] as i64);
        print_i64(l.nums[1] as i64);
        print_i64(unsafe { *(&raw const l.nums[1] as *const i64) });
    }

    fn ranges() {
        let l = nums([10u32, 20, 30, 40, 50]);
        let s = &l.nums[..];
        print_u32(s[1..][1..3][1]);
        print_u32(s.get(4).copied().unwrap_or(0) + s.get(5).copied().unwrap_or(1));
        let (a, b, c) = (&s[..2], &s[2..=3], &s[4..]);
        print_usize(a.len() * 100 + b.len() * 10 + c.len());
        print_u32(a[1] + b[1] + c[0]);
        let (f, r) = s.split_first().unwrap();
        let (z, m) = r.split_last().unwrap();
        print_u32(f + z + m[2 - 1]);
        print_u32(s.iter().rev().skip(1).step_by(2).sum());
        print_bool(s.as_ptr_range().contains(&&raw const s[4]));
        print_usize(unsafe { (&raw const s[4]).offset_from(&raw const s[1]) } as usize);
        for w in s.rchunks(2) {
            print_u32(w[0])
        }
    }

    pub(super) const CASES: &[Case] = &[
        ("atomics", atomics),
        ("from_ptr", from_ptr),
        ("pairs_case", pairs_case),
        ("pun_case", pun_case),
        ("drops", drops),
        ("mix_case", mix_case),
        ("strs_case", strs_case),
        ("fns_case", fns_case),
        ("enums", enums),
        ("ranges", ranges),
    ];
}

/// A program that keeps `&str`s in linear memory still iterates over ordinary arrays of them.
mod labels {
    use super::*;
    #[repr(C)]
    struct Labels {
        pair: Pair,
        names: [&'static str; 3],
    }
    #[inline(never)]
    fn mk() -> Labels {
        Labels {
            pair: bytes(),
            names: ["x", "y", "z"],
        }
    }
    #[inline(never)]
    fn join(n: &[&str]) {
        for s in n {
            print_str(s)
        }
    }
    fn uses() {
        let l = mk();
        print_i32(l.pair.0);
        print_str(l.names[1]);
    }

    fn ordinary_iter() {
        let names = ["alpha", "beta", "gamma"];
        for n in names.iter() {
            print_str(n)
        }
    }

    fn ordinary_slice() {
        join(&["alpha", "beta", "gamma"]);
    }

    fn ordinary_two() {
        join(&["alpha", "beta"]);
    }

    fn contains() {
        let names = ["alpha", "beta", "gamma"];
        print_bool(names.contains(&"beta"));
        print_bool(names.contains(&"nope"));
    }

    pub(super) const CASES: &[Case] = &[
        ("uses", uses),
        ("ordinary_iter", ordinary_iter),
        ("ordinary_slice", ordinary_slice),
        ("ordinary_two", ordinary_two),
        ("contains", contains),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(aggregates::CASES);
    run(labels::CASES);
}
