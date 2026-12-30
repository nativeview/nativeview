//! Addresses as numbers: of functions, which can be called by them, and of strings and their parts.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `f as fn(_) -> _ as usize`.
mod functions {
    use super::*;
    use core::hint::black_box as bb;
    #[inline(never)]
    fn one(n: u32) -> u32 {
        n + 1
    }
    #[inline(never)]
    fn two(n: u32) -> u32 {
        n + 2
    }
    unsafe extern "C" fn ext(n: u32) -> u32 {
        n * 2
    }
    // Functions as addresses.
    #[inline(never)]
    fn functions() {
        unsafe {
            let f: fn(u32) -> u32 = bb(one);
            let a = f as usize;
            print_bool(a != 0);
            print_bool(a == f as *const () as usize);
            print_bool(a == one as fn(u32) -> u32 as usize);
            print_bool(a == one as *const () as usize);
            print_bool(a != two as fn(u32) -> u32 as usize);
            print_bool(a == bb(f) as usize);
            let back: fn(u32) -> u32 = mem::transmute(a);
            print_u32(back(1));
            let back: fn(u32) -> u32 = mem::transmute(a as *const ());
            print_u32(back(2));
            print_bool(back == f);
            let g: unsafe extern "C" fn(u32) -> u32 = ext;
            let b = g as usize;
            let g2: unsafe extern "C" fn(u32) -> u32 = mem::transmute(b);
            print_u32(g2(4));
            let mut table: Vec<usize> = vec![
                one as fn(u32) -> u32 as usize,
                two as fn(u32) -> u32 as usize,
            ];
            print_bool(table.contains(&a));
            table.sort();
            table.dedup();
            print_usize(table.len());
            print_u32(
                table
                    .iter()
                    .map(|a| mem::transmute::<usize, fn(u32) -> u32>(*a)(10))
                    .sum(),
            );
            let c = f as usize as u64;
            print_bool(c as usize == a);
            let fmt = format!("{a}");
            print_bool(fmt.parse::<usize>() == Ok(a));
            let o: Option<fn(u32) -> u32> = mem::transmute(a);
            print_u32(o.unwrap()(5));
            let o: Option<fn(u32) -> u32> = mem::transmute(0usize);
            print_bool(o.is_none());
            let k = |n: u32| n * 3;
            let kf: fn(u32) -> u32 = k;
            print_u32(mem::transmute::<usize, fn(u32) -> u32>(kf as usize)(3));
            print_bool(a % 1 == 0 && a + 1 > a);
            let at = core::sync::atomic::AtomicUsize::new(f as usize);
            print_u32(mem::transmute::<usize, fn(u32) -> u32>(
                at.load(core::sync::atomic::Ordering::SeqCst),
            )(6));
            print_bool(core::ptr::fn_addr_eq(f, back));
            print_bool(f.addr_of() == a);
        }
    }
    trait AddrOf {
        fn addr_of(self) -> usize;
    }
    impl AddrOf for fn(u32) -> u32 {
        fn addr_of(self) -> usize {
            self as usize
        }
    }
    // An address that is used again.
    #[derive(Clone, Copy, Debug, PartialEq)]
    #[repr(C)]
    struct Two {
        a: &'static u32,
        b: u32,
    }
    union Bits {
        n: u64,
        p: [u32; 2],
    }
    #[inline(never)]
    fn reused() {
        unsafe {
            use alloc::alloc::{alloc, alloc_zeroed, dealloc};
            use core::alloc::Layout;
            print_u32(
                (*(&raw const *bb(&Two { a: &7, b: 9 })).cast::<[u32; 4]>())
                    [mem::size_of::<*const u32>() / 4],
            );
            let l = Layout::from_size_align(16, 8).unwrap();
            let mut sum = 0u32;
            for i in 0..40u32 {
                let b = bb(Box::new(Two {
                    a: Box::leak(Box::new(i)),
                    b: i,
                }));
                sum += *b.a + b.b;
                drop(b);
                let p = alloc(l).cast::<u32>();
                p.write(i * 1000);
                p.add(1).write(3);
                sum = sum.wrapping_add(p.read() + p.add(1).read());
                dealloc(p.cast(), l);
                let p = alloc_zeroed(l).cast::<u32>();
                sum += *p.add(1) + *p;
                dealloc(p.cast(), l)
            }
            print_u32(sum);
            let mut v: Vec<Two> = Vec::new();
            for i in 0..20 {
                v.push(Two { a: &5, b: i })
            }
            let n: u32 = v.iter().map(|t| *t.a + t.b).sum();
            print_u32(n);
            drop(v);
            let mut w: Vec<Bits> = Vec::new();
            for i in 0..20 {
                w.push(Bits { n: i })
            }
            print_u64(w.iter().map(|b| b.n).sum());
            print_u32(w[3].p[0] + w[3].p[1]);
        }
    }
    // Parts of strings that somebody owns.
    fn at(whole: &str, part: &str) -> usize {
        part.as_ptr() as usize - whole.as_ptr() as usize
    }
    #[inline(never)]
    fn owners() {
        let r: Rc<str> = Rc::from(bb("one two three"));
        print_usize(at(&r, r.split(' ').nth(1).unwrap()));
        print_usize(at(&r, &r[7..]));
        print_usize(r[7..].as_ptr() as usize - r.as_ptr() as usize);
        for w in r.split(' ') {
            print_usize(at(&r, w))
        }
        let a: Arc<str> = Arc::from(bb("héllo wörld"));
        print_usize(at(&a, &a[7..]));
        for (i, c) in a.char_indices() {
            if c == 'w' {
                print_usize(at(&a, &a[i..]))
            }
        }
        let b: Box<str> = bb("box of text").into();
        print_usize(at(&b, &b[4..]));
        print_usize(at(&b, b.rsplit(' ').next().unwrap()));
        let s = bb(String::from("a string here"));
        print_usize(at(&s, &s[2..]));
        print_usize(at(&s, s.trim_start_matches('a')));
        let c: alloc::borrow::Cow<str> = bb("cow text").into();
        print_usize(at(&c, &c[4..]));
        let n: Rc<str> = r.clone();
        print_usize(at(&n, &r[4..]));
        let start = r.as_ptr() as usize;
        let mut rest = &*r;
        let mut t = 0;
        while let Some(c) = rest.chars().next() {
            let (one, more) = rest.split_at(c.len_utf8());
            t = t * 3 + one.as_ptr() as usize - start;
            t %= 10007;
            rest = more
        }
        print_usize(t);
    }
    // A block that is given a type and written through the first pointer to it.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Hd {
        a: u32,
        b: u32,
    }
    #[inline(never)]
    fn first_pointer() {
        unsafe {
            use alloc::alloc::{alloc, dealloc};
            use core::alloc::Layout;
            let l = Layout::from_size_align(16, 8).unwrap();
            let p = alloc(l);
            let w = p.cast::<u32>();
            w.write(0x01020304);
            w.add(1).write(5);
            *p = 9;
            *p.add(4) = 7;
            print_u32(*w);
            print_u32(*w.add(1));
            print_u32(*p.add(1) as u32);
            print_u32(p.read() as u32);
            p.add(8).write_bytes(0xff, 4);
            print_u32(*w.add(2));
            dealloc(p, l);
            let p = alloc(l);
            let w = p.cast::<Hd>();
            w.write(Hd { a: 1, b: 2 });
            w.add(1).write(Hd { a: 3, b: 4 });
            print_str(&format!("{:?}", *w.add(1)));
            dealloc(p, l);
            let p = alloc(l);
            let w = p.cast::<u64>();
            w.write(1 << 40);
            w.add(1).write(2);
            print_u32(*p.add(5) as u32);
            *p.add(8) = 3;
            print_u64(*w.add(1));
            let s = core::slice::from_raw_parts(p, 16);
            print_u32(s.iter().map(|b| *b as u32).sum());
            dealloc(p, l);
        }
    }
    pub(super) const CASES: &[Case] = &[("functions", functions)];
}

