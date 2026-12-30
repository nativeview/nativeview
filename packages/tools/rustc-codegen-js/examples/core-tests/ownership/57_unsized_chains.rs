//! Unsized structs inside unsized structs. A reference to the inner one is a wide pointer into the
//! same bytes as the outer one, so code that only ever sees the inner type has to know that.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `Header<Header<[u32]>>`, out of an array that lives in linear memory.
mod slices {
    use super::*;
    trait M {
        fn v(&self) -> i32;
    }
    impl M for Pair {
        fn v(&self) -> i32 {
            self.0 + self.1
        }
    }
    #[repr(C)]
    struct Header<T: ?Sized> {
        prefix: u32,
        tail: T,
    }
    #[inline(never)]
    fn arr() -> [u32; 3] {
        unsafe { mem::transmute::<[u8; 12], [u32; 3]>([1, 0, 0, 1, 2, 0, 0, 1, 3, 0, 0, 1]) }
    }
    #[inline(never)]
    fn hsum(h: &Header<[u32]>) -> u32 {
        let mut a = h.prefix;
        for &x in &h.tail {
            a = a.wrapping_mul(3).wrapping_add(x)
        }
        a
    }
    #[inline(never)]
    fn hset(h: &mut Header<[u32]>) {
        h.prefix = 9;
        h.tail[1] = 8;
    }
    #[inline(never)]
    fn hhsum(h: &Header<Header<[u32]>>) -> u32 {
        h.prefix * 1000 + hsum(&h.tail)
    }
    #[inline(never)]
    fn hdyn(h: &Header<dyn M>) -> i32 {
        h.prefix as i32 * 100 + h.tail.v()
    }
    #[inline(never)]
    fn hhdyn(h: &Header<Header<dyn M>>) -> i32 {
        h.prefix as i32 * 1000 + hdyn(&h.tail)
    }
    #[inline(never)]
    fn sum(x: &[u32]) -> u32 {
        let mut a = 0u32;
        for &v in x {
            a = a.wrapping_mul(3).wrapping_add(v)
        }
        a
    }
    #[inline(never)]
    fn rawsum(h: *const Header<[u32]>) -> u32 {
        unsafe {
            let t = &raw const (*h).tail;
            (*h).prefix.wrapping_add(sum(&*t))
        }
    }
    #[inline(never)]
    fn lastof(h: &Header<[u32]>) -> u32 {
        *h.tail.last().unwrap()
    }
    #[inline(never)]
    fn sizeof(h: &Header<Header<[u32]>>) -> usize {
        mem::size_of_val(h) + mem::size_of_val(&h.tail) * 100
    }
    fn plain() {
        let h = Header {
            prefix: 5,
            tail: arr(),
        };
        print_u32(hsum(&h));
    }

    fn set() {
        let mut h = Header {
            prefix: 5,
            tail: arr(),
        };
        hset(&mut h);
        print_u32(h.prefix);
        print_u32(h.tail[1]);
        print_u32(hsum(&h));
    }

    fn last() {
        let h = Header {
            prefix: 5,
            tail: arr(),
        };
        print_u32(lastof(&h));
    }

    fn raw() {
        let h = Header {
            prefix: 5,
            tail: arr(),
        };
        let w: &Header<[u32]> = &h;
        print_u32(rawsum(w));
    }

    fn nested() {
        let h = Header {
            prefix: 5,
            tail: Header {
                prefix: 6,
                tail: arr(),
            },
        };
        print_u32(hhsum(&h));
        print_usize(sizeof(&h));
    }

    fn nested_local() {
        let h = Header {
            prefix: 5,
            tail: Header {
                prefix: 6,
                tail: arr(),
            },
        };
        let w: &Header<Header<[u32]>> = &h;
        print_u32(sum(&w.tail.tail));
        print_u32(w.tail.prefix);
        let i: &Header<[u32]> = &w.tail;
        print_u32(sum(&i.tail));
    }

    fn rc() {
        let h: Rc<Header<[u32]>> = Rc::new(Header {
            prefix: 5,
            tail: arr(),
        });
        print_u32(hsum(&h));
        print_u32(sum(&h.tail));
    }

