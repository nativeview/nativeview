//! Where something starts. The first byte of a struct is one of its fields, and a pointer to that byte is one
//! to all of the struct, which is how it is freed. A part of a string is somewhere in it, and by how much is what
//! the addresses of the two say.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Read, written, compared, moved to the next one and given back.
mod structs {
    use super::*;
    use core::hint::black_box as bb;
    use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
    // The first byte of a struct is a field, and also where the struct is.
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Flags {
        kind: u8,
        on: bool,
        level: i8,
        more: u8,
        n: u32,
    }
    #[repr(C)]
    struct Outer {
        flags: Flags,
        name: String,
    }
    #[repr(C)]
    struct Wide {
        tag: bool,
        n: u64,
    }
    struct Sole(u8);
    struct SoleBool {
        on: bool,
    }
    struct Deep {
        sole: Sole,
    }
    struct Mixed {
        kind: u8,
        big: u64,
        text: String,
        half: u16,
        last: u8,
    }
    #[inline(never)]
    fn boxes() {
        let b = bb(Box::new(Flags {
            kind: 3,
            on: true,
            level: -4,
            more: 5,
            n: 6,
        }));
        print_u32(b.kind as u32 + b.n);
        drop(b);
        let b = bb(Box::new(Outer {
            flags: Flags {
                kind: 7,
                on: false,
                level: 1,
                more: 2,
                n: 3,
            },
            name: "o".to_owned(),
        }));
        print_str(&b.name);
        drop(b);
        let b = bb(Box::new(Wide {
            tag: true,
            n: 1 << 40,
        }));
        print_u64(b.n + b.tag as u64);
        drop(b);
        drop(bb(Box::new(Sole(8))));
        drop(bb(Box::new(SoleBool { on: true })));
        drop(bb(Box::new(Deep { sole: Sole(9) })));
        let m = bb(Box::new(Mixed {
            kind: 1,
            big: 2,
            text: "m".to_owned(),
            half: 3,
            last: 4,
        }));
        print_u32(m.kind as u32 + m.half as u32 + m.last as u32);
        print_str(&m.text);
        drop(m);
        let a = bb(Box::new(AtomicBool::new(false)));
        a.store(true, SeqCst);
        print_bool(a.swap(false, SeqCst));
        print_bool(a.load(SeqCst));
        drop(a);
        let a = bb(Box::new(AtomicU8::new(200)));
        print_u32(a.fetch_add(100, SeqCst) as u32);
        print_u32(a.load(SeqCst) as u32);
        drop(a);
        let v = bb(vec![Sole(1), Sole(2)]);
        print_u32(v.iter().map(|s| s.0 as u32).sum());
        drop(v);
        let v: Box<[Flags]> = bb(vec![
            Flags {
                kind: 1,
                on: true,
                level: 0,
                more: 0,
                n: 0
            };
            3
        ])
        .into_boxed_slice();
        print_usize(v.len());
        drop(v);
        let boxed: Box<dyn Fn() -> u32> = {
            let flags = Flags {
                kind: 4,
                on: true,
                level: 0,
                more: 0,
                n: 9,
            };
            Box::new(move || flags.kind as u32 + flags.n)
        };
        print_u32(boxed());
        drop(boxed);
    }
    #[inline(never)]
    fn first_byte() {
        unsafe {
            let mut f = bb(Flags {
                kind: 3,
                on: true,
                level: -4,
                more: 5,
                n: 6,
            });
            let p: *mut u8 = (&raw mut f).cast();
            print_u32(*p as u32);
            *p = 250;
            print_u32(f.kind as u32);
            print_u32(p.read() as u32);
            p.write(251);
            print_u32(f.kind as u32);
            print_u32(ptr::replace(p, 9) as u32);
            print_u32(f.kind as u32);
            let back: *mut Flags = p.cast();
            (*back).n += 1;
            print_u32(f.n);
            print_bool(p.cast::<Flags>() == &raw mut f);
            print_bool(p.addr() == (&raw const f).addr());
            print_bool(p.cast_const() == &raw const f.kind);
            print_usize(p.add(4).addr() - p.addr());
            print_usize(p.add(4).offset_from(p) as usize);
            let r: &mut u8 = &mut *p;
            *r += 1;
            print_u32(f.kind as u32);
            let s = core::slice::from_raw_parts(p, 1);
            print_u32(s[0] as u32);
            let mut all = bb([
                Flags {
                    kind: 1,
                    on: true,
                    level: 0,
                    more: 0,
                    n: 0,
                },
                Flags {
                    kind: 2,
                    on: true,
                    level: 0,
                    more: 0,
                    n: 0,
                },
            ]);
            let p: *mut u8 = all.as_mut_ptr().cast();
            let step = mem::size_of::<Flags>();
            print_u32(*p as u32 + *p.add(step) as u32);
            *p.add(step) = 77;
            print_u32(all[1].kind as u32);
            print_u32((*p.add(step).cast::<Flags>()).kind as u32);
            let mut w = bb(Wide { tag: true, n: 5 });
            let t: *mut bool = (&raw mut w).cast();
            print_bool(*t);
            *t = false;
            print_bool(w.tag);
            print_bool((*t.cast::<Wide>()).n == 5);
            let mut o = bb(Outer {
                flags: f,
                name: "x".to_owned(),
            });
            let p: *mut u8 = (&raw mut o).cast();
            print_u32(*p as u32);
            *p = 1;
            print_u32(o.flags.kind as u32);
            print_str(&(*p.cast::<Outer>()).name);
            print_u32((*p.cast::<Flags>()).n);
            let mut s = bb(Sole(5));
            let p: *mut u8 = (&raw mut s).cast();
            *p += 1;
            print_u32(s.0 as u32);
            let mut d = bb(Deep { sole: Sole(5) });
            let p: *mut u8 = (&raw mut d).cast();
            *p += 2;
            print_u32(d.sole.0 as u32);
            print_u32((*p.cast::<Deep>()).sole.0 as u32);
            let raw = Box::into_raw(Box::new(Flags {
                kind: 30,
                on: true,
                level: -4,
                more: 5,
                n: 60,
            }));
            let p: *mut u8 = raw.cast();
            *p += 1;
            print_u32((*raw).kind as u32 + *p as u32);
            alloc::alloc::dealloc(p, core::alloc::Layout::new::<Flags>());
            let p: *mut u8 = Box::into_raw(Box::new(Sole(40))).cast();
            *p += 1;
            print_u32(*p as u32);
            drop(Box::from_raw(p.cast::<Sole>()));
            let p = alloc::alloc::alloc(core::alloc::Layout::new::<Flags>());
            p.cast::<Flags>().write(Flags {
                kind: 50,
                on: true,
                level: 0,
                more: 0,
                n: 1,
            });
            print_u32((*p.cast::<Flags>()).kind as u32);
            ptr::drop_in_place(p.cast::<Flags>());
            alloc::alloc::dealloc(p, core::alloc::Layout::new::<Flags>());
        }
    }
    pub(super) const CASES: &[Case] = &[("boxes", boxes), ("first_byte", first_byte)];
}

