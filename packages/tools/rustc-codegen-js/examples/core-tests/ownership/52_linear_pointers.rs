//! Pointers into linear memory that reach code written for the object model: walked, compared, cast,
//! swapped, filled, unaligned, and kept while memory grows.
#![no_std]
#![no_main]
#![allow(internal_features)]
#![feature(core_intrinsics)]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// See the file header.
mod pointers {
    use super::*;
    #[inline(never)]
    fn grow() -> usize {
        let mut v: alloc::vec::Vec<Pair> = alloc::vec::Vec::new();
        let p = bytes();
        for i in 0..40000 {
            v.push(Pair(i, p.1));
        }
        v.len()
    }
    #[inline(never)]
    fn set0(x: &mut [u32], f: fn() -> usize) -> usize {
        x[0] = 7;
        let n = f();
        x[0] = 8;
        x[1] = 9;
        n
    }
    #[inline(never)]
    fn setr(x: &mut u32, f: fn() -> usize) -> usize {
        *x = 7;
        let n = f();
        *x = 8;
        n
    }
    #[inline(never)]
    fn setraw(x: *mut u32, f: fn() -> usize) -> usize {
        unsafe {
            *x = 7;
            let n = f();
            *x = 8;
            n
        }
    }
    fn grow_slice() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        print_usize(set0(&mut l.nums, grow));
        print_u32(l.nums[0]);
        print_u32(l.nums[1]);
    }

    fn grow_ref() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        print_usize(setr(&mut l.nums[1], grow));
        print_u32(l.nums[1]);
    }

    fn grow_raw() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        print_usize(setraw(&raw mut l.nums[1], grow));
        print_u32(l.nums[1]);
    }

    fn grow_raw_local() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        let p = &raw mut l.nums[1];
        print_usize(grow());
        unsafe {
            *p = 9;
        }
        print_u32(l.nums[1]);
    }

    #[inline(never)]
    fn eq<T: PartialEq>(a: &[T], b: &[T]) -> bool {
        a == b
    }
    #[inline(never)]
    fn cmp8(a: &[u8], b: &[u8]) -> i32 {
        a.cmp(b) as i32
    }
    fn eq_case() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        let m = Nums {
            pair: bytes(),
            nums: [1u32, 2, 4],
        };
        print_bool(eq(&l.nums, &m.nums));
        print_bool(eq(&l.nums, &[1, 2, 3]));
        print_bool(eq(&[1, 2, 3], &l.nums));
        print_bool(eq(&l.nums[..2], &m.nums[..2]));
    }

    fn eq_i16() {
        let l = Nums {
            pair: bytes(),
            nums: [1i16, -2, 3],
        };
        print_bool(eq(&l.nums, &[1, -2, 3]));
        print_bool(eq(&l.nums, &[1, 2, 3]));
    }

    fn eq_u8() {
        let l = Nums {
            pair: bytes(),
            nums: [1u8, 2, 3],
        };
        print_bool(eq(&l.nums, &[1, 2, 3]));
        print_i32(cmp8(&l.nums, &[1, 2, 4]));
    }

    fn eq_str() {
        let l = Nums {
            pair: bytes(),
            nums: ["a", "bc"],
        };
        print_bool(eq(&l.nums, &["a", "bc"]));
        print_bool(eq(&l.nums, &["a", "bd"]));
    }

    #[inline(never)]
    fn wb<T>(p: *mut T, b: u8, n: usize) {
        unsafe { ptr::write_bytes(p, b, n) }
    }
    fn wbytes_lin() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        wb(&raw mut l.nums[0], 0, 2);
        for x in l.nums {
            print_u32(x)
        }
    }

    fn wbytes_lin_pat() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        wb(&raw mut l.nums[0], 0x11, 2);
        for x in l.nums {
            print_u32(x)
        }
    }

    fn wbytes_lin_dir() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        unsafe {
            ptr::write_bytes(&raw mut l.nums[0], 0, 2);
        }
        for x in l.nums {
            print_u32(x)
        }
    }

    fn wbytes_js_hyb() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        let mut d = [5u32; 6];
        unsafe {
            ptr::write_bytes(&raw mut d[1], 0, 2);
        }
        for x in d {
            print_u32(x)
        }
        print_u32(l.nums[2]);
    }

    fn wbytes_js_u64() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        let mut d = [5u64; 6];
        unsafe {
            ptr::write_bytes(&raw mut d[1], 0, 2);
        }
        for x in d {
            print_u64(x)
        }
        print_u32(l.nums[2]);
    }

    fn wbytes_bool() {
        let mut l = Nums {
            pair: bytes(),
            nums: [true, true, true],
        };
        wb(&raw mut l.nums[1], 0, 1);
        for x in l.nums {
            print_bool(x)
        }
    }

    trait Sh {
        fn n(&self) -> i32;
    }
    impl Sh for i32 {
        fn n(&self) -> i32 {
            *self * 10
        }
    }
    impl Sh for Pair {
        fn n(&self) -> i32 {
            self.0 + self.1
        }
    }
    #[repr(C)]
    struct WithDyn<'a> {
        pair: Pair,
        d: &'a dyn Sh,
    }
    #[inline(never)]
    fn call(d: &dyn Sh) -> i32 {
        d.n()
    }
    fn dyn_in_lin() {
        let l = Nums {
            pair: bytes(),
            nums: [4i32, 5],
        };
        let w = WithDyn {
            pair: bytes(),
            d: &l.nums[1],
        };
        print_i32(call(w.d));
        print_i32(w.d.n());
        let v = WithDyn {
            pair: bytes(),
            d: &l.pair,
        };
        print_i32(call(v.d));
    }

    fn dyn_arr() {
        let l = Nums {
            pair: bytes(),
            nums: [4i32, 5],
        };
        let w: Nums<&dyn Sh, 2> = Nums {
            pair: bytes(),
            nums: [&l.nums[1], &l.pair],
        };
        let s: &[&dyn Sh] = &w.nums;
        let mut t = 0;
        for d in s {
            t = t * 100 + d.n();
        }
        print_i32(t);
    }

    #[inline(never)]
    fn vol<T: Copy>(p: *const T) -> T {
        unsafe { p.read_volatile() }
    }
    #[inline(never)]
    fn wvol<T>(p: *mut T, v: T) {
        unsafe { p.write_volatile(v) }
    }
    fn volatile() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        print_u32(vol(&raw const l.nums[1]));
        wvol(&raw mut l.nums[1], 77);
        print_u32(l.nums[1]);
        let mut j = [4u32, 5];
        unsafe {
            print_u32((&raw const j[1]).read_volatile());
            (&raw mut j[1]).write_volatile(6);
            (&raw mut l.nums[0]).write_volatile(16);
        }
        print_u32(j[1]);
        print_u32(l.nums[0]);
    }

    #[inline(never)]
    fn addr<T>(p: *const T) -> usize {
        p.addr()
    }
    fn addr_case() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        print_usize(addr(&raw const l.nums[2]) - addr(&raw const l.nums[0]));
        print_usize(addr(&l.nums[2]) - addr(&l.pair));
        print_bool((&raw const l.nums[1]).is_null());
        print_usize(addr(&raw const l.nums[1]) % 4);
        print_bool(addr(&raw const l.nums[0]) == (&raw const l.nums[0]) as usize);
    }

    #[inline(never)]
    fn same<T>(a: *const T, b: *const T) -> bool {
        a == b
    }
    #[inline(never)]
    fn lt<T>(a: *const T, b: *const T) -> bool {
        a < b
    }
    fn ptreq() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        let p = &raw const l.nums[1];
        print_bool(same(p, &l.nums[1]));
        print_bool(same(p, l.nums.as_ptr().wrapping_add(1)));
        print_bool(lt(p, &l.nums[2]));
        print_bool(lt(&l.nums[2], p));
        print_bool(same(p.cast::<u8>(), (&l.nums[1] as *const u32).cast()));
    }

    #[inline(never)]
    fn walk(p: *const u32, n: usize) -> u32 {
        let mut a = 0;
        let mut q = p;
        unsafe {
            let e = p.add(n);
            while q != e {
                a = a * 10 + *q;
                q = q.add(1);
            }
            a * 10 + e.offset_from(p) as u32
        }
    }
    fn walk_case() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        print_u32(walk(&raw const l.nums[0], 3));
        print_u32(walk(l.nums.as_ptr(), 2));
        print_u32(walk([4, 5, 6].as_ptr(), 2));
    }

    #[inline(never)]
    fn bwalk(p: *const u32) -> u32 {
        unsafe {
            let b = p.cast::<u8>();
            *b.add(4).cast::<u32>() + *b as u32 + p.byte_add(8).read()
        }
    }
    fn bytewalk() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32, 20, 300],
        };
        print_u32(bwalk(&raw const l.nums[0]));
    }

    #[inline(never)]
    fn asf(p: *const u32) -> f32 {
        unsafe { p.cast::<f32>().read() }
    }
    #[inline(never)]
    fn asi(p: *const u32) -> i32 {
        unsafe { p.cast::<i32>().read() }
    }
    #[inline(never)]
    fn asu64(p: *const u32) -> u64 {
        unsafe { p.cast::<u64>().read_unaligned() }
    }
    #[inline(never)]
    fn asu16(p: *const u32) -> u16 {
        unsafe { p.cast::<u16>().add(1).read() }
    }
    fn casts() {
        let l = Nums {
            pair: bytes(),
            nums: [0x3fc00000u32, 0xffffffff, 3, 4],
        };
        print_f64(asf(&raw const l.nums[0]) as f64);
        print_i32(asi(&raw const l.nums[1]));
    }

    fn cast_u64() {
        let l = Nums {
            pair: bytes(),
            nums: [0x3fc00000u32, 0xffffffff, 3, 4],
        };
        print_u64(asu64(&raw const l.nums[1]));
    }

    fn cast_u16() {
        let l = Nums {
            pair: bytes(),
            nums: [0x3fc00000u32, 0xffffffff, 3, 4],
        };
        print_u32(asu16(&raw const l.nums[0]) as u32);
    }

    #[repr(C, packed)]
    struct Pk {
        pair: Pair,
        b: u8,
        x: u32,
        ys: [u16; 3],
        z: u64,
        f: bool,
    }
    #[inline(never)]
    fn rdu<T: Copy>(p: *const T) -> T {
        unsafe { p.read_unaligned() }
    }
    #[inline(never)]
    fn wru<T>(p: *mut T, v: T) {
        unsafe { p.write_unaligned(v) }
    }
    #[inline(never)]
    fn rdn(p: *const u16, i: usize) -> u16 {
        unsafe { p.add(i).read_unaligned() }
    }
    fn packed() {
        let mut k = Pk {
            pair: bytes(),
            b: 1,
            x: 0xdeadbeef,
            ys: [1, 2, 3],
            z: 1 << 50,
            f: true,
        };
        print_u32(rdu(&raw const k.x));
        print_u64(rdu(&raw const k.z));
        print_bool(rdu(&raw const k.f));
        wru(&raw mut k.x, 5);
        wru(&raw mut k.z, 6);
        print_u32({ k.x });
        print_u64({ k.z });
        print_u32(k.b as u32);
    }

    fn packed_walk() {
        let k = Pk {
            pair: bytes(),
            b: 1,
            x: 0xdeadbeef,
            ys: [1, 2, 3],
            z: 1 << 50,
            f: true,
        };
        let p = &raw const k.ys as *const u16;
        print_u32(rdn(p, 0) as u32);
        print_u32(rdn(p, 1) as u32);
        print_u32(rdn(p, 2) as u32);
        let q = &raw const k.x;
        print_u32(unsafe { q.read_unaligned() });
        print_usize(addr(q) - addr(&raw const k as *const u32));
        print_bool(same(q, (q as *const u8) as *const u32));
    }

    #[inline(never)]
    fn atom(a: &core::sync::atomic::AtomicU32) -> u32 {
        a.fetch_add(5, core::sync::atomic::Ordering::SeqCst)
    }
    fn atomic() {
        let l = Nums {
            pair: bytes(),
            nums: [
                core::sync::atomic::AtomicU32::new(1),
                core::sync::atomic::AtomicU32::new(2),
            ],
        };
        print_u32(atom(&l.nums[1]));
        print_u32(l.nums[1].load(core::sync::atomic::Ordering::SeqCst));
    }

    #[inline(never)]
    fn sw<T>(a: *mut T, b: *mut T) {
        unsafe { ptr::swap(a, b) }
    }
    #[inline(never)]
    fn rep<T>(a: &mut T, b: T) -> T {
        mem::replace(a, b)
    }
    fn swap() {
        let mut l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3],
        };
        let mut j = 9u32;
        sw(&raw mut l.nums[0], &raw mut l.nums[2]);
        sw(&raw mut l.nums[1], &raw mut j);
        for x in l.nums {
            print_u32(x)
        }
        print_u32(j);
        print_u32(rep(&mut l.nums[1], 44));
        print_u32(l.nums[1]);
    }

    fn swap_strs() {
        let mut l = Nums {
            pair: bytes(),
            nums: ["a", "b", "c"],
        };
        let mut j = "j";
        sw(&raw mut l.nums[0], &raw mut l.nums[2]);
        sw(&raw mut l.nums[1], &raw mut j);
        for x in l.nums {
            print_str(x)
        }
        print_str(j);
        print_str(rep(&mut l.nums[1], "zz"));
        print_str(l.nums[1]);
    }

    #[inline(never)]
    fn chunks(x: &[u32]) -> u32 {
        let (c, r) = x.as_chunks::<2>();
        let mut a = 0;
        for [p, q] in c {
            a = a * 100 + p * 10 + q;
        }
        a * 10 + r.len() as u32
    }
    fn chunks_case() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3, 4, 5],
        };
        print_u32(chunks(&l.nums));
    }

    #[inline(never)]
    fn arr2<T: Copy>(x: &[T]) -> [T; 2] {
        let a: &[T; 2] = x[..2].try_into().unwrap();
        *a
    }
    fn tryinto() {
        let l = Nums {
            pair: bytes(),
            nums: [1u32, 2, 3, 4, 5],
        };
        let a = arr2(&l.nums);
        print_u32(a[1]);
    }

    fn tryinto_bool() {
        let l = Nums {
            pair: bytes(),
            nums: [true, false, true, true, false],
        };
        let a = arr2(&l.nums);
        print_bool(a[0]);
        print_bool(a[1]);
    }

    fn tryinto_str() {
        let l = Nums {
            pair: bytes(),
            nums: ["x", "y", "z"],
        };
        let a = arr2(&l.nums);
        print_str(a[1]);
    }

    pub(super) const CASES: &[Case] = &[
        ("grow_slice", grow_slice),
        ("grow_ref", grow_ref),
        ("grow_raw", grow_raw),
        ("grow_raw_local", grow_raw_local),
        ("eq_case", eq_case),
        ("eq_i16", eq_i16),
        ("eq_u8", eq_u8),
        ("eq_str", eq_str),
        ("wbytes_lin", wbytes_lin),
        ("wbytes_lin_pat", wbytes_lin_pat),
        ("wbytes_lin_dir", wbytes_lin_dir),
        ("wbytes_js_hyb", wbytes_js_hyb),
        ("wbytes_js_u64", wbytes_js_u64),
        ("wbytes_bool", wbytes_bool),
        ("dyn_in_lin", dyn_in_lin),
        ("dyn_arr", dyn_arr),
        ("volatile", volatile),
        ("addr_case", addr_case),
        ("ptreq", ptreq),
        ("walk_case", walk_case),
        ("bytewalk", bytewalk),
        ("casts", casts),
        ("cast_u64", cast_u64),
        ("cast_u16", cast_u16),
        ("packed", packed),
        ("packed_walk", packed_walk),
        ("atomic", atomic),
        ("swap", swap),
        ("swap_strs", swap_strs),
        ("chunks_case", chunks_case),
        ("tryinto", tryinto),
        ("tryinto_bool", tryinto_bool),
        ("tryinto_str", tryinto_str),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(pointers::CASES);
}