/// Of counted and owned ones, and once they are changed.
mod strings {
    use super::*;
    use core::hint::black_box as bb;
    fn at(whole: &str, part: &str) -> usize {
        part.as_ptr() as usize - whole.as_ptr() as usize
    }

    #[inline(never)]
    fn shared(r: Rc<str>, a: Arc<str>) {
        unsafe {
            print_usize(at(&r, &r[7..]));
            print_bool(r.as_ptr() == r.as_ptr());
            print_bool(Rc::as_ptr(&r) as *const u8 == r.as_ptr());
            print_bool(ptr::eq(r.as_ptr(), Rc::as_ptr(&r).cast()));
            print_usize(r[4..].as_ptr().offset_from(r.as_ptr()) as usize);
            print_usize(r[4..].as_ptr().offset_from(Rc::as_ptr(&r).cast::<u8>()) as usize);
            let twin: Rc<str> = Rc::from(&*r);
            print_bool(twin.as_ptr() == r.as_ptr());
            print_bool(Rc::ptr_eq(&r, &twin));
            print_usize(at(&twin, &twin[2..]));
            print_usize(at(&r, &r[3..]));
            print_bool(*twin == *r);
            let n = r.clone();
            print_usize(at(&n, &r[5..]));
            print_bool(n.as_ptr() == r.as_ptr());
            for w in a.split(' ') {
                print_usize(at(&a, w))
            }
            let raw = Arc::into_raw(a);
            print_usize((&*raw).len());
            let a = Arc::from_raw(raw);
            print_str(&a[..3]);
            print_u32(*a.as_ptr().add(4) as u32);
            let p = a.as_ptr();
            print_bool(p.wrapping_add(3) == a[3..].as_ptr());
            print_bool(p < a[1..].as_ptr());
        }
    }
    fn run_shared() {
        shared(Rc::from(bb("one two three")), Arc::from(bb("héé wörld ok")))
    }