    fn boxed() {
        let h: Box<Header<[u32]>> = Box::new(Header {
            prefix: 5,
            tail: arr(),
        });
        print_u32(hsum(&h));
        print_u32(sum(&h.tail));
    }

    fn trait_object() {
        let h = Header {
            prefix: 5,
            tail: Header {
                prefix: 6,
                tail: bytes(),
            },
        };
        print_i32(hhdyn(&h));
    }

    fn rcdyn() {
        let h: Rc<Header<dyn M>> = Rc::new(Header {
            prefix: 6,
            tail: bytes(),
        });
        print_i32(hdyn(&h));
    }

    pub(super) const CASES: &[Case] = &[
        ("plain", plain),
        ("set", set),
        ("last", last),
        ("raw", raw),
        ("nested", nested),
        ("nested_local", nested_local),
        ("rc", rc),
        ("boxed", boxed),
        ("trait_object", trait_object),
        ("rcdyn", rcdyn),
    ];
}

/// The same out of an array that does not.
mod objects {
    use super::*;
    #[repr(C)]
    struct Header<T: ?Sized> {
        prefix: u32,
        tail: T,
    }
    #[inline(never)]
    fn sum(x: &[u32]) -> u32 {
        let mut a = 0u32;
        for &v in x {
            a = a.wrapping_mul(3).wrapping_add(v)
        }
        a
    }
    #[inline(never)]
    fn hsum(h: &Header<[u32]>) -> u32 {
        h.prefix.wrapping_add(sum(&h.tail))
    }
    fn nested() {
        let mut h = Header {
            prefix: 1,
            tail: Header {
                prefix: 2,
                tail: [3u32, 4, 5],
            },
        };
        {
            let w: &mut Header<Header<[u32]>> = &mut h;
            w.tail.tail[1] = 40;
            w.tail.prefix = 20;
            print_u32(hsum(&w.tail));
            print_u32(*w.tail.tail.last().unwrap());
        }
        print_u32(h.tail.tail[1]);
        print_u32(h.tail.prefix);
    }

    fn nested3() {
        let mut h = Header {
            prefix: 1,
            tail: Header {
                prefix: 2,
                tail: Header {
                    prefix: 3,
                    tail: [3u32, 4, 5],
                },
            },
        };
        let w: &mut Header<Header<Header<[u32]>>> = &mut h;
        w.tail.tail.tail[2] = 9;
        print_u32(sum(&w.tail.tail.tail));
        print_u32(hsum(&w.tail.tail));
    }

    fn nested_raw() {
        let mut h = Header {
            prefix: 1,
            tail: Header {
                prefix: 2,
                tail: [3u32, 4, 5],
            },
        };
        let w: *mut Header<Header<[u32]>> = &mut h;
        unsafe {
            (*w).tail.tail[0] = 7;
            let t: *mut Header<[u32]> = &raw mut (*w).tail;
            (*t).tail[2] = 11;
            (*t).prefix = 12;
            let s: *mut [u32] = &raw mut (*t).tail;
            print_usize(s.len());
            print_u32(sum(&*s));
            print_u32(hsum(&*t));
        }
        print_u32(h.tail.prefix);
        print_u32(h.tail.tail[2]);
    }

    fn refcell() {
        let h = Header {
            prefix: 1,
            tail: core::cell::RefCell::new([1u32, 2, 3]),
        };
        let w: &Header<core::cell::RefCell<[u32]>> = &h;
        w.tail.borrow_mut()[1] = 50;
        print_u32(sum(&w.tail.borrow()));
        print_u32(h.tail.borrow()[1]);
    }

    fn rc_refcell() {
        let r: Rc<core::cell::RefCell<[u32]>> = Rc::new(core::cell::RefCell::new([1u32, 2, 3]));
        r.borrow_mut()[1] = 50;
        let q = r.clone();
        print_u32(sum(&q.borrow()));
    }

