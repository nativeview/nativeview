//! A cast from the elements of an ordinary `Vec` or array to `[T; N]`, in a program that has `[T; N]` in
//! linear memory: `as_chunks_mut`, `first_chunk_mut`, `try_into`. The storage moves there and the
//! JavaScript array goes on showing it, so what is written through one is read through the other.
//! And arrays of numbers read as other numbers, which takes no memory at all, and pointers that lost
//! their type or became a number on the way.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `chunks` and its neighbours are generic and not inlined: they see only the pointer.
mod arrays {
    use super::*;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Alt {
        a: u32,
        b: u32,
    }
    #[inline(never)]
    fn chunks<T: Copy, const N: usize>(items: &mut [T], with: [T; N]) -> usize {
        let (chunks, rest) = items.as_chunks_mut::<N>();
        let count = chunks.len();
        chunks[count - 1] = with;
        chunks[0][1] = chunks[0][0];
        count * 10 + rest.len()
    }
    #[inline(never)]
    fn read<T: Copy, const N: usize>(items: &[T]) -> &[[T; N]] {
        items.as_chunks::<N>().0
    }
    #[inline(never)]
    fn first<T, const N: usize>(items: &mut [T]) -> &mut [T; N] {
        items.first_chunk_mut::<N>().unwrap()
    }
    #[inline(never)]
    fn as_ref<const N: usize>(items: &[u32]) -> &[u32; N] {
        items.try_into().ok().unwrap()
    }
    #[inline(never)]
    fn total(items: &[u32; 2]) -> u32 {
        items[0] * 10 + items[1]
    }
    #[inline(never)]
    fn swap2<T, const N: usize>(a: &mut [T; N], b: &mut [T; N]) {
        mem::swap(a, b)
    }
    fn chunk_writes() {
        let l = nums([1u32, 2]);
        let mut v = vec![1u32, 2, 3, 4, 5, 6, 7];
        print_usize(chunks(&mut v, l.nums));
        for x in &v {
            print_u32(*x)
        }
        let mut a = [9u32; 5];
        print_usize(chunks(&mut a, [7, 8]));
        for x in a {
            print_u32(x)
        }
        print_bool(a == [9, 9, 7, 8, 9]);
        print_bool(a == [9, 9, 9, 9, 9]);
        print_usize(a.len());
    }

    fn chunk_reads() {
        let l = nums([1u32, 2]);
        let v: Vec<u32> = (0..9).collect();
        let c = read::<u32, 2>(&v);
        print_usize(c.len());
        for x in c {
            print_u32(total(x))
        }
        print_u32(total(&l.nums));
        print_u32(v.iter().sum());
        drop(v);
        let w = vec![5u32; 4];
        print_u32(read::<u32, 2>(&w).iter().flatten().sum());
    }

    fn array_refs() {
        let l = nums([1u32, 2]);
        let mut v = vec![3u32, 4, 5];
        {
            let f = first::<u32, 2>(&mut v[1..]);
            f[0] = 40;
            f.reverse();
        }
        for x in &v {
            print_u32(*x)
        }
        print_u32(total(as_ref(&v[..2])));
        let mut m = l;
        swap2(first::<u32, 2>(&mut v), &mut m.nums);
        print_u32(v[0] * 100 + v[1] * 10 + v[2]);
        print_u32(total(&m.nums));
        v.push(6);
        v.insert(0, 8);
        print_u32(v[0] * 10 + v[4]);
        print_usize(v.len());
    }

    fn small_kinds() {
        let l = nums([true, false]);
        let mut f = vec![true, true, false, true, true];
        print_usize(chunks(&mut f, l.nums));
        for x in &f {
            print_bool(*x)
        }
        let k = nums([-1i16, 5]);
        let mut h = [1i16, 2, 3, 4];
        print_usize(chunks(&mut h, k.nums));
        for x in h {
            print_i32(x as i32)
        }
    }

    fn wide_kinds() {
        let l = nums([1u64 << 60, 2]);
        let mut v = vec![3u64, 4, 5, 6, 7];
        print_usize(chunks(&mut v, l.nums));
        for x in &v {
            print_u64(*x)
        }
        let k = nums([0.5f64, -1.0]);
        let mut f = vec![1.5f64, 2.5, 3.5];
        print_usize(chunks(&mut f, k.nums));
        for x in &f {
            print_u64(x.to_bits())
        }
    }

    fn text_kinds() {
        let l = nums(["a", "b"]);
        let mut v = vec!["x", "yy", "zzz"];
        print_usize(chunks(&mut v, l.nums));
        for x in &v {
            print_str(x)
        }
        print_str(&v.concat());
    }

    fn loops() {
        let l = nums([1u32, 1]);
        let mut sum = 0u32;
        for i in 0..200u32 {
            let mut a = [i, i + 1, i + 2, i + 3];
            first::<u32, 2>(&mut a)[1] += l.nums[0];
            sum = sum.wrapping_add(a[1]).wrapping_add(total(as_ref(&a[2..])));
            let v = vec![i; 4];
            sum += read::<u32, 2>(&v)[1][1];
        }
        print_u32(sum);
    }

