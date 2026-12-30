//! The tail of an unsized struct in linear memory: nested, wrapped, behind a raw pointer, reborrowed,
//! in a `Box` and an `Rc`; and slices of byte-backed structs matched from either end.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `w.tail` as a place of its own.
mod tails {
    use super::*;
    #[inline(never)]
    fn s_u32(x: &[u32]) -> u32 {
        let mut a = 0u32;
        for &v in x {
            a = a.wrapping_mul(3).wrapping_add(v)
        }
        a
    }
    #[inline(never)]
    fn s_bool(x: &[bool]) -> u32 {
        let mut a = 0u32;
        for &v in x {
            a = a * 2 + v as u32
        }
        a
    }
    #[inline(never)]
    fn s_u64(x: &[u64]) -> u64 {
        let mut a = 0u64;
        for &v in x {
            a = a.wrapping_mul(3).wrapping_add(v)
        }
        a
    }
    #[inline(never)]
    fn s_pair(x: &[Pair]) -> i32 {
        let mut a = 0;
        for v in x {
            a = a * 3 + v.0 + v.1
        }
        a
    }
    // ---- nested DSTs, wrappers, reborrows, raw ----
    fn tail_nested() {
        let mut l = Lin {
            pair: bytes(),
            tail: Lin1 {
                pair: Pair(1, 2),
                b: 7,
                tail: [1u32, 2, 3],
            },
        };
        let w: &mut Lin<Lin1<[u32]>> = &mut l;
        print_u32(s_u32(&w.tail.tail));
        w.tail.tail[1] = 1000;
        print_u32(s_u32(&w.tail.tail));
        print_u32(w.tail.b as u32);
        print_i32(w.tail.pair.1);
        let inner: &mut Lin1<[u32]> = &mut w.tail;
        inner.b = 8;
        print_u32(s_u32(&inner.tail));
        print_u32(l.tail.b as u32);
        print_u32(l.tail.tail[1]);
    }

    fn tail_wrap() {
        let mut l = Lin {
            pair: bytes(),
            tail: ManuallyDrop::new([1u32, 2, 3]),
        };
        let w: &mut Lin<ManuallyDrop<[u32]>> = &mut l;
        print_u32(s_u32(&w.tail));
        w.tail[0] = 9;
        print_u32(s_u32(&*w.tail));
    }

    fn tail_wrap2() {
        let mut l = Lin {
            pair: bytes(),
            tail: Wrap([true, false, true]),
        };
        let w: &mut Lin<Wrap<[bool]>> = &mut l;
        print_u32(s_bool(&w.tail.0));
        w.tail.0[1] = true;
        print_u32(s_bool(&w.tail.0));
    }

    fn tail_raw() {
        let mut l = Lin {
            pair: bytes(),
            tail: [1u32, 2, 3],
        };
        let r: *mut Lin<[u32]> = &mut l;
        unsafe {
            print_u32(s_u32(&(*r).tail));
            (&mut (*r).tail)[2] = 99;
            print_u32(s_u32(&*(&raw const (*r).tail)));
            let t: *mut [u32] = &raw mut (*r).tail;
            (*t)[0] = 50;
            print_u32((*t)[0]);
            print_usize(t.len());
            print_u32(*(t as *mut u32).add(2));
        }
        print_u32(l.tail[0]);
    }

    fn tail_reborrow() {
        let mut l = Lin {
            pair: bytes(),
            tail: [1u32, 2, 3, 4],
        };
        let w: &mut Lin<[u32]> = &mut l;
        let t = &mut w.tail;
        {
            let u = &mut t[1..3];
            u[0] = 20;
            print_u32(s_u32(u));
        }
        let (a, b) = t.split_at_mut(2);
        a[0] = 7;
        b[1] = 8;
        print_u32(s_u32(t));
        if let [x, .., y] = &mut w.tail {
            *x += 1;
            *y += 1;
        }
        print_u32(s_u32(&w.tail));
        if let [_, rest @ ..] = &w.tail {
            print_u32(s_u32(rest));
        }
    }