    fn rc_nested() {
        let r: Rc<Header<Header<[u32]>>> = Rc::new(Header {
            prefix: 1,
            tail: Header {
                prefix: 2,
                tail: [3u32, 4, 5],
            },
        });
        let q = r.clone();
        print_u32(hsum(&q.tail));
        print_usize(Rc::strong_count(&r));
        let p = Rc::into_raw(q);
        let b = unsafe { Rc::from_raw(p) };
        print_u32(b.tail.tail[2]);
    }

    fn rc_md() {
        let r: Rc<ManuallyDrop<[u32]>> = Rc::new(ManuallyDrop::new([3u32, 4, 5]));
        print_u32(sum(&r));
    }

    pub(super) const CASES: &[Case] = &[
        ("nested", nested),
        ("nested3", nested3),
        ("nested_raw", nested_raw),
        ("refcell", refcell),
        ("rc_refcell", rc_refcell),
        ("rc_nested", rc_nested),
        ("rc_md", rc_md),
    ];
}

/// `Rc<Header<dyn M>>` and `Arc<Header<dyn M>>`, whose value lives in linear memory.
mod dynamic {
    use super::*;
    use alloc::sync::Arc;
    trait M {
        fn v(&self) -> i32;
        fn set(&mut self, x: i32);
    }
    impl M for Pair {
        fn v(&self) -> i32 {
            self.0 + self.1
        }
        fn set(&mut self, x: i32) {
            self.0 = x
        }
    }
    struct Header<T: ?Sized> {
        prefix: u32,
        tail: T,
    }
    #[inline(never)]
    fn hdyn(h: &Header<dyn M>) -> i32 {
        h.prefix as i32 * 100 + h.tail.v()
    }
    #[inline(never)]
    fn hset(h: &mut Header<dyn M>) {
        h.prefix += 1;
        h.tail.set(7);
    }
    impl Header<dyn M> {
        #[inline(never)]
        fn total(&self) -> i32 {
            self.prefix as i32 + self.tail.v()
        }
    }
    fn rc() {
        let h: Rc<Header<dyn M>> = Rc::new(Header {
            prefix: 6,
            tail: bytes(),
        });
        print_i32(hdyn(&h));
        print_i32(h.total());
    }

    fn arc() {
        let h: Arc<Header<dyn M>> = Arc::new(Header {
            prefix: 6,
            tail: bytes(),
        });
        print_i32(h.total());
    }

    fn rc_direct() {
        let h: Rc<Header<dyn M>> = Rc::new(Header {
            prefix: 6,
            tail: bytes(),
        });
        print_u32(h.prefix);
        print_i32(h.tail.v());
    }

    pub(super) const CASES: &[Case] = &[("rc", rc), ("arc", arc), ("rc_direct", rc_direct)];
}

/// `&w.tail` of a `Header<Header<dyn M>>`.
mod nested {
    use super::*;
    trait M {
        fn v(&self) -> i32;
    }
    impl M for Pair {
        fn v(&self) -> i32 {
            self.0 + self.1
        }
    }
    struct Header<T: ?Sized> {
        prefix: u32,
        tail: T,
    }
    #[inline(never)]
    fn hdyn(h: &Header<dyn M>) -> i32 {
        h.prefix as i32 * 100 + h.tail.v()
    }
    fn nested() {
        let h = Header {
            prefix: 5,
            tail: Header {
                prefix: 6,
                tail: bytes(),
            },
        };
        let w: &Header<Header<dyn M>> = &h;
        print_i32(hdyn(&w.tail));
    }

    pub(super) const CASES: &[Case] = &[("nested", nested)];
}

/// `Rc<RefCell<dyn M>>`, borrowed by functions that never see the concrete type.
mod cells {
    use super::*;
    use core::cell::RefCell;
    trait M {
        fn v(&self) -> i32;
        fn set(&mut self, x: i32);
    }
    impl M for Pair {
        fn v(&self) -> i32 {
            self.0 + self.1
        }
        fn set(&mut self, x: i32) {
            self.0 = x
        }
    }
    #[inline(never)]
    fn peek(c: &RefCell<dyn M>) -> i32 {
        c.borrow().v()
    }
    #[inline(never)]
    fn poke(c: &RefCell<dyn M>) {
        c.borrow_mut().set(9)
    }
    fn rc_refcell_dyn() {
        let h: Rc<RefCell<dyn M>> = Rc::new(RefCell::new(bytes()));
        print_i32(peek(&h));
        poke(&h);
        print_i32(peek(&h));
        print_i32(h.borrow().v());
    }