    fn rows() {
        let l = nums([1u32, 2, 3]);
        let mut rows = vec![[1u32, 2], [3, 4], [5, 6]];
        {
            let flat = rows.as_flattened_mut();
            print_usize(chunks(flat, l.nums));
        }
        for r in &rows {
            print_u32(r[0] * 10 + r[1])
        }
        rows.push([7, 8]);
        print_u32(rows.iter().map(|r| r[1]).sum());
    }

    fn transmutes() {
        unsafe {
            print_u64(mem::transmute::<[u32; 2], u64>([1, 2]));
            let w: [u32; 2] = mem::transmute(1u64 << 33 | 5);
            print_u32(w[0] + w[1]);
            let b: [u8; 8] = mem::transmute([1.0f32, -2.0]);
            for x in b {
                print_u32(x as u32)
            }
            let f: [f32; 2] = mem::transmute(b);
            print_u32(f[1].to_bits());
            print_u64(mem::transmute::<[[u16; 2]; 2], u64>([[1, 2], [3, 4]]));
            let r: [[u16; 2]; 2] = mem::transmute(0x0004_0003_0002_0001u64);
            print_u32(r[1][0] as u32);
            print_u32(mem::transmute::<[bool; 4], u32>([true, false, true, false]));
            let q: [u32; 4] = mem::transmute(1u128 << 100 | 7);
            print_u32(q[0] + q[3]);
            let h: [i16; 4] = mem::transmute(-2i64);
            print_i32(h[0] as i32 + h[3] as i32);
            let c: [char; 2] = mem::transmute([97u32, 98]);
            print_u32(c[1] as u32);
            let d: [i64; 2] = mem::transmute([1u32, 0, 0xffff_ffff, 0xffff_ffff]);
            print_i32((d[0] + d[1] * 2) as i32);
        }
    }

    fn equal() {
        let (a, b) = ([1u32, 2], [1u32, 3]);
        let v = vec![1u32, 2, 1, 3];
        print_bool(v[..2] == a);
        print_bool(v[2..] == a);
        print_bool(v.as_chunks::<2>().0 == [a, b]);
        print_bool([[1u16, 2], [3, 4]] == [[1u16, 2], [3, 5]]);
        print_bool([a, b] == [a, b]);
        print_bool([0.0f32, 1.0] == [-0.0, 1.0]);
        print_bool([f64::NAN] == [f64::NAN]);
    }

    fn struct_to_bytes() {
        let mut p = [Alt { a: 1, b: 2 }, Alt { a: 3, b: 4 }];
        let q = p.as_mut_ptr();
        unsafe {
            (*q.byte_add(8)).a = 30;
            print_u32((*q.cast::<u8>().add(8).cast::<Alt>()).a);
            print_usize(q.byte_add(8).byte_offset_from(q) as usize);
            print_u32((*q.wrapping_byte_add(16).wrapping_byte_sub(8)).b);
        }
        print_u32(p[1].a + p[0].b);
    }

    fn erased() {
        let bytes = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let words = [0x0403_0201u32, 0x0807_0605, 9];
        let mut v = vec![Alt { a: 1, b: 2 }, Alt { a: 3, b: 4 }, Alt { a: 5, b: 6 }];
        unsafe {
            let nothing = core::hint::black_box(bytes.as_ptr().add(2).cast::<()>());
            for x in *nothing.cast::<[u8; 4]>() {
                print_u32(x as u32)
            }
            print_u32(nothing.cast::<u16>().read_unaligned() as u32);
            let nothing = core::hint::black_box(words.as_ptr().add(1).cast::<()>());
            let w = *nothing.cast::<[u32; 2]>();
            print_u32(w[0] + w[1]);
            for x in *nothing.cast::<[u8; 3]>() {
                print_u32(x as u32)
            }
            let nothing = core::hint::black_box((&raw const words).cast::<()>());
            let w = *nothing.cast::<[u32; 3]>();
            print_u32(w[2]);
            let nothing = core::hint::black_box(v.as_mut_ptr().cast::<u8>().add(8).cast::<()>());
            (*nothing.cast::<Alt>()).b = 40;
            let alt = &mut *nothing.cast::<Alt>().wrapping_byte_add(8);
            alt.a += 10;
            print_u32(nothing.cast::<Alt>().read().a);
            let rows = [[1u16, 2], [3, 4], [5, 6]];
            let row = core::hint::black_box(rows.as_ptr()).wrapping_byte_add(4);
            print_u32((*row)[1] as u32);
            print_u32((*row.wrapping_byte_add(4))[0] as u32);
            let block = alloc::alloc::alloc(core::alloc::Layout::new::<Alt>()).cast::<()>();
            let made = core::hint::black_box(block).cast::<Alt>();
            made.write(Alt { a: 7, b: 8 });
            print_u32((*made).a + (*made).b);
            drop(Box::from_raw(made));
        }
        for x in &v {
            print_u32(x.a * 100 + x.b)
        }
    }

