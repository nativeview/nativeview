//! Trait objects and unions in constants. A union says nothing about which of its fields it holds, so
//! it is in linear memory from the start; what is behind a trait object may be there or not.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// See the file header.
mod objects {
    use super::*;

    use core::any::Any;
    use core::fmt::{Debug, Display};
    #[repr(C)]
    union Raw {
        bytes: [u8; 8],
        word: u64,
    }
    static RAW: Raw = Raw {
        word: 0x0807060504030201,
    };
    #[repr(C)]
    #[derive(Clone, Copy)]
    union Num {
        int: u32,
        float: f32,
    }
    const NUMS: [Num; 2] = [Num { int: 0x3f80_0000 }, Num { float: 2.5 }];
    struct Tagged {
        kind: u8,
        num: Num,
    }
    static TAGGED: &[Tagged] = &[
        Tagged {
            kind: 0,
            num: Num { int: 7 },
        },
        Tagged {
            kind: 1,
            num: Num { float: -1.5 },
        },
    ];
    trait Shape: Sync {
        fn area(&self) -> u32;
        fn name(&self) -> &'static str {
            "shape"
        }
        fn key(&self) -> [u8; 4] {
            *b"none"
        }
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Square {
        side: u32,
    }
    struct Named {
        key: [u8; 4],
        n: u32,
    }
    struct Unit;
    impl Shape for Square {
        fn area(&self) -> u32 {
            self.side * self.side
        }
        fn name(&self) -> &'static str {
            "square"
        }
    }
    impl Shape for Named {
        fn area(&self) -> u32 {
            u32::from_le_bytes(self.key) & 0xff + self.n
        }
        fn key(&self) -> [u8; 4] {
            self.key
        }
    }
    impl Shape for Unit {
        fn area(&self) -> u32 {
            1
        }
        fn name(&self) -> &'static str {
            "unit"
        }
    }
    impl Shape for u32 {
        fn area(&self) -> u32 {
            *self
        }
        fn name(&self) -> &'static str {
            "number"
        }
    }
    impl Shape for [u8; 4] {
        fn area(&self) -> u32 {
            u32::from_be_bytes(*self)
        }
        fn key(&self) -> [u8; 4] {
            *self
        }
    }
    static SQUARE: Square = Square { side: 5 };
    static FIVE: u32 = 55;
    static ONE: &dyn Shape = &Square { side: 3 };
    static SHAPES: &[&dyn Shape] = &[
        &Square { side: 2 },
        &SQUARE,
        &Named {
            key: *b"abcd",
            n: 3,
        },
        &Unit,
        &7u32,
        &FIVE,
        &*b"\0\0\x01\x02",
    ];
    const MAYBE: Option<&dyn Shape> = Some(&Named {
        key: *b"wxyz",
        n: 0,
    });
    const NONE: Option<&dyn Shape> = None;
    struct Plugin {
        id: [u8; 4],
        shape: &'static dyn Shape,
        show: &'static (dyn Debug + Sync),
        other: Option<&'static Plugin>,
    }
    static P1: Plugin = Plugin {
        id: *b"plg1",
        shape: &SQUARE,
        show: &"text",
        other: Some(&P2),
    };
    static P2: Plugin = Plugin {
        id: *b"plg2",
        shape: &Named {
            key: *b"pppp",
            n: 9,
        },
        show: &(1u8, 'x'),
        other: Some(&P1),
    };
    struct Light {
        shape: &'static dyn Shape,
        show: &'static (dyn Display + Sync),
    }
    static LIGHT: Light = Light {
        shape: &11u32,
        show: &12.5f64,
    };
    const RAW_SHAPE: *const dyn Shape = &Square { side: 6 };
    const ANY: &dyn Any = &0x0102_0304_u32;
    static mut COUNTED: &mut dyn Bump = &mut Counter {
        n: 1,
        key: *b"cnt0",
    };
    trait Bump {
        fn bump(&mut self) -> u32;
    }
    struct Counter {
        n: u32,
        key: [u8; 4],
    }
    impl Bump for Counter {
        fn bump(&mut self) -> u32 {
            self.n += 1;
            self.key[3] += 1;
            self.n * 1000 + self.key[3] as u32
        }
    }
    static mut LIGHT_COUNT: &mut dyn Bump = &mut Plain { n: 10 };
    struct Plain {
        n: u32,
    }
    impl Bump for Plain {
        fn bump(&mut self) -> u32 {
            self.n += 1;
            self.n
        }
    }
    static mut NESTED: &mut [u32; 3] = &mut [1, 2, 3];
    static mut NESTED_KEY: &mut [u8; 4] = &mut [b'n', b'e', b's', b't'];
    trait Handler {
        const H: &'static dyn Shape;
    }
    impl Handler for u8 {
        const H: &'static dyn Shape = &Square { side: 9 };
    }
    impl Handler for u16 {
        const H: &'static dyn Shape = &Named {
            key: *b"hhhh",
            n: 1,
        };
    }
    #[inline(never)]
    fn area<T: Handler>() -> u32 {
        T::H.area()
    }
    #[inline(never)]
    fn show(b: &[u8]) {
        for x in b {
            print_u32(*x as u32)
        }
    }
    #[inline(never)]
    fn describe(s: &dyn Shape) {
        print_u32(s.area());
        print_str(s.name());
        show(&s.key())
    }
    fn union() {
        unsafe {
            show(&RAW.bytes);
            print_u64(RAW.word);
            let at = &RAW.bytes[2];
            print_u32(*at as u32);
        }
    }

    fn union_numbers() {
        unsafe {
            print_f64(NUMS[0].float as f64);
            print_u32(NUMS[1].int);
            let mut n = NUMS;
            n[0].float = 1.25;
            print_u32(n[0].int);
            print_u32(NUMS[0].int);
            for t in TAGGED {
                print_f64(if t.kind == 0 {
                    t.num.int as f64
                } else {
                    t.num.float as f64
                })
            }
            print_u32(TAGGED[1].num.int);
        }
    }

    fn objects() {
        describe(ONE);
        for s in SHAPES {
            describe(*s)
        }
    }

    fn maybe_object() {
        print_bool(NONE.is_none());
        if let Some(s) = MAYBE {
            describe(s)
        }
        print_u32(MAYBE.map_or(0, |s| s.area()));
    }

    fn plugins() {
        let p = &P1;
        describe(p.shape);
        print_str(&format!("{:?}", p.show));
        show(&p.id);
        let q = p.other.unwrap();
        describe(q.shape);
        print_str(&format!("{:?}", q.show));
        show(&q.id);
        print_bool(core::ptr::eq(q.other.unwrap(), &P1));
        print_u32(u32::from_le_bytes(q.id));
    }

    fn light() {
        describe(LIGHT.shape);
        print_str(&format!("{}", LIGHT.show));
        unsafe { describe(&*RAW_SHAPE) }
        print_bool(ANY.is::<u32>());
        print_u32(*ANY.downcast_ref::<u32>().unwrap());
        print_bool(ANY.downcast_ref::<i32>().is_none());
    }

    fn mutable_objects() {
        unsafe {
            print_u32(COUNTED.bump());
            print_u32(COUNTED.bump());
            print_u32(LIGHT_COUNT.bump());
            print_u32(LIGHT_COUNT.bump());
        }
    }

    fn nested_statics() {
        unsafe {
            NESTED[1] += 5;
            print_u32(NESTED[1] + NESTED[2]);
            NESTED_KEY[0] = b'N';
            show(&*NESTED_KEY);
            print_u32(u32::from_le_bytes(*NESTED_KEY));
        }
    }

    fn generic_objects() {
        print_u32(area::<u8>());
        print_u32(area::<u16>());
    }

    struct Stats {
        key: [u8; 4],
        hits: u32,
        inner: &'static mut [u16; 2],
    }
    static mut STATS: &mut Stats = &mut Stats {
        key: *b"stat",
        hits: 1,
        inner: &mut [3, 4],
    };
    static mut DEEP: &mut Option<(u8, &mut [&mut u32])> = &mut Some((1, &mut [&mut 7, &mut 8]));
    static mut EMPTY: &mut [u32] = &mut [];
    static mut TREE: (&mut (&mut [u8; 4], u8), &mut u64) = (&mut (&mut [1, 2, 3, 4], 5), &mut 6);
    #[inline(never)]
    fn hit(by: u16) -> u32 {
        unsafe {
            STATS.hits += by as u32;
            STATS.inner[1] += by;
            STATS.key[0] = b'S';
            STATS.hits
        }
    }
    #[inline(never)]
    fn read() -> u32 {
        unsafe { STATS.hits * 100 + STATS.inner[1] as u32 }
    }
    fn nested_deep() {
        print_u32(read());
        print_u32(hit(1));
        print_u32(hit(2));
        print_u32(read());
        unsafe {
            show(&STATS.key);
            print_u32(u32::from_le_bytes(STATS.key));
            let (n, cells) = DEEP.as_mut().unwrap();
            *cells[1] += *n as u32;
            print_u32(*DEEP.as_ref().unwrap().1[1]);
            print_u32(*DEEP.as_ref().unwrap().1[0]);
            print_usize(EMPTY.len());
            (TREE.0).0[2] = 9;
            *TREE.1 += 1 << 40;
            show(&*(TREE.0).0);
            print_u32((TREE.0).1 as u32);
            print_u64(*TREE.1);
        }
    }

    pub(super) const CASES: &[Case] = &[
        ("union", union),
        ("union_numbers", union_numbers),
        ("objects", objects),
        ("maybe_object", maybe_object),
        ("plugins", plugins),
        ("light", light),
        ("mutable_objects", mutable_objects),
        ("nested_statics", nested_statics),
        ("generic_objects", generic_objects),
        ("nested_deep", nested_deep),
    ];
}

