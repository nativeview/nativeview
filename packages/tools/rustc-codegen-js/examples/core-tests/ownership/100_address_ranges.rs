//! How long an address is good for, and how far: it leads back to every byte of what was exposed, nothing else
//! has one of those as long as that is there, and a program does not run out of them.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// More pointers than there would be room for if each kept its address.
const MANY: usize = 300_000;

/// Memory that is larger than a page.
mod large {
    use super::*;
    use core::hint::black_box as bb;

    #[inline(never)]
    unsafe fn read<T: Copy>(start: usize, at: usize) -> T {
        *((start + at * mem::size_of::<T>()) as *const T)
    }

    #[inline(never)]
    fn elements() {
        let bytes: Vec<u8> = (0..10_000).map(|n| n as u8).collect();
        let start = bytes.as_ptr() as usize;
        // These come right after it.
        let words: Vec<u32> = (0..5_000).collect();
        let other = words.as_ptr() as usize;
        let boxed: Box<[u64; 2_000]> = bb(Box::new([7; 2_000]));
        let third = boxed.as_ptr() as usize;
        let local = bb([1.5f32; 3_000]);
        let fourth = local.as_ptr() as usize;
        for at in [0, 1, 4_095, 4_096, 5_000, 9_999] {
            print_u32(unsafe { read::<u8>(start, at) } as u32);
        }
        for at in [0, 1_023, 1_024, 4_999] {
            print_u32(unsafe { read(other, at) });
        }
        print_u64(unsafe { read(third, 1_999) });
        print_f64(unsafe { read::<f32>(fourth, 2_999) } as f64);
        // A part of it, whose own start was exposed.
        let part = &bytes[6_000..];
        let start = part.as_ptr() as usize;
        print_u32(unsafe { read::<u8>(start, 3_999) } as u32);
    }

    #[inline(never)]
    fn is_apart<T>(a: &[T], b: &[T]) -> bool {
        let (a, b) = (a.as_ptr_range(), b.as_ptr_range());
        a.end <= b.start || b.end <= a.start
    }

    /// Without `unsafe`: whether one slice is a part of another.
    #[inline(never)]
    fn overlaps() {
        let all: Vec<Vec<u8>> = [10_000, 1, 4_096, 300, 70_000].map(|n| vec![1; n]).into();
        let mut apart = 0;
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                apart += is_apart(a, b) as u32;
            }
        }
        print_u32(apart);
        print_bool(is_apart(&all[0], &all[0][5_000..]));
        print_bool(is_apart(&all[0][..5_000], &all[0][5_000..]));
        let range = all[0].as_ptr_range();
        print_usize(
            all.iter()
                .filter(|other| range.contains(&other.as_ptr()))
                .count(),
        );
        print_bool(range.contains(&all[0][9_999..].as_ptr()));
    }

    /// A vector may move when it grows, and what was next to it stays where it is.
    #[inline(never)]
    fn growing() {
        let mut list: Vec<u32> = Vec::with_capacity(4);
        let next: Vec<u32> = vec![9; 4];
        let (_, beside) = (list.as_ptr() as usize, next.as_ptr() as usize);
        let mut bad = 0;
        for n in 0..20_000 {
            list.push(n);
            let last = &raw const list[n as usize] as usize;
            bad += (unsafe { *(last as *const u32) } != n) as u32;
        }
        print_u32(bad);
        print_u32(unsafe { read(list.as_ptr() as usize, 19_999) });
        print_u32(unsafe { read(beside, 3) });
        list.truncate(10);
        list.shrink_to_fit();
        print_u32(unsafe { read(list.as_ptr() as usize, 9) });
    }

    pub(super) const CASES: &[Case] = &[
        ("elements", elements),
        ("overlaps", overlaps),
        ("growing", growing),
    ];
}

/// One pointer after the other.
mod many {
    use super::*;
    use core::hint::black_box as bb;

    #[derive(Clone)]
    struct Node {
        id: u32,
        name: &'static str,
    }

    #[inline(never)]
    fn boxes() {
        let first = Rc::new(Node {
            id: 1,
            name: "first",
        });
        let (at, mut bad) = (Rc::as_ptr(&first) as usize, 0);
        for id in 0..MANY as u32 {
            let node = Rc::new(Node { id, name: "one" });
            let start = Rc::as_ptr(&node) as usize;
            let value = Box::new(id);
            let same = &raw const *value as usize;
            bad += (start == at || same == start || same == at) as u32;
            bad +=
                unsafe { (*(start as *const Node)).id != id || *(same as *const u32) != id } as u32;
        }
        print_u32(bad);
        print_str(unsafe { (*(at as *const Node)).name });
    }

    #[inline(never)]
    fn lists() {
        let mut bad = 0;
        for n in 0..MANY {
            let list = vec![n as u32; 3];
            let start = list.as_ptr() as usize;
            bad += unsafe { *((start + 8) as *const u32) != n as u32 } as u32;
        }
        print_u32(bad);
    }

    #[inline(never)]
    fn texts() {
        let (mut sum, mut bad) = (0, 0);
        for n in 0..MANY as u32 / 4 {
            let text = alloc::format!("{n}");
            let part: &str = bb(&text);
            sum += part.as_ptr() as usize % 1;
            bad += unsafe { *(part.as_ptr() as usize as *const u8) != text.as_bytes()[0] } as u32;
            bad += part.as_ptr().is_null() as u32;
        }
        print_usize(sum);
        print_u32(bad);
    }

    /// Nothing but numbers is left of them, for a while.
    #[inline(never)]
    fn numbers() {
        let at: Vec<usize> = (0..20_000u32)
            .map(|id| Box::into_raw(Box::new(Node { id, name: "kept" })) as usize)
            .collect();
        let mut sorted = at.clone();
        sorted.sort();
        sorted.dedup();
        print_usize(sorted.len());
        let mut sum = 0;
        for at in at {
            let node = unsafe { Box::from_raw(at as *mut Node) };
            sum += node.id as usize + node.name.len();
        }
        print_usize(sum);
    }

    pub(super) const CASES: &[Case] = &[
        ("boxes", boxes),
        ("lists", lists),
        ("texts", texts),
        ("numbers", numbers),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(large::CASES);
    run(many::CASES);
}
