//! Pointers to one type read as another, in a program that needs no linear memory: a cast converts
//! what the elements are, a pattern like `[_, rest @ ..]` borrows them, and neither copies.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// See the file header.
mod recasts {
    use super::*;
    #[inline(never)]
    fn split(j: &mut [u32; 4]) -> u32 {
        let [a, rest @ ..] = j;
        *a = 10;
        rest[2] = 40;
        rest.len() as u32
    }
    #[inline(never)]
    fn mid(j: &mut [String; 4]) {
        let [a, m @ .., z] = j;
        m[0].push('!');
        core::mem::swap(&mut m[1], a);
        z.push('?');
    }
    #[inline(never)]
    fn nest(j: &mut [u32; 5]) {
        let [_, r @ .., _] = j;
        let [b, .., y] = r;
        *b += 100;
        *y += 200;
    }
    #[inline(never)]
    fn nest2(j: &mut [u32; 5]) -> u32 {
        let [_, r @ .., _] = j;
        let [b, k @ ..] = r;
        *b += 1;
        k[1] += 7;
        k[0]
    }
    #[inline(never)]
    fn byval(j: [u32; 4]) -> [u32; 3] {
        let [_, r @ ..] = j;
        r
    }
    #[inline(never)]
    fn alias(mut j: [u32; 4]) -> u32 {
        let [_, mut r @ ..] = j;
        j[1] = 90;
        r[1] = 50;
        j[1] * 1000 + j[2] * 100 + r[0] * 10 + r[1]
    }
    #[inline(never)]
    fn raw(j: &mut [u32; 4]) -> u32 {
        let [_, r @ ..] = j;
        let p = r as *mut [u32; 3];
        unsafe {
            (*p)[1] = 77;
            let q = p as *mut u32;
            *q.add(2) = 88;
            q.read()
        }
    }
    #[inline(never)]
    fn arr2(j: &mut [[u8; 2]; 3]) {
        let [_, r @ ..] = j;
        r[1] = [9, 8];
        r[0][1] = 7;
    }
    #[inline(never)]
    fn assign(j: &mut [u32; 4]) {
        let [_, r @ ..] = j;
        *r = [7, 8, 9];
    }
    #[inline(never)]
    fn iter(j: &mut [u32; 4]) {
        let [_, r @ ..] = j;
        for x in r.iter_mut() {
            *x *= 2
        }
        r.reverse();
        r.sort();
    }
    #[inline(never)]
    fn slices(j: &mut [u32]) -> u32 {
        match j {
            [a, r @ .., z] => {
                r[0] = *a;
                core::mem::swap(a, z);
                r.len() as u32
            }
            _ => 0,
        }
    }
    fn split_case() {
        let mut j = [1, 2, 3, 4];
        print_u32(split(&mut j));
        for x in j {
            print_u32(x)
        }
    }

    fn mid_case() {
        let mut j = ["a".into(), "b".into(), "c".into(), "d".into()];
        mid(&mut j);
        print_str(&j.join(","));
    }

    fn nest_case() {
        let mut j = [1, 2, 3, 4, 5];
        nest(&mut j);
        print_u32(nest2(&mut j));
        for x in j {
            print_u32(x)
        }
    }

    fn byval_case() {
        for x in byval([1, 2, 3, 4]) {
            print_u32(x)
        }
        print_u32(alias([1, 2, 3, 4]));
    }

    fn raw_case() {
        let mut j = [1, 2, 3, 4];
        print_u32(raw(&mut j));
        for x in j {
            print_u32(x)
        }
    }

    fn arr2_case() {
        let mut j = [[1, 2], [3, 4], [5, 6]];
        arr2(&mut j);
        for x in j.as_flattened() {
            print_u32(*x as u32)
        }
    }

    fn assign_case() {
        let mut j = [1, 2, 3, 4];
        assign(&mut j);
        for x in j {
            print_u32(x)
        }
        iter(&mut j);
        for x in j {
            print_u32(x)
        }
    }

    fn slices_case() {
        let mut j = [1, 2, 3, 4];
        print_u32(slices(&mut j));
        print_u32(slices(&mut j[1..]));
        for x in j {
            print_u32(x)
        }
    }