    fn erased_rows() {
        let j = [1u32, 2, 3, 4];
        let v = vec![Alt { a: 1, b: 2 }, Alt { a: 3, b: 4 }, Alt { a: 5, b: 6 }];
        let r = [[1u16, 2], [3, 4], [5, 6]];
        unsafe {
            let p = core::hint::black_box((&raw const j[2..]).cast::<[u32; 2]>().cast::<()>());
            print_u32((*p.cast::<[u32; 2]>())[1]);
            print_u32(*p.cast::<u32>());
            print_u32((*p.cast::<[u8; 8]>())[4] as u32);
            print_usize(p.addr() - j.as_ptr().addr());
            print_usize(p.addr() % 4);
            let p = core::hint::black_box((&raw const v[1..]).cast::<[Alt; 2]>().cast::<()>());
            print_usize(p.addr() - v.as_ptr().addr());
            print_u32((*p.cast::<[Alt; 2]>())[1].b);
            let p = core::hint::black_box((&raw const r[1]).cast::<()>());
            print_u32((*p.cast::<[u16; 2]>())[0] as u32);
            print_u32(*p.cast::<u16>().add(1) as u32);
        }
    }

    fn addresses() {
        let v = vec![Alt { a: 1, b: 2 }, Alt { a: 3, b: 4 }, Alt { a: 5, b: 6 }];
        let s = [Alt { a: 1, b: 2 }, Alt { a: 3, b: 4 }];
        let n = [1u16, 2, 3];
        let r = [[1u32, 2], [3, 4]];
        print_usize(v[1..].as_ptr().addr() - v.as_ptr().addr());
        print_usize(s[1..].as_ptr().addr() - s.as_ptr().addr());
        print_bool(v.as_ptr().addr() == v.as_ptr() as usize);
        print_bool(s.as_ptr().addr() == s.as_ptr().expose_provenance());
        print_usize(n[2..].as_ptr().addr() - n.as_ptr().addr());
        print_usize(r[1..].as_ptr().addr() - r.as_ptr().addr());
        print_bool(v.as_ptr().is_aligned());
        print_usize(v.as_ptr().align_offset(4));
        print_bool(ptr::addr_eq(&raw const v[1], v[1..].as_ptr()));
        let unsized_: *const [Alt] = &raw const v[1..];
        print_usize(unsized_.addr() - v.as_ptr().addr());
        let b = Box::new(Alt { a: 7, b: 8 });
        let p: *const Alt = &*b;
        print_bool(p.addr() == p as usize);
        print_bool(p.addr() != v.as_ptr().addr());
        print_usize(ptr::null::<Alt>().addr());
        print_usize(ptr::dangling::<Alt>().addr());
        let rc = Rc::new(Alt { a: 1, b: 2 });
        print_bool(Rc::as_ptr(&rc).addr() == Rc::as_ptr(&rc.clone()).addr());
        print_usize(Rc::as_ptr(&rc).addr() % 4);
        unsafe {
            let back = ptr::with_exposed_provenance::<Alt>(v[2..].as_ptr().expose_provenance());
            print_u32((*back).b);
            let bytes = v.as_ptr().cast::<u8>().add(8);
            print_usize(bytes.addr() - v.as_ptr().addr());
            let word: usize = mem::transmute(v[1..].as_ptr());
            print_bool(word == v[1..].as_ptr().addr());
        }
    }

    static TABLE: [u8; 96] = {
        let mut t = [0u8; 96];
        let mut i = 0;
        while i < 96 {
            t[i] = (i * 7 % 251) as u8;
            i += 1;
        }
        t
    };
    #[inline(never)]
    fn sum_from(p: core::ptr::NonNull<u8>, n: usize) -> u32 {
        (0..n).map(|i| unsafe { *p.add(i).as_ref() } as u32).sum()
    }
    fn long_text() {
        let l = nums([1u32, 2]);
        let name = "ada";
        let s = format!("use nativeview_reactive::Signal;\nuse nativeview_ui::prelude::*;\nuse nativeview_view::{{View, component, view}};\n\n{name}\n and quite a lot of text that follows it: {}", l.nums[1]);
        print_str(&s);
        print_usize(s.len());
        print_u32(sum_from(core::ptr::NonNull::from(&TABLE).cast(), 96));
        let p: *const u8 = unsafe { mem::transmute(&TABLE) };
        print_u32(unsafe { *p.add(95) } as u32 + l.nums[0]);
        let q = TABLE.as_ptr().cast::<[u8; 32]>();
        print_u32(unsafe { (*q.add(2))[31] } as u32);
        print_u32(TABLE.as_chunks::<4>().0[23][3] as u32);
    }

    pub(super) const CASES: &[Case] = &[
        ("chunk_writes", chunk_writes),
        ("chunk_reads", chunk_reads),
        ("array_refs", array_refs),
        ("small_kinds", small_kinds),
        ("wide_kinds", wide_kinds),
        ("text_kinds", text_kinds),
        ("loops", loops),
        ("rows", rows),
        ("transmutes", transmutes),
        ("equal", equal),
        ("struct_to_bytes", struct_to_bytes),
        ("erased", erased),
        ("erased_rows", erased_rows),
        ("addresses", addresses),
        ("long_text", long_text),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(arrays::CASES);
}
