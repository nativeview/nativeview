//! A loop gives back the linear stack that a pass took: what a callee returned on it, and the temporaries
//! that values are put together in. Every loop here runs often enough to use up the stack otherwise.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// What a pass keeps is a local, which has a slot of its own.
mod loops {
    use super::*;

    type Wide = Nums<u64, 12>;
    #[inline(never)]
    fn make(i: u32) -> Wide {
        let mut w = nums([i as u64; 12]);
        w.nums[3] += 1;
        w
    }
    #[inline(never)]
    fn find(i: u32) -> Option<Wide> {
        if i % 3 == 0 {
            None
        } else {
            Some(make(i))
        }
    }
    #[inline(never)]
    fn eat(w: Wide) -> u64 {
        w.nums[0] ^ w.nums[3] ^ w.pair.0 as u64
    }
    #[inline(never)]
    fn tried(i: u32) -> Result<Wide, u32> {
        if i % 7 == 0 {
            Err(i)
        } else {
            Ok(make(i))
        }
    }
    #[inline(never)]
    fn all_of(n: u32) -> Result<u64, u32> {
        let mut sum = 0;
        for i in 1..n {
            let w = tried(if i == n - 1 { 7 } else { i * 7 + 1 })?;
            sum += w.nums[3];
        }
        Ok(sum)
    }
    struct Steps {
        at: u32,
        last: Wide,
    }
    impl Iterator for Steps {
        type Item = Wide;
        fn next(&mut self) -> Option<Wide> {
            self.at += 1;
            if self.at > 30_000 {
                return None;
            }
            self.last.nums[0] += 1;
            let mut w = self.last;
            w.nums[1] = self.at as u64;
            Some(w)
        }
    }
    trait Source {
        fn give(&self, i: u32) -> Wide;
    }
    struct Plain;
    impl Source for Plain {
        fn give(&self, i: u32) -> Wide {
            make(i)
        }
    }
    struct Doubled(u32);
    impl Source for Doubled {
        fn give(&self, i: u32) -> Wide {
            let mut w = make(i * 2);
            w.nums[0] = self.0 as u64;
            w
        }
    }
    #[inline(never)]
    fn nest(depth: u32) -> Wide {
        let mut w = make(depth);
        if depth == 0 {
            return w;
        }
        for i in 0..3u32 {
            let inner = nest(depth - 1);
            w.nums[i as usize] += inner.nums[0] + inner.nums[3];
        }
        w
    }
    #[inline(never)]
    fn grown(mut w: Wide, n: u32) -> Wide {
        for i in 0..n {
            w = add(w, make(i));
            w.nums[2] ^= i as u64;
        }
        w
    }
    #[inline(never)]
    fn add(a: Wide, b: Wide) -> Wide {
        let mut r = a;
        for i in 0..12 {
            r.nums[i] = r.nums[i].wrapping_add(b.nums[i]);
        }
        r
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Cell2 {
        name: &'static str,
        w: Wide,
    }
    fn calls() {
        let mut sum = 0u64;
        for i in 0..30_000u32 {
            let w = make(i);
            sum += w.nums[3];
        }
        print_u64(sum);
    }

    fn two_calls() {
        let mut sum = 0u64;
        let mut prev = make(5);
        for i in 0..20_000u32 {
            let w = make(i);
            sum = sum.wrapping_add(w.nums[3] * prev.nums[0]);
            prev = w;
        }
        print_u64(sum);
        print_u64(prev.nums[3]);
    }

    fn options() {
        let mut sum = 0u64;
        for i in 0..30_000u32 {
            if let Some(w) = find(i) {
                sum += w.nums[3];
            }
            match find(i + 1) {
                Some(w) if w.nums[0] % 2 == 0 => sum += 1,
                Some(w) => sum += w.nums[1] & 1,
                None => sum += 5,
            }
        }
        print_u64(sum);
    }

    fn iterator() {
        let mut sum = 0u64;
        let mut steps = Steps {
            at: 0,
            last: make(1),
        };
        while let Some(w) = steps.next() {
            sum += w.nums[1];
        }
        print_u64(sum);
        print_u64(steps.last.nums[0]);
        let more = Steps {
            at: 0,
            last: make(2),
        }
        .filter(|w| w.nums[1] % 2 == 0)
        .map(|w| eat(w))
        .fold(0u64, |a, b| a.wrapping_add(b));
        print_u64(more);
    }

    fn aggregates() {
        let mut sum = 0u64;
        for i in 0..30_000u32 {
            sum += eat(Nums {
                pair: Pair(1, i as i32),
                nums: [i as u64; 12],
            });
            sum += eat(Nums {
                pair: bytes(),
                nums: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, i as u64],
            });
        }
        print_u64(sum);
    }

