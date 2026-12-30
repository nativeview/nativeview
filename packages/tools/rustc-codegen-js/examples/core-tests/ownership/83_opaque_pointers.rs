//! Pointers that go through `*mut c_void`, which is how a callback gets its state. It is one byte large, like
//! what a struct with a single field may start with, but nobody asks for that byte: the pointer is still one to
//! the struct.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Boxes of structs with one field, and what a pointer to one is equal to.
mod opaque {
    use super::*;
    use core::ffi::c_void;
    use core::hint::black_box as bb;
    // A struct that is nothing but one field, through a pointer that lost its type.
    #[derive(Debug)]
    struct SU {
        p: u32,
    }
    struct SA {
        p: Arc<u32>,
    }
    struct SR {
        p: Rc<String>,
    }
    struct SS {
        s: String,
    }
    struct SB {
        b: Box<u32>,
    }
    struct SO {
        o: Option<Box<u32>>,
    }
    struct SF {
        f: fn(u32) -> u32,
    }
    struct ST {
        t: (u32, u32),
    }
    struct SV {
        v: Vec<u32>,
    }
    struct SBool {
        on: bool,
    }
    struct S8 {
        b: u8,
    }
    struct SI {
        i: i8,
    }
    struct S64 {
        n: u64,
    }
    struct SFl {
        f: f32,
    }
    struct Deep {
        a: SA2,
    }
    struct SA2 {
        b: SA,
    }
    #[repr(C)]
    struct RC {
        p: *mut u32,
    }
    #[repr(transparent)]
    struct RT(u32);
    struct Ar {
        a: [u32; 2],
    }
    enum E1 {
        Only(u32),
    }
    struct SE {
        e: Option<u32>,
    }
    trait Greet {
        fn greet(&self) -> u32;
    }
    struct B {
        n: u32,
        name: String,
    }
    impl Greet for B {
        fn greet(&self) -> u32 {
            self.n + self.name.len() as u32
        }
    }
    #[inline(never)]
    fn there<T>(v: T) -> *mut c_void {
        Box::into_raw(Box::new(v)).cast::<c_void>()
    }
    #[inline(never)]
    unsafe fn back<T>(p: *mut c_void) -> T {
        unsafe { *Box::from_raw(p.cast::<T>()) }
    }
    #[inline(never)]
    unsafe fn peek<'a, T>(p: *mut c_void) -> &'a T {
        unsafe { &*p.cast::<T>() }
    }
    #[inline(never)]
    unsafe fn unit<T>(p: *mut T) -> *mut T {
        unsafe {
            let q = p.cast::<()>();
            let r = q.cast::<c_void>();
            r.cast::<u8>().cast::<()>().cast::<T>()
        }
    }
    fn inc(n: u32) -> u32 {
        n + 1
    }
    #[inline(never)]
    fn direct() {
        unsafe {
            let q = Box::into_raw(Box::new(SU { p: bb(7) }))
                .cast::<c_void>()
                .cast::<SU>();
            print_u32((*q).p);
            (*q).p = 8;
            print_u32(Box::from_raw(q).p);
            let q = Box::into_raw(Box::new(SA { p: Arc::new(bb(9)) }))
                .cast::<c_void>()
                .cast::<SA>();
            print_u32(*(*q).p);
            print_usize(Arc::strong_count(&(*q).p));
            drop(Box::from_raw(q));
            let q = Box::into_raw(Box::new(SR {
                p: Rc::new("rc".to_owned()),
            }))
            .cast::<c_void>()
            .cast::<SR>();
            print_str(&(*q).p);
            drop(Box::from_raw(q));
            let arc = Arc::new(B {
                n: 5,
                name: "abc".to_owned(),
            });
            let q = Box::into_raw(Box::new(Arc::clone(&arc))).cast::<c_void>();
            let r = &*q.cast::<Arc<B>>();
            print_u32(r.greet());
            print_usize(Arc::strong_count(&arc));
            drop(Box::from_raw(q.cast::<Arc<B>>()));
            print_usize(Arc::strong_count(&arc));
        }
    }
    #[inline(never)]
    fn calls() {
        unsafe {
            let q = there(SU { p: bb(7) });
            print_u32(peek::<SU>(q).p);
            (*q.cast::<SU>()).p += 1;
            print_u32(back::<SU>(q).p);
            print_u32(*back::<SA>(there(SA { p: Arc::new(3) })).p);
            print_str(
                &back::<SR>(there(SR {
                    p: Rc::new("x".to_owned()),
                }))
                .p,
            );
            print_str(&back::<SS>(there(SS { s: "s".to_owned() })).s);
            print_u32(*back::<SB>(there(SB { b: Box::new(4) })).b);
            print_u32(
                *back::<SO>(there(SO {
                    o: Some(Box::new(5)),
                }))
                .o
                .unwrap(),
            );
            print_bool(back::<SO>(there(SO { o: None })).o.is_none());
            print_u32((back::<SF>(there(SF { f: inc })).f)(5));
            print_u32(back::<ST>(there(ST { t: (1, 2) })).t.1);
            print_usize(back::<SV>(there(SV { v: vec![1, 2, 3] })).v.len());
            print_bool(back::<SBool>(there(SBool { on: true })).on);
            print_u32(back::<S8>(there(S8 { b: 200 })).b as u32);
            print_i32(back::<SI>(there(SI { i: -3 })).i as i32);
            print_u64(back::<S64>(there(S64 { n: 1 << 40 })).n);
            print_f64(back::<SFl>(there(SFl { f: 1.5 })).f as f64);
            print_u32(
                *back::<Deep>(there(Deep {
                    a: SA2 {
                        b: SA { p: Arc::new(6) },
                    },
                }))
                .a
                .b
                .p,
            );
            let mut n = 11;
            let r = back::<RC>(there(RC { p: &raw mut n }));
            *r.p += 1;
            print_u32(n);
            print_u32(back::<RT>(there(RT(13))).0);
            print_u32(back::<Ar>(there(Ar { a: [1, 14] })).a[1]);
            print_u32(match back::<E1>(there(E1::Only(15))) {
                E1::Only(n) => n,
            });
            print_u32(back::<SE>(there(SE { e: Some(16) })).e.unwrap());
        }
    }
    #[inline(never)]
    fn arcs() {
        unsafe {
            let arc = Arc::new(B {
                n: 5,
                name: "abc".to_owned(),
            });
            let q = there(Arc::clone(&arc));
            print_u32(peek::<Arc<B>>(q).greet());
            let again = peek::<Arc<B>>(q).clone();
            print_usize(Arc::strong_count(&arc));
            drop(back::<Arc<B>>(q));
            print_usize(Arc::strong_count(&again));
            drop(again);
            print_usize(Arc::strong_count(&arc));
            let dy: Arc<dyn Greet> = arc.clone();
            let q = there(dy);
            print_u32(peek::<Arc<dyn Greet>>(q).greet());
            drop(back::<Arc<dyn Greet>>(q));
            print_usize(Arc::strong_count(&arc));
            let q = there(Rc::new(RefCell::new(vec![1u32])));
            peek::<Rc<RefCell<Vec<u32>>>>(q).borrow_mut().push(2);
            print_usize(back::<Rc<RefCell<Vec<u32>>>>(q).borrow().len());
            let q = Arc::into_raw(arc.clone()).cast::<c_void>();
            print_u32((*q.cast::<B>()).greet());
            drop(Arc::from_raw(q.cast::<B>()));
            print_usize(Arc::strong_count(&arc));
            let q = Rc::into_raw(Rc::new(SU { p: 21 })).cast::<c_void>();
            print_u32((*q.cast::<SU>()).p);
            drop(Rc::from_raw(q.cast::<SU>()));
            let c: Box<dyn Fn(u32) -> u32> = Box::new(move |n| n + arc.n);
            let q = there(c);
            print_u32(peek::<Box<dyn Fn(u32) -> u32>>(q)(1));
            drop(back::<Box<dyn Fn(u32) -> u32>>(q));
        }
    }
    #[inline(never)]
    fn places() {
        unsafe {
            let mut s = bb(SU { p: 31 });
            let q = (&raw mut s).cast::<c_void>();
            (*q.cast::<SU>()).p += 1;
            print_u32(s.p);
            let n = q.cast::<u32>();
            *n += 1;
            print_u32(s.p);
            print_u32((*n.cast::<SU>()).p);
            print_bool(q == (&raw mut s.p).cast());
            print_bool(n.cast::<c_void>() == q);
            let mut v = bb(vec![SU { p: 1 }, SU { p: 2 }, SU { p: 3 }]);
            let q = v.as_mut_ptr().cast::<c_void>();
            (*q.cast::<SU>().add(1)).p = 20;
            *q.cast::<u32>().add(2) += 30;
            print_u32(v.iter().map(|s| s.p).sum());
            let end = q.byte_add(8);
            print_u32((*end.cast::<SU>()).p);
            let mut pair = bb((SU { p: 4 }, SA { p: Arc::new(5) }));
            let q = (&raw mut pair.1).cast::<c_void>();
            print_u32(*(*q.cast::<SA>()).p);
            let q = (&raw mut pair.0).cast::<c_void>();
            (*q.cast::<SU>()).p = 6;
            print_u32(pair.0.p);
            let u = unit(Box::into_raw(Box::new(SU { p: 41 })));
            print_u32(Box::from_raw(u).p);
            let u = unit(Box::into_raw(Box::new(SA { p: Arc::new(42) })));
            print_u32(*Box::from_raw(u).p);
            let u = Box::into_raw(Box::new(SBool { on: true }))
                .cast::<c_void>()
                .cast::<bool>();
            print_bool(*u);
            drop(Box::from_raw(u.cast::<SBool>()));
            let i = Box::into_raw(Box::new(S8 { b: 7 }))
                .cast::<c_void>()
                .cast::<i8>();
            print_i32(*i as i32);
            drop(Box::from_raw(i.cast::<S8>()));
            let i = Box::into_raw(Box::new(SU { p: 44 })).cast::<i8>();
            print_u32((*i.cast::<SU>()).p);
            drop(Box::from_raw(i.cast::<SU>()));
            let i = Box::into_raw(Box::new(SU { p: 45 })).cast::<MaybeUninit<u8>>();
            print_u32(Box::from_raw(i.cast::<SU>()).p);
            let i = Box::into_raw(Box::new(SU { p: 46 })).cast::<bool>();
            print_u32(Box::from_raw(i.cast::<SU>()).p);
        }
    }
    pub(super) const CASES: &[Case] = &[
        ("direct", direct),
        ("calls", calls),
        ("arcs", arcs),
        ("places", places),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(opaque::CASES);
}
