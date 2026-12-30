//! Constants that nothing was written to, or not everywhere. Such a byte is no zero: `slice::sort` has a
//! buffer of them on the stack, which becomes one of its elements with the first that is moved there.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Long enough for the buffer, with elements and closures of either memory model.
mod sorts {
    use super::*;
    use core::hint::black_box as bb;
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Span {
        at: (u32, u32),
        len: u64,
        open: bool,
    }
    fn noise(n: u32) -> u32 {
        n.wrapping_mul(2654435761).rotate_left(7) ^ 0x5bd1
    }
    #[inline(never)]
    fn stable_pairs() {
        let mut all: Vec<(Span, Span)> = (0..60)
            .map(|i| {
                let s = Span {
                    at: (noise(i) % 97, i),
                    len: noise(i) as u64,
                    open: i % 2 == 0,
                };
                (s, Span { len: i as u64, ..s })
            })
            .collect();
        all.sort_by(|a, b| a.0.at.0.cmp(&b.0.at.0));
        print_bool(all.windows(2).all(|w| (w[0].0.at) <= (w[1].0.at)));
        print_u32(all[7].0.at.1);
        print_u64(all[59].1.len);
        all.sort_by_key(|p| core::cmp::Reverse(p.1.len));
        print_u64(all[0].1.len);
        all.sort_unstable_by_key(|p| p.0.len);
        print_u32(all[30].0.at.1);
    }
    #[inline(never)]
    fn stable_strings() {
        let mut all: Vec<String> = (0..120).map(|i| format!("{}-{i}", noise(i) % 31)).collect();
        all.sort();
        print_str(&all[17]);
        print_str(&all[119]);
        all.sort_by_key(|s| s.len());
        print_str(&all[0]);
        print_str(&all[60]);
        let mut boxed: Vec<(Box<u32>, Option<String>)> = (0..80)
            .map(|i| {
                (
                    Box::new(noise(i) % 40),
                    (i % 3 == 0).then(|| format!("{i}")),
                )
            })
            .collect();
        boxed.sort_by(|a, b| a.0.cmp(&b.0));
        print_u32(*boxed[40].0);
        print_str(
            &boxed
                .iter()
                .filter_map(|b| b.1.as_deref())
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    #[inline(never)]
    fn stable_numbers() {
        let mut a: Vec<u64> = (0..300).map(|i| noise(i) as u64 * 5).collect();
        a.sort();
        print_u64(a[150]);
        let mut b: Vec<f64> = (0..90).map(|i| noise(i) as f64 / 3.0).collect();
        b.sort_by(|a, b| b.total_cmp(a));
        print_u64(b[45] as u64);
        let mut c: Vec<(u8, bool)> = (0..200).map(|i| (noise(i) as u8, i % 7 == 0)).collect();
        c.sort();
        print_u32(c[100].0 as u32);
        let mut d: Vec<Option<u32>> = (0..70).map(|i| (i % 5 != 0).then(|| noise(i))).collect();
        d.sort();
        print_str(&format!("{:?}", &d[13..16]));
        let mut e: Vec<[u16; 3]> = (0..70)
            .map(|i| {
                let n = noise(i);
                [n as u16, (n >> 8) as u16, i as u16]
            })
            .collect();
        e.sort();
        print_u32(e[35][2] as u32);
        let mut f: Vec<&str> = "the quick brown fox jumps over the lazy dog and then some more words are needed for this to be long enough to need a buffer".split(' ').collect();
        f.sort_by_key(|w| w.len());
        print_str(&f.join(" "));
    }
    // Elements outside of linear memory that point into it, whose sort is compiled when the program is linked.
    #[derive(Clone, Copy)]
    struct Word {
        low: u16,
        high: u16,
    }
    struct Named<'a> {
        word: &'a Word,
        name: String,
        n: u32,
    }
    #[inline(never)]
    fn stable_mixed() {
        let words: Vec<Word> = (0..90)
            .map(|i| {
                let n = noise(i);
                Word {
                    low: n as u16 % 50,
                    high: (n >> 16) as u16,
                }
            })
            .collect();
        print_u32(unsafe { mem::transmute::<Word, u32>(bb(Word { low: 1, high: 2 })) });
        let mut all: Vec<Named> = words
            .iter()
            .enumerate()
            .map(|(i, word)| Named {
                word,
                name: format!("w{i}"),
                n: i as u32,
            })
            .collect();
        all.sort_by(|a, b| a.word.low.cmp(&b.word.low));
        print_bool(
            all.windows(2)
                .all(|w| (w[0].word.low, w[0].n) <= (w[1].word.low, w[1].n)),
        );
        print_str(&all[44].name);
        print_u32(all.iter().map(|n| n.word.high as u32).sum());
        all.sort_unstable_by(|a, b| b.word.high.cmp(&a.word.high));
        print_str(&all[0].name);
        all.sort_by_key(|n| n.n);
        print_bool(
            all.iter()
                .enumerate()
                .all(|(i, n)| n.n == i as u32 && n.name[1..] == format!("{i}")),
        );
        let mut refs: Vec<(&Word, u32)> = words.iter().zip(0..).collect();
        refs.sort_by_key(|r| r.0.low);
        print_u32(refs[60].1);
        let mut own: Vec<Word> = words.clone();
        own.sort_by_key(|w| (w.low, w.high));
        print_u32(own[45].high as u32);
    }
    // The elements are objects, and what compares them is in linear memory.
    #[inline(never)]
    fn by_closure() {
        let mut pairs: Vec<(String, String)> = (0..70)
            .map(|i| (format!("{}", noise(i) % 23), format!("k{i}")))
            .collect();
        let mut word = bb(Word { low: 0, high: 7 });
        pairs.sort_by(move |a, b| {
            word.low = word.low.wrapping_add(1);
            let by = a.0.cmp(&b.0);
            if word.high == 7 {
                by
            } else {
                by.reverse()
            }
        });
        print_str(&pairs[0].1);
        print_str(&pairs[33].0);
        print_str(&pairs[33].1);
        print_str(&pairs[69].1);
        word.high = 8;
        pairs.sort_by(move |a, b| {
            let by = a.1.len().cmp(&b.1.len()).then_with(|| a.1.cmp(&b.1));
            if word.high == 7 {
                by
            } else {
                by.reverse()
            }
        });
        print_str(&pairs.iter().map(|p| p.1.as_str()).collect::<String>());
        let mut all: Vec<(Option<Box<u32>>, u64)> = (0..50)
            .map(|i| ((i % 4 != 0).then(|| Box::new(noise(i) % 9)), i as u64))
            .collect();
        all.sort_by_key(move |a| (a.0.as_deref().copied(), word.high));
        print_u64(all[20].1);
        print_u32(all.iter().filter_map(|a| a.0.as_deref()).sum());
    }
    pub(super) const CASES: &[Case] = &[
        ("stable_pairs", stable_pairs),
        ("stable_strings", stable_strings),
        ("stable_numbers", stable_numbers),
        ("stable_mixed", stable_mixed),
        ("by_closure", by_closure),
    ];
}

/// Whole arrays, parts of them, and what is next to them.
mod constants {
    use super::*;
    use core::hint::black_box as bb;
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Span {
        at: (u32, u32),
        len: u64,
        open: bool,
    }
    #[derive(Clone, Copy)]
    struct Word {
        low: u16,
        high: u16,
    }
    struct Block {
        align: [u64; 0],
        bytes: [MaybeUninit<u8>; 512],
        used: usize,
    }
    impl Block {
        const NEW: Block = Block {
            align: [],
            bytes: [const { MaybeUninit::uninit() }; 512],
            used: 0,
        };
    }
    const HALF: [MaybeUninit<u8>; 100] = {
        let mut all = [const { MaybeUninit::uninit() }; 100];
        let mut i = 0;
        while i < 50 {
            all[i] = MaybeUninit::new(i as u8 * 3);
            i += 1
        }
        all
    };
    const FULL: [MaybeUninit<u8>; 100] = [MaybeUninit::new(9); 100];
    const WORDS: [MaybeUninit<u64>; 80] = [const { MaybeUninit::uninit() }; 80];
    const NESTED: ([MaybeUninit<[u16; 2]>; 3], MaybeUninit<(u32, bool)>, u8) = (
        [const { MaybeUninit::uninit() }; 3],
        MaybeUninit::uninit(),
        4,
    );
    static SLOTS: &[MaybeUninit<u8>] = &[const { MaybeUninit::uninit() }; 300];
    /// A `T` in linear memory has this compiled when the program is linked.
    #[inline(never)]
    fn unwritten<T: Copy>(beside: T) -> T {
        unsafe {
            let kept = bb([beside; 2]);
            let mut block = bb(Block::NEW);
            let p = block.bytes.as_mut_ptr().cast::<(Span, Span)>();
            let s = Span {
                at: (1, 2),
                len: 3,
                open: true,
            };
            for i in 0..5 {
                p.add(i).write((Span { len: i as u64, ..s }, s));
                block.used += 1
            }
            print_u64(
                (0..block.used)
                    .map(|i| (*p.add(i)).0.len + (*p.add(i)).1.at.1 as u64)
                    .sum(),
            );
            print_usize(block.align.len());
            let mut other = bb(Block::NEW);
            let q = other.bytes.as_mut_ptr().cast::<Option<Box<u32>>>();
            q.write(Some(Box::new(5)));
            q.add(1).write(None);
            print_u32(q.read().map_or(0, |b| *b));
            print_bool((*q.add(1)).is_none());
            let mut half = bb(HALF);
            print_u32(half[49].assume_init() as u32);
            half[50].write(7);
            print_u32(half[50].assume_init() as u32 + half[1].assume_init() as u32);
            print_u32(bb(FULL).iter().map(|b| b.assume_init() as u32).sum());
            let mut words = bb(WORDS);
            words[79].write(1 << 40);
            words[0] = words[79];
            print_u64(words[0].assume_init());
            let mut nested = bb(NESTED);
            nested.0[2].write([5, 6]);
            (*nested.0[1].as_mut_ptr())[1] = 8;
            nested.1.write((9, true));
            print_u32(
                nested.0[2].assume_init()[1] as u32 + nested.1.assume_init().0 + nested.2 as u32,
            );
            print_u32((*nested.0[1].as_ptr())[1] as u32);
            print_usize(bb(SLOTS).len());
            let mut slots = SLOTS.to_vec();
            slots[299].write(3);
            print_u32(slots[299].assume_init() as u32);
            kept[1]
        }
    }
    fn beside_a_number() {
        print_u32(unwritten(5_u32))
    }

    fn beside_a_word() {
        let word = unwritten(bb(Word { low: 3, high: 4 }));
        print_u32(word.low as u32 * 10 + word.high as u32)
    }

    pub(super) const CASES: &[Case] = &[
        ("beside_a_number", beside_a_number),
        ("beside_a_word", beside_a_word),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(sorts::CASES);
    run(constants::CASES);
}
