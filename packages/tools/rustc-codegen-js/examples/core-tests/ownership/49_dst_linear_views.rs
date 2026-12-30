//! Slices whose elements live in linear memory, one case per kind of element.
//!
//! A slice in the object model is `{ buf, off, len }` over a buffer whose elements are the Rust
//! values. Over linear memory the buffer has to be a view that decodes them, whatever they are:
//! integers of every width, floats, `bool`, `char`, enums, references, `&str`, function pointers.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Read and written through `&[T]` by code that knows nothing about linear memory.
mod kinds {
    use super::*;
    // ---- element kinds through a linear tail ----
    #[inline(never)]
    fn s_u16(x: &[u16]) -> u32 {
        let mut a = 0u32;
        for &v in x {
            a = a * 3 + v as u32
        }
        a
    }
    #[inline(never)]
    fn s_i16(x: &[i16]) -> i32 {
        let mut a = 0i32;
        for &v in x {
            a = a * 3 + v as i32
        }
        a
    }
    #[inline(never)]
    fn s_i8(x: &[i8]) -> i32 {
        let mut a = 0i32;
        for &v in x {
            a = a * 3 + v as i32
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
    fn s_i64(x: &[i64]) -> i64 {
        let mut a = 0i64;
        for &v in x {
            a = a.wrapping_mul(3).wrapping_add(v)
        }
        a
    }
    #[inline(never)]
    fn s_f64(x: &[f64]) -> f64 {
        let mut a = 0f64;
        for &v in x {
            a = a * 2.0 + v
        }
        a
    }
    #[inline(never)]
    fn s_f32(x: &[f32]) -> f32 {
        let mut a = 0f32;
        for &v in x {
            a = a * 2.0 + v
        }
        a
    }
    #[inline(never)]
    fn s_char(x: &[char]) -> u32 {
        let mut a = 0u32;
        for &v in x {
            a = a * 3 + v as u32
        }
        a
    }
    fn tail_u16() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 9,
            tail: [1u16, 60000, 3],
        };
        let w: &mut Lin1<[u16]> = &mut l;
        print_u32(s_u16(&w.tail));
        w.tail[1] = 7;
        print_u32(s_u16(&w.tail));
        print_u32(l.b as u32);
        print_u32(l.tail[1] as u32);
    }

