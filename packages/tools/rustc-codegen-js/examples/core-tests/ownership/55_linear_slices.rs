//! The slice algorithms of `core` and `alloc`, over elements of every kind in linear memory.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `algo` changes a slice in place, `each` makes other collections out of it.
mod slices {
    use super::*;

    #[inline(never)]
    fn algo<T: Ord + Copy>(s: &mut [T], show: fn(T)) {
        s.sort();
        for &x in s.iter() {
            show(x)
        }
        s.reverse();
        for x in s.iter().rev() {
            show(*x)
        }
        s.rotate_left(1);
        s.swap(0, 2);
        for w in s.windows(2) {
            print_bool(w[0] < w[1])
        }
        let (a, b) = s.split_at_mut(1);
        mem::swap(&mut a[0], &mut b[0]);
        for c in s.chunks(2) {
            show(c[0]);
            print_usize(c.len())
        }
        show(*s.iter().max().unwrap());
        s.sort_unstable();
        print_bool(s.binary_search(&s[1]).is_ok());
        show(*s.first().unwrap());
        show(*s.last().unwrap());
        s.copy_within(1..3, 0);
        show(s[0]);
        let l = s.len();
        s[l - 1] = s[0];
        s.fill(s[1]);
        show(s[l - 1]);
        print_bool(s.iter().all(|x| *x == s[0]));
    }
    fn u32() {
        let mut l = nums([5u32, 1, 4, 2, 3]);
        algo(&mut l.nums, print_u32);
        print_i32(l.pair.1)
    }

    fn i16() {
        let mut l = nums([5i16, -1, 4, -2, 3]);
        algo(&mut l.nums, |x| print_i32(x as i32))
    }

    fn u64() {
        let mut l = nums([5u64, 1 << 40, 4, 2, 3]);
        algo(&mut l.nums, print_u64)
    }

    fn i128() {
        let mut l = nums([5i128, -(1 << 100), 4, 2, 3]);
        algo(&mut l.nums, |x| print_i64((x >> 60) as i64 ^ x as i64))
    }

    fn str() {
        let mut l = nums(["pear", "apple", "fig", "kiwi", "date"]);
        algo(&mut l.nums, print_str)
    }

    fn bool() {
        let mut l = nums([true, false, true, false, false]);
        algo(&mut l.nums, print_bool)
    }

    fn char() {
        let mut l = nums(['z', 'a', 'é', '😀', 'b']);
        algo(&mut l.nums, |c| print_u32(c as u32))
    }

    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
    enum Dir {
        N,
        E = 5,
        S = -3,
        W,
    }
    fn enums() {
        let mut l = nums([Dir::W, Dir::S, Dir::N, Dir::E, Dir::N]);
        algo(&mut l.nums, |d| print_i32(d as i32));
        print_str(&format!("{:?}", l.nums))
    }

    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
    enum Plain {
        A,
        B,
        C,
    }
    fn plain() {
        let mut l = nums([Plain::C, Plain::A, Plain::B, Plain::C, Plain::A]);
        algo(&mut l.nums, |d| print_i32(d as i32));
        print_str(&format!("{:?}", l.nums))
    }

    fn optbool() {
        let mut l = nums([Some(true), None, Some(false), None, Some(true)]);
        algo(&mut l.nums, |d| {
            print_i32(match d {
                None => -1,
                Some(b) => b as i32,
            })
        });
        if let Some(b) = &mut l.nums[0] {
            *b = !*b;
        }
        print_str(&format!("{:?}", l.nums))
    }

    fn optplain() {
        let mut l = nums([Some(Plain::B), None, Some(Plain::A), None, Some(Plain::C)]);
        algo(&mut l.nums, |d| {
            print_i32(match d {
                None => -1,
                Some(b) => b as i32,
            })
        });
        print_str(&format!("{:?}", l.nums))
    }

    fn slices() {
        let mut l = nums([&[3u16, 4][..], &[1], &[], &[2, 9, 9], &[1, 1]]);
        algo(&mut l.nums, |d| {
            print_usize(d.len() * 10 + d.first().copied().unwrap_or(7) as usize)
        })
    }