/// `MaybeUninit::uninit()` is a constant too, and what it could point at is not there.
mod nothing {
    use super::*;

    use core::fmt::Debug;
    struct Tail<T: ?Sized> {
        id: u32,
        tail: T,
    }
    type Held = Rc<Tail<dyn Debug>>;
    #[inline(never)]
    fn made(from: usize) -> [Held; 3] {
        core::array::from_fn(|i| {
            let i = i + from;
            if i % 2 == 0 {
                Rc::new(Tail {
                    id: i as u32,
                    tail: i,
                }) as Held
            } else {
                Rc::new(Tail {
                    id: i as u32,
                    tail: "odd",
                })
            }
        })
    }
    #[inline(never)]
    fn maybe(fail: usize) -> Option<[Held; 3]> {
        let mut all: [Option<Held>; 3] = [const { None }; 3];
        for (i, slot) in all.iter_mut().enumerate() {
            if i == fail {
                return None;
            }
            *slot = Some(Rc::new(Tail {
                id: i as u32,
                tail: [i; 2],
            }))
        }
        Some(all.map(|h| h.unwrap()))
    }
    #[inline(never)]
    fn blank<T, const N: usize>() -> [MaybeUninit<T>; N] {
        [const { MaybeUninit::uninit() }; N]
    }
    fn from_fn() {
        for h in made(4) {
            print_u32(h.id);
            print_str(&format!("{:?}", &h.tail))
        }
    }

    fn failed() {
        print_bool(maybe(1).is_none());
        let all = maybe(9).unwrap();
        print_usize(all.len());
        print_str(&format!("{:?}", &all[2].tail));
    }

    fn blank_case() {
        let mut a = blank::<Held, 2>();
        a[1].write(made(1)[0].clone());
        print_u32(unsafe { a[1].assume_init_ref() }.id);
        unsafe { a[1].assume_init_drop() };
        let mut b = blank::<[u8; 4], 3>();
        b[2].write(*b"last");
        print_u32(u32::from_le_bytes(unsafe { b[2].assume_init() }));
        let mut c = blank::<(u64, &str), 2>();
        c[0].write((1 << 40, "x"));
        let (n, s) = unsafe { c[0].assume_init() };
        print_u64(n);
        print_str(s);
    }

    pub(super) const CASES: &[Case] = &[
        ("from_fn", from_fn),
        ("failed", failed),
        ("blank_case", blank_case),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(objects::CASES);
    run(nothing::CASES);
}
