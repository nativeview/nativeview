//! Writing through a `&mut str`. A string is a value in JavaScript and equal strings share the bytes that
//! `as_bytes` makes of them, so whoever gives out a `&mut str` has to keep bytes of its own: the `Box`, the
//! field or the raw pointer it was taken out of. Nothing else may change, least of all a literal that
//! happens to be equal.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// The writers are not inlined: they see a `&mut str` and nothing about where it came from.
mod writes {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
    struct Tag {
        name: Box<str>,
        id: u32,
    }
    #[inline(never)]
    fn shout(s: &mut str) {
        s.make_ascii_uppercase()
    }
    #[inline(never)]
    fn set_first(s: &mut str, to: u8) {
        unsafe { s.as_bytes_mut()[0] = to }
    }
    #[inline(never)]
    fn owned(s: &str) -> Box<str> {
        s.into()
    }
    #[repr(C)]
    struct Mixed {
        pair: Pair,
        name: Box<str>,
    }
    fn boxed() {
        let mut b = owned("xyz");
        b.make_ascii_uppercase();
        print_str(&b);
        print_str("xyz");
        print_u32("xyz".as_bytes()[0] as u32);
        print_str(core::str::from_utf8(owned("xyz").as_bytes()).ok().unwrap());
        set_first(&mut b, b'a');
        print_str(&b);
        print_usize(b.len());
        shout(&mut b);
        print_str(&b);
        print_u32(b.as_bytes()[0] as u32);
    }

    fn fields() {
        let mut t = Tag {
            name: owned("ada"),
            id: 1,
        };
        let u = t.clone();
        shout(&mut t.name);
        print_str(&t.name);
        print_str(&u.name);
        print_bool(t == u);
        print_bool(t < u);
        print_str(&format!("{t:?}"));
        let r = &mut t;
        r.name.make_ascii_lowercase();
        print_bool(t == u);
        let mut all = vec![t, u];
        for t in &mut all {
            set_first(&mut t.name, b'e');
        }
        all[1].name[1..].make_ascii_uppercase();
        for t in &all {
            print_str(&t.name)
        }
        all.sort();
        print_str(&all[0].name);
        let mut o = Some(owned("opt"));
        if let Some(b) = &mut o {
            shout(b)
        }
        print_str(o.as_deref().unwrap());
        let mut a = [owned("one"), owned("two")];
        let i = core::hint::black_box(1);
        a[i].make_ascii_uppercase();
        print_str(&a[0]);
        print_str(&a[i]);
    }

    fn consumed() {
        let up = |s: &str| {
            let mut b = owned(s);
            shout(&mut b);
            b
        };
        print_str(&up("a").into_string());
        print_usize(up("bc").into_boxed_bytes().len());
        print_str(&Rc::<str>::from(up("d")));
        print_str(&String::from(up("e")));
        let mut s = up("f").into_string();
        s.push('!');
        print_str(&s);
        print_str(&up("g").clone());
        let c: Box<[u8]> = up("h").into();
        print_u32(c[0] as u32);
        print_str(&[up("i"), up("j")].concat());
    }

    fn leaked() {
        let l: &'static mut str = Box::leak(owned("leak"));
        shout(l);
        print_str(l);
        print_str("leak");
        let l: &'static str = Box::leak(owned("keep"));
        print_str(l);
        let p = Box::into_raw(owned("raw"));
        unsafe {
            (*p).make_ascii_uppercase();
            set_first(&mut *p, b'P');
            print_str(&*p);
            print_str(&Box::from_raw(p));
        }
        print_str("raw");
        let l = "own".to_owned().leak();
        shout(l);
        print_str(l);
    }

    fn from_utf8_mut() {
        let mut a = *b"abc";
        {
            let s = core::str::from_utf8_mut(&mut a).ok().unwrap();
            shout(s);
            print_str(s);
        }
        print_u32(a[0] as u32);
        let mut v = b"vec".to_vec();
        shout(core::str::from_utf8_mut(&mut v[1..]).ok().unwrap());
        print_u32(v[0] as u32);
        print_u32(v[1] as u32);
        let e: &mut str = Default::default();
        print_usize(e.len());
    }

    fn strings() {
        let mut s = "hello".to_owned();
        if let Some(x) = s.get_mut(0..1) {
            shout(x)
        }
        print_str(&s);
        s[1..3].make_ascii_uppercase();
        print_str(&s);
        set_first(&mut s, b'j');
        unsafe {
            s.as_mut_str().as_bytes_mut()[4] = b'y';
        }
        print_str(&s);
        print_str("hello");
        let mut b = s.into_boxed_str();
        shout(&mut b);
        print_str(&b);
        let mut c = alloc::borrow::Cow::Borrowed("cow");
        shout(c.to_mut());
        print_str(&c);
        print_str("cow");
    }

    fn linear() {
        let mut m = Mixed {
            pair: bytes(),
            name: owned("lin"),
        };
        shout(&mut m.name);
        print_i32(m.pair.0);
        print_str(&m.name);
        print_str("lin");
        let mut b = Box::new(m);
        b.name.make_ascii_lowercase();
        set_first(&mut b.name, b'L');
        print_str(&b.name);
    }

    fn split() {
        let mut s = "hello world".to_owned();
        {
            let (a, b) = s.split_at_mut(5);
            shout(a);
            set_first(b, b'_');
            print_str(a);
            print_str(b);
        }
        print_str(&s);
        let mut b = owned("left:right");
        if let Some((l, r)) = b.split_at_mut_checked(4) {
            shout(r);
            print_str(l);
        }
        print_str(&b);
        let p: *const str = "erased";
        print_bool(p.cast::<()>().is_null());
        print_u32(unsafe { *p.cast::<()>().cast::<u8>().add(1) } as u32);
        print_usize(core::mem::size_of_val(&*b));
    }

    fn copies() {
        let t = {
            let mut t = Tag {
                name: owned("one"),
                id: 1,
            };
            print_str(&t.name);
            let u = t.clone();
            shout(&mut t.name);
            print_str(&t.name);
            print_bool(t == u);
            t
        };
        print_str(&t.name);
        let mut b = owned("two");
        print_str(&b);
        shout(&mut b);
        let mut t = Tag { name: b, id: 2 };
        set_first(&mut t.name, b't');
        print_str(&t.name);
        let c = core::hint::black_box(true);
        let mut m = if c { owned("yes") } else { owned("no") };
        if c {
            shout(&mut m)
        }
        let pair = (m, 1u32);
        print_str(&pair.0);
        let p = Box::into_raw(owned("raw"));
        let q = p;
        unsafe {
            shout(&mut *p);
            print_str(&*q);
            set_first(&mut *q, b'b');
            print_str(&*p);
            drop(Box::from_raw(q));
        }
    }

    pub(super) const CASES: &[Case] = &[
        ("boxed", boxed),
        ("fields", fields),
        ("consumed", consumed),
        ("leaked", leaked),
        ("from_utf8_mut", from_utf8_mut),
        ("strings", strings),
        ("linear", linear),
        ("split", split),
        ("copies", copies),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(writes::CASES);
}
