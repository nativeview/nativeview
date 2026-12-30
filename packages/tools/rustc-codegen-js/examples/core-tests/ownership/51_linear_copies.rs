//! `ptr::copy` and `ptr::copy_nonoverlapping` within linear memory, within the object model, and from
//! one to the other, for elements of every kind and through pointers of every form.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Each one takes a direct call and one through a function that is not inlined.
mod copies {
    use super::*;
    #[inline(never)]
    fn mv<T>(s: *const T, d: *mut T, n: usize) {
        unsafe { ptr::copy(s, d, n) }
    }
    #[inline(never)]
    fn mvn<T>(s: *const T, d: *mut T, n: usize) {
        unsafe { ptr::copy_nonoverlapping(s, d, n) }
    }
    // numeric -> JS array and back, hybrid caller, raw places
    fn u32_raw() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0x11223344u32, 0x55667788, 0x99aabbcc],
        };
        let mut d = [0u32; 4];
        unsafe {
            ptr::copy(&raw const l.nums[0], d.as_mut_ptr(), 3);
        }
        print_u32(d[0]);
        print_u32(d[2]);
        d[1] = 0xdeadbeef;
        unsafe {
            ptr::copy(d.as_ptr(), &raw mut l.nums[0], 3);
        }
        print_u32(l.nums[1]);
        print_u32(l.nums[2]);
    }

    fn u32_raw_nov() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0x11223344u32, 0x55667788, 0x99aabbcc],
        };
        let mut d = [0u32; 4];
        unsafe {
            ptr::copy_nonoverlapping(&raw const l.nums[0], d.as_mut_ptr(), 3);
        }
        print_u32(d[0]);
        print_u32(d[2]);
        d[1] = 0xdeadbeef;
        unsafe {
            ptr::copy_nonoverlapping(d.as_ptr(), &raw mut l.nums[0], 3);
        }
        print_u32(l.nums[1]);
        print_u32(l.nums[2]);
    }

    // both numeric, overlapping
    fn u32_num_num() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32 << 24, 2 << 24, 3 << 24, 4 << 24],
        };
        let p = &raw mut l.nums[0];
        unsafe {
            ptr::copy(p as *const u32, p.add(1), 3);
        }
        for x in l.nums {
            print_u32(x)
        }
        unsafe {
            let p = &raw mut l.nums[0];
            ptr::copy(p.add(1) as *const u32, p, 3);
        }
        for x in l.nums {
            print_u32(x)
        }
    }

    fn u32_num_num_fn() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32 << 24, 2 << 24, 3 << 24, 4 << 24],
        };
        let p = &raw mut l.nums[0];
        let q = &raw mut l.nums[2];
        mv(p as *const u32, q, 2);
        for x in l.nums {
            print_u32(x)
        }
    }

    fn u32_num_js_fn() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32 << 24, 2 << 24, 3 << 24],
        };
        let mut d = [0u32; 3];
        mv(&raw const l.nums[0], d.as_mut_ptr(), 3);
        for x in d {
            print_u32(x)
        }
    }

    fn u32_js_num_fn() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0u32; 3],
        };
        let d = [1u32 << 24, 2 << 24, 3 << 24];
        mvn(d.as_ptr(), &raw mut l.nums[0], 3);
        for x in l.nums {
            print_u32(x)
        }
    }

    fn u64_js_num() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0u64; 3],
        };
        let d = [1u64 << 40, 2 << 40, 3 << 40];
        unsafe {
            ptr::copy(d.as_ptr(), l.nums.as_mut_ptr(), 3);
        }
        for x in l.nums {
            print_u64(x)
        }
        let mut e = [0u64; 3];
        unsafe {
            ptr::copy(l.nums.as_ptr(), e.as_mut_ptr(), 3);
        }
        for x in e {
            print_u64(x)
        }
    }

    fn bool() {
        let mut l = Nums {
            pair: bytes(),
            nums: [true, false, true],
        };
        let mut d = [false; 4];
        unsafe {
            ptr::copy(l.nums.as_ptr(), d.as_mut_ptr(), 3);
        }
        for x in d {
            print_bool(x)
        }
        d[1] = true;
        d[2] = false;
        unsafe {
            ptr::copy(d.as_ptr(), l.nums.as_mut_ptr(), 3);
        }
        for x in l.nums {
            print_bool(x)
        }
    }

    fn bool_raw() {
        let mut l = Nums {
            pair: bytes(),
            nums: [true, false, true],
        };
        let mut d = [false; 4];
        unsafe {
            ptr::copy(&raw const l.nums[0], d.as_mut_ptr(), 3);
        }
        for x in d {
            print_bool(x)
        }
        d[1] = true;
        d[2] = false;
        unsafe {
            ptr::copy(d.as_ptr(), &raw mut l.nums[0], 3);
        }
        for x in l.nums {
            print_bool(x)
        }
    }

    fn i8_raw() {
        let l = Nums {
            pair: bytes(),
            nums: [-1i8, 2, -3],
        };
        let mut d = [0i8; 4];
        unsafe {
            ptr::copy(&raw const l.nums[0], d.as_mut_ptr(), 3);
        }
        for x in d {
            print_i32(x as i32)
        }
    }

    fn u8_raw() {
        let mut l = Nums {
            pair: bytes(),
            nums: [255u8, 2, 253],
        };
        let mut d = [0u8; 4];
        unsafe {
            ptr::copy(&raw const l.nums[0], d.as_mut_ptr(), 3);
        }
        for x in d {
            print_i32(x as i32)
        }
        d[0] = 9;
        unsafe {
            ptr::copy(d.as_ptr(), &raw mut l.nums[0], 2);
        }
        for x in l.nums {
            print_i32(x as i32)
        }
    }

    fn refs() {
        let (a, b, c) = (1, 2, 3);
        let l = Nums {
            pair: bytes(),
            nums: [&a, &b, &c],
        };
        let mut d = [&c; 4];
        unsafe {
            ptr::copy(l.nums.as_ptr(), d.as_mut_ptr(), 3);
        }
        for x in d {
            print_i32(*x)
        }
    }

    fn refs_raw() {
        let (a, b, c) = (1, 2, 3);
        let l = Nums {
            pair: bytes(),
            nums: [&a, &b, &c],
        };
        let mut d = [&c; 4];
        unsafe {
            ptr::copy(&raw const l.nums[0], d.as_mut_ptr(), 3);
        }
        for x in d {
            print_i32(*x)
        }
    }

    fn refs_one() {
        let (a, b, c) = (1, 2, 3);
        let l = Nums {
            pair: bytes(),
            nums: [&a, &b, &c],
        };
        let mut d = &c;
        unsafe {
            ptr::copy_nonoverlapping(&raw const l.nums[1], &raw mut d, 1);
        }
        print_i32(*d);
    }

    fn strs_raw() {
        let l = Nums {
            pair: bytes(),
            nums: ["a", "bc", "def"],
        };
        let mut d = [""; 4];
        unsafe {
            ptr::copy_nonoverlapping(&raw const l.nums[0], d.as_mut_ptr(), 3);
        }
        for x in d {
            print_str(x)
        }
    }

    fn strs_vec() {
        let l = Nums {
            pair: bytes(),
            nums: ["a", "bc", "def"],
        };
        let mut v: alloc::vec::Vec<&str> = alloc::vec::Vec::new();
        v.extend_from_slice(&l.nums);
        for x in v {
            print_str(x)
        }
    }

    fn strs_iter() {
        let l = Nums {
            pair: bytes(),
            nums: ["a", "bc", "def"],
        };
        for x in l.nums.iter() {
            print_str(x)
        }
    }

    fn strs_byval() {
        let l = Nums {
            pair: bytes(),
            nums: ["a", "bc", "def"],
        };
        for x in l.nums {
            print_str(x)
        }
    }

    fn uninit64() {
        let mut l = Nums {
            pair: bytes(),
            nums: [MaybeUninit::<u64>::new(7); 3],
        };
        let mut d = [const { MaybeUninit::<u64>::uninit() }; 3];
        d[0].write(1 << 40);
        unsafe {
            ptr::copy(d.as_ptr(), &raw mut l.nums[0], 3);
        }
        print_u64(unsafe { l.nums[0].assume_init() });
    }

    fn uninit32() {
        let mut l = Nums {
            pair: bytes(),
            nums: [MaybeUninit::<u32>::new(7); 3],
        };
        let mut d = [const { MaybeUninit::<u32>::uninit() }; 3];
        d[0].write(1 << 20);
        unsafe {
            ptr::copy(d.as_ptr(), &raw mut l.nums[0], 3);
        }
        print_u32(unsafe { l.nums[0].assume_init() });
    }

    fn zero() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32; 3],
        };
        let mut d = [9u32; 3];
        unsafe {
            ptr::copy(&raw const l.nums[0], d.as_mut_ptr(), 0);
            ptr::copy(ptr::NonNull::<u32>::dangling().as_ptr(), d.as_mut_ptr(), 0);
            ptr::copy(d.as_ptr(), &raw mut l.nums[0], 0);
        }
        print_u32(d[0]);
        print_u32(l.nums[0]);
    }

    fn single_field() {
        let l = Nums {
            pair: bytes(),
            nums: [0xaabbccddu32; 1],
        };
        let mut x = 5u32;
        unsafe {
            ptr::copy(&raw const l.nums[0], &raw mut x, 1);
        }
        print_u32(x);
        struct O<'a> {
            r: &'a i32,
            v: u32,
        }
        let q = 3;
        let mut o = O { r: &q, v: 1 };
        unsafe {
            ptr::copy(&raw const l.nums[0], &raw mut o.v, 1);
        }
        print_u32(o.v);
        print_i32(*o.r);
    }

    fn bytes_view() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0x11223344u32, 0x55667788],
        };
        let mut d = [0u8; 8];
        unsafe {
            ptr::copy(l.nums.as_ptr() as *const u8, d.as_mut_ptr(), 8);
        }
        for x in d {
            print_i32(x as i32)
        }
        d[0] = 1;
        unsafe {
            ptr::copy(d.as_ptr(), l.nums.as_mut_ptr() as *mut u8, 8);
        }
        print_u32(l.nums[0]);
    }

    fn bytes_view_nov() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0x11223344u32, 0x55667788],
        };
        let mut d = [0u8; 8];
        unsafe {
            ptr::copy_nonoverlapping(l.nums.as_ptr() as *const u8, d.as_mut_ptr(), 8);
        }
        for x in d {
            print_i32(x as i32)
        }
        d[0] = 1;
        unsafe {
            ptr::copy_nonoverlapping(d.as_ptr(), l.nums.as_mut_ptr() as *mut u8, 8);
        }
        print_u32(l.nums[0]);
    }

    fn js_bytes_in_lin() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0u32; 2],
        };
        let d = [0x11223344u32, 0x55667788];
        unsafe {
            ptr::copy(d.as_ptr() as *const u8, l.nums.as_mut_ptr() as *mut u8, 8);
        }
        print_u32(l.nums[0]);
        print_u32(l.nums[1]);
    }

    fn js_bytes_in_lin_nov() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0u32; 2],
        };
        let d = [0x11223344u32, 0x55667788];
        unsafe {
            ptr::copy_nonoverlapping(d.as_ptr() as *const u8, l.nums.as_mut_ptr() as *mut u8, 8);
        }
        print_u32(l.nums[0]);
        print_u32(l.nums[1]);
    }

    fn mis() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0x11223344u32, 0x55667788, 0],
        };
        let p = &raw mut l.nums[0] as *mut u8;
        unsafe {
            ptr::copy(p, p.add(3), 8);
        }
        print_u32(l.nums[0]);
        print_u32(l.nums[1]);
        print_u32(l.nums[2]);
    }

    fn mis_from_slice() {
        let mut l = Nums {
            pair: bytes(),
            nums: [0x11223344u32, 0x55667788, 0],
        };
        let p = l.nums.as_mut_ptr() as *mut u8;
        unsafe {
            ptr::copy(p, p.add(3), 8);
        }
        print_u32(l.nums[0]);
        print_u32(l.nums[1]);
        print_u32(l.nums[2]);
    }

    fn enums() {
        let mut l = Nums {
            pair: bytes(),
            nums: [Some(3u32), None, Some(5)],
        };
        let p = &raw mut l.nums[0];
        unsafe {
            ptr::copy(p as *const Option<u32>, p.add(1), 2);
        }
        for x in l.nums {
            print_u32(x.unwrap_or(99))
        }
    }

    fn struct_vec() {
        let l = Nums {
            pair: bytes(),
            nums: [Pair(1, 2), Pair(3, 4)],
        };
        let mut v = alloc::vec::Vec::new();
        v.extend_from_slice(&l.nums);
        v.push(Pair(5, 6));
        for p in &v {
            print_i32(p.0 + p.1)
        }
        v.remove(0);
        print_i32(v[0].0);
        v.insert(1, Pair(8, 8));
        print_i32(v[1].1);
        print_i32(v[2].0);
    }

    fn from_raw_parts() {
        let l = Nums {
            pair: bytes(),
            nums: [0x11223344u32, 0x55667788, 7],
        };
        let s = unsafe { core::slice::from_raw_parts(&raw const l.nums[0], 3) };
        print_u32(s[2]);
        let mut a = 0u32;
        for x in s {
            a = a.wrapping_add(*x)
        }
        print_u32(a);
    }

    pub(super) const CASES: &[Case] = &[
        ("u32_raw", u32_raw),
        ("u32_raw_nov", u32_raw_nov),
        ("u32_num_num", u32_num_num),
        ("u32_num_num_fn", u32_num_num_fn),
        ("u32_num_js_fn", u32_num_js_fn),
        ("u32_js_num_fn", u32_js_num_fn),
        ("u64_js_num", u64_js_num),
        ("bool", bool),
        ("bool_raw", bool_raw),
        ("i8_raw", i8_raw),
        ("u8_raw", u8_raw),
        ("refs", refs),
        ("refs_raw", refs_raw),
        ("refs_one", refs_one),
        ("strs_raw", strs_raw),
        ("strs_vec", strs_vec),
        ("strs_iter", strs_iter),
        ("strs_byval", strs_byval),
        ("uninit64", uninit64),
        ("uninit32", uninit32),
        ("zero", zero),
        ("single_field", single_field),
        ("bytes_view", bytes_view),
        ("bytes_view_nov", bytes_view_nov),
        ("js_bytes_in_lin", js_bytes_in_lin),
        ("js_bytes_in_lin_nov", js_bytes_in_lin_nov),
        ("mis", mis),
        ("mis_from_slice", mis_from_slice),
        ("enums", enums),
        ("struct_vec", struct_vec),
        ("from_raw_parts", from_raw_parts),
    ];
}

