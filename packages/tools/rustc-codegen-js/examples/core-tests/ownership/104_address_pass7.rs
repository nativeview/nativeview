//! Wave 11O Pass 7 regressions: opaque/niche enum leaves, fresh & retyped heap edge cases,
//! field offsets & container_of, nested/array/Vec interior pointers, overlapping aggregateView
//! copy, aggregateView ptr::eq/offset_from/sub-arrays, exactAggregateAt, window-over-recast,
//! hybrid ByteSet pointer recovery, heterogeneous tuples, FakeRc ZST fields, and linear ZST stride.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use alloc::alloc::{Layout, alloc, alloc_zeroed, dealloc, realloc};
use prelude::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct S {
    x: u32,
    y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct B {
    a: u32,
    b: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Single {
    v: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NestSingle {
    inner: Single,
    z: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Outer2 {
    inner: NestSingle,
    w: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Nest {
    inner: S,
    z: u32,
}

#[derive(Clone, Copy)]
enum MyEnum {
    First(u32),
    Second(u32),
}

impl MyEnum {
    fn tag_val(self) -> (u32, u32) {
        match self {
            MyEnum::First(v) => (1, v),
            MyEnum::Second(v) => (2, v),
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy)]
enum Color {
    Red = 1,
    Blue = 2,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HasEnumA {
    e: MyEnum,
    z: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HasEnumB {
    val: MyEnum,
    w: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HasNicheA {
    opt: Option<NonZeroU32>,
    color: Color,
    flag: Option<bool>,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct HasNicheB {
    n: Option<NonZeroU32>,
    c: Color,
    f: Option<bool>,
}

#[repr(C)]
struct FakeRc {
    strong: u32,
    weak: u32,
    value: (),
}

#[repr(align(16))]
#[derive(Clone, Copy)]
struct A16;

#[repr(C, align(4))]
struct Aligned16([MaybeUninit<u8>; 16]);

#[inline(never)]
fn read_u32(addr: usize) -> u32 {
    unsafe { *(addr as *const u32) }
}

#[inline(never)]
fn read_i8(addr: usize) -> i8 {
    unsafe { *(addr as *const i8) }
}

#[inline(never)]
fn read_bool(addr: usize) -> bool {
    unsafe { *(addr as *const bool) }
}

#[inline(never)]
fn opaque_and_niche_enums() {
    let mut earr = [MyEnum::First(11), MyEnum::Second(22)];
    let ea = (&raw mut earr) as usize;
    let back = unsafe { *(ea as *const [MyEnum; 2]) };
    let (t0, v0) = back[0].tag_val();
    let (t1, v1) = back[1].tag_val();
    print_u32(t0);
    print_u32(v0);
    print_u32(t1);
    print_u32(v1);
    unsafe {
        (ea as *mut [MyEnum; 2]).write([MyEnum::Second(77), MyEnum::First(88)]);
    }
    let (t0b, v0b) = earr[0].tag_val();
    let (t1b, v1b) = earr[1].tag_val();
    print_u32(t0b);
    print_u32(v0b);
    print_u32(t1b);
    print_u32(v1b);

    let mut ha = HasEnumA { e: MyEnum::First(33), z: 44 };
    let hap = (&raw mut ha) as usize;
    let hb = unsafe { *(hap as *const HasEnumB) };
    let (ht, hv) = hb.val.tag_val();
    print_u32(ht);
    print_u32(hv);
    print_u32(hb.w);
    unsafe {
        (hap as *mut HasEnumB).write(HasEnumB { val: MyEnum::Second(55), w: 66 });
    }
    let (ht2, hv2) = ha.e.tag_val();
    print_u32(ht2);
    print_u32(hv2);
    print_u32(ha.z);

    let mut na = HasNicheA {
        opt: NonZeroU32::new(9),
        color: Color::Blue,
        flag: Some(true),
    };
    let nap = (&raw mut na) as usize;
    let nb = unsafe { *(nap as *const HasNicheB) };
    print_u32(nb.n.map_or(0, |v| v.get()));
    print_u32(nb.c as u32);
    print_bool(nb.f == Some(true));
    unsafe {
        (nap as *mut HasNicheB).write(HasNicheB {
            n: None,
            c: Color::Red,
            f: Some(false),
        });
    }
    print_u32(na.opt.map_or(0, |v| v.get()));
    print_u32(na.color as u32);
    print_bool(na.flag == Some(false));
}

#[inline(never)]
fn heap_edge_cases() {
    let layout = Layout::from_size_align(16, 4).unwrap();
    unsafe {
        // Sub-case 1: write_bytes on fresh block
        let raw = alloc(layout);
        let addr = raw as usize;
        ptr::write_bytes(raw, 0xAB, 8);
        print_u32(read_u32(addr));
        print_i32(read_i8(addr) as i32);
        dealloc(raw, layout);

        // Sub-case 2: fresh byte-written/zeroed read as i8, bool, S, [u32; 2]
        let raw2 = alloc(layout);
        let addr2 = raw2 as usize;
        raw2.write(0xEF);
        print_i32(read_i8(addr2) as i32);
        let bytes_s: [u8; 8] = [0x44, 0x33, 0x22, 0x11, 0x88, 0x77, 0x66, 0x55];
        for i in 0..8 {
            raw2.add(i).write(bytes_s[i]);
        }
        let rs = *(addr2 as *const S);
        print_u32(rs.x);
        print_u32(rs.y);
        let ra = *(addr2 as *const [u32; 2]);
        print_u32(ra[0]);
        print_u32(ra[1]);
        dealloc(raw2, layout);

        let zraw = alloc_zeroed(layout);
        let zaddr = zraw as usize;
        print_bool(read_bool(zaddr));
        let zs = *(zaddr as *const S);
        print_u32(zs.x);
        print_u32(zs.y);
        dealloc(zraw, layout);

        // Sub-case 3: realloc past SMALLEST=256 + expose via *mut u8
        let r3 = alloc(layout);
        let p3 = r3 as *mut u32;
        p3.write(0x1122_3344);
        p3.add(1).write(0x5566_7788);
        let big = realloc(r3, layout, 512);
        let big_addr = big as usize;
        print_u32(read_u32(big_addr));
        print_u32(read_u32(big_addr + 4));
        dealloc(big, Layout::from_size_align(512, 4).unwrap());

        // Sub-case 4: fresh alloc / Box::new_uninit / stack [MaybeUninit<u8>; 16] retyped to S
        let r4 = alloc(layout);
        let a4 = r4 as usize;
        let ps = r4 as *mut S;
        ps.write(S { x: 11, y: 22 });
        print_u32(read_u32(a4));
        print_u32(read_u32(a4 + 4));
        let b4 = *(a4 as *const B);
        print_u32(b4.a);
        print_u32(b4.b);
        dealloc(r4, layout);

        let mut bu = Box::<S>::new_uninit();
        let ba = (bu.as_mut_ptr() as *mut u8) as usize;
        bu.as_mut_ptr().write(S { x: 31, y: 42 });
        let bu = bu.assume_init();
        print_u32(read_u32(ba));
        print_u32(read_u32(ba + 4));
        let bb = *(ba as *const B);
        print_u32(bb.a);
        print_u32(bb.b);
        drop(bu);

        let mut stack_raw = Aligned16([MaybeUninit::<u8>::uninit(); 16]);
        let sa = stack_raw.0.as_mut_ptr() as usize;
        let sp = stack_raw.0.as_mut_ptr() as *mut S;
        sp.write(S { x: 51, y: 62 });
        print_u32(read_u32(sa));
        print_u32(read_u32(sa + 4));
        let sb = *(sa as *const B);
        print_u32(sb.a);
        print_u32(sb.b);
    }
}

#[inline(never)]
fn field_offsets_and_interior() {
    // P1-1: address s.y before s.x
    let s = S { x: 11, y: 22 };
    let py = (&raw const s.y) as usize;
    let px = (&raw const s.x) as usize;
    print_bool(py > px);
    print_usize(py - px);
    print_bool((&raw const s.x) < (&raw const s.y));
    print_u32(read_u32(px));
    print_u32(read_u32(py));

    // P1-2: recast view preserves fo; container_of from s2.y
    let mut s2 = S { x: 71, y: 82 };
    let py_i32 = ((&raw mut s2.y) as *const i32) as usize;
    let ps2 = py_i32 - mem::offset_of!(S, y);
    print_bool(ps2 == (&raw const s2) as usize);
    print_u32(read_u32(ps2));
    let b2 = unsafe { *(ps2 as *const B) };
    print_u32(b2.a);
    print_u32(b2.b);
    unsafe { (ps2 as *mut S).write(S { x: 171, y: 182 }) };
    print_u32(s2.x);
    print_u32(s2.y);

    // P1-2: nested struct, stack array, Vec<S> interior field pointers
    let n = Nest { inner: S { x: 1, y: 2 }, z: 3 };
    let niy = (&raw const n.inner.y) as usize;
    let na = (&raw const n) as usize;
    print_usize(niy - na);
    print_u32(read_u32(niy));

    let arr = [S { x: 10, y: 20 }, S { x: 30, y: 40 }];
    let a1x = (&raw const arr[1].x) as usize;
    let a1y = (&raw const arr[1].y) as usize;
    let ap1 = unsafe { arr.as_ptr().add(1) } as usize;
    print_bool(a1x == ap1);
    print_bool(a1y == ap1 + 4);
    print_u32(read_u32(a1x));
    print_u32(read_u32(a1y));

    let v = vec![S { x: 50, y: 60 }, S { x: 70, y: 80 }];
    let v1y = (&raw const v[1].y) as usize;
    let vp1 = unsafe { v.as_ptr().add(1) } as usize;
    print_bool(v1y == vp1 + 4);
    print_u32(read_u32(v1y));
}

#[inline(never)]
fn views_copy_and_identity() {
    // P1-3: overlapping ptr::copy upward and straddling
    let mut arr = [S { x: 1, y: 2 }, S { x: 3, y: 4 }, S { x: 5, y: 6 }];
    let base = arr.as_mut_ptr() as usize;
    unsafe { ptr::copy(base as *const B, (base + 8) as *mut B, 2) };
    print_u32(arr[0].x);
    print_u32(arr[1].x);
    print_u32(arr[1].y);
    print_u32(arr[2].x);
    print_u32(arr[2].y);

    arr = [S { x: 1, y: 2 }, S { x: 3, y: 4 }, S { x: 5, y: 6 }];
    unsafe { ptr::copy(base as *const B, (base + 4) as *mut B, 2) };
    print_u32(arr[0].x);
    print_u32(arr[0].y);
    print_u32(arr[1].x);
    print_u32(arr[1].y);
    print_u32(arr[2].x);
    print_u32(arr[2].y);

    arr = [S { x: 1, y: 2 }, S { x: 3, y: 4 }, S { x: 5, y: 6 }];
    // P1-4: ptr::eq, MIR offset_from, sub-array _strided_of, b1_ref.b
    let orig_b = arr.as_ptr() as *const B;
    let addr_b = base as *const B;
    print_bool(ptr::eq(orig_b, addr_b));
    print_bool(ptr::eq(orig_b as *const (), addr_b as *const ()));
    let diff = unsafe { addr_b.add(2).offset_from(addr_b) };
    print_i32(diff as i32);

    let sub_ref = unsafe { &*((base + 8) as *const [S; 2]) };
    print_bool(sub_ref.as_ptr() as usize == base + 8);
    print_bool((&raw const sub_ref[1]) as usize == base + 16);

    let b1_ref = unsafe { &*addr_b.add(1) };
    print_bool((&raw const b1_ref.b) as usize == base + 12);

    // P1-5: [Nest; 2] -> *const S and Outer2 -> *const Single
    let narr = [
        Nest { inner: S { x: 1, y: 2 }, z: 3 },
        Nest { inner: S { x: 4, y: 5 }, z: 6 },
    ];
    let na = narr.as_ptr() as usize;
    let pa = na as *const S;
    print_bool(pa as usize == na);
    let p1 = unsafe { *pa.add(1) };
    print_u32(p1.x);
    print_u32(p1.y);

    let o2 = Outer2 { inner: NestSingle { inner: Single { v: 10 }, z: 20 }, w: 30 };
    let oa = (&raw const o2) as usize;
    let ps = oa as *const Single;
    print_bool(ps as usize == oa);
    print_u32(unsafe { (*ps.add(1)).v });
    print_u32(unsafe { (*ps.add(2)).v });

    // P1-6: window over recast view preserves underlying u32/f32 layout
    let x: u32 = 0x1122_3344;
    let xa = ((&raw const x) as *const [u8; 4]) as usize;
    print_u32(read_u32(xa));
    let f: f32 = 1.5;
    let fa = ((&raw const f) as *const [u8; 4]) as usize;
    print_f64(unsafe { *(fa as *const f32) } as f64);
}

#[inline(never)]
fn tuples_and_fake_rc() {
    // P1-8: heterogeneous tuples
    let tup: (u32, u8) = (0x1122_3344, 0xAB);
    let p1 = (&raw const tup.1) as usize;
    let pt = (&raw const tup) as usize;
    print_bool(p1 - pt == mem::offset_of!((u32, u8), 1));
    print_u32(unsafe { *(p1 as *const u8) } as u32);

    let tup2: (u32, S) = (7, S { x: 8, y: 9 });
    let t2p0 = (&raw const tup2.0) as usize;
    let t2p1 = (&raw const tup2.1) as usize;
    let t2pt = (&raw const tup2) as usize;
    print_bool(t2p0 - t2pt == mem::offset_of!((u32, S), 0));
    print_bool(t2p1 - t2pt == mem::offset_of!((u32, S), 1));
    let back_s = unsafe { *(t2p1 as *const S) };
    print_u32(back_s.x);
    print_u32(back_s.y);

    // Reordered tuple (u8, u32)
    let tup3: (u8, u32) = (0xCD, 0x5566_7788);
    let q0 = &raw const tup3.0;
    let q1 = &raw const tup3.1;
    let qt = (&raw const tup3) as usize;
    print_bool((q0 as usize) - qt == mem::offset_of!((u8, u32), 0));
    print_bool((q1 as usize) - qt == mem::offset_of!((u8, u32), 1));
    print_bool((q0 as usize) > (q1 as usize) || (q0 as usize) < (q1 as usize));
    print_bool((q0.cast::<u8>() < q1.cast::<u8>()) == ((q0 as usize) < (q1 as usize)));

    // P2-1: user FakeRc ZST field must round-trip ptr::eq
    let frc = FakeRc { strong: 1, weak: 2, value: () };
    let fp = &raw const frc.value;
    let fpa = fp as usize;
    print_bool(fpa != 0);
    print_bool(ptr::eq(fp, fpa as *const ()));
    print_u32(frc.strong + frc.weak);
}

#[inline(never)]
fn hybrid_byteset_and_zst() {
    let _seed = bytes();
    // P1-7: object-model array exposed -> cast to ByteSet *mut Pair
    let mut arr = [10i32, 20i32];
    let addr = arr.as_mut_ptr() as usize;
    let p = addr as *mut Pair;
    unsafe {
        print_i32((*p).0);
        print_i32((*p).1);
        (*p).0 = 99;
        (*p).1 = 88;
    }
    print_i32(arr[0]);
    print_i32(arr[1]);

    // P1-7: object-model struct S exposed -> cast to ByteSet *mut Pair
    let mut s = S { x: 100, y: 200 };
    let sa = (&raw mut s) as usize;
    let sp = sa as *mut Pair;
    unsafe {
        print_i32((*sp).0);
        print_i32((*sp).1);
        (*sp).0 = 300;
        (*sp).1 = 400;
    }
    print_u32(s.x);
    print_u32(s.y);

    // P2-1 in hybrid function
    let frc = FakeRc { strong: 3, weak: 4, value: () };
    let fp = &raw const frc.value;
    print_bool(ptr::eq(fp, (fp as usize) as *const ()));

    // P2-2: hybrid linear ZST array indexing & offsetting must use stride 0, not 1
    let lz = nums([A16, A16, A16, A16]);
    let idx = core::hint::black_box(3usize);
    let p0 = &raw const lz.nums[0];
    let pi = &raw const lz.nums[idx];
    let poff = unsafe { p0.add(idx) };
    print_bool(pi as usize == p0 as usize);
    print_bool(poff as usize == p0 as usize);
    print_bool((pi as usize) % 16 == 0);
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(&[
        ("opaque_and_niche_enums", opaque_and_niche_enums),
        ("heap_edge_cases", heap_edge_cases),
        ("field_offsets_and_interior", field_offsets_and_interior),
        ("views_copy_and_identity", views_copy_and_identity),
        ("tuples_and_fake_rc", tuples_and_fake_rc),
        ("hybrid_byteset_and_zst", hybrid_byteset_and_zst),
    ]);
}
