//! Every intrinsic that `core` does not turn into something else, called from a function of the object
//! model and from one that is compiled again when the program is linked. Where there is no lowering for
//! one, its body in `core` is called.
#![no_std]
#![no_main]
#![allow(internal_features)]
#![feature(core_intrinsics, float_exponent_methods, ptr_mask, ptr_metadata)]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `both` makes the two functions out of an expression, and a case that prints what they return.
mod intrinsics {
    use super::*;
    use core::hint::black_box as bb;
    use core::intrinsics as i;
    trait Show {
        fn show(self);
    }
    impl Show for u8 {
        fn show(self) {
            print_u32(self as u32)
        }
    }
    impl Show for u16 {
        fn show(self) {
            print_u32(self as u32)
        }
    }
    impl Show for u32 {
        fn show(self) {
            print_u32(self)
        }
    }
    impl Show for i32 {
        fn show(self) {
            print_i32(self)
        }
    }
    impl Show for u64 {
        fn show(self) {
            print_u64(self)
        }
    }
    impl Show for i64 {
        fn show(self) {
            print_i64(self)
        }
    }
    impl Show for u128 {
        fn show(self) {
            print_u64(self as u64);
            print_u64((self >> 64) as u64)
        }
    }
    impl Show for f64 {
        fn show(self) {
            print_u64(self.to_bits())
        }
    }
    impl Show for f32 {
        fn show(self) {
            print_u32(self.to_bits())
        }
    }
    impl Show for bool {
        fn show(self) {
            print_bool(self)
        }
    }
    impl Show for &str {
        fn show(self) {
            print_str(self)
        }
    }
    impl<A: Show, B: Show> Show for (A, B) {
        fn show(self) {
            self.0.show();
            self.1.show()
        }
    }
    impl Show for [u8; 5] {
        fn show(self) {
            for b in self {
                print_u32(b as u32)
            }
        }
    }