    #[inline(never)]
    fn changed() {
        let mut r: Rc<str> = Rc::from(bb("abc def"));
        let first = r.as_ptr() as usize;
        print_usize(r[4..].as_ptr() as usize - first);
        Rc::get_mut(&mut r).unwrap().make_ascii_uppercase();
        print_str(&r);
        print_u32(r.as_bytes()[0] as u32);
        print_u32("abc def".as_bytes()[0] as u32);
        print_usize(r[4..].as_ptr() as usize - first);
        print_u32(r[4..].as_bytes()[1] as u32);
        let b: Rc<[u8]> = r.into();
        print_u32(b[1] as u32);
        let s = bb("ABC DEF");
        print_u32(s.as_bytes()[2] as u32);
        let mut b = b;
        Rc::get_mut(&mut b).unwrap()[2] = b'x';
        print_u32(s.as_bytes()[2] as u32);
        print_str(core::str::from_utf8(&b).unwrap());
    }
    #[inline(never)]
    fn owned() {
        let mut s = String::from(bb("one two"));
        print_usize(at(&s, &s[4..]));
        s.push_str(" three");
        print_usize(at(&s, s.split(' ').nth(2).unwrap()));
        let b = s.clone().into_boxed_str();
        print_usize(at(&b, &b[4..]));
        print_bool(s.as_ptr() == s.as_bytes().as_ptr());
        s.clear();
        s.push_str("xyz");
        print_u32(s.as_bytes()[1] as u32);
        print_u32("one two".as_bytes()[1] as u32);
        let c: alloc::borrow::Cow<str> = alloc::borrow::Cow::Owned(s);
        print_usize(at(&c, &c[1..]));
    }
    pub(super) const CASES: &[Case] = &[
        ("shared", run_shared),
        ("changed", changed),
        ("owned", owned),
    ];
}

