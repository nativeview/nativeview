//! Arithmetic in functions that are compiled when the program is linked, because what they work on is in
//! linear memory: every operation of every integer and float type on numbers that are at an edge of
//! something. A case prints a hash of the results of each operation.
#![no_std]
#![no_main]
#![allow(internal_features)]
#![feature(core_intrinsics, float_exponent_methods)]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `op` applies an operation to each number, or to each pair of them.
mod operators {
    use super::*;
    use core::intrinsics as i;
    #[inline(never)]
    fn mix(h: &Cell<u64>, v: u64) {
        h.set((h.get().rotate_left(7) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }
    #[inline(never)]
    fn say(name: &str, h: &Cell<u64>) {
        print_str(&format!("{name} {:016x}", h.replace(0)))
    }
    macro_rules! op {
        ($h:ident, $n:ident, $name:literal, |$a:ident, $b:ident| $e:expr) => {
            for $a in $n.nums {
                for $b in $n.nums {
                    mix($h, ($e) as u64)
                }
            }
            say(concat!(stringify!($name)), $h);
        };
        ($h:ident, $n:ident, $name:literal, |$a:ident| $e:expr) => {
            for $a in $n.nums {
                mix($h, ($e) as u64)
            }
            say($name, $h);
        };
    }
    macro_rules! ints {
        ($case:ident, $f:ident, $t:ident, $u:ident, $floats:ident) => {
            #[inline(never)]
            fn $f(n: &Nums<$t, 13>, fl: &Nums<f64, 20>, fs: &Nums<f32, 20>, h: &Cell<u64>) {
                op!(h, n, "add", |a, b| i::wrapping_add(a, b));
                op!(h, n, "sub", |a, b| i::wrapping_sub(a, b));
                op!(h, n, "mul", |a, b| i::wrapping_mul(a, b));
                op!(h, n, "add_o", |a, b| {
                    let (v, o) = i::add_with_overflow(a, b);
                    (v as u64) ^ ((o as u64) << 7)
                });
                op!(h, n, "sub_o", |a, b| {
                    let (v, o) = i::sub_with_overflow(a, b);
                    (v as u64) ^ ((o as u64) << 7)
                });
                op!(h, n, "mul_o", |a, b| {
                    let (v, o) = i::mul_with_overflow(a, b);
                    (v as u64) ^ ((o as u64) << 7)
                });
                op!(h, n, "add_s", |a, b| i::saturating_add(a, b));
                op!(h, n, "sub_s", |a, b| i::saturating_sub(a, b));
                op!(
                    h,
                    n,
                    "div",
                    |a, b| if b == 0 || (b as i64 == -1 && a == $t::MIN) {
                        0
                    } else {
                        a / b
                    }
                );
                op!(
                    h,
                    n,
                    "rem",
                    |a, b| if b == 0 || (b as i64 == -1 && a == $t::MIN) {
                        0
                    } else {
                        a % b
                    }
                );
                op!(h, n, "and", |a, b| a & b);
                op!(h, n, "or", |a, b| a | b);
                op!(h, n, "xor", |a, b| a ^ b);
                op!(h, n, "not", |a| !a);
                op!(h, n, "shl", |a, b| {
                    let s = (b as u32) % $t::BITS;
                    a << s
                });
                op!(h, n, "shr", |a, b| {
                    let s = (b as u32) % $t::BITS;
                    a >> s
                });
                op!(h, n, "shl64", |a, b| {
                    let s = (b as u64) % $t::BITS as u64;
                    a << s
                });
                op!(h, n, "shr64", |a, b| {
                    let s = (b as u64) % $t::BITS as u64;
                    a >> s
                });
                op!(h, n, "shl8", |a, b| {
                    let s = (b as u8 % $t::BITS as u8) as i8;
                    a << s
                });
                op!(h, n, "shr8", |a, b| {
                    let s = (b as u8 % $t::BITS as u8) as i8;
                    a >> s
                });
                op!(h, n, "wshl", |a, b| a.wrapping_shl(b as u32));
                op!(h, n, "wshr", |a, b| a.wrapping_shr(b as u32));
                op!(h, n, "rotl", |a, b| a.rotate_left(b as u32));
                op!(h, n, "rotr", |a, b| a.rotate_right(b as u32));
                op!(h, n, "pop", |a| i::ctpop(a));
                op!(h, n, "clz", |a| i::ctlz(a));
                op!(h, n, "ctz", |a| i::cttz(a));
                op!(h, n, "swap", |a| i::bswap(a));
                op!(h, n, "rev", |a| i::bitreverse(a));
                op!(h, n, "cmp", |a, b| a.cmp(&b) as i8);
                op!(h, n, "cmp_i", |a, b| i::three_way_compare(a, b) as i8);
                op!(h, n, "lt", |a, b| (a < b) as u8
                    + 2 * (a <= b) as u8
                    + 4 * (a > b) as u8
                    + 8 * (a >= b) as u8
                    + 16 * (a == b) as u8
                    + 32 * (a != b) as u8);
                op!(h, n, "as8", |a| (a as u8 as u64) ^ (a as i8 as u64));
                op!(h, n, "as16", |a| (a as u16 as u64) ^ (a as i16 as u64) << 1);
                op!(h, n, "as32", |a| (a as u32 as u64) ^ (a as i32 as u64) << 1);
                op!(h, n, "as64", |a| (a as u64) ^ (a as i64 as u64) << 1);
                op!(h, n, "as128", |a| ((a as u128) >> 64) as u64
                    ^ (a as i128 >> 3) as u64);
                op!(h, n, "ptr", |a| (a as usize as u32 as u64)
                    ^ (a as isize as i32 as u64) << 1);
                op!(h, n, "f64", |a| (a as f64).to_bits());
                op!(h, n, "f32", |a| (a as f32).to_bits());
                op!(h, n, "back", |a| (a as f32) as $t);
                op!(h, n, "chk", |a, b| a
                    .checked_add(b)
                    .map_or(1, |v| v as u64 ^ 3)
                    ^ a.checked_mul(b).map_or(2, |v| v as u64 ^ 5)
                    ^ a.checked_div(b).map_or(4, |v| v as u64 ^ 9));
                op!(h, n, "pow", |a| a.wrapping_pow(5));
                op!(h, n, "abs", |a| (a as i64).unsigned_abs() as $t);
                op!(h, n, "max", |a, b| a.max(b) as u64 ^ (a.min(b) as u64) << 1);
                op!(h, n, "rem_e", |a, b| a.checked_rem_euclid(b).unwrap_or(7));
                op!(h, fl, "from64", |a| a as $t);
                op!(h, fs, "from32", |a| a as $t);
                op!(h, n, "unary", |a| {
                    let mut a = a;
                    a ^= 3;
                    a |= 8;
                    a = i::wrapping_add(a, 1);
                    a = !a;
                    i::wrapping_sub(0, a)
                });
            }
            fn $case() {
                let m = $t::MAX;
                $f(
                    &nums([
                        0,
                        1,
                        2,
                        3,
                        7,
                        m,
                        m - 1,
                        $t::MIN,
                        $t::MIN + 1,
                        m / 2,
                        m / 2 + 1,
                        m / 3,
                        m / 7 * 5,
                    ]),
                    &nums(FL),
                    &nums(FS),
                    &Cell::new(0),
                );
            }
        };
    }
    const FL: [f64; 20] = [
        0.5,
        -0.5,
        0.0,
        -0.0,
        1.5,
        -1.5,
        0.999,
        -0.999,
        255.5,
        256.0,
        -128.9,
        -129.0,
        65535.9,
        4294967295.9,
        4294967296.0,
        -2147483649.0,
        1e19,
        -1e40,
        f64::INFINITY,
        f64::NAN,
    ];
    const FS: [f32; 20] = [
        0.5,
        -2.5,
        0.0,
        -0.0,
        1.5,
        -1.5,
        0.999,
        -0.999,
        255.5,
        256.0,
        -128.9,
        -129.0,
        65535.9,
        4294967000.0,
        4294967296.0,
        -2147483904.0,
        1e19,
        -1e38,
        f32::NEG_INFINITY,
        f32::NAN,
    ];
    ints!(u8, f_u8, u8, u8, x);
    ints!(i8, f_i8, i8, u8, x);
    ints!(u16, f_u16, u16, u16, x);
    ints!(i16, f_i16, i16, u16, x);
    ints!(u32, f_u32, u32, u32, x);
    ints!(i32, f_i32, i32, u32, x);
    ints!(u64, f_u64, u64, u64, x);
    ints!(i64, f_i64, i64, u64, x);
    ints!(u128, f_u128, u128, u128, x);
    ints!(i128, f_i128, i128, u128, x);
    macro_rules! floats {
        ($case:ident, $f:ident, $t:ident, $src:ident, $floor:ident $ceil:ident $trunc:ident $round:ident $even:ident $sqrt:ident) => {
            #[inline(never)]
            fn $f(n: &Nums<$t, 20>, h: &Cell<u64>) {
                let bits = |x: $t| if x.is_nan() { 7u64 } else { x.to_bits() as u64 };
                op!(h, n, "add", |a, b| bits(a + b));
                op!(h, n, "sub", |a, b| bits(a - b));
                op!(h, n, "mul", |a, b| bits(a * b));
                op!(h, n, "div", |a, b| bits(a / b));
                op!(h, n, "rem", |a, b| bits(a % b));
                op!(h, n, "neg", |a| bits(-a));
                op!(h, n, "cmp", |a, b| (a < b) as u8
                    + 2 * (a <= b) as u8
                    + 4 * (a > b) as u8
                    + 8 * (a >= b) as u8
                    + 16 * (a == b) as u8
                    + 32 * (a != b) as u8);
                op!(h, n, "part", |a, b| a
                    .partial_cmp(&b)
                    .map_or(9, |o| o as i8));
                op!(h, n, "total", |a, b| if a.is_nan() || b.is_nan() {
                    0
                } else {
                    a.total_cmp(&b) as i8
                });
                op!(h, n, "as32", |a| if a.is_nan() {
                    7
                } else {
                    (a as f32).to_bits()
                });
                op!(h, n, "as64", |a| if a.is_nan() {
                    7
                } else {
                    (a as f64).to_bits()
                });
                op!(h, n, "sum", |a, b| {
                    let mut s = a;
                    s += b;
                    s *= 3.0;
                    s -= 0.1;
                    s /= 7.0;
                    bits(s)
                });
                op!(h, n, "abs", |a| bits(a.abs()));
                op!(h, n, "floor", |a| bits(i::$floor(a))
                    ^ bits(i::$ceil(a)) << 1
                    ^ bits(i::$trunc(a)) << 2
                    ^ bits(i::$round(a)) << 3
                    ^ bits(i::$even(a)) << 4);
                op!(h, n, "sqrt", |a| bits(i::$sqrt(a)));
                op!(h, n, "sign", |a, b| bits(a.copysign(b)));
                op!(h, n, "minmax", |a, b| if a == b {
                    0
                } else {
                    bits(a.max(b)) ^ bits(a.min(b)) << 1
                });
                op!(h, n, "clamp", |a| bits(a.clamp(-1.0, 200.0)));
                op!(h, n, "fract", |a| bits(a - i::$trunc(a)));
                op!(h, n, "bits", |a| bits($t::from_bits(a.to_bits() ^ 1)));
                op!(h, n, "recip", |a| bits(1.0 / (a + 0.1)));
            }
            fn $case() {
                $f(&nums($src), &Cell::new(0));
            }
        };
    }
    floats!(f64, f_f64, f64, FL, floor ceil trunc round round_ties_even sqrt);
    floats!(f32, f_f32, f32, FS, floor ceil trunc round round_ties_even sqrt);
    #[inline(never)]
    fn bools(n: &Nums<bool, 2>, c: &Nums<char, 3>) {
        for a in n.nums {
            for b in n.nums {
                print_u32(
                    (a & b) as u32
                        + 2 * (a | b) as u32
                        + 4 * (a ^ b) as u32
                        + 8 * (a < b) as u32
                        + 16 * (a == b) as u32
                        + 32 * !a as u32
                        + 64 * (a.cmp(&b) as i8 + 1) as u32,
                )
            }
        }
        for a in c.nums {
            print_u32(a as u32 + (a as u8) as u32);
            print_u64(a as u64);
            print_bool(a < 'b');
            print_i64(a as i8 as i64)
        }
        let mut x = n.nums[0];
        x &= n.nums[1];
        print_bool(x);
        x |= true;
        print_bool(x);
        x ^= true;
        print_bool(x);
    }
    fn bools_case() {
        bools(&nums([false, true]), &nums(['a', 'ÿ', '\u{10ffff}']));
    }

    pub(super) const CASES: &[Case] = &[
        ("u8", u8),
        ("f64", f64),
        ("i8", i8),
        ("u16", u16),
        ("i16", i16),
        ("u32", u32),
        ("i32", i32),
        ("u64", u64),
        ("i64", i64),
        ("u128", u128),
        ("i128", i128),
        ("f32", f32),
        ("bools_case", bools_case),
    ];
}

/// The operations that JavaScript does not have, on random numbers of every size: rounded once, as in hardware.
mod rounding {
    use super::*;
    use core::hint::black_box as bb;
    fn show_fma(x: f64, y: f64, z: f64) -> u64 {
        let r = core::intrinsics::fma(bb(x), bb(y), bb(z));
        if r.is_nan() {
            1
        } else {
            r.to_bits()
        }
    }
    fn show_fmaf(x: f32, y: f32, z: f32) -> u32 {
        let r = core::intrinsics::fma(bb(x), bb(y), bb(z));
        if r.is_nan() {
            1
        } else {
            r.to_bits()
        }
    }
    fn next(s: &mut u64) -> u64 {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        *s
    }
    /// A double whose exponent is within `spread` of `at`, with few or many bits.
    fn some(s: &mut u64, at: i64, spread: u64) -> f64 {
        let bits = next(s);
        let mantissa = bits >> 12;
        let mantissa = match next(s) % 4 {
            0 => mantissa >> 40 << 40,
            1 => mantissa | 0xf_ffff_ffff_f000,
            2 => mantissa & 0xf_ffff,
            _ => mantissa,
        };
        let exponent =
            (at + (next(s) % (2 * spread + 1)) as i64 - spread as i64).clamp(0, 2046) as u64;
        f64::from_bits((next(s) & 1) << 63 | exponent << 52 | mantissa)
    }
    fn fma() {
        let mut s = 0x9e37_79b9_7f4a_7c15_u64;
        for (at, of, z_at, spread) in [
            (1023, 1023, 1023, 3),
            (1023, 1023, 1023, 60),
            (1023, 1023, 970, 4),
            (1023, 1023, 1076, 4),
            (500, 523, 2, 4),
            (30, 1000, 9, 6),
            (0, 1023, 0, 3),
            (500, 500, 0, 40),
            (2040, 1026, 2040, 6),
            (1500, 1560, 2044, 9),
            (1023, 1023, 1023, 1100),
            (0, 0, 0, 2),
            (1023, 2, 0, 3),
        ] {
            let mut hash = 0_u64;
            for _ in 0..400 {
                let (x, y, z) = (
                    some(&mut s, at, spread),
                    some(&mut s, of, spread),
                    some(&mut s, z_at, spread),
                );
                hash = hash.rotate_left(7) ^ show_fma(x, y, z) ^ show_fma(x, y, -x * y);
            }
            print_u64(hash);
        }
    }

    fn fmaf() {
        let mut s = 0x9e37_79b9_7f4a_7c15_u64;
        for spread in [2, 20, 60, 300] {
            let mut hash = 0_u32;
            for _ in 0..1500 {
                let mut f = || some(&mut s, 1023, spread) as f32;
                let (x, y, z) = (f(), f(), f());
                hash = hash.rotate_left(7) ^ show_fmaf(x, y, z) ^ show_fmaf(x, y, -x * y);
            }
            print_u32(hash);
        }
        for _ in 0..3 {
            print_u32(show_fmaf(
                f32::from_bits(0x3f80_0001),
                f32::from_bits(0x3f80_0001),
                f32::from_bits(0x3380_0000),
            ))
        }
    }

    fn fma_edges() {
        for x in [
            0.0,
            -0.0,
            1.5,
            -1.5,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::MAX,
            f64::MIN_POSITIVE,
            5e-324,
        ] {
            for y in [0.0, -0.0, 2.0, -3.0, f64::INFINITY, f64::MAX, 5e-324] {
                let mut hash = 0;
                for z in [
                    0.0,
                    -0.0,
                    1.0,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NAN,
                    f64::MAX,
                    -f64::MAX,
                    5e-324,
                    -5e-324,
                    f64::MIN_POSITIVE,
                ] {
                    hash = u64::rotate_left(hash, 9) ^ show_fma(x, y, z)
                }
                print_u64(hash)
            }
        }
    }

    fn scalbn() {
        let mut s = 0x9e37_79b9_7f4a_7c15_u64;
        let mut hash = 0_u64;
        let mut h32 = 0_u32;
        let mut e = 0_i64;
        for n in -2300..2300 {
            let x = some(&mut s, 1023, 1023);
            hash = hash.rotate_left(7) ^ bb(x).scalbn(bb(n)).to_bits();
            hash = hash.rotate_left(7) ^ bb(1.0_f64).scalbn(bb(n)).to_bits();
            let y = some(&mut s, 1023, 149) as f32;
            h32 = h32.rotate_left(7) ^ bb(y).scalbn(bb(n / 8)).to_bits();
            e = e.wrapping_mul(31)
                + bb(x).ilogb().unwrap_or(-7) as i64
                + bb(y).ilogb().unwrap_or(-7) as i64;
        }
        print_u64(hash);
        print_u32(h32);
        print_i64(e);
        for n in [i32::MIN, i32::MAX] {
            print_u64(bb(1.5_f64).scalbn(n).to_bits());
            print_u64(bb(5e-324_f64).scalbn(n).to_bits());
            print_bool(bb(f64::NAN).scalbn(n).is_nan());
            print_u64(bb(f64::INFINITY).scalbn(n).to_bits());
            print_u64(bb(-0.0_f64).scalbn(n).to_bits())
        }
    }

    fn ilogb() {
        for bits in [
            1_u64,
            3,
            0x8,
            0xf_ffff_ffff_ffff,
            0x10_0000_0000_0000,
            0x3ff0_0000_0000_0000,
            0x7fef_ffff_ffff_ffff,
            0x7ff0_0000_0000_0000,
            0,
            1 << 63,
            0x3fe0_0000_0000_0001,
            0x1f_ffff_ffff_ffff,
        ] {
            print_i32(bb(f64::from_bits(bits)).ilogb().unwrap_or(-7))
        }
        for bits in [
            1_u32,
            3,
            0x7f_ffff,
            0x80_0000,
            0x3f80_0000,
            0x7f7f_ffff,
            0x7f80_0000,
            0,
        ] {
            print_i32(bb(f32::from_bits(bits)).ilogb().unwrap_or(-7))
        }
    }

    pub(super) const CASES: &[Case] = &[
        ("fma", fma),
        ("fmaf", fmaf),
        ("fma_edges", fma_edges),
        ("scalbn", scalbn),
        ("ilogb", ilogb),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(operators::CASES);
    run(rounding::CASES);
}
