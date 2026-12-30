//! Values that pass between linear memory and the object model: reinterpreted, promoted, erased,
//! swapped, compared, and held in cells.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// See the file header.
mod values {
    use super::*;

    #[inline(never)]
    fn mv<T>(d: *mut T, s: *const T, n: usize) {
        unsafe { ptr::copy(s, d, n) }
    }
    #[inline(never)]
    fn mvn<T>(d: *mut T, s: *const T, n: usize) {
        unsafe { ptr::copy_nonoverlapping(s, d, n) }
    }
    fn mixed() {
        let mut l = nums([1u32, 2, 3]);
        let mut v = vec![7u32, 8, 9, 10];
        mvn(l.nums.as_mut_ptr(), &v[1], 2);
        mv(&mut v[2], &l.nums[1], 2);
        for x in l.nums {
            print_u32(x)
        }
        for x in &v {
            print_u32(*x)
        }
        mv(&mut l.nums[1], &l.nums[0], 2);
        for x in l.nums {
            print_u32(x)
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    struct In {
        x: u32,
        y: [u32; 2],
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Out {
        a: In,
        b: u32,
    }
    #[inline(never)]
    fn alias(p: &mut Out, l: &Lin<u32>) -> u32 {
        let mut c = *p;
        c.a.x = 99;
        c.a.y[0] = 98;
        p.b = l.tail;
        p.a.x * 1000 + p.a.y[0] * 100 + c.a.x + p.b
    }
    #[inline(never)]
    fn alias2(l: &Lin<u32>) -> u32 {
        let o = Out {
            a: In { x: 1, y: [2, 3] },
            b: 4,
        };
        let mut v = [o; 3];
        let mut w = v;
        w[1].a.x = 50;
        v[2].a.y[1] = 60;
        mvn(&mut v[0], &w[1], 1);
        v[0].a.y[0] = 70;
        w[1].a.x * 10000 + w[1].a.y[0] * 1000 + v[1].a.x * 100 + v[2].a.y[1] + l.tail
    }
    fn alias_case() {
        let l = Lin {
            pair: bytes(),
            tail: 5,
        };
        let mut o = Out {
            a: In { x: 1, y: [2, 3] },
            b: 4,
        };
        print_u32(alias(&mut o, &l));
        print_u32(alias2(&l));
    }

    fn promote() {
        let mut v = vec![0u8; 8];
        unsafe {
            *(v.as_mut_ptr() as *mut Pair) = Pair(0x01020304, 5);
        }
        print_u32(v[0] as u32);
        print_u32(v[4] as u32);
        v.push(9);
        print_u32(v[3] as u32);
        print_u32(v[8] as u32);
        print_usize(v.len());
    }

    fn bytes_of() {
        let j = [1u32, 0x01020304];
        let b = unsafe { core::slice::from_raw_parts(j.as_ptr() as *const u8, 8) };
        for x in b {
            print_u32(*x as u32)
        }
        let f = [1.5f32, -2.0];
        let b = unsafe { core::slice::from_raw_parts(f.as_ptr() as *const u8, 8) };
        for x in b {
            print_u32(*x as u32)
        }
        let q = [-2i64];
        let b = unsafe { core::slice::from_raw_parts(q.as_ptr().cast::<u8>(), 8) };
        print_u32(b[0] as u32 + b[7] as u32);
        let t = [true, false];
        let b = unsafe { core::slice::from_raw_parts(t.as_ptr().cast::<u8>(), 2) };
        print_u32(b[0] as u32 * 10 + b[1] as u32);
    }

    fn bytes_mut() {
        let mut j = [1u32, 2];
        {
            let b = unsafe { core::slice::from_raw_parts_mut(j.as_mut_ptr() as *mut u8, 8) };
            b[1] = 1;
            b[4..].copy_from_slice(&[9, 0, 0, 1]);
            b[7] += 1;
        }
        print_u32(j[0]);
        print_u32(j[1]);
    }

    fn lin_bytes() {
        let mut l = nums([1u32, 2]);
        {
            let b = unsafe { core::slice::from_raw_parts_mut(l.nums.as_mut_ptr() as *mut u8, 8) };
            b[1] = 1;
            b[4..].copy_from_slice(&[9, 0, 0, 1]);
        }
        print_u32(l.nums[0]);
        print_u32(l.nums[1]);
        let p = &raw const l as *const u8;
        print_u32(unsafe { *p.add(8) } as u32);
    }

    #[inline(never)]
    fn rd<T: Copy>(p: *const T) -> T {
        unsafe { p.read() }
    }
    fn reinterpret() {
        let l = nums([0x3fc00000u32, 0x80000001]);
        print_f64(rd(&raw const l.nums[0] as *const f32) as f64);
        print_i32(rd(&raw const l.nums[1] as *const i32));
        print_u64(rd(l.nums.as_ptr() as *const u64));
        print_u32(rd(l.nums.as_ptr() as *const [u16; 2])[1] as u32);
        let j = [0x3fc00000u32, 0x80000001];
        print_i32(rd(&raw const j[1] as *const i32));
        print_f64(rd(&raw const j[0] as *const f32) as f64);
        let i = [-1i8, 2];
        print_u32(rd(&raw const i[0] as *const u8) as u32);
    }

    fn uninit() {
        let mut l: Nums<MaybeUninit<u64>, 3> = Nums {
            pair: bytes(),
            nums: [const { MaybeUninit::uninit() }; 3],
        };
        l.nums[0].write(5);
        let mut j = [MaybeUninit::<u64>::uninit(), MaybeUninit::new(6)];
        unsafe {
            ptr::swap(&mut l.nums[0], &mut j[0]);
            ptr::swap(&mut l.nums[1], &mut j[1]);
            print_u64(j[0].assume_init());
            print_u64(l.nums[1].assume_init());
        }
        mvn(l.nums.as_mut_ptr(), &j[1], 1);
        l.nums[2] = MaybeUninit::uninit();
        l.nums[2] = MaybeUninit::new(8);
        print_u64(unsafe { l.nums[2].assume_init() });
    }

    fn write_bytes() {
        let mut j = [1u32, 2, 3];
        unsafe {
            ptr::write_bytes(j.as_mut_ptr(), 0xff, 2);
        }
        print_u32(j[0]);
        print_u32(j[2]);
        let mut l = nums([1u16, 2, 3]);
        unsafe {
            ptr::write_bytes(&mut l.nums[1], 1, 2);
        }
        for x in l.nums {
            print_u32(x as u32)
        }
        let mut o = [In { x: 1, y: [2, 3] }; 2];
        unsafe {
            ptr::write_bytes(&mut o[1], 0, 1);
        }
        print_u32(o[0].x * 100 + o[1].x * 10 + o[1].y[1]);
        let z: In = unsafe { mem::zeroed() };
        print_u32(z.y[0]);
        let mut b = [false; 3];
        unsafe {
            ptr::write_bytes(b.as_mut_ptr(), 1, 2);
        }
        print_bool(b[1]);
        print_bool(b[2]);
    }

    fn raw_eq() {
        let (a, b) = (nums([1u32, 2]), nums([1u32, 2]));
        print_bool(a.nums == b.nums);
        print_bool([1u32, 2] == a.nums);
        let (c, d) = ([1u8; 4], [1u8, 1, 1, 2]);
        print_bool(c == d);
        let e = nums(["a", "b"]);
        print_bool(e.nums == ["a", "b"]);
        print_bool(e.nums[..1] == ["a"]);
    }

    fn mask() {
        let l = nums([1u32, 2, 3, 4]);
        let p = &raw const l.nums[1];
        let q = p.map_addr(|a| a & !3);
        print_u32(rd(q));
        let t = p.map_addr(|a| a | 1);
        print_usize(t.addr() & 3);
        print_u32(rd(t.map_addr(|a| a & !1)));
        print_bool(p.is_aligned());
        print_usize(p.addr() - (&raw const l).addr());
        let u = p.addr() as *const u32;
        print_u32(rd(u));
    }

    #[inline(never)]
    fn er(p: *const ()) -> u32 {
        unsafe { *(p as *const u32) }
    }
    #[repr(C)]
    struct Erased {
        pair: Pair,
        data: *const (),
        f: fn(*const ()) -> u32,
    }
    fn erased() {
        let l = nums([1u32, 22]);
        print_u32(er(&raw const l.nums[1] as *const ()));
        let j = 33u32;
        print_u32(er(&raw const j as *const ()));
        let e = Erased {
            pair: bytes(),
            data: &raw const l.nums[1] as *const (),
            f: er,
        };
        print_u32((e.f)(e.data));
        let e = Erased {
            pair: bytes(),
            data: &raw const j as *const (),
            f: er,
        };
        print_u32((e.f)(e.data));
    }

    #[repr(C)]
    struct Tree<'a> {
        pair: Pair,
        kids: [Option<&'a Tree<'a>>; 2],
        names: &'a [&'a str],
        tag: Option<&'a str>,
        big: u128,
    }
    #[inline(never)]
    fn depth(t: &Tree) -> i32 {
        t.kids.iter().map(|k| k.map_or(0, depth)).max().unwrap() + 1
    }
    #[inline(never)]
    fn names(t: &Tree, out: &mut String) {
        for n in t.names {
            out.push_str(n)
        }
        if let Some(x) = t.tag {
            out.push_str(x)
        }
        for k in t.kids.iter().flatten() {
            names(k, out)
        }
    }
    fn tree() {
        let leaf = Tree {
            pair: bytes(),
            kids: [None, None],
            names: &["x", "y"],
            tag: Some("!"),
            big: 1 << 90,
        };
        let mid = Tree {
            pair: bytes(),
            kids: [None, Some(&leaf)],
            names: &[],
            tag: None,
            big: 3,
        };
        let top = Tree {
            pair: bytes(),
            kids: [Some(&mid), Some(&leaf)],
            names: &["t"],
            tag: Some("top"),
            big: u128::MAX,
        };
        print_i32(depth(&top));
        let mut s = String::new();
        names(&top, &mut s);
        print_str(&s);
        print_u64((top.big >> 64) as u64);
        print_u64((leaf.big >> 64) as u64);
    }

    #[inline(never)]
    fn cells(c: &[Cell<u32>]) -> u32 {
        c[0].set(c[1].get() + 1);
        c[1].replace(50) + c[0].get()
    }
    fn cells_case() {
        let l = nums([Cell::new(1u32), Cell::new(2)]);
        print_u32(cells(&l.nums));
        print_u32(l.nums[0].get() + l.nums[1].get());
        let r = nums([RefCell::new("a"), RefCell::new("b")]);
        *r.nums[1].borrow_mut() = "c";
        print_str(*r.nums[1].borrow());
        r.nums[0].swap(&r.nums[1]);
        print_str(*r.nums[0].borrow());
        let mut n = nums([1u32, 2]);
        let cs = Cell::from_mut(&mut n.nums[..]).as_slice_of_cells();
        print_u32(cells(cs));
        print_u32(n.nums[0]);
    }

    fn vol() {
        let mut l = nums([Some(true), None]);
        unsafe {
            (&raw mut l.nums[1]).write_volatile(Some(false));
            print_bool((&raw const l.nums[1]).read_volatile() == Some(false));
        }
        let mut s = nums(["a", "b"]);
        unsafe {
            (&raw mut s.nums[0]).write_volatile("c");
            print_str((&raw const s.nums[0]).read_volatile());
            let mut j = ["d"];
            (&raw mut j[0]).write_volatile("e");
            print_str((&raw const j[0]).read_volatile());
        }
    }

    fn swapn() {
        let mut l = nums([1u32, 2, 3]);
        let mut j = [7u32, 8, 9];
        unsafe {
            ptr::swap_nonoverlapping(l.nums.as_mut_ptr(), j.as_mut_ptr(), 2);
        }
        for x in l.nums {
            print_u32(x)
        }
        for x in j {
            print_u32(x)
        }
        l.nums[1..].swap_with_slice(&mut j[..2]);
        print_u32(l.nums[1] * 10 + j[1]);
        l.nums.copy_from_slice(&j);
        print_u32(l.nums[2]);
        j.clone_from_slice(&l.nums);
        print_u32(j[0]);
    }

    fn fnptrs() {
        fn a(x: u32) -> u32 {
            x + 1
        }
        fn b(x: u32) -> u32 {
            x * 2
        }
        let mut l = nums([a as fn(u32) -> u32, b]);
        for f in &l.nums {
            print_u32(f(5))
        }
        l.nums.swap(0, 1);
        print_u32(l.nums[0](6));
        let v = l.nums.to_vec();
        print_u32(v[1](6));
        print_bool(core::ptr::fn_addr_eq(v[1], a as fn(u32) -> u32));
    }

    fn const_slices() {
        const T: &[&str] = &["one", "two"];
        static S: [u16; 3] = [7, 8, 9];
        const N: &[Option<bool>] = &[Some(true), None];
        let l = Lin {
            pair: bytes(),
            tail: (T, &S[1..], N),
        };
        for x in l.tail.0 {
            print_str(x)
        }
        print_u32(l.tail.1.iter().map(|x| *x as u32).sum());
        print_usize(l.tail.2.iter().filter(|x| x.is_some()).count());
    }

    pub(super) const CASES: &[Case] = &[
        ("mixed", mixed),
        ("alias_case", alias_case),
        ("promote", promote),
        ("bytes_of", bytes_of),
        ("bytes_mut", bytes_mut),
        ("lin_bytes", lin_bytes),
        ("reinterpret", reinterpret),
        ("uninit", uninit),
        ("write_bytes", write_bytes),
        ("raw_eq", raw_eq),
        ("mask", mask),
        ("erased", erased),
        ("tree", tree),
        ("cells_case", cells_case),
        ("vol", vol),
        ("swapn", swapn),
        ("fnptrs", fnptrs),
        ("const_slices", const_slices),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(values::CASES);
}
