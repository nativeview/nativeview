//! Pointers in constants: what they point at may be in linear memory or not, at the start of an
//! allocation, in the middle of it or in a `static`, and nested in any type to any depth.
//! `[u8; 16]`, `[u8; 4]` and `[u32; 4]` are in linear memory here.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `only_passed` is about functions that hand such a constant on without looking at it.
mod constants {
    use super::*;

    pub const MAGIC: &[u8; 16] = b"NV_PROG_DATA\0\0\0\0";
    const WORDS: &[u32; 4] = &[1, 2, 3, 0x0403_0201];
    const DEEP: &&&[u8; 4] = &&&[1, 2, 3, 4];
    const PAIR: &(&[u8; 4], u32) = &(&[1, 2, 3, 4], 7);
    const LIST: &[&[u8; 4]; 2] = &[&[1, 2, 3, 4], b"abcd"];
    const MAYBE: &Option<&[u8; 4]> = &Some(b"abcd");
    static HELD: &[u8; 4] = b"held";
    struct Reader<'a> {
        data: &'a [u8],
        pos: usize,
    }
    impl<'a> Reader<'a> {
        #[inline]
        fn read_exact(&mut self, len: usize) -> Result<&'a [u8], u8> {
            if self.data.len() - self.pos < len {
                return Err(1);
            }
            let start = self.pos;
            self.pos = start + len;
            Ok(&self.data[start..self.pos])
        }
    }
    #[inline(never)]
    fn check(data: &[u8]) -> Result<usize, u8> {
        let mut r = Reader { data, pos: 0 };
        let magic = r.read_exact(16)?;
        if magic != MAGIC {
            return Err(9);
        }
        Ok(r.pos)
    }
    #[inline(never)]
    fn same<T: PartialEq + ?Sized>(a: &T, b: &T) -> bool {
        a == b
    }
    #[inline(never)]
    fn bits(a: &[u8; 16]) -> u128 {
        u128::from_le_bytes(*a)
    }
    fn magic() {
        let mut file: Vec<u8> = Vec::new();
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&[1, 2, 3]);
        print_i32(check(&file).map_or(-1, |n| n as i32));
        file[3] = 0;
        print_i32(check(&file).map_or(-1, |n| n as i32));
        print_i32(check(&file[..4]).map_or(-1, |n| n as i32));
        print_u64(bits(MAGIC) as u64);
    }

    fn same_case() {
        let four = [1u8, 2, 3, 4];
        let v = vec![1u8, 2, 3, 4, 5];
        print_bool(same(&&four, *DEEP));
        print_bool(same(&v[..4], &DEEP[..]));
        print_bool(v[..4] == ***DEEP);
        print_bool(&v[..4] == **DEEP);
        print_bool(same(&(&four, 7), PAIR));
        print_bool(PAIR.0 == &four);
        print_bool(same(LIST, &[&four, HELD]));
        print_bool(LIST[1] == b"abcd");
        print_bool(LIST.contains(&&four));
        print_bool(same(MAYBE, &Some(&four)));
        print_bool(*MAYBE == Some(b"abcd"));
        print_bool(&v[1..] == HELD);
    }

    fn words() {
        let v = vec![1u32, 2, 3, 0x0403_0201];
        print_bool(v == WORDS);
        print_bool(&v[..] == WORDS);
        print_bool(same(&WORDS, &&[1, 2, 3, 4]));
        print_u32(WORDS[3]);
        let b: [u8; 4] = WORDS[3].to_le_bytes();
        print_bool(&b == **DEEP);
    }

    fn calls() {
        let pick = |i: usize| -> &'static [u8; 4] { [**DEEP, HELD, LIST[1]][i] };
        print_bool(pick(0) == LIST[0]);
        print_bool(pick(1) == b"held");
        print_u32(u32::from_le_bytes(*pick(2)));
        print_u32(u32::from_le_bytes(***DEEP));
        print_u32(MAYBE.map_or(0, |b| u32::from_be_bytes(*b)));
        let all: Vec<&[u8; 4]> = LIST.to_vec();
        print_u32(all.iter().map(|b| b[0] as u32).sum());
        print_bool(all[1] == *LIST.last().unwrap());
    }

    fn linear() {
        let (a, b, c) = (nums([1u8; 16]), nums([2u8; 4]), nums([3u32; 4]));
        print_u32(a.nums[1] as u32 + b.nums[2] as u32 + c.nums[3]);
        print_bool(same(&&a.nums, &MAGIC));
        print_bool(same(&&b.nums, *DEEP));
        print_bool(same(&&c.nums, &WORDS));
    }

    #[derive(Clone, Copy, PartialEq)]
    struct Named {
        name: &'static str,
        n: Option<&'static str>,
    }
    static ONE: Named = Named {
        name: "one",
        n: Some("eins"),
    };
    static COUNT: i32 = 41;
    static ROWS: [[u8; 4]; 3] = [*b"row0", *b"row1", *b"row2"];
    const NESTED: &[[u8; 4]; 2] = &[*b"zero", *b"next"];
    const INNER: &[u8; 4] = &NESTED[1];
    const THIRD: &u32 = &[11, 12, 13][2];
    const FIELD: &&str = &("a", "b", 3).1;
    const REFS: (&Named, &i32, u8) = (&ONE, &COUNT, 7);
    const RAWS: (*const Named, *const i32, *const [u8; 4], *const u32) =
        (&ONE, &COUNT, INNER, THIRD);
    const MIXED: (Nums<u8, 4>, &str) = (
        Nums {
            pair: Pair(1, 2),
            nums: *b"mixd",
        },
        "text",
    );
    const LINEAR: Nums<&Named, 2> = Nums {
        pair: Pair(3, 4),
        nums: [
            &ONE,
            &Named {
                name: "two",
                n: None,
            },
        ],
    };
    const WIDE: Nums<&[u64; 2], 2> = Nums {
        pair: Pair(5, 6),
        nums: [&[1 << 40, 2], &[3, 1 << 50]],
    };
    const SLICES: Nums<&[Named], 1> = Nums {
        pair: Pair(7, 8),
        nums: [&[
            Named { name: "x", n: None },
            Named {
                name: "y",
                n: Some("z"),
            },
        ]],
    };
    const TEXTS: Nums<&[&str], 1> = Nums {
        pair: Pair(7, 8),
        nums: [&["p", "q"]],
    };
    const EMPTY: Nums<&[u16], 2> = Nums {
        pair: Pair(0, 0),
        nums: [&[], &[9, 8]],
    };
    const FUNCS: (fn(&[u8]) -> Result<usize, u8>, &[u8; 4]) = (check, INNER);
    enum Tree {
        Leaf(&'static [u8; 4]),
        Pair(&'static Tree, &'static Tree),
    }
    const TREE: &Tree = &Tree::Pair(
        &Tree::Leaf(b"left"),
        &Tree::Pair(&Tree::Leaf(b"mid."), &Tree::Leaf(INNER)),
    );
    fn leaves(tree: &Tree, out: &mut Vec<[u8; 4]>) {
        match tree {
            Tree::Leaf(leaf) => out.push(**leaf),
            Tree::Pair(a, b) => {
                leaves(a, out);
                leaves(b, out)
            }
        }
    }
    #[inline(never)]
    fn pair() -> &'static (&'static [u8; 4], u32) {
        PAIR
    }
    #[inline(never)]
    fn refs() -> (&'static Named, &'static i32, u8) {
        REFS
    }
    #[inline(never)]
    fn tree() -> &'static Tree {
        TREE
    }
    #[inline(never)]
    fn show(b: &[u8; 4]) {
        for x in b {
            print_u32(*x as u32)
        }
    }
    fn offsets() {
        show(INNER);
        show(&NESTED[0]);
        print_u32(*THIRD);
        print_str(FIELD);
        print_bool(INNER == b"next");
        show(&ROWS[1]);
        let r: &'static [u8; 4] = const { &ROWS[2] };
        show(r);
    }

    fn statics() {
        let (one, count, n) = refs();
        print_str(one.name);
        print_str(one.n.unwrap_or(""));
        print_i32(*count + n as i32);
        print_bool(core::ptr::eq(one, &ONE));
        print_bool(core::ptr::eq(count, &COUNT));
        let (a, b, c, d) = RAWS;
        unsafe {
            print_str((*a).name);
            print_i32(*b);
            show(&*c);
            print_u32(*d);
        }
    }

    fn only_passed() {
        let p = pair();
        show(p.0);
        print_u32(p.1);
        let mut all = Vec::new();
        leaves(tree(), &mut all);
        print_usize(all.len());
        for leaf in &all {
            show(leaf)
        }
    }

    fn mixed() {
        let mut m = MIXED;
        print_u32(m.0.nums[0] as u32);
        m.0.nums[0] = 1;
        m.0.pair.0 = 50;
        let again = MIXED;
        print_u32(again.0.nums[0] as u32);
        print_i32(again.0.pair.0 + m.0.pair.0);
        print_str(again.1);
        let many = [MIXED; 2];
        print_i32(many[1].0.pair.1);
        let kept: Vec<_> = (0..3).map(|_| MIXED).collect();
        print_u32(kept.iter().map(|k| k.0.nums[3] as u32).sum());
    }

    fn inside() {
        let l = LINEAR;
        print_str(l.nums[0].name);
        print_str(l.nums[1].name);
        print_bool(l.nums[1].n.is_none());
        print_bool(core::ptr::eq(l.nums[0], &ONE));
        let w = WIDE;
        print_u64(w.nums[0][0]);
        print_u64(w.nums[1][1]);
        print_bool((w.nums[1] as *const [u64; 2]).is_aligned());
        let s = SLICES;
        print_usize(s.nums[0].len());
        print_str(s.nums[0][1].n.unwrap_or(""));
        for x in s.nums[0] {
            print_str(x.name)
        }
        print_str(&TEXTS.nums[0].concat());
        print_usize(EMPTY.nums[0].len());
        print_u32(EMPTY.nums[1].iter().map(|x| *x as u32).sum());
    }

    fn functions() {
        let (f, b) = FUNCS;
        print_bool(f(MAGIC).is_ok());
        print_bool(f(b).is_err());
        show(b);
    }

    pub(super) const CASES: &[Case] = &[
        ("magic", magic),
        ("same_case", same_case),
        ("words", words),
        ("calls", calls),
        ("linear", linear),
        ("offsets", offsets),
        ("statics", statics),
        ("only_passed", only_passed),
        ("mixed", mixed),
        ("inside", inside),
        ("functions", functions),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(constants::CASES);
}