    fn bytes() {
        let mut j = [1u8, 2, 3, 4];
        {
            let [a, r @ ..] = &mut j;
            r[0] = 200;
            *a = r.len() as u8;
            r.copy_from_slice(&[9, 8, 7]);
        }
        for x in j {
            print_u32(x as u32)
        }
    }

    #[inline(never)]
    fn rd<T: Copy>(p: *const T) -> T {
        unsafe { p.read() }
    }
    #[inline(never)]
    fn wr<T: Copy>(p: *mut T, v: T) {
        unsafe { p.write(v) }
    }
    fn recast() {
        let i = [-1i8, 2];
        print_u32(rd(&raw const i[0] as *const u8) as u32);
        let mut u = [200u8, 3];
        print_i32(rd(u.as_ptr() as *const i8) as i32);
        wr(&raw mut u[1] as *mut i8, -2);
        print_u32(u[1] as u32);
        let f = [1.5f32, -2.0];
        print_u32(rd(&raw const f[1] as *const u32));
        let mut w = [0x3fc00000u32, 0];
        print_f64(rd(w.as_ptr() as *const f32) as f64);
        wr(w.as_mut_ptr().wrapping_add(1) as *mut f32, 2.0);
        print_u32(w[1]);
        let b = [true, false];
        print_u32(
            rd(b.as_ptr() as *const u8) as u32 * 10 + rd(&raw const b[1] as *const u8) as u32,
        );
        let d = [1.0f64];
        print_u64(rd(d.as_ptr() as *const u64));
        let q = [-1i64];
        print_u64(rd(q.as_ptr() as *const u64));
        let v = [u32::MAX, 5];
        print_i32(rd(v.as_ptr() as *const i32));
    }