    fn question() {
        print_u64(all_of(20_000).unwrap_or(0));
        print_u32(all_of(20_000).err().unwrap_or(0));
    }

    fn dynamic() {
        let sources: [&dyn Source; 2] = [&Plain, &Doubled(3)];
        let pick: [fn(u32) -> Wide; 2] = [make, |i| make(i + 1)];
        let mut sum = 0u64;
        for i in 0..20_000u32 {
            sum += sources[i as usize % 2].give(i).nums[0];
            sum += pick[i as usize % 2](i).nums[3];
        }
        print_u64(sum);
    }

    fn nested() {
        let mut sum = 0u64;
        for i in 0..150u32 {
            let outer = make(i);
            for j in 0..150u32 {
                let inner = make(j);
                if inner.nums[3] > outer.nums[3] {
                    continue;
                }
                sum += inner.nums[0] * outer.nums[0];
            }
            sum += outer.nums[11];
        }
        print_u64(sum);
    }

    fn value_of_loop() {
        let mut i = 0u32;
        let w = loop {
            i += 1;
            let w = make(i);
            if w.nums[3] == 20_000 {
                break w;
            }
        };
        print_u64(w.nums[0]);
        let mut j = 0;
        let label = 'out: loop {
            let a = make(j);
            loop {
                let b = make(j + 1);
                j += 1;
                if b.nums[0] == 15_000 {
                    break 'out add(a, b);
                }
                if j % 100 == 0 {
                    break;
                }
            }
        };
        print_u64(label.nums[0]);
    }

    fn recursion() {
        let w = nest(8);
        print_u64(w.nums[0]);
        print_u64(w.nums[2]);
    }

    fn params() {
        let w = grown(make(1), 20_000);
        print_u64(w.nums[0]);
        print_u64(w.nums[2]);
        print_u64(w.nums[3]);
    }

    fn swaps() {
        let (mut a, mut b) = (make(1), make(2));
        for i in 0..30_001u32 {
            mem::swap(&mut a, &mut b);
            if i % 2 == 0 {
                a = mem::replace(&mut b, a);
            }
        }
        print_u64(a.nums[0]);
        print_u64(b.nums[0]);
    }

    fn kept() {
        let mut kept: Vec<Wide> = Vec::new();
        let mut named: Vec<Cell2> = Vec::new();
        let mut boxes: Vec<Box<Wide>> = Vec::new();
        for i in 0..12_000u32 {
            let w = make(i);
            if i % 3000 == 1 {
                kept.push(w);
                named.push(Cell2 { name: "n", w });
                boxes.push(Box::new(make(i + 1)));
            }
        }
        for i in 0..kept.len() {
            print_u64(kept[i].nums[3]);
            print_u64(named[i].w.nums[0]);
            print_str(named[i].name);
            print_u64(boxes[i].nums[0]);
        }
    }

    fn pointers() {
        let mut best: Option<&Wide> = None;
        let all = [make(3), make(9), make(4)];
        for round in 0..10_000u32 {
            for w in &all {
                let probe = make(round % 5);
                if probe.nums[0] == 4 && best.is_none_or(|b| b.nums[0] < w.nums[0]) {
                    best = Some(w);
                }
            }
        }
        print_u64(best.unwrap().nums[3]);
    }

    fn closures() {
        let base = make(7);
        let get = move |i: u32| {
            let mut w = base;
            w.nums[1] = i as u64;
            w
        };
        let mut sum = 0u64;
        for i in 0..30_000 {
            sum += get(i).nums[1] + get(i).nums[0];
        }
        print_u64(sum);
    }

    fn while_state() {
        let mut state = 0u8;
        let mut i = 0u32;
        let mut sum = 0u64;
        while i < 30_000 {
            state = match state {
                0 => {
                    sum += make(i).nums[0];
                    1
                }
                1 => {
                    if find(i).is_some() {
                        2
                    } else {
                        0
                    }
                }
                _ => {
                    sum += eat(make(i));
                    0
                }
            };
            i += 1;
        }
        print_u64(sum);
    }

    fn text() {
        let mut out = String::new();
        for i in 0..3_000u32 {
            let w = make(i);
            if i % 1000 == 7 {
                let _ = write!(out, "{}:{:?};", w.nums[3], &w.nums[..2]);
            }
        }
        print_str(&out);
    }

    pub(super) const CASES: &[Case] = &[
        ("calls", calls),
        ("two_calls", two_calls),
        ("options", options),
        ("iterator", iterator),
        ("aggregates", aggregates),
        ("question", question),
        ("dynamic", dynamic),
        ("nested", nested),
        ("value_of_loop", value_of_loop),
        ("recursion", recursion),
        ("params", params),
        ("swaps", swaps),
        ("kept", kept),
        ("pointers", pointers),
        ("closures", closures),
        ("while_state", while_state),
        ("text", text),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(loops::CASES);
}