    fn tail_bool_sub() {
        let mut l = Lin {
            pair: bytes(),
            tail: [true, false, false, true],
        };
        let w: &mut Lin<[bool]> = &mut l;
        let t = &mut w.tail;
        t[1..3][1] = true;
        print_u32(s_bool(t));
        if let [_, rest @ ..] = &w.tail {
            print_u32(s_bool(rest));
        }
        let last = w.tail.last_mut().unwrap();
        *last = false;
        print_u32(s_bool(&w.tail));
    }

    fn tail_str() {
        let l = Lin {
            pair: bytes(),
            tail: *b"hello",
        };
        let w: &Lin<[u8]> = &l;
        let s: &Lin<str> = unsafe { &*(w as *const Lin<[u8]> as *const Lin<str>) };
        print_usize(s.tail.len());
        print_str(&s.tail);
    }

    fn tail_iter() {
        let mut l = Lin {
            pair: bytes(),
            tail: [5u32, 6, 7],
        };
        let w: &mut Lin<[u32]> = &mut l;
        for x in w.tail.iter_mut() {
            *x *= 2
        }
        let v: u32 = w
            .tail
            .iter()
            .rev()
            .take(2)
            .copied()
            .fold(0, |a, b| a * 100 + b);
        print_u32(v);
        w.tail.reverse();
        print_u32(s_u32(&w.tail));
        w.tail.swap(0, 2);
        print_u32(s_u32(&w.tail));
        print_bool(w.tail == [10, 12, 14]);
    }

    fn tail_sort() {
        let mut l = Lin {
            pair: bytes(),
            tail: [5u32, 1, 7, 3],
        };
        let w: &mut Lin<[u32]> = &mut l;
        w.tail.sort_unstable();
        print_u32(s_u32(&w.tail));
        w.tail.rotate_left(1);
        print_u32(s_u32(&w.tail));
        w.tail.copy_within(0..2, 2);
        print_u32(s_u32(&w.tail));
        w.tail.fill(4);
        print_u32(s_u32(&w.tail));
    }

    fn tail_boolops() {
        let mut l = Lin {
            pair: bytes(),
            tail: [true, false, true, true],
        };
        let w: &mut Lin<[bool]> = &mut l;
        w.tail.copy_within(0..2, 1);
        print_u32(s_bool(&w.tail));
        w.tail.reverse();
        print_u32(s_bool(&w.tail));
        w.tail.swap(0, 3);
        print_u32(s_bool(&w.tail));
        w.tail.fill(true);
        print_u32(s_bool(&w.tail));
        print_bool(w.tail.contains(&false));
        let src = [false, true, false, true];
        w.tail.copy_from_slice(&src);
        print_u32(s_bool(&w.tail));
        let mut back = [false; 4];
        back.copy_from_slice(&w.tail);
        print_u32(s_bool(&back));
    }

    fn tail_cfs() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 1,
            tail: [0u64; 3],
        };
        let w: &mut Lin1<[u64]> = &mut l;
        w.tail.copy_from_slice(&[1 << 40, 2, 3]);
        print_u64(s_u64(&w.tail));
        let v = alloc::vec::Vec::from(&w.tail);
        print_u64(s_u64(&v));
        w.tail.copy_within(1.., 0);
        print_u64(s_u64(&w.tail));
    }

    fn tail_box() {
        let b: Box<Lin<[u32]>> = Box::new(Lin {
            pair: bytes(),
            tail: [3u32, 4, 5],
        });
        print_u32(s_u32(&b.tail));
        print_i32(b.pair.1);
    }

    fn tail_rc() {
        let b: Rc<Lin<[u32]>> = Rc::new(Lin {
            pair: bytes(),
            tail: [3u32, 4, 5],
        });
        let c = b.clone();
        print_u32(s_u32(&c.tail));
        print_i32(b.pair.1);
        print_usize(Rc::strong_count(&b));
    }

    fn tail_rcslice() {
        let b: Rc<[Pair]> = Rc::new([bytes(), Pair(3, 4)]);
        print_i32(s_pair(&b));
        let c: Rc<[Pair]> = Rc::from(&[bytes(), Pair(8, 9)][..]);
        print_i32(s_pair(&c));
    }

    pub(super) const CASES: &[Case] = &[
        ("tail_nested", tail_nested),
        ("tail_wrap", tail_wrap),
        ("tail_wrap2", tail_wrap2),
        ("tail_raw", tail_raw),
        ("tail_reborrow", tail_reborrow),
        ("tail_bool_sub", tail_bool_sub),
        ("tail_str", tail_str),
        ("tail_iter", tail_iter),
        ("tail_sort", tail_sort),
        ("tail_boolops", tail_boolops),
        ("tail_cfs", tail_cfs),
        ("tail_box", tail_box),
        ("tail_rc", tail_rc),
        ("tail_rcslice", tail_rcslice),
    ];
}