    /// Each expression in a function of the object model and in one that is lowered again.
    macro_rules! both { ($case:ident: $($name:ident: $ty:ty = $value:expr;)*) => {
    mod $case {
        use super::*;
        pub mod objects { use super::*; $(#[inline(never)] pub fn $name() -> $ty { unsafe { $value } })* }
        pub mod linear { use super::*; $(#[inline(never)] pub fn $name() -> $ty {
            let pair = bytes();
            if bb(pair.0) == 1 { panic!() }
            unsafe { $value }
        })* }
    }
    fn $case() {
        $(print_str(stringify!($name)); $case::objects::$name().show(); $case::linear::$name().show();)*}
} }

    both!(funnel:
        shl8: u8 = i::unchecked_funnel_shl(bb(0x81_u8), bb(0xf3), bb(3));
        shr8: u8 = i::unchecked_funnel_shr(bb(0x81_u8), bb(0xf3), bb(3));
        shl0: u32 = i::unchecked_funnel_shl(bb(0x8000_0001_u32), bb(0xffff_0000), bb(0));
        shr0: u32 = i::unchecked_funnel_shr(bb(0x8000_0001_u32), bb(0xffff_0000), bb(0));
        shl32: u32 = i::unchecked_funnel_shl(bb(0x8000_0001_u32), bb(0xffff_0000), bb(31));
        shr32: u32 = i::unchecked_funnel_shr(bb(0x8000_0001_u32), bb(0xffff_0000), bb(31));
        shl64: u64 = i::unchecked_funnel_shl(bb(0x8000_0001_0203_0405_u64), bb(0xffff_0000_1111_2222), bb(37));
        shr64: u64 = i::unchecked_funnel_shr(bb(0x8000_0001_0203_0405_u64), bb(0xffff_0000_1111_2222), bb(37));
        shl128: u128 = i::unchecked_funnel_shl(bb(!0_u128 >> 3), bb(0xffff_0000_1111_2222 << 64), bb(100));
        shr128: u128 = i::unchecked_funnel_shr(bb(!0_u128 >> 3), bb(0xffff_0000_1111_2222 << 64), bb(100));
    );
    both!(carryless:
        mul8: u8 = i::carryless_mul(bb(0xf3_u8), bb(0x1d));
        mul16: u16 = i::carryless_mul(bb(0xf3a1_u16), bb(0x1d07));
        mul32: u32 = i::carryless_mul(bb(0xf3a1_0009_u32), bb(0x1d07_8001));
        mul64: u64 = i::carryless_mul(bb(0xf3a1_0009_dead_beef_u64), bb(0x1d07_8001_0000_ffff));
        mul128: u128 = i::carryless_mul(bb(!0_u128), bb(0x1d07_8001_0000_ffff << 50));
    );
    both!(scale:
        up: f64 = bb(1.5_f64).scalbn(bb(10));
        down: f64 = bb(1.5_f64).scalbn(bb(-1074));
        under: f64 = bb(1.5_f64).scalbn(bb(-3000));
        over: f64 = bb(-1.5_f64).scalbn(bb(3000));
        from_subnormal: f64 = bb(f64::from_bits(3)).scalbn(bb(1100));
        ties: f64 = bb(f64::from_bits(0x3ff8_0000_0000_0001)).scalbn(bb(-1050));
        zero: f64 = bb(-0.0_f64).scalbn(bb(5));
        single: f32 = bb(1.1754945_f32).scalbn(bb(-140));
        single_max: f32 = bb(1.5_f32).scalbn(bb(128));
        single_far: f32 = bb(1.5_f32).scalbn(bb(i32::MIN));
    );
    both!(exponent:
        one: i32 = bb(1.0_f64).ilogb().unwrap_or(77);
        big: i32 = bb(1e300_f64).ilogb().unwrap_or(77);
        small: i32 = bb(-1e-300_f64).ilogb().unwrap_or(77);
        subnormal: i32 = bb(f64::from_bits(5)).ilogb().unwrap_or(77);
        zero: i32 = bb(0.0_f64).ilogb().unwrap_or(77);
        nan: i32 = bb(f64::NAN).ilogb().unwrap_or(77);
        infinite: i32 = bb(f64::INFINITY).ilogb().unwrap_or(77);
        single: i32 = bb(1.0e-44_f32).ilogb().unwrap_or(77);
        single_max: i32 = bb(f32::MAX).ilogb().unwrap_or(77);
    );
    both!(floats:
        fuse: f64 = i::fmuladd(bb(3.0_f64), bb(4.0), bb(5.0));
        fused: f64 = i::fma(bb(3.0_f64), bb(4.0), bb(5.0));
        fused32: f32 = i::fma(bb(3.0_f32), bb(4.5), bb(5.0));
        algebraic: f64 = i::fadd_algebraic(bb(0.1_f64), i::fmul_algebraic(bb(2.0), bb(8.0)));
        remainder: f32 = i::frem_algebraic(bb(7.5_f32), i::fdiv_algebraic(bb(4.0), bb(2.0)));
        minus: f32 = i::fsub_algebraic(bb(7.1_f32), bb(0.2));
        to_int: i32 = i::float_to_int_unchecked::<f64, i32>(bb(-7.9));
        to_wide: i64 = i::float_to_int_unchecked::<f32, i64>(bb(-7.9e10));
        to_byte: u8 = i::float_to_int_unchecked::<f32, u8>(bb(254.9));
        abs: f32 = i::fabs(bb(-0.0_f32));
        sign: f64 = i::copysign(bb(2.5_f64), bb(-0.0));
        lowest: f64 = i::minimum(bb(0.0_f64), bb(-0.0));
        highest: f32 = i::maximum(bb(f32::NAN), bb(3.0));
        lower: f64 = i::minimum_number_nsz(bb(f64::NAN), bb(3.0));
        higher: f64 = i::maximum_number_nsz(bb(2.0), bb(f64::NAN));
    );
    both!(words:
        carry32: (u32, u32) = i::carrying_mul_add(bb(!0_u32), bb(!0), bb(!0), bb(!0));
        carry64: (u64, u64) = i::carrying_mul_add(bb(!0_u64), bb(!0), bb(!0), bb(!0));
        or_apart: u64 = i::disjoint_bitor(bb(0xf0_u64), bb(0x0f));
        exact: i64 = i::exact_div(bb(-84_i64), bb(2));
        most: u32 = i::integer_max(bb(3_u32), bb(!0));
        least: i32 = i::integer_min(bb(3_i32), bb(-9));
        select: u64 = i::select_unpredictable(bb(true), bb(5_u64), bb(6));
        turn: u8 = i::rotate_left(bb(0x81_u8), bb(9));
        back: u64 = i::rotate_right(bb(0x81_u64), bb(65));
    );
    struct Droppy(u8);
    impl Drop for Droppy {
        fn drop(&mut self) {
            print_u32(self.0 as u32)
        }
    }
    enum Three {
        A,
        B(u64),
        C,
    }
    trait Say {
        fn say(&self) -> u32;
    }
    impl Say for u16 {
        fn say(&self) -> u32 {
            *self as u32
        }
    }
    both!(types:
        drops: (bool, bool) = (const { i::needs_drop::<Droppy>() }, const { i::needs_drop::<Pair>() });
        variants: u32 = (const { i::variant_count::<Three>() }) as u32;
        name: &'static str = (const { i::type_name::<u16>() });
        offset: u32 = (const { i::offset_of::<Lin1<u32>>(0, 2) }) as u32;
        same: bool = i::reflection::type_id_eq(core::any::TypeId::of::<Pair>(), core::any::TypeId::of::<Pair>());
        other: bool = i::reflection::type_id_eq(core::any::TypeId::of::<Pair>(), core::any::TypeId::of::<u8>());
        vtable: (u32, u32) = {
            let object: *const dyn Say = bb(&5_u16);
            let meta: *const () = mem::transmute(ptr::metadata(object));
            (i::vtable_size(meta) as u32, i::vtable_align(meta) as u32)
        };
        val: (u32, u32) = {
            let object: &dyn Say = bb(&5_u16);
            ((i::size_of_val(object) as u32) + object.say(), i::align_of_val(object) as u32)
        };
        compare: u8 = i::ptr_guaranteed_cmp(bb(&5_u16) as *const u16 as *const (), ptr::null());
        known: bool = i::is_val_statically_known(bb(5_u16));
    );
    both!(memory:
        volatile_copy: [u8; 5] = {
            let mut a = bb([1_u8, 2, 3, 4, 5]);
            let p = a.as_mut_ptr();
            i::volatile_copy_memory(p.add(1), p, 4);
            a
        };
        volatile_copy_apart: [u8; 5] = {
            let (mut a, b) = (bb([1_u8, 2, 3, 4, 5]), bb([9_u8, 8, 7, 6, 5]));
            i::volatile_copy_nonoverlapping_memory(a.as_mut_ptr().add(2), b.as_ptr(), 3);
            a
        };
        volatile_set: [u8; 5] = {
            let mut a = bb([1_u8, 2, 3, 4, 5]);
            i::volatile_set_memory(a.as_mut_ptr().add(2), bb(7), 2);
            a
        };
        past: u32 = {
            let mut a = bb(5_u32);
            i::nontemporal_store(&raw mut a, bb(77));
            a
        };
        linear_past: (i32, i32) = {
            let (mut a, b) = (bytes(), Pair(bb(5), bb(6)));
            i::nontemporal_store(&raw mut a, b);
            let mut c = bytes();
            i::volatile_copy_memory(&raw mut c, &raw const a, 1);
            (a.0 + c.0, a.1 + c.1)
        };
        ahead: u32 = {
            let a = bb([1_u32, 2, 3]);
            i::prefetch_read_data::<u32, 0>(&raw const a[1]);
            i::prefetch_write_data::<u32, 0>(&raw const a[1]);
            a[1]
        };
        assumed: u32 = { let a = bb(3_u32); i::assume(a == 3); a };
        masked: u32 = {
            let a = bb([1_u32, 2, 3]);
            let p = a.as_ptr().cast::<u8>().add(6);
            *p.mask(!3).cast::<u32>()
        };
        masked_linear: i32 = {
            let a = bb([bytes(), Pair(bb(5), bb(6))]);
            let p = a.as_ptr().cast::<u8>().add(14);
            *p.mask(!3).cast::<i32>()
        };
    );
    macro_rules! atomics { ($case:ident $module:ident $ty:ty, $start:expr, $operand:expr) => { both!($case:
    add: ($ty, $ty) = { let mut a = bb($start); let o = i::atomic_xadd::<$ty, $ty, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb($operand)); (o, a) };
    sub: ($ty, $ty) = { let mut a = bb($start); let o = i::atomic_xsub::<$ty, $ty, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb($operand)); (o, a) };
    and: ($ty, $ty) = { let mut a = bb($start); let o = i::atomic_and::<$ty, $ty, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb($operand)); (o, a) };
    nand: ($ty, $ty) = { let mut a = bb($start); let o = i::atomic_nand::<$ty, $ty, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb($operand)); (o, a) };
    or: ($ty, $ty) = { let mut a = bb($start); let o = i::atomic_or::<$ty, $ty, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb($operand)); (o, a) };
    xor: ($ty, $ty) = { let mut a = bb($start); let o = i::atomic_xor::<$ty, $ty, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb($operand)); (o, a) };
    xchg: ($ty, $ty) = { let mut a = bb($start); let o = i::atomic_xchg::<$ty, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb($operand)); (o, a) };
    cxchg: (($ty, bool), $ty) = { let mut a = bb($start); let o = i::atomic_cxchg::<$ty, { i::AtomicOrdering::SeqCst }, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb($start), bb($operand)); (o, a) };
    cxchg_fail: (($ty, bool), $ty) = { let mut a = bb($start); let o = i::atomic_cxchgweak::<$ty, { i::AtomicOrdering::SeqCst }, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb($operand), bb($operand)); (o, a) };
    load: $ty = { let a = bb($start); i::atomic_load::<$ty, { i::AtomicOrdering::SeqCst }, false>(&raw const a) };
    store: $ty = { let mut a = bb($start); i::atomic_store::<$ty, { i::AtomicOrdering::SeqCst }, false>(&raw mut a, bb($operand)); a };
); } }
    atomics!(atomic_u8 u8 u8, 250, 10);
    atomics!(atomic_u32 u32 u32, !0 - 1, 0x8000_0003);
    atomics!(atomic_i32 i32 i32, i32::MAX, -7);
    atomics!(atomic_u64 u64 u64, !0 - 1, 0x8000_0003_0000_0001);
    atomics!(atomic_i64 i64 i64, i64::MIN, -7);
    both!(atomic_order:
        max: (i64, i64) = { let mut a = bb(-5_i64); let o = i::atomic_max::<i64, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb(3)); (o, a) };
        min: (i32, i32) = { let mut a = bb(-5_i32); let o = i::atomic_min::<i32, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb(3)); (o, a) };
        umax: (u32, u32) = { let mut a = bb(!0_u32); let o = i::atomic_umax::<u32, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb(3)); (o, a) };
        umin: (u64, u64) = { let mut a = bb(!0_u64); let o = i::atomic_umin::<u64, { i::AtomicOrdering::SeqCst }>(&raw mut a, bb(3)); (o, a) };
    );
    both!(pointers:
        wide: bool = { let a = bb(5_u32); let p = &raw const a; let n = p as u64; n as *const u32 == p && n != 0 };
        signed: bool = { let a = bb(5_u32); let p = &raw const a; let n = p as i64; n as *const u32 == p };
        linear: i32 = { let a = bytes(); let p = &raw const a; let n = p as u64; (*(n as *const Pair)).1 };
        addr: bool = { let a = bb(5_u32); (&raw const a as u128) % 4 == 0 };
        null: bool = (bb(0_u64) as *const u32).is_null();
    );
    pub(super) const CASES: &[Case] = &[
        ("funnel", funnel),
        ("carryless", carryless),
        ("scale", scale),
        ("exponent", exponent),
        ("floats", floats),
        ("words", words),
        ("types", types),
        ("memory", memory),
        ("atomic_u8", atomic_u8),
        ("atomic_u32", atomic_u32),
        ("atomic_i32", atomic_i32),
        ("atomic_u64", atomic_u64),
        ("atomic_i64", atomic_i64),
        ("atomic_order", atomic_order),
        ("pointers", pointers),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(intrinsics::CASES);
}
