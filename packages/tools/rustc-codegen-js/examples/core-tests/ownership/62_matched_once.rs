//! What a `match` looks at is evaluated once, however many tests the arms come to: a call that moves
//! something on, in front of or-patterns, ranges and `matches!`, for enums and for integers of every
//! width. An enum has no order in JavaScript, so `A | B` is two comparisons there.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Every scrutinee is a call with an effect that the case prints.
mod branches {
    use super::*;

    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Word,
        Digit,
        Space,
        End,
    }
    struct Lexer<'a> {
        bytes: &'a [u8],
        at: usize,
    }
    impl Lexer<'_> {
        #[inline(never)]
        fn next(&mut self) -> Kind {
            let kind = match self.bytes.get(self.at) {
                None => Kind::End,
                Some(b'0'..=b'9') => Kind::Digit,
                Some(b' ') => Kind::Space,
                Some(_) => Kind::Word,
            };
            self.at += 1;
            kind
        }
    }
    #[inline(never)]
    fn tick(n: &Cell<u32>) -> u32 {
        n.set(n.get() + 1);
        n.get()
    }
    #[inline(never)]
    fn tick64(n: &Cell<u64>) -> u64 {
        n.set(n.get() + 1);
        n.get()
    }
    #[inline(never)]
    fn tick_i64(n: &Cell<i64>) -> i64 {
        n.set(n.get() + 1);
        n.get()
    }
    #[inline(never)]
    fn tick128(n: &Cell<u128>) -> u128 {
        n.set(n.get() + 1);
        n.get()
    }
    #[inline(never)]
    fn pop(v: &mut Vec<u32>) -> Option<u32> {
        v.pop()
    }
    #[inline(never)]
    fn pop_big(v: &mut Vec<u64>) -> Result<u64, String> {
        v.pop().ok_or_else(|| "empty".to_owned())
    }
    #[derive(Clone, Copy)]
    #[repr(u8)]
    enum Level {
        Low = 1,
        Mid = 2,
        High = 3,
        Top = 9,
    }
    #[inline(never)]
    fn level(n: &Cell<u32>) -> Level {
        match tick(n) % 4 {
            0 => Level::Low,
            1 => Level::Mid,
            2 => Level::High,
            _ => Level::Top,
        }
    }
    fn tags() {
        let mut l = Lexer {
            bytes: b"a1 b",
            at: 0,
        };
        let mut text = 0;
        loop {
            match l.next() {
                Kind::Word | Kind::Digit => text += 1,
                Kind::Space => text += 10,
                Kind::End => break,
            }
        }
        print_u32(text);
        print_usize(l.at);
        let mut l = Lexer {
            bytes: b"  1",
            at: 0,
        };
        while matches!(l.next(), Kind::Space | Kind::End) {}
        print_usize(l.at);
        if !matches!(l.next(), Kind::Word | Kind::Digit) {
            print_usize(l.at)
        }
        if let Kind::Digit | Kind::Space = l.next() {
            print_str("no")
        }
        print_usize(l.at);
    }

    fn wide() {
        let n = Cell::new(2u64);
        match tick64(&n) {
            3..=5 => print_str("in"),
            _ => print_str("out"),
        }
        print_u64(n.get());
        if (4..=6).contains(&tick64(&n)) {
            print_str("in")
        }
        print_u64(n.get());
        let i = Cell::new(-3i64);
        match tick_i64(&i) {
            -2..=1 => print_str("in"),
            _ => print_str("out"),
        }
        print_i64(i.get());
        while !matches!(tick_i64(&i), 3..=4) {}
        print_i64(i.get());
        let w = Cell::new(1u128 << 100);
        match tick128(&w) {
            5..=9 => print_str("in"),
            x => print_u32((x - (1 << 100)) as u32),
        }
        print_u32(w.get() as u32);
    }

    fn narrow() {
        let n = Cell::new(0);
        match tick(&n) {
            1 | 2 | 3 => print_str("few"),
            4..=9 => print_str("some"),
            _ => print_str("many"),
        }
        print_u32(n.get());
        if matches!(tick(&n), 5..=8) {
            print_str("no")
        }
        print_u32(n.get());
        match level(&n) {
            Level::Low | Level::Mid => print_str("low"),
            Level::High => print_str("high"),
            Level::Top => print_str("top"),
        }
        print_u32(n.get());
        if !matches!(level(&n), Level::Mid | Level::High) {
            print_str("ends")
        }
        print_u32(n.get());
    }

    fn dropped() {
        let mut v = vec![1u32, 2, 3, 4];
        pop(&mut v);
        pop(&mut v);
        print_usize(v.len());
        let _ = pop(&mut v);
        print_usize(v.len());
        let mut b = vec![1u64, 2];
        pop_big(&mut b).ok();
        print_usize(b.len());
        drop(pop_big(&mut b));
        print_usize(b.len());
    }

    fn nested() {
        let n = Cell::new(0u32);
        let k = Cell::new(0u64);
        let mut out = 0u32;
        for _ in 0..6 {
            out = out * 10
                + match (tick(&n) % 3, level(&n)) {
                    (0 | 1, Level::Low | Level::Mid) => 1,
                    (_, Level::High | Level::Top) => match tick64(&k) {
                        1..=2 => 2,
                        3 => 3,
                        _ => 4,
                    },
                    _ => 5,
                }
        }
        print_u32(out);
        print_u32(n.get());
        print_u64(k.get());
    }

    pub(super) const CASES: &[Case] = &[
        ("tags", tags),
        ("wide", wide),
        ("narrow", narrow),
        ("dropped", dropped),
        ("nested", nested),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(branches::CASES);
}