/// `[.., z]`, `last()`, `split_last()`: an element counted from the end of a slice, whose length only the slice knows.
mod patterns {
    use super::*;
    #[inline(never)]
    fn pairs(n: i32) -> [Pair; 3] {
        [bytes(), Pair(n, 4), Pair(5, 6)]
    }
    #[inline(never)]
    fn last_user(x: &[Pair]) -> i32 {
        match x {
            [.., l] => l.0 * 10 + l.1,
            [] => -1,
        }
    }
    #[inline(never)]
    fn last2_user(x: &[Pair]) -> i32 {
        match x {
            [.., k, l] => k.0 * 10 + l.1,
            _ => -1,
        }
    }
    #[inline(never)]
    fn firstlast(x: &[Pair]) -> i32 {
        match x {
            [a, .., l] => a.0 * 100 + l.0 * 10 + l.1,
            _ => -1,
        }
    }
    fn last() {
        let a = pairs(3);
        let s: &[Pair] = &a;
        print_i32(s.last().unwrap().0);
        print_i32(s.last().unwrap().1);
    }

    fn last_user_case() {
        let a = pairs(3);
        print_i32(last_user(&a));
        print_i32(last_user(&a[..2]));
        print_i32(last_user(&a[..1]));
    }

    fn last2() {
        let a = pairs(3);
        print_i32(last2_user(&a));
    }

    fn firstlast_case() {
        let a = pairs(3);
        print_i32(firstlast(&a));
    }

    fn last_mut() {
        let mut a = pairs(3);
        {
            let s: &mut [Pair] = &mut a;
            s.last_mut().unwrap().0 = 77;
        }
        print_i32(a[0].0);
        print_i32(a[2].0);
    }

    fn split_last() {
        let a = pairs(3);
        let s: &[Pair] = &a;
        let (l, r) = s.split_last().unwrap();
        print_i32(l.0);
        print_usize(r.len());
        print_i32(r[1].0);
    }

    fn vec_last() {
        let v = alloc::vec::Vec::from(pairs(3));
        print_i32(v.last().unwrap().0);
    }

    fn arr_last() {
        let a = pairs(3);
        let [.., l] = a;
        print_i32(l.0);
        let [_, m, _] = a;
        print_i32(m.0);
    }

    fn sub_mid() {
        let a = pairs(3);
        let s: &[Pair] = &a;
        if let [_, m @ .., _] = s {
            print_usize(m.len());
            print_i32(m[0].0);
        }
        if let [m @ .., _] = s {
            print_usize(m.len());
            print_i32(m[1].0);
        }
    }

    pub(super) const CASES: &[Case] = &[
        ("last", last),
        ("last_user_case", last_user_case),
        ("last2", last2),
        ("firstlast_case", firstlast_case),
        ("last_mut", last_mut),
        ("split_last", split_last),
        ("vec_last", vec_last),
        ("arr_last", arr_last),
        ("sub_mid", sub_mid),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(tails::CASES);
    run(patterns::CASES);
}