    fn refs() {
        let (a, b, c, d, e) = (5u32, 1, 4, 2, 3);
        let mut l = nums([&a, &b, &c, &d, &e]);
        algo(&mut l.nums, |d| print_u32(*d))
    }

    #[inline(never)]
    fn each<T: Clone + PartialEq + core::fmt::Debug + core::hash::Hash>(s: &[T]) {
        let v = s.to_vec();
        print_bool(v == s);
        print_bool(s == &v[..]);
        let b: Box<[T]> = s.into();
        print_bool(*b == *s);
        let mut w = Vec::new();
        w.extend_from_slice(s);
        w.extend(s.iter().cloned());
        w.drain(1..3);
        w.dedup();
        print_usize(w.len());
        print_str(&format!("{:?} {:?}", w, &s[1..]));
        let r: Rc<[T]> = Rc::from(s);
        print_bool(r.contains(&s[2]));
        print_bool(s.starts_with(&v[..2]));
        print_bool(s.iter().eq(v.iter()));
        print_usize(s.iter().position(|x| *x == s[2]).unwrap());
        print_bool(s.concat_ok());
        let j = [s, &v].concat();
        print_usize(j.len());
        let mut h = Fx(7);
        s.hash(&mut h);
        let mut g = Fx(7);
        v.hash(&mut g);
        print_bool(h.0 == g.0);
    }
    trait C {
        fn concat_ok(&self) -> bool;
    }
    impl<T: Clone + PartialEq> C for [T] {
        fn concat_ok(&self) -> bool {
            let (a, b) = self.split_at(1);
            let mut v = a.to_vec();
            v.append(&mut b.to_vec());
            v == self
        }
    }
    use core::hash::Hash as _;
    struct Fx(u64);
    impl core::hash::Hasher for Fx {
        fn finish(&self) -> u64 {
            self.0
        }
        fn write(&mut self, b: &[u8]) {
            for x in b {
                self.0 = (self.0 ^ *x as u64).wrapping_mul(0x100000001b3)
            }
        }
    }
    fn gen_u32() {
        each(&nums([5u32, 1, 4, 4]).nums)
    }

    fn gen_u8() {
        each(&nums([5u8, 1, 4, 4]).nums)
    }

    fn gen_i64() {
        each(&nums([5i64, -1, 4, 4]).nums)
    }

    fn gen_str() {
        each(&nums(["a", "bb", "", ""]).nums)
    }

    fn gen_bool() {
        each(&nums([true, false, false, true]).nums)
    }

    fn gen_plain() {
        each(&nums([Plain::A, Plain::B, Plain::C, Plain::C]).nums)
    }

    fn gen_opt() {
        each(&nums([Some(Plain::A), None, Some(Plain::C), None]).nums)
    }

    fn gen_js() {
        each(&[5u32, 1, 4, 4]);
        each(&["a", "b", "c", "c"]);
        each(&[Plain::A, Plain::B, Plain::C, Plain::C])
    }

    fn float() {
        let l = nums([1.5f32, -0.0, f32::NAN]);
        let d = nums([1.5f64, -2.25, 1e9]);
        let mut a = l.nums.to_vec();
        a.sort_by(|a, b| a.total_cmp(b));
        print_str(&format!(
            "{:?} {:?} {}",
            a,
            d.nums,
            l.nums[1].is_sign_negative()
        ));
        print_f64(d.nums.iter().sum());
    }

    fn join() {
        let l = nums(["a", "b", "c"]);
        print_str(&l.nums.join("-"));
        print_str(&l.nums.concat());
        let s: String = l.nums.iter().copied().collect();
        print_str(&s);
        let v: Vec<String> = l.nums.iter().map(|s| (*s).to_owned()).collect();
        print_str(&v.join("+"));
    }

    fn fmt() {
        let l = nums([1u32, 22, 333]);
        let mut s = String::new();
        for x in &l.nums {
            write!(s, "{x:>4}|{:?}|{x:x};", x).unwrap();
        }
        write!(s, "{} {}", l.pair.0, l.nums[2]).unwrap();
        print_str(&s);
        let t = nums(["q", "r"]);
        print_str(&format!("{0} {1:?} {0:>3}", t.nums[0], t.nums[1]));
    }