    pub(super) const CASES: &[Case] = &[("rc_refcell_dyn", rc_refcell_dyn)];
}

/// The same with nothing in between.
mod inline_cells {
    use super::*;
    use core::cell::RefCell;
    trait M {
        fn v(&self) -> i32;
        fn set(&mut self, x: i32);
    }
    impl M for Pair {
        fn v(&self) -> i32 {
            self.0 + self.1
        }
        fn set(&mut self, x: i32) {
            self.0 = x
        }
    }
    fn rc_refcell_dyn_inline() {
        let h: Rc<RefCell<dyn M>> = Rc::new(RefCell::new(bytes()));
        print_i32(h.borrow().v());
        h.borrow_mut().set(9);
        print_i32(h.borrow().v());
    }

    pub(super) const CASES: &[Case] = &[("rc_refcell_dyn_inline", rc_refcell_dyn_inline)];
}

/// `Rc<RefCell<[u32]>>`.
mod slice_cells {
    use super::*;
    #[repr(C)]
    struct Header<T: ?Sized> {
        prefix: u32,
        tail: T,
    }
    #[inline(never)]
    fn arr() -> [u32; 3] {
        unsafe { mem::transmute::<[u8; 12], [u32; 3]>([1, 0, 0, 1, 2, 0, 0, 1, 3, 0, 0, 1]) }
    }
    #[inline(never)]
    fn hsum(h: &Header<[u32]>) -> u32 {
        let mut a = h.prefix;
        for &x in &h.tail {
            a = a.wrapping_mul(3).wrapping_add(x)
        }
        a
    }
    fn rc() {
        let h: Rc<Header<[u32]>> = Rc::new(Header {
            prefix: 5,
            tail: arr(),
        });
        print_u32(hsum(&h));
    }

    fn rc_refcell() {
        let h: Rc<core::cell::RefCell<[u32]>> = Rc::new(core::cell::RefCell::new(arr()));
        h.borrow_mut()[1] = 4;
        let mut a = 0u32;
        for &x in h.borrow().iter() {
            a = a.wrapping_mul(3).wrapping_add(x)
        }
        print_u32(a);
    }

    pub(super) const CASES: &[Case] = &[("rc", rc), ("rc_refcell", rc_refcell)];
}

/// Fields called `buf`, `off` and `tail`, which is what the runtime calls its own.
mod ring {
    use super::*;
    trait M {
        fn v(&self) -> i32;
    }
    struct Obj {
        x: i32,
    }
    impl M for Obj {
        fn v(&self) -> i32 {
            self.x
        }
    }
    struct Item {
        id: i32,
        tail: i32,
    }
    struct Ring<T: ?Sized> {
        buf: [Item; 2],
        off: usize,
        tail: T,
    }
    #[inline(never)]
    fn use_ring(r: &Ring<dyn M>) -> i32 {
        r.off as i32 * 100 + r.buf[0].id * 10 + r.tail.v()
    }
    #[inline(never)]
    fn use_slice(r: &Ring<[u32]>) -> u32 {
        r.off as u32 * 100 + r.tail[1]
    }
    fn trait_object() {
        let r = Ring {
            buf: [Item { id: 1, tail: 5 }, Item { id: 2, tail: 6 }],
            off: 1,
            tail: Obj { x: 7 },
        };
        print_i32(use_ring(&r));
    }

    fn slice() {
        let r = Ring {
            buf: [Item { id: 1, tail: 5 }, Item { id: 2, tail: 6 }],
            off: 1,
            tail: [3u32, 4],
        };
        print_u32(use_slice(&r));
    }

    pub(super) const CASES: &[Case] = &[("trait_object", trait_object), ("slice", slice)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(slices::CASES);
    run(objects::CASES);
    run(dynamic::CASES);
    run(nested::CASES);
    run(cells::CASES);
    run(inline_cells::CASES);
    run(slice_cells::CASES);
    run(ring::CASES);
}