/// Of one string in another.
mod parts {
    use super::*;
    use core::hint::black_box as bb;
    #[inline(never)]
    fn one(n: u32) -> u32 {
        n + 1
    }
    #[inline(never)]
    fn two(n: u32) -> u32 {
        n + 2
    }
    unsafe extern "C" fn ext(n: u32) -> u32 {
        n * 2
    }
    // Functions as addresses.
    #[inline(never)]
    fn functions() {
        unsafe {
            let f: fn(u32) -> u32 = bb(one);
            let a = f as usize;
            print_bool(a != 0);
            print_bool(a == f as *const () as usize);
            print_bool(a == one as fn(u32) -> u32 as usize);
            print_bool(a == one as *const () as usize);
            print_bool(a != two as fn(u32) -> u32 as usize);
            print_bool(a == bb(f) as usize);
            let back: fn(u32) -> u32 = mem::transmute(a);
            print_u32(back(1));
            let back: fn(u32) -> u32 = mem::transmute(a as *const ());
            print_u32(back(2));
            print_bool(back == f);
            let g: unsafe extern "C" fn(u32) -> u32 = ext;
            let b = g as usize;
            let g2: unsafe extern "C" fn(u32) -> u32 = mem::transmute(b);
            print_u32(g2(4));
            let mut table: Vec<usize> = vec![
                one as fn(u32) -> u32 as usize,
                two as fn(u32) -> u32 as usize,
            ];
            print_bool(table.contains(&a));
            table.sort();
            table.dedup();
            print_usize(table.len());
            print_u32(
                table
                    .iter()
                    .map(|a| mem::transmute::<usize, fn(u32) -> u32>(*a)(10))
                    .sum(),
            );
            let c = f as usize as u64;
            print_bool(c as usize == a);
            let fmt = format!("{a}");
            print_bool(fmt.parse::<usize>() == Ok(a));
            print_bool((f as u32 as usize) == a);
            let o: Option<fn(u32) -> u32> = mem::transmute(a);
            print_u32(o.unwrap()(5));
            let o: Option<fn(u32) -> u32> = mem::transmute(0usize);
            print_bool(o.is_none());
            let k = |n: u32| n * 3;
            let kf: fn(u32) -> u32 = k;
            print_u32(mem::transmute::<usize, fn(u32) -> u32>(kf as usize)(3));
            print_bool(a % 1 == 0 && a + 1 > a);
            let at = core::sync::atomic::AtomicUsize::new(f as usize);
            print_u32(mem::transmute::<usize, fn(u32) -> u32>(
                at.load(core::sync::atomic::Ordering::SeqCst),
            )(6));
            print_bool(core::ptr::fn_addr_eq(f, back));
            print_bool(f.addr_of() == a);
        }
    }
    trait AddrOf {
        fn addr_of(self) -> usize;
    }
    impl AddrOf for fn(u32) -> u32 {
        fn addr_of(self) -> usize {
            self as usize
        }
    }
    // An address that is used again.
    #[derive(Clone, Copy, Debug, PartialEq)]
    #[repr(C)]
    struct Two {
        a: &'static u32,
        b: u32,
    }
    union Bits {
        n: u64,
        p: [u32; 2],
    }
    #[inline(never)]
    fn reused() {
        unsafe {
            use alloc::alloc::{alloc, alloc_zeroed, dealloc};
            use core::alloc::Layout;
            print_u32(
                (*(&raw const *bb(&Two { a: &7, b: 9 })).cast::<[u32; 4]>())
                    [mem::size_of::<*const u32>() / 4],
            );
            let l = Layout::from_size_align(16, 8).unwrap();
            let mut sum = 0u32;
            for i in 0..40u32 {
                let b = bb(Box::new(Two {
                    a: Box::leak(Box::new(i)),
                    b: i,
                }));
                sum += *b.a + b.b;
                drop(b);
                let p = alloc(l).cast::<u32>();
                p.write(i * 1000);
                p.add(1).write(3);
                sum = sum.wrapping_add(p.read() + p.add(1).read());
                dealloc(p.cast(), l);
                let p = alloc_zeroed(l).cast::<u32>();
                sum += *p.add(1) + *p;
                dealloc(p.cast(), l)
            }
            print_u32(sum);
            let mut v: Vec<Two> = Vec::new();
            for i in 0..20 {
                v.push(Two { a: &5, b: i })
            }
            let n: u32 = v.iter().map(|t| *t.a + t.b).sum();
            print_u32(n);
            drop(v);
            let mut w: Vec<Bits> = Vec::new();
            for i in 0..20 {
                w.push(Bits { n: i })
            }
            print_u64(w.iter().map(|b| b.n).sum());
            print_u32(w[3].p[0] + w[3].p[1]);
        }
    }
    // Parts of strings that somebody owns.
    fn at(whole: &str, part: &str) -> usize {
        part.as_ptr() as usize - whole.as_ptr() as usize
    }
    #[inline(never)]
    fn owners() {
        let r: Rc<str> = Rc::from(bb("one two three"));
        print_usize(at(&r, r.split(' ').nth(1).unwrap()));
        print_usize(at(&r, &r[7..]));
        print_usize(r[7..].as_ptr() as usize - r.as_ptr() as usize);
        for w in r.split(' ') {
            print_usize(at(&r, w))
        }
        let a: Arc<str> = Arc::from(bb("héllo wörld"));
        print_usize(at(&a, &a[7..]));
        for (i, c) in a.char_indices() {
            if c == 'w' {
                print_usize(at(&a, &a[i..]))
            }
        }
        let b: Box<str> = bb("box of text").into();
        print_usize(at(&b, &b[4..]));
        print_usize(at(&b, b.rsplit(' ').next().unwrap()));
        let s = bb(String::from("a string here"));
        print_usize(at(&s, &s[2..]));
        print_usize(at(&s, s.trim_start_matches('a')));
        let c: alloc::borrow::Cow<str> = bb("cow text").into();
        print_usize(at(&c, &c[4..]));
        let n: Rc<str> = r.clone();
        print_usize(at(&n, &r[4..]));
        let start = r.as_ptr() as usize;
        let mut rest = &*r;
        let mut t = 0;
        while let Some(c) = rest.chars().next() {
            let more = &rest[c.len_utf8()..];
            t = t * 3 + rest.as_ptr() as usize - start;
            t %= 10007;
            rest = more
        }
        print_usize(t);
    }
    // A block that is given a type and written through the first pointer to it.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Hd {
        a: u32,
        b: u32,
    }
    #[inline(never)]
    fn first_pointer() {
        unsafe {
            use alloc::alloc::{alloc, dealloc};
            use core::alloc::Layout;
            let l = Layout::from_size_align(16, 8).unwrap();
            let p = alloc(l);
            let w = p.cast::<u32>();
            w.write(0x01020304);
            w.add(1).write(5);
            *p = 9;
            *p.add(4) = 7;
            print_u32(*w);
            print_u32(*w.add(1));
            print_u32(*p.add(1) as u32);
            print_u32(p.read() as u32);
            p.add(8).write_bytes(0xff, 4);
            print_u32(*w.add(2));
            dealloc(p, l);
            let p = alloc(l);
            let w = p.cast::<Hd>();
            w.write(Hd { a: 1, b: 2 });
            w.add(1).write(Hd { a: 3, b: 4 });
            print_str(&format!("{:?}", *w.add(1)));
            dealloc(p, l);
            let p = alloc(l);
            let w = p.cast::<u64>();
            w.write(1 << 40);
            w.add(1).write(2);
            print_u32(*p.add(5) as u32);
            *p.add(8) = 3;
            print_u64(*w.add(1));
            let s = core::slice::from_raw_parts(p, 16);
            print_u32(s.iter().map(|b| *b as u32).sum());
            dealloc(p, l);
        }
    }
    pub(super) const CASES: &[Case] = &[("owners", owners)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(functions::CASES);
    run(strings::CASES);
    run(parts::CASES);
}
