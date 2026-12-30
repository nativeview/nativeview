//! Structs that end in a trait object, a slice or a `str`: with a concrete type of every kind behind
//! the vtable, in raw allocations, cast into each other, and with fields named like the runtime's.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// See the file header.
mod tails {
    use super::*;

    trait M {
        fn n(&self) -> i32;
        fn set(&mut self, _v: i32) {}
    }
    impl M for u32 {
        fn n(&self) -> i32 {
            *self as i32
        }
        fn set(&mut self, v: i32) {
            *self = v as u32
        }
    }
    impl M for i8 {
        fn n(&self) -> i32 {
            *self as i32
        }
        fn set(&mut self, v: i32) {
            *self = v as i8
        }
    }
    impl M for u64 {
        fn n(&self) -> i32 {
            *self as i32
        }
        fn set(&mut self, v: i32) {
            *self = v as u64
        }
    }
    impl M for &str {
        fn n(&self) -> i32 {
            self.len() as i32
        }
        fn set(&mut self, _v: i32) {
            *self = "changed"
        }
    }
    impl M for bool {
        fn n(&self) -> i32 {
            *self as i32
        }
        fn set(&mut self, v: i32) {
            *self = v != 0
        }
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Color {
        Red,
        Green,
        Blue,
    }
    impl M for Color {
        fn n(&self) -> i32 {
            *self as i32
        }
        fn set(&mut self, _: i32) {
            *self = Color::Blue
        }
    }
    impl M for Option<bool> {
        fn n(&self) -> i32 {
            match self {
                None => -1,
                Some(b) => *b as i32,
            }
        }
        fn set(&mut self, _: i32) {
            *self = None
        }
    }
    impl M for Box<i32> {
        fn n(&self) -> i32 {
            **self
        }
        fn set(&mut self, v: i32) {
            **self = v
        }
    }
    impl M for Pair {
        fn n(&self) -> i32 {
            self.1
        }
        fn set(&mut self, v: i32) {
            self.1 = v
        }
    }
    struct Loud(i32);
    impl Drop for Loud {
        fn drop(&mut self) {
            print_i32(-self.0)
        }
    }
    impl M for Loud {
        fn n(&self) -> i32 {
            self.0
        }
        fn set(&mut self, v: i32) {
            self.0 = v
        }
    }
    #[repr(C)]
    struct Header<T: ?Sized> {
        prefix: u32,
        tail: T,
    }
    #[inline(never)]
    fn nn(m: &dyn M) -> i32 {
        m.n()
    }
    #[inline(never)]
    fn ss(m: &mut dyn M, v: i32) {
        m.set(v)
    }
    #[inline(never)]
    fn lin(l: &mut Lin<dyn M>, v: i32) {
        print_i32(l.tail.n());
        l.tail.set(v);
        print_i32(nn(&l.tail));
        print_i32(l.pair.1);
    }
    fn mk<T>(tail: T) -> Lin<T> {
        Lin {
            pair: bytes(),
            tail,
        }
    }
    fn dyn_u32() {
        lin(&mut mk(7u32), 9)
    }

    fn dyn_i8() {
        lin(&mut mk(-7i8), -9)
    }

    fn dyn_u64() {
        lin(&mut mk(7u64), 9)
    }

    fn dyn_str() {
        lin(&mut mk("hello"), 9)
    }

    fn dyn_bool() {
        lin(&mut mk(true), 0)
    }

    fn dyn_enum() {
        lin(&mut mk(Color::Green), 0)
    }

    fn dyn_optbool() {
        lin(&mut mk(Some(true)), 0)
    }

    fn dyn_box() {
        lin(&mut mk(Box::new(5)), 6)
    }

    fn dyn_pair() {
        lin(&mut mk(bytes()), 6)
    }

    fn dyn_boxed() {
        let mut b: Box<Lin<dyn M>> = Box::new(mk(3u32));
        lin(&mut b, 4);
        let c: Box<Lin<dyn M>> = Box::new(mk(Loud(8)));
        print_i32(c.tail.n());
        drop(c);
        print_i32(0);
    }

    fn dyn_rc() {
        let b: Rc<Lin<dyn M>> = Rc::new(mk(3u32));
        let c = b.clone();
        print_i32(c.tail.n());
        let w = Rc::downgrade(&b);
        print_usize(Rc::strong_count(&b));
        drop(b);
        drop(c);
        print_bool(w.upgrade().is_none());
    }