/// A single scalar field, read and copied by raw pointer.
mod scalars {
    use super::*;
    #[repr(C)]
    struct LinBuf {
        pair: Pair,
        nums: [u32; 3],
    }
    fn scalar_field() {
        #[repr(C)]
        struct S {
            pair: Pair,
            v: u32,
            w: u64,
        }
        let s = S {
            pair: bytes(),
            v: 0x1122_3344,
            w: 1 << 40,
        };
        let mut x = 0u32;
        let mut y = 0u64;
        unsafe {
            ptr::copy_nonoverlapping(&raw const s.v, &mut x, 1);
            ptr::copy_nonoverlapping(&raw const s.w, &mut y, 1);
        }
        print_u32(x);
        print_u64(y);
    }

    fn read_ctl() {
        let s = LinBuf {
            pair: bytes(),
            nums: [0x1122_3344, 0x5566_7788, 0x99aa_bbcc],
        };
        let p = &raw const s.nums[1];
        print_u32(unsafe { *p });
        print_u32(unsafe { p.read() });
        print_u32(unsafe { ptr::read(p) });
    }

    pub(super) const CASES: &[Case] = &[("scalar_field", scalar_field), ("read_ctl", read_ctl)];
}

/// Elements that were never written have no value to encode.
mod uninit {
    use super::*;
    #[repr(C)]
    struct L {
        pair: Pair,
        a: u64,
        nums: [u64; 3],
    }
    fn uninit() {
        let mut l = L {
            pair: bytes(),
            a: 1,
            nums: [1, 2, 3],
        };
        let mut d = [const { MaybeUninit::<u64>::uninit() }; 4];
        d[0].write(1 << 40);
        unsafe {
            ptr::copy(d.as_ptr(), (&raw mut l.nums[0]) as *mut MaybeUninit<u64>, 3);
        }
        print_u64(l.nums[0]);
        print_u64(l.a);
    }

    pub(super) const CASES: &[Case] = &[("uninit", uninit)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(copies::CASES);
    run(scalars::CASES);
    run(uninit::CASES);
}