    #[inline(never)]
    fn pat(s: &[u32]) -> u32 {
        match s {
            [] => 0,
            [a] => *a,
            [a, .., b] if a == b => 1000 + a,
            [a, mid @ .., b] => a * 100 + b * 10 + mid.len() as u32,
        }
    }
    #[inline(never)]
    fn patm(s: &mut [&str]) {
        if let [first, .., last] = s {
            mem::swap(first, last);
        }
        if let [_, rest @ ..] = s {
            rest[0] = "rest";
        }
    }
    fn pat_case() {
        let l = nums([5u32, 1, 4, 2]);
        print_u32(pat(&l.nums));
        print_u32(pat(&l.nums[..1]));
        print_u32(pat(&l.nums[1..1]));
        print_u32(pat(&[3, 9, 3]));
        let mut t = nums(["a", "b", "c"]);
        patm(&mut t.nums);
        for x in t.nums {
            print_str(x)
        }
        let mut j = ["x", "y", "z"];
        patm(&mut j);
        for x in j {
            print_str(x)
        }
    }

    fn arr_pat() {
        let mut j = [1u32, 2, 3, 4];
        {
            let [a, rest @ ..] = &mut j;
            *a = 10;
            rest[2] = 40;
        }
        {
            let [.., y, z] = &mut j;
            mem::swap(y, z);
        }
        for x in j {
            print_u32(x)
        }
        let mut l = nums([1u32, 2, 3, 4]);
        {
            let [a, rest @ ..] = &mut l.nums;
            *a = 10;
            rest[2] = 40;
        }
        {
            let [.., y, z] = &mut l.nums;
            mem::swap(y, z);
        }
        for x in l.nums {
            print_u32(x)
        }
        let [p, q @ ..] = l.nums;
        print_u32(p + q[0] + q.len() as u32);
        let [p, q @ .., r] = j;
        print_u32(p + q[0] + r + q.len() as u32);
    }

    fn iters() {
        let mut l = nums([1u32, 2, 3, 4, 5, 6]);
        for x in l.nums.iter_mut().step_by(2) {
            *x *= 10
        }
        for c in l.nums.chunks_exact_mut(2) {
            c.swap(0, 1)
        }
        for (a, b) in l.nums.iter().zip(l.nums.iter().skip(1)) {
            print_u32(a * 100 + b)
        }
        let v: Vec<&[u32]> = l.nums.split(|x| *x == 30).collect();
        print_usize(v.len());
        print_usize(v[1].len());
        let (lo, hi): (Vec<u32>, Vec<u32>) = l.nums.iter().partition(|x| **x > 5);
        print_usize(lo.len() * 10 + hi.len());
        let a: [u32; 3] = l.nums[2..5].try_into().unwrap();
        print_u32(a[2]);
        let r: &[u32; 2] = l.nums[..2].try_into().unwrap();
        print_u32(r[1]);
        let (c, rem) = l.nums.as_chunks::<4>();
        print_u32(c[0][3] + rem.len() as u32);
        print_u32(*l.nums.select_nth_unstable(2).1);
    }

    pub(super) const CASES: &[Case] = &[
        ("u32", u32),
        ("i16", i16),
        ("u64", u64),
        ("i128", i128),
        ("str", str),
        ("bool", bool),
        ("char", char),
        ("enums", enums),
        ("plain", plain),
        ("optbool", optbool),
        ("optplain", optplain),
        ("slices", slices),
        ("refs", refs),
        ("gen_u32", gen_u32),
        ("gen_u8", gen_u8),
        ("gen_i64", gen_i64),
        ("gen_str", gen_str),
        ("gen_bool", gen_bool),
        ("gen_plain", gen_plain),
        ("gen_opt", gen_opt),
        ("gen_js", gen_js),
        ("float", float),
        ("join", join),
        ("fmt", fmt),
        ("pat_case", pat_case),
        ("arr_pat", arr_pat),
        ("iters", iters),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(slices::CASES);
}