    fn dyn_rc_cell() {
        let b: Rc<RefCell<dyn M>> = Rc::new(RefCell::new(bytes()));
        b.borrow_mut().set(77);
        print_i32(b.borrow().n());
        let c: Rc<RefCell<dyn M>> = Rc::new(RefCell::new(5u32));
        c.borrow_mut().set(78);
        print_i32(c.borrow().n());
        let r = c.borrow_mut();
        print_bool(c.try_borrow().is_err());
        drop(r);
        print_bool(c.try_borrow().is_ok());
    }

    fn dyn_arc_nested() {
        let b: Arc<Lin<RefCell<dyn M>>> = Arc::new(mk(RefCell::new("abc")));
        b.tail.borrow_mut().set(0);
        print_i32(b.tail.borrow().n());
        print_i32(b.pair.0);
    }

    #[inline(never)]
    fn deep(p: &&&Lin<dyn M>) -> i32 {
        (***p).pair.0 + (***p).tail.n()
    }
    #[inline(never)]
    fn many(p: &[&Lin<dyn M>]) -> i32 {
        let mut a = 0;
        for i in 0..p.len() {
            a = a * 100 + (*p[i]).pair.0 + p[i].tail.n();
        }
        a
    }
    fn deep_case() {
        let a = mk(3u32);
        let b = mk("four");
        print_i32(deep(&&(&a as &Lin<dyn M>)));
        print_i32(many(&[&a, &b]));
    }

    #[inline(never)]
    fn deeps(p: &&Pair, q: &[&Pair], r: &[&[Pair]]) -> i32 {
        (**p).1 + q[1].0 + r[0][1].1
    }
    fn deep_pair() {
        let (a, b) = (bytes(), Pair(5, 6));
        print_i32(deeps(&&a, &[&a, &b], &[&[a, b]]));
    }

    unsafe fn dst<T: ?Sized>(n: usize, len: usize) -> *mut u8 {
        let _ = len;
        unsafe { alloc::alloc::alloc(alloc::alloc::Layout::from_size_align(n, 4).unwrap()) }
    }
    fn str1() {
        unsafe {
            let p = dst::<str>(8, 3);
            let h = ptr::slice_from_raw_parts_mut(p, 3) as *mut Header<str>;
            (*h).prefix = 9;
            ptr::copy_nonoverlapping("xyz".as_ptr(), &raw mut (*h).tail as *mut u8, 3);
            let b = &*h;
            print_u32(b.prefix);
            print_str(&b.tail);
            print_usize(b.tail.len());
            print_usize(mem::size_of_val(b));
        }
    }

    fn str2() {
        unsafe {
            let p = dst::<str>(12, 3);
            let h = ptr::slice_from_raw_parts_mut(p, 3) as *mut Header<Header<str>>;
            (*h).prefix = 9;
            (*h).tail.prefix = 8;
            ptr::copy_nonoverlapping("xyz".as_ptr(), &raw mut (*h).tail.tail as *mut u8, 3);
            let b = &*h;
            print_u32(b.prefix);
            print_u32(b.tail.prefix);
            print_str(&b.tail.tail);
            let i = &b.tail;
            print_u32(i.prefix);
            print_str(&i.tail);
            print_usize(mem::size_of_val(b));
            print_usize(mem::size_of_val(i));
        }
    }

    #[inline(never)]
    fn inner(h: &Header<[u32]>) -> u32 {
        h.prefix * 100 + h.tail.iter().sum::<u32>() + h.tail.len() as u32
    }
    fn slice2() {
        unsafe {
            let p = dst::<[u32]>(16, 2);
            let h = ptr::slice_from_raw_parts_mut(p as *mut u32, 2) as *mut Header<Header<[u32]>>;
            (*h).prefix = 9;
            (*h).tail.prefix = 8;
            (*h).tail.tail[0] = 5;
            (*h).tail.tail[1] = 6;
            print_u32(inner(&(*h).tail));
            let m = &mut (*h).tail;
            m.tail[1] = 7;
            m.prefix = 1;
            print_u32(inner(m));
            print_u32((*h).tail.tail[1]);
        }
    }

    fn cast_str() {
        let h = Header {
            prefix: 4,
            tail: *b"abc",
        };
        let s: &Header<[u8]> = &h;
        let t = unsafe { &*(s as *const Header<[u8]> as *const Header<str>) };
        print_u32(t.prefix);
        print_str(&t.tail);
        let l = mk(*b"lin");
        let s: &Lin<[u8]> = &l;
        let t = unsafe { &*(s as *const Lin<[u8]> as *const Lin<str>) };
        print_i32(t.pair.0);
        print_str(&t.tail);
    }