    fn recast_slice() {
        let mut u = vec![200u8, 3, 255];
        let s = unsafe { core::slice::from_raw_parts(u.as_ptr() as *const i8, 3) };
        print_i32(s.iter().map(|x| *x as i32).sum());
        {
            let s = unsafe { core::slice::from_raw_parts_mut(u.as_mut_ptr() as *mut i8, 3) };
            s[0] = -1;
            s.sort();
        }
        print_u32(u[0] as u32 * 1000 + u[1] as u32 * 10 + u[2] as u32 % 10);
        let f = [1.0f32, -1.0];
        let s = unsafe { core::slice::from_raw_parts(f.as_ptr().cast::<u32>(), 2) };
        print_u32(s[0]);
        print_u32(s[1]);
        print_bool(s.as_ptr() as usize == f.as_ptr() as usize);
        print_bool(core::ptr::eq(s.as_ptr() as *const f32, f.as_ptr()));
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    #[repr(u8)]
    enum E {
        A,
        B,
        C,
    }
    fn recast_enum() {
        let e = [E::B, E::C];
        print_u32(rd(e.as_ptr() as *const u8) as u32);
        print_u32(rd(&raw const e[1] as *const u8) as u32);
        let u = [2u8, 0];
        print_str(&format!("{:?}", rd(u.as_ptr() as *const E)));
        let c = ['a', 'é'];
        print_u32(rd(&raw const c[1] as *const u32));
        let u = [97u32];
        print_str(&format!("{}", rd(u.as_ptr() as *const char)));
        let o = [Some(true), None];
        print_u32(rd(o.as_ptr() as *const u8) as u32);
    }

    fn erase() {
        let j = [1u32, 2, 3];
        let p = &raw const j as *const ();
        let q = p as *const [u32; 3];
        unsafe {
            print_u32((*q)[1]);
            print_u32((*(p as *const u32).add(2)));
        }
        let s = (1u32, "x");
        let p = &raw const s as *const ();
        print_str(unsafe { (*(p as *const (u32, &str))).1 });
        let r = &raw const j[1..] as *const [u32; 2];
        let p = r as *const ();
        print_u32(unsafe { (*(p as *const [u32; 2]))[1] });
    }

    fn flat() {
        let mut j = [[1u32, 2], [3, 4], [5, 6]];
        {
            let f = j.as_flattened_mut();
            f[3] = 40;
            f.swap(0, 5);
            print_u32(f.iter().sum());
            let (c, r) = f.as_chunks::<2>();
            print_u32(c[1][1]);
            print_usize(r.len());
        }
        print_u32(j[0][0] * 100 + j[1][1]);
        let v = vec![[1u8, 2], [3, 4]];
        let f: Vec<u8> = v.into_flattened();
        print_usize(f.len());
        print_u32(f[3] as u32);
        let n = [[[1i16; 2]; 2]; 2];
        print_i32(
            n.as_flattened()
                .as_flattened()
                .iter()
                .map(|x| *x as i32)
                .sum(),
        );
        let p = j.as_ptr() as *const u32;
        print_u32(unsafe { *p.add(3) });
    }

    struct Fld {
        x: u32,
        s: String,
        a: [u32; 3],
    }
    fn from_ref() {
        let mut f = Fld {
            x: 5,
            s: "q".into(),
            a: [1, 2, 3],
        };
        {
            let r = core::slice::from_ref(&f.x);
            print_u32(r[0]);
            print_usize(r.iter().count());
            print_u32(r.iter().sum());
        }
        {
            let m = core::slice::from_mut(&mut f.x);
            m[0] = 6;
            for x in m.iter_mut() {
                *x += 1
            }
            m.reverse();
        }
        print_u32(f.x);
        {
            let r = core::slice::from_mut(&mut f.s);
            r[0].push('!');
            for x in r {
                x.push('?')
            }
        }
        print_str(&f.s);
        let o = Some(3u32);
        print_u32(o.as_slice()[0]);
        print_usize(o.iter().count());
        print_u32(o.as_slice().iter().sum());
        let one: &[u32; 1] = core::array::from_ref(&f.x);
        print_u32(one[0]);
        let y = 9u32;
        print_u32(
            core::slice::from_ref(&y)
                .iter()
                .rev()
                .copied()
                .max()
                .unwrap(),
        );
    }

    #[inline(never)]
    fn bytes_of<T>(t: &T) -> &[u8] {
        unsafe {
            core::slice::from_raw_parts(t as *const T as *const u8, core::mem::size_of::<T>())
        }
    }
    fn bytes_of_case() {
        for b in bytes_of(&0x01020304u32) {
            print_u32(*b as u32)
        }
        print_u32(bytes_of(&1.0f64)[7] as u32);
        print_u32(bytes_of(&[1u16, 0x203])[3] as u32);
        let v = vec![1.0f32, 2.0];
        let s = unsafe { core::slice::from_raw_parts(v.as_ptr() as *const u8, 8) };
        print_u32(s.iter().map(|x| *x as u32).sum());
        print_usize(s.as_ptr() as usize - v.as_ptr() as usize);
        let p = &0x01020304u32 as *const u32 as *const u8;
        unsafe {
            print_u32(*p as u32);
            print_u32(*p.add(3) as u32);
            print_u32(p.add(1).read() as u32);
            print_u32((p.add(2) as *const u16).read() as u32)
        }
    }

    fn bytes_mut() {
        let mut v = vec![1u32, 2];
        {
            let s = unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, 8) };
            s[1] = 1;
            s[4..8].copy_from_slice(&[9, 0, 0, 1]);
            s[7] += 1;
        }
        print_u32(v[0]);
        print_u32(v[1]);
        let mut x = 0u32;
        unsafe {
            *(&raw mut x as *mut u8).add(2) = 3;
            core::ptr::write_bytes((&raw mut x as *mut u8).add(3), 1, 1);
        }
        print_u32(x);
    }

    fn unaligned() {
        let b = [1u8, 2, 3, 4, 5, 6, 7, 8, 9];
        unsafe {
            let p = b.as_ptr();
            print_u32((p.add(1) as *const u32).read_unaligned());
            print_u32((p.add(4) as *const u32).read());
            print_u64((p.add(1) as *const u64).read_unaligned());
            print_u32((p.add(3) as *const u16).read_unaligned() as u32);
            print_u32((p as *const f32).read_unaligned().to_bits());
        }
        let v: Vec<u8> = b.iter().copied().collect();
        unsafe {
            print_u32((v.as_ptr().add(2) as *const u32).read_unaligned());
            let s = core::slice::from_raw_parts(v.as_ptr() as *const u32, 2);
            print_u32(s[1]);
        }
        let mut w = vec![0u8; 8];
        unsafe {
            (w.as_mut_ptr().add(3) as *mut u32).write_unaligned(0x01020304);
            (w.as_mut_ptr() as *mut u16).write(0x0506);
        }
        print_str(&format!("{w:?}"));
    }

    fn vec_cast() {
        let v = vec![200u8, 1];
        let mut v = core::mem::ManuallyDrop::new(v);
        let i: Vec<i8> = unsafe { Vec::from_raw_parts(v.as_mut_ptr() as *mut i8, 2, v.capacity()) };
        print_i32(i[0] as i32);
        let mut i = i;
        i.push(-3);
        print_i32(i.iter().map(|x| *x as i32).sum());
        let f = vec![1.0f32; 3];
        let mut f = core::mem::ManuallyDrop::new(f);
        let u: Vec<u32> = unsafe { Vec::from_raw_parts(f.as_mut_ptr().cast(), 3, f.capacity()) };
        print_u32(u[2]);
        let b: Box<[u8]> = vec![1, 2, 255].into();
        let c: Box<[i8]> = unsafe { Box::from_raw(Box::into_raw(b) as *mut [i8]) };
        print_i32(c[2] as i32);
    }

    use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::*};
    fn atomic() {
        let mut a = 5u32;
        {
            let x = unsafe { AtomicU32::from_ptr(&raw mut a) };
            x.fetch_add(2, SeqCst);
        }
        print_u32(a);
        let b = AtomicI32::new(-1);
        print_u32(unsafe { *(b.as_ptr() as *const u32) });
        let c = AtomicBool::new(true);
        print_bool(c.swap(false, SeqCst));
        print_bool(c.load(SeqCst));
        print_u32(unsafe { *(c.as_ptr() as *const u8) } as u32);
    }

    fn slice_eq() {
        let v = vec![1i8, -2];
        let u = unsafe { &*(&v[..] as *const [i8] as *const [u8]) };
        print_u32(u[1] as u32);
        print_bool(u == [1, 254]);
        print_usize(u.len());
        let h = unsafe { &*(&[1.0f32, 2.0][..] as *const [f32] as *const [u32]) };
        print_u32(h[1]);
    }

    fn heap_sizes() {
        use alloc::alloc::{alloc, dealloc, Layout};
        unsafe {
            let layout = Layout::from_size_align_unchecked(16, 8);
            let block = alloc(layout);
            let words = block as *mut i32;
            for i in 0..4 {
                *words.add(i) = i as i32 + 7;
            }
            print_i32(*words);
            let wide = block as *mut i64;
            print_i64(*wide);
            *wide.add(1) = -1;
            print_i32(*words.add(2));
            print_i32(*words.add(1));
            print_i32(*(block.add(4) as *mut i32));
            (block.add(12) as *mut i32).write(5);
            print_i32(*words.add(3));
            dealloc(block, layout);
        }
    }

    #[repr(C)]
    struct Head {
        len: usize,
        cap: usize,
    }
    unsafe fn thin<T: Clone>(items: &[T], show: fn(&T)) {
        use alloc::alloc::{alloc, dealloc, Layout};
        let (layout, at) = Layout::new::<Head>()
            .extend(Layout::array::<T>(items.len()).unwrap())
            .unwrap();
        unsafe {
            let block = alloc(layout.pad_to_align());
            (block as *mut Head).write(Head {
                len: items.len(),
                cap: items.len(),
            });
            let first = block.add(at) as *mut T;
            for (i, item) in items.iter().enumerate() {
                first.add(i).write(item.clone());
            }
            let head = &*(block as *const Head);
            print_usize(head.len + head.cap);
            let again = block.add(at) as *mut T;
            for i in 0..head.len {
                show(&*again.add(i));
            }
            for i in 0..(*(block as *mut Head)).len {
                core::ptr::drop_in_place(again.add(i));
            }
            dealloc(block, layout.pad_to_align());
        }
    }
    fn heap_layouts() {
        unsafe {
            thin(&[1u32, 2, 3], |x| print_u32(*x));
            thin(&[String::from("a"), String::from("b")], |x| print_str(x));
            thin(&[1u64 << 40, 5], |x| print_u64(*x));
            thin(&[true, false], |x| print_bool(*x));
            thin(&[(1u8, 2u32), (3, 4)], |x| print_u32(x.0 as u32 + x.1));
        }
        use alloc::alloc::{alloc, dealloc, Layout};
        unsafe {
            let layout = Layout::from_size_align_unchecked(16, 4);
            let block = alloc(layout);
            *(block as *mut u32) = 3;
            let rest = block.add(4) as *mut u32;
            for i in 0..3 {
                rest.add(i as usize).write(i * 10);
            }
            print_u32(*(block as *const u32));
            print_u32((0..3).map(|i| *rest.add(i)).sum());
            print_u32(*(block as *const u32).add(2));
            dealloc(block, layout);
            let bump = alloc(layout);
            *(bump.add(8) as *mut u16) = 7;
            *(bump.add(4) as *mut i32) = -7;
            *bump = 1;
            print_i32(
                *(bump.add(4) as *mut i32) + *(bump.add(8) as *mut u16) as i32 + *bump as i32,
            );
            dealloc(bump, layout);
        }
    }

    fn mixed_blocks() {
        use alloc::{rc::Rc, sync::Arc};
        let names: Rc<[String]> = ["a", "bc", "def"].map(String::from).to_vec().into();
        print_usize(names.iter().map(|n| n.len()).sum());
        print_str(names.last().unwrap());
        let other = Rc::clone(&names);
        print_bool(Rc::ptr_eq(&names, &other));
        drop(names);
        print_str(&other[1]);
        let triples: Arc<[(u8, u64, u32)]> = (1..4u8).map(|i| (i, u64::from(i) << 33, 7)).collect();
        print_u64(triples.iter().map(|t| t.1 + u64::from(t.0)).sum());
        let none: Rc<[[u32; 5]]> = Rc::from(Vec::new());
        print_usize(none.len());
        let nested: Rc<[Vec<u16>]> = vec![vec![1], vec![2, 3]].into();
        print_u32(nested.iter().flatten().map(|x| u32::from(*x)).sum());
        use alloc::alloc::{alloc, dealloc, Layout};
        unsafe {
            let layout = Layout::from_size_align(20, 4).unwrap();
            let block = alloc(layout);
            let first = block as *mut (u32, u32, u32);
            first.write((1, 2, 3));
            let tail = block.add(12) as *mut u32;
            tail.write(4);
            print_u32((*first).2 + *tail);
            print_i32((tail as *const u8).offset_from(first as *const u8) as i32);
            print_bool((first.add(1) as *const u8) == (tail as *const u8));
            print_bool((first as *const u8) < (tail as *const u8));
            print_usize(tail as usize - first as usize);
            dealloc(first as *mut u8, layout);
        }
    }

    pub(super) const CASES: &[Case] = &[
        ("split_case", split_case),
        ("mid_case", mid_case),
        ("nest_case", nest_case),
        ("byval_case", byval_case),
        ("raw_case", raw_case),
        ("arr2_case", arr2_case),
        ("assign_case", assign_case),
        ("slices_case", slices_case),
        ("bytes", bytes),
        ("recast", recast),
        ("recast_slice", recast_slice),
        ("recast_enum", recast_enum),
        ("erase", erase),
        ("flat", flat),
        ("from_ref", from_ref),
        ("bytes_of_case", bytes_of_case),
        ("bytes_mut", bytes_mut),
        ("unaligned", unaligned),
        ("vec_cast", vec_cast),
        ("atomic", atomic),
        ("slice_eq", slice_eq),
        ("heap_sizes", heap_sizes),
        ("heap_layouts", heap_layouts),
        ("mixed_blocks", mixed_blocks),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(recasts::CASES);
}