    fn tail_i16() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 9,
            tail: [-1i16, -30000, 3],
        };
        let w: &mut Lin1<[i16]> = &mut l;
        print_i32(s_i16(&w.tail));
        w.tail[2] = -7;
        print_i32(s_i16(&w.tail));
        print_i32(l.tail[2] as i32);
    }

    fn tail_i8() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 9,
            tail: [-1i8, -100, 3],
        };
        let w: &mut Lin1<[i8]> = &mut l;
        print_i32(s_i8(&w.tail));
        w.tail[2] = -7;
        print_i32(s_i8(&w.tail));
        print_i32(l.tail[2] as i32);
    }

    fn tail_u64() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 9,
            tail: [1u64 << 60, 7, 3],
        };
        let w: &mut Lin1<[u64]> = &mut l;
        print_u64(s_u64(&w.tail));
        w.tail[2] = u64::MAX;
        print_u64(s_u64(&w.tail));
        print_u64(l.tail[2]);
    }

    fn tail_i64() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 9,
            tail: [-1i64 << 60, 7, 3],
        };
        let w: &mut Lin1<[i64]> = &mut l;
        print_i64(s_i64(&w.tail));
        w.tail[2] = i64::MIN;
        print_i64(s_i64(&w.tail));
        print_i64(l.tail[2]);
    }

    fn tail_f64() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 9,
            tail: [1.5f64, -2.25, 3.0],
        };
        let w: &mut Lin1<[f64]> = &mut l;
        print_f64(s_f64(&w.tail));
        w.tail[2] = 0.5;
        print_f64(s_f64(&w.tail));
        print_f64(l.tail[2]);
    }

    fn tail_f32() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 9,
            tail: [1.5f32, -2.25, 3.0],
        };
        let w: &mut Lin1<[f32]> = &mut l;
        print_f64(s_f32(&w.tail) as f64);
        w.tail[2] = 0.5;
        print_f64(s_f32(&w.tail) as f64);
    }

    fn tail_char() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 9,
            tail: ['a', '🌱', 'c'],
        };
        let w: &mut Lin1<[char]> = &mut l;
        print_u32(s_char(&w.tail));
        w.tail[2] = 'é';
        print_u32(s_char(&w.tail));
    }

    #[repr(u8)]
    #[derive(Clone, Copy, PartialEq)]
    enum E8 {
        A = 3,
        B = 200,
    }
    #[repr(i16)]
    #[derive(Clone, Copy, PartialEq)]
    enum E16 {
        A = -3,
        B = 20000,
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Plain {
        X,
        Y,
        Z,
    }
    #[inline(never)]
    fn s_e8(x: &[E8]) -> u32 {
        let mut a = 0;
        for &v in x {
            a = a * 2 + v as u32
        }
        a
    }
    #[inline(never)]
    fn s_e16(x: &[E16]) -> i32 {
        let mut a = 0;
        for &v in x {
            a = a * 2 + v as i16 as i32
        }
        a
    }
    #[inline(never)]
    fn s_plain(x: &[Plain]) -> u32 {
        let mut a = 0;
        for &v in x {
            a = a * 4
                + match v {
                    Plain::X => 1,
                    Plain::Y => 2,
                    Plain::Z => 3,
                }
        }
        a
    }
    #[inline(never)]
    fn set_plain(x: &mut [Plain]) {
        x[0] = Plain::Z;
        x[2] = Plain::Y;
    }
    fn tail_e8() {
        let mut l = Lin {
            pair: bytes(),
            tail: [E8::A, E8::B, E8::A],
        };
        let w: &mut Lin<[E8]> = &mut l;
        print_u32(s_e8(&w.tail));
        w.tail[0] = E8::B;
        print_u32(s_e8(&w.tail));
    }

    fn tail_e16() {
        let mut l = Lin1 {
            pair: bytes(),
            b: 1,
            tail: [E16::A, E16::B, E16::A],
        };
        let w: &mut Lin1<[E16]> = &mut l;
        print_i32(s_e16(&w.tail));
        w.tail[0] = E16::B;
        print_i32(s_e16(&w.tail));
    }

    fn tail_plain_rd() {
        let l = Lin {
            pair: bytes(),
            tail: [Plain::X, Plain::Y, Plain::Z],
        };
        let w: &Lin<[Plain]> = &l;
        print_u32(s_plain(&w.tail));
    }

    fn tail_plain_local() {
        let mut l = Lin {
            pair: bytes(),
            tail: [Plain::X, Plain::Y, Plain::Z],
        };
        let w: &mut Lin<[Plain]> = &mut l;
        print_bool(w.tail[1] == Plain::Y);
        w.tail[1] = Plain::Z;
        print_bool(l.tail[1] == Plain::Z);
    }

    fn tail_plain_wr() {
        let mut l = Lin {
            pair: bytes(),
            tail: [Plain::X, Plain::Y, Plain::Z],
        };
        let w: &mut Lin<[Plain]> = &mut l;
        set_plain(&mut w.tail);
        print_bool(l.tail[0] == Plain::Z);
        print_bool(l.tail[2] == Plain::Y);
    }

    // Control: same element kind via plain linear array unsizing (no tail projection).
    fn array_plain_arr() {
        let l = Lin {
            pair: bytes(),
            tail: [Plain::X, Plain::Y, Plain::Z],
        };
        let s: &[Plain] = &l.tail;
        print_u32(s_plain(s));
    }

    #[inline(never)]
    fn s_ref(x: &[&i32]) -> i32 {
        let mut a = 0;
        for &v in x {
            a = a * 3 + *v
        }
        a
    }
    #[inline(never)]
    fn s_str(x: &[&str]) -> usize {
        let mut a = 0;
        for &v in x {
            a = a * 10 + v.len()
        }
        a
    }
    fn tail_ref() {
        let (a, b, c) = (1, 2, 3);
        let l = Lin {
            pair: bytes(),
            tail: [&a, &b, &c],
        };
        let w: &Lin<[&i32]> = &l;
        print_i32(s_ref(&w.tail));
    }

    fn array_ref_arr() {
        let (a, b, c) = (1, 2, 3);
        let l = Lin {
            pair: bytes(),
            tail: [&a, &b, &c],
        };
        let s: &[&i32] = &l.tail;
        print_i32(s_ref(s));
    }

    fn tail_ref_local() {
        let (a, b, c) = (1, 2, 3);
        let l = Lin {
            pair: bytes(),
            tail: [&a, &b, &c],
        };
        let w: &Lin<[&i32]> = &l;
        print_i32(*w.tail[1] + *w.tail[2]);
    }

    fn tail_strs() {
        let l = Lin {
            pair: bytes(),
            tail: ["a", "bc", "def"],
        };
        let w: &Lin<[&str]> = &l;
        print_usize(s_str(&w.tail));
    }

    fn array_strs_arr() {
        let l = Lin {
            pair: bytes(),
            tail: ["a", "bc", "def"],
        };
        let s: &[&str] = &l.tail;
        print_usize(s_str(s));
    }

    fn tail_strs_local() {
        let l = Lin {
            pair: bytes(),
            tail: ["a", "bc", "def"],
        };
        let w: &Lin<[&str]> = &l;
        print_str(w.tail[2]);
    }

    type F = fn(i32) -> i32;
    fn inc(x: i32) -> i32 {
        x + 1
    }
    fn dbl(x: i32) -> i32 {
        x * 2
    }
    #[inline(never)]
    fn s_fn(x: &[F]) -> i32 {
        let mut a = 5;
        for &v in x {
            a = v(a)
        }
        a
    }
    fn tail_fn() {
        let l = Lin {
            pair: bytes(),
            tail: [inc as F, dbl as F, inc as F],
        };
        let w: &Lin<[F]> = &l;
        print_i32(s_fn(&w.tail));
    }

    fn array_fn_arr() {
        let l = Lin {
            pair: bytes(),
            tail: [inc as F, dbl as F, inc as F],
        };
        let s: &[F] = &l.tail;
        print_i32(s_fn(s));
    }

    #[inline(never)]
    fn s_tup(x: &[(u8, u32)]) -> u32 {
        let mut a = 0;
        for v in x {
            a = a * 3 + v.0 as u32 + v.1
        }
        a
    }
    fn tail_tup() {
        let mut l = Lin {
            pair: bytes(),
            tail: [(1u8, 100u32), (2, 200), (3, 300)],
        };
        let w: &mut Lin<[(u8, u32)]> = &mut l;
        print_u32(s_tup(&w.tail));
        w.tail[1].1 = 5;
        print_u32(s_tup(&w.tail));
        print_u32(l.tail[1].1);
    }

    #[inline(never)]
    fn s_pair(x: &[Pair]) -> i32 {
        let mut a = 0;
        for v in x {
            a = a * 3 + v.0 + v.1
        }
        a
    }
    fn tail_pair() {
        let mut l = Lin {
            pair: bytes(),
            tail: [Pair(1, 2), Pair(3, 4)],
        };
        let w: &mut Lin<[Pair]> = &mut l;
        print_i32(s_pair(&w.tail));
        w.tail[1] = Pair(9, 9);
        print_i32(s_pair(&w.tail));
    }

    #[inline(never)]
    fn s_nested(x: &[[u16; 2]]) -> u32 {
        let mut a = 0;
        for v in x {
            a = a * 3 + v[0] as u32 + v[1] as u32
        }
        a
    }
    fn tail_nested_arr() {
        let mut l = Lin {
            pair: bytes(),
            tail: [[1u16, 2], [3, 4], [5, 6]],
        };
        let w: &mut Lin<[[u16; 2]]> = &mut l;
        print_u32(s_nested(&w.tail));
        w.tail[2][1] = 50;
        print_u32(s_nested(&w.tail));
    }

    #[inline(never)]
    fn s_opt(x: &[Option<u32>]) -> u32 {
        let mut a = 0;
        for v in x {
            a = a * 3
                + match v {
                    Some(k) => *k,
                    None => 1000,
                }
        }
        a
    }
    fn tail_opt() {
        let mut l = Lin {
            pair: bytes(),
            tail: [Some(1u32), None, Some(3)],
        };
        let w: &mut Lin<[Option<u32>]> = &mut l;
        print_u32(s_opt(&w.tail));
        w.tail[1] = Some(77);
        print_u32(s_opt(&w.tail));
    }

    #[inline(never)]
    fn s_nz(x: &[NonZeroU32]) -> u32 {
        let mut a = 0;
        for v in x {
            a = a * 3 + v.get()
        }
        a
    }
    fn tail_nz() {
        let l = Lin {
            pair: bytes(),
            tail: [NonZeroU32::new(5).unwrap(), NonZeroU32::new(600).unwrap()],
        };
        let w: &Lin<[NonZeroU32]> = &l;
        print_u32(s_nz(&w.tail));
    }

    #[inline(never)]
    fn s_cell(x: &[Cell<u32>]) -> u32 {
        let mut a = 0;
        for v in x {
            a = a * 3 + v.get();
            v.set(v.get() + 1)
        }
        a
    }
    fn tail_cell() {
        let l = Lin {
            pair: bytes(),
            tail: [Cell::new(5u32), Cell::new(600)],
        };
        let w: &Lin<[Cell<u32>]> = &l;
        print_u32(s_cell(&w.tail));
        print_u32(l.tail[1].get());
    }

    fn tail_unit() {
        let l = Lin {
            pair: bytes(),
            tail: [(), (), ()],
        };
        let w: &Lin<[()]> = &l;
        print_usize(w.tail.len());
        let mut n = 0;
        for _ in &w.tail {
            n += 1
        }
        print_i32(n);
    }

    fn tail_empty() {
        let l = Lin {
            pair: bytes(),
            tail: [0u32; 0],
        };
        let w: &Lin<[u32]> = &l;
        print_usize(w.tail.len());
        print_u32({
            let mut a = 0;
            for &x in &w.tail {
                a += x
            }
            a
        });
    }

    #[inline(never)]
    fn s_u128(x: &[u128]) -> u64 {
        let mut a = 0u128;
        for v in x {
            a = a.wrapping_mul(3).wrapping_add(*v)
        }
        (a >> 64) as u64 ^ a as u64
    }
    fn tail_u128() {
        let l = Lin {
            pair: bytes(),
            tail: [5u128 << 70, 9, 1 << 100],
        };
        let w: &Lin<[u128]> = &l;
        print_u64(s_u128(&w.tail));
    }

    fn array_u128_arr() {
        let l = Lin {
            pair: bytes(),
            tail: [5u128 << 70, 9, 1 << 100],
        };
        let s: &[u128] = &l.tail;
        print_u64(s_u128(s));
    }

    pub(super) const CASES: &[Case] = &[
        ("tail_u16", tail_u16),
        ("tail_i16", tail_i16),
        ("tail_i8", tail_i8),
        ("tail_u64", tail_u64),
        ("tail_i64", tail_i64),
        ("tail_f64", tail_f64),
        ("tail_f32", tail_f32),
        ("tail_char", tail_char),
        ("tail_e8", tail_e8),
        ("tail_e16", tail_e16),
        ("tail_plain_rd", tail_plain_rd),
        ("tail_plain_local", tail_plain_local),
        ("tail_plain_wr", tail_plain_wr),
        ("array_plain_arr", array_plain_arr),
        ("tail_ref", tail_ref),
        ("array_ref_arr", array_ref_arr),
        ("tail_ref_local", tail_ref_local),
        ("tail_strs", tail_strs),
        ("array_strs_arr", array_strs_arr),
        ("tail_strs_local", tail_strs_local),
        ("tail_fn", tail_fn),
        ("array_fn_arr", array_fn_arr),
        ("tail_tup", tail_tup),
        ("tail_pair", tail_pair),
        ("tail_nested_arr", tail_nested_arr),
        ("tail_opt", tail_opt),
        ("tail_nz", tail_nz),
        ("tail_cell", tail_cell),
        ("tail_unit", tail_unit),
        ("tail_empty", tail_empty),
        ("tail_u128", tail_u128),
        ("array_u128_arr", array_u128_arr),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(kinds::CASES);
}