    fn cast_str2() {
        let h = Header {
            prefix: 4,
            tail: Header {
                prefix: 5,
                tail: *b"abc",
            },
        };
        let s: &Header<Header<[u8]>> = &h;
        let t = unsafe { &*(s as *const Header<Header<[u8]>> as *const Header<Header<str>>) };
        print_u32(t.tail.prefix);
        print_str(&t.tail.tail);
        let i = &t.tail;
        print_str(&i.tail);
    }

    fn rc_uninit() {
        let mut r = Rc::<[u32]>::new_uninit_slice(3);
        for (i, x) in Rc::get_mut(&mut r).unwrap().iter_mut().enumerate() {
            x.write(i as u32 + 1);
        }
        let r = unsafe { r.assume_init() };
        print_u32(r.iter().sum());
        let s: Rc<str> = "hey".into();
        print_str(&s);
        let t: Rc<[u8]> = s.into();
        print_usize(t.len());
    }

    #[repr(C)]
    struct Ring<T: ?Sized> {
        buf: u32,
        off: u32,
        len: u32,
        ptr: u32,
        meta: u32,
        tail: T,
    }
    #[inline(never)]
    fn ring(r: &mut Ring<[u32]>) -> u32 {
        r.off += 1;
        r.tail[1] += r.buf;
        r.tail.iter().sum::<u32>() * 10 + r.off + r.len + r.ptr + r.meta
    }
    fn ring_case() {
        let mut r = Ring {
            buf: 5,
            off: 1,
            len: 3,
            ptr: 4,
            meta: 6,
            tail: [1u32, 2, 3],
        };
        print_u32(ring(&mut r));
        print_u32(r.tail[1]);
        let mut b: Box<Ring<[u32]>> = Box::new(r);
        print_u32(ring(&mut b));
        let c: Rc<Ring<[u32]>> = Rc::new(Ring {
            buf: 1,
            off: 2,
            len: 3,
            ptr: 4,
            meta: 5,
            tail: [9],
        });
        print_u32(c.tail[0] + c.off);
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Slot {
        buf: [u32; 2],
        off: usize,
    }
    #[derive(Clone, Debug, PartialEq)]
    struct Fat {
        ptr: u32,
        meta: u32,
        buf_: u8,
        buf__: u8,
        buf: u8,
    }
    #[inline(never)]
    fn rslot(s: &Slot) -> u32 {
        s.buf[s.off]
    }
    #[inline(never)]
    fn mv<T>(d: *mut T, s: *const T, n: usize) {
        unsafe { ptr::copy(s, d, n) }
    }
    fn slotlike() {
        let mut s = Slot {
            buf: [3, 4],
            off: 1,
        };
        print_u32(rslot(&s));
        let p = &raw mut s;
        unsafe {
            (*p).off = 0;
        }
        print_u32(rslot(&s));
        let mut v = vec![
            s,
            Slot {
                buf: [7, 8],
                off: 1,
            },
        ];
        let t = v.remove(0);
        print_u32(t.buf[0] + v[0].buf[1]);
        let mut w = [s; 2];
        mv(&mut w[0], &v[0], 1);
        print_u32(w[0].buf[0]);
        print_u32(w[1].buf[0]);
        print_bool(w[0] == v[0]);
        print_str(&format!("{:?}", w[1]));
        let r: Rc<Slot> = Rc::new(s);
        print_u32(rslot(&r));
        let f = Fat {
            ptr: 1,
            meta: 2,
            buf_: 3,
            buf__: 4,
            buf: 5,
        };
        let g = Box::new(f.clone());
        print_str(&format!("{:?}", g));
        print_bool(*g == f);
    }

    pub(super) const CASES: &[Case] = &[
        ("dyn_u32", dyn_u32),
        ("dyn_i8", dyn_i8),
        ("dyn_u64", dyn_u64),
        ("dyn_str", dyn_str),
        ("dyn_bool", dyn_bool),
        ("dyn_enum", dyn_enum),
        ("dyn_optbool", dyn_optbool),
        ("dyn_box", dyn_box),
        ("dyn_pair", dyn_pair),
        ("dyn_boxed", dyn_boxed),
        ("dyn_rc", dyn_rc),
        ("dyn_rc_cell", dyn_rc_cell),
        ("dyn_arc_nested", dyn_arc_nested),
        ("deep_case", deep_case),
        ("deep_pair", deep_pair),
        ("str1", str1),
        ("str2", str2),
        ("slice2", slice2),
        ("cast_str", cast_str),
        ("cast_str2", cast_str2),
        ("rc_uninit", rc_uninit),
        ("ring_case", ring_case),
        ("slotlike", slotlike),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(tails::CASES);
}
