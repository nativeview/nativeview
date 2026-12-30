//! Statics that point at each other, at themselves and into the middle of each other, that are written
//! through such a pointer, and that hold a `&mut` to a value without a name.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// See the file header.
mod statics {
    use super::*;

    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    struct Ring {
        name: &'static str,
        next: &'static Ring,
    }
    static RA: Ring = Ring {
        name: "a",
        next: &RB,
    };
    static RB: Ring = Ring {
        name: "b",
        next: &RC,
    };
    static RC: Ring = Ring {
        name: "c",
        next: &RA,
    };
    struct Key {
        key: [u8; 4],
        next: Option<&'static Key>,
        first: &'static u8,
    }
    static KA: Key = Key {
        key: *b"keya",
        next: Some(&KB),
        first: &KB.key[3],
    };
    static KB: Key = Key {
        key: *b"keyb",
        next: Some(&KA),
        first: &KA.key[2],
    };
    static KC: Key = Key {
        key: *b"keyc",
        next: None,
        first: &KC.key[1],
    };
    struct Hits {
        key: [u8; 4],
        hits: AtomicU32,
        last: Cell<u32>,
    }
    unsafe impl Sync for Hits {}
    static HITS: [Hits; 2] = [const {
        Hits {
            key: *b"hit0",
            hits: AtomicU32::new(5),
            last: Cell::new(0),
        }
    }; 2];
    static SECOND: &Hits = &HITS[1];
    static COUNTERS: (u32, [AtomicU32; 3]) = (9, [const { AtomicU32::new(1) }; 3]);
    static MIDDLE: &AtomicU32 = &COUNTERS.1[1];
    static mut BUF: [u8; 8] = *b"01234567";
    static mut CURSOR: *mut u8 = unsafe { (&raw mut BUF).cast::<u8>().add(3) };
    static mut GRID: [[u16; 2]; 3] = [[1, 2], [3, 4], [5, 6]];
    static mut CELL: *mut u16 = unsafe { &raw mut GRID[1][1] };
    static mut TOTAL: u32 = 3;
    static mut TOTAL_AT: &mut u32 = unsafe { &mut *(&raw mut TOTAL) };
    pub const MAGIC: &[u8; 16] = b"NV_PROG_DATA\0\0\0\0";
    const TAIL: &[u8] = MAGIC.split_at(3).1;
    const TEXT: &str = "header:value";
    const VALUE: &str = TEXT.split_at(7).1;
    const TEXT_AT: *const u8 = unsafe { TEXT.as_ptr().add(7) };
    const LONG: &[u32] = &[10, 20, 30, 40, 50];
    const LONG_AT: *const u32 = unsafe { LONG.as_ptr().add(2) };
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Tok {
        Eof,
        Word(&'static [u8; 4]),
        Num(u64),
        Many(&'static [Tok]),
        Wide { a: u8, b: &'static str },
    }
    const TOKS: &[Tok] = &[
        Tok::Eof,
        Tok::Word(b"word"),
        Tok::Num(1 << 60),
        Tok::Many(&[
            Tok::Num(1),
            Tok::Word(b"in__"),
            Tok::Wide { a: 3, b: "wide" },
        ]),
        Tok::Wide { a: 1, b: "end" },
    ];
    static TOK_AT: &Tok = &TOKS[3];
    #[repr(u8)]
    #[derive(Clone, Copy, PartialEq)]
    enum Op {
        Push = 3,
        Pop = 9,
        Neg = 200,
    }
    const OPS: &[Op; 4] = &[Op::Push, Op::Neg, Op::Pop, Op::Push];
    const OP_AT: &Op = &OPS[1];
    #[repr(C, packed)]
    #[derive(Clone, Copy)]
    struct Packed {
        a: u8,
        b: u32,
        key: [u8; 4],
        text: &'static str,
    }
    const PACKED: &[Packed; 2] = &[
        Packed {
            a: 1,
            b: 0x01020304,
            key: *b"pack",
            text: "p",
        },
        Packed {
            a: 2,
            b: 0x05060708,
            key: *b"tail",
            text: "q",
        },
    ];
    trait Named {
        const NAME: &'static [u8; 4];
        const TABLE: &'static [(&'static [u8; 4], u32)] = &[(Self::NAME, 1), (b"base", 2)];
    }
    impl Named for u8 {
        const NAME: &'static [u8; 4] = b"u8__";
    }
    impl Named for u16 {
        const NAME: &'static [u8; 4] = b"u16_";
        const TABLE: &'static [(&'static [u8; 4], u32)] = &[(<u8 as Named>::NAME, 7)];
    }
    #[inline(never)]
    fn total<T: Named>() -> u32 {
        T::TABLE.iter().map(|(k, n)| k[1] as u32 * n).sum()
    }
    #[inline(never)]
    fn show(b: &[u8]) {
        for x in b {
            print_u32(*x as u32)
        }
    }
    #[inline(never)]
    fn walk(mut r: &'static Ring, n: usize) -> String {
        let mut s = String::new();
        for _ in 0..n {
            s.push_str(r.name);
            r = r.next
        }
        s
    }
    fn rings() {
        print_str(&walk(&RA, 7));
        print_bool(core::ptr::eq(RA.next.next.next, &RA));
        print_bool(core::ptr::eq(RC.next, &RA));
    }

    fn keys() {
        let mut k = &KA;
        for _ in 0..3 {
            show(&k.key);
            k = k.next.unwrap()
        }
        print_bool(core::ptr::eq(KA.next.unwrap().next.unwrap(), &KA));
        print_u32(*KA.first as u32);
        print_u32(*KB.first as u32);
        print_u32(*KC.first as u32);
        print_bool(KC.next.is_none());
        print_bool(core::ptr::eq(KC.first, &KC.key[1]));
        print_u32(u32::from_le_bytes(KB.key));
    }

    fn hits() {
        HITS[1].hits.fetch_add(2, Relaxed);
        SECOND.last.set(77);
        print_u32(SECOND.hits.load(Relaxed));
        print_u32(HITS[1].last.get());
        print_u32(HITS[0].hits.load(Relaxed));
        print_u32(HITS[0].last.get());
        show(&SECOND.key);
        print_bool(core::ptr::eq(SECOND, &HITS[1]));
        print_u32(u32::from_be_bytes(HITS[0].key));
    }

    fn middle() {
        MIDDLE.fetch_add(4, Relaxed);
        print_u32(COUNTERS.1[1].load(Relaxed));
        print_u32(COUNTERS.1[0].load(Relaxed));
        COUNTERS.1[1].store(50, Relaxed);
        print_u32(MIDDLE.load(Relaxed));
        print_u32(COUNTERS.0);
    }

    fn mutable() {
        unsafe {
            print_u32(*CURSOR as u32);
            *CURSOR = b'x';
            CURSOR = CURSOR.add(1);
            *CURSOR = b'y';
            show(&*(&raw const BUF));
            print_u32(u32::from_le_bytes(*(&raw const BUF).cast::<[u8; 4]>()));
            *CELL += 10;
            CELL = CELL.sub(1);
            *CELL += 20;
            print_u32(GRID[1][0] as u32);
            print_u32(GRID[1][1] as u32);
            *TOTAL_AT += 4;
            print_u32(TOTAL);
            TOTAL = 90;
            print_u32(*TOTAL_AT);
        }
    }

    fn tails() {
        show(TAIL);
        print_str(VALUE);
        print_usize(VALUE.len());
        unsafe {
            print_u32(*TEXT_AT as u32);
            print_u32(*TEXT_AT.add(1) as u32);
            print_u32(*TEXT_AT.sub(7) as u32);
            print_u32(*LONG_AT);
            print_u32(*LONG_AT.add(2));
            print_u32(*LONG_AT.sub(2));
            print_u32(core::slice::from_raw_parts(LONG_AT, 3).iter().sum());
            print_str(core::str::from_utf8_unchecked(core::slice::from_raw_parts(
                TEXT_AT, 5,
            )));
        }
    }

    fn weigh(t: &Tok) -> u64 {
        match t {
            Tok::Eof => 1,
            Tok::Word(w) => u32::from_le_bytes(**w) as u64,
            Tok::Num(n) => *n,
            Tok::Many(m) => m.iter().map(weigh).sum(),
            Tok::Wide { a, b } => *a as u64 * b.len() as u64,
        }
    }
    fn tokens() {
        for t in TOKS {
            print_u64(weigh(t))
        }
        print_u64(weigh(TOK_AT));
        print_bool(*TOK_AT == TOKS[3]);
        print_bool(TOKS[1] == Tok::Word(Box::leak(Box::new(nums(*b"word").nums))));
        print_bool(TOKS.contains(&Tok::Wide { a: 1, b: "end" }));
        print_str(&format!("{:?}", TOK_AT));
    }

    fn ops() {
        print_u32(*OP_AT as u32);
        for o in OPS {
            print_u32(*o as u32)
        }
        print_bool(OPS[3] == Op::Push);
        print_bool(OPS.iter().any(|o| *o == Op::Pop));
        let raw: [u8; 4] = unsafe { mem::transmute(*OPS) };
        show(&raw);
        print_u32(*OP_AT as u32);
    }

    fn packed() {
        let p = PACKED[1];
        let b = p.b;
        print_u32(b);
        show(&{ p.key });
        print_str({ p.text });
        print_u32(u32::from_le_bytes({ PACKED[0].key }));
        let all = *PACKED;
        let sum: u32 = all.iter().map(|p| p.b).sum();
        print_u32(sum);
        print_str({ all[0].text });
    }

    fn generic() {
        print_u32(total::<u8>());
        print_u32(total::<u16>());
        print_u32(u32::from_le_bytes(*u8::NAME));
        print_bool(u8::TABLE[0].0 == u16::TABLE[0].0);
    }

    static mut KEPT: &mut [u32; 2] = &mut [8, 9];
    fn nested() {
        unsafe {
            KEPT[0] += 1;
            print_u32(KEPT[0]);
            print_u32(KEPT[1]);
        }
    }

    fn captured() {
        let f = const { |i: usize| -> &'static [u8; 4] { [b"cap0", b"cap1"][i] } };
        show(f(1));
        print_u32(u32::from_le_bytes(*f(0)));
        let g: fn(usize) -> &'static [u8; 4] = f;
        show(g(0));
        let table: &'static [(fn(usize) -> &'static [u8; 4], &'static str)] =
            &[(|i| [b"tab0", b"tab1"][i], "first")];
        show((table[0].0)(1));
        print_str(table[0].1);
    }

    pub(super) const CASES: &[Case] = &[
        ("rings", rings),
        ("keys", keys),
        ("hits", hits),
        ("middle", middle),
        ("mutable", mutable),
        ("tails", tails),
        ("tokens", tokens),
        ("ops", ops),
        ("packed", packed),
        ("generic", generic),
        ("nested", nested),
        ("captured", captured),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(statics::CASES);
}