/// Asked for as soon as the part is cut out, which is all that a string can promise.
mod strings {
    use super::*;
    use core::hint::black_box as bb;
    // Where a part of a string is in it, by the addresses of the two.
    fn at(whole: &str, part: &str) -> usize {
        part.as_ptr() as usize - whole.as_ptr() as usize
    }
    #[inline(never)]
    fn parts() {
        let s = bb("héllo wörld, again");
        for w in s.split(' ') {
            print_usize(at(s, w));
        }
        let (a, b) = s.split_at(7);
        print_usize(at(s, a));
        print_usize(at(s, b));
        print_usize(at(s, &s[3..5]));
        print_usize(at(&s[3..], &s[7..10]));
        print_usize(at(s, s.trim_start_matches('h')));
        for (i, c) in s.char_indices() {
            if c == 'w' || c == 'a' {
                print_usize(at(s, &s[i..]));
                print_usize(i)
            }
        }
        let owned = bb(String::from("one two  three"));
        for w in owned.split_whitespace() {
            print_usize(at(&owned, w));
        }
        print_usize(at(&owned, owned.trim_end()));
        print_usize(at(&owned, owned.lines().next().unwrap()));
        let last = owned.rsplit(' ').next().unwrap();
        print_usize(at(&owned, last));
        print_bool(core::ptr::eq(&owned[8..], &owned[8..]));
        print_usize(at(&owned, &owned[14..]));
        let e = bb("");
        print_usize(at(e, e));
        let same = bb("abab");
        print_usize(at(same, &same[2..]));
        print_usize(at(same, &same[2..3]));
        let twice: Vec<&str> = same.split("a").collect();
        print_usize(at(same, twice[2]));
        // As `unicode_segmentation::GraphemeIndices` has it.
        let start = s.as_ptr() as usize;
        let mut rest = s;
        let mut found = 0;
        while let Some(c) = rest.chars().next() {
            let (one, more) = rest.split_at(c.len_utf8());
            found = found * 3 + (one.as_ptr() as usize - start);
            rest = more
        }
        print_usize(found % 100_000);
    }
    #[inline(never)]
    fn ranges() {
        let s = bb("héllo wörld, again");
        let end = s.as_bytes().as_ptr_range();
        print_usize(end.end as usize - end.start as usize);
        print_usize(s[5..].as_bytes().as_ptr() as usize - s.as_bytes().as_ptr() as usize);
        let p = &s.as_bytes()[2..];
        print_usize(p.as_ptr() as usize - s.as_ptr() as usize);
    }
    pub(super) const CASES: &[Case] = &[("parts", parts), ("ranges", ranges)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(structs::CASES);
    run(strings::CASES);
}
