//! A value of any type handed on as a `*const ()`, through a `dyn FnMut` that knows nothing about it, and
//! read as what it was: a reference to a local, to a field behind a closure, and to the inside of a `RefCell`.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `all` compares what comes out of the three readers with what went in.
mod reads {
    use super::*;

    trait Reader {
        fn eval(&self, f: &mut dyn FnMut(*const ()));
    }
    struct Typed<T, F: Fn() -> T> {
        func: F,
        mark: core::marker::PhantomData<fn() -> T>,
    }
    impl<T: 'static, F: Fn() -> T> Reader for Typed<T, F> {
        fn eval(&self, f: &mut dyn FnMut(*const ())) {
            let val = (self.func)();
            f(core::ptr::from_ref(&val).cast::<()>());
        }
    }
    struct Visit<T: 'static> {
        read: Box<dyn Fn(&mut dyn FnMut(&T))>,
    }
    impl<T: 'static> Reader for Visit<T> {
        fn eval(&self, f: &mut dyn FnMut(*const ())) {
            (self.read)(&mut |val: &T| f(core::ptr::from_ref(val).cast::<()>()));
        }
    }
    struct Held<T: 'static>(RefCell<T>);
    impl<T: 'static> Reader for Held<T> {
        fn eval(&self, f: &mut dyn FnMut(*const ())) {
            let held = self.0.borrow();
            f((&raw const *held).cast::<()>());
        }
    }
    #[inline(never)]
    fn relay(r: &dyn Reader, f: &mut dyn FnMut(*const ())) -> bool {
        let mut seen = false;
        r.eval(&mut |p| {
            seen = true;
            f(p)
        });
        seen
    }
    #[inline(never)]
    fn with<T: 'static, R>(r: &dyn Reader, f: impl FnOnce(&T) -> R) -> Option<R> {
        let (mut out, mut f) = (None, Some(f));
        relay(r, &mut |p| {
            if let Some(f) = f.take() {
                out = Some(f(unsafe { &*p.cast::<T>() }))
            }
        });
        out
    }
    fn all<T: Clone + PartialEq + 'static>(val: T) {
        let (a, b, c) = (val.clone(), val.clone(), val.clone());
        let readers: [Rc<dyn Reader>; 3] = [
            Rc::new(Typed {
                func: Box::new(move || a.clone()) as Box<dyn Fn() -> T>,
                mark: core::marker::PhantomData,
            }),
            Rc::new(Visit {
                read: Box::new(move |f| f(&b)),
            }),
            Rc::new(Held(RefCell::new(c))),
        ];
        for r in &readers {
            print_bool(
                with::<T, T>(&**r, T::clone) == Some(val.clone())
                    && with::<T, bool>(&**r, |x| *x == val) == Some(true),
            );
        }
    }
    #[derive(Clone, PartialEq)]
    enum Mode {
        On,
        Off,
        Auto,
    }
    #[derive(Clone, PartialEq)]
    enum One {
        Only,
    }
    #[derive(Clone, PartialEq)]
    enum Shape {
        Dot,
        Line(f32),
        Named(String),
    }
    #[derive(Clone, PartialEq)]
    struct New<T>(T);
    #[derive(Clone, PartialEq)]
    struct Field<T> {
        a: T,
    }
    #[derive(Clone, PartialEq)]
    struct Two {
        a: bool,
        b: Option<u8>,
    }
    fn bools() {
        all(true);
        all(Some(true));
        all(None::<bool>);
        all(Some(Some(false)));
        all(None::<Option<bool>>);
        all(Some(None::<bool>));
    }

    fn bytes() {
        all(7u8);
        all(Some(7u8));
        all(None::<u8>);
        all(Some(core::num::NonZeroU8::MIN));
        all(None::<core::num::NonZeroU8>);
    }

    fn enums() {
        all(Mode::Auto);
        all(Some(Mode::Off));
        all(None::<Mode>);
        all(Some(Some(Mode::On)));
        all(Some(One::Only));
        all(None::<One>);
        all(Some(core::cmp::Ordering::Greater));
    }

    fn wrapped() {
        all(New(Some(true)));
        all(Field { a: Some(false) });
        all(New(true));
        all((Some(true),));
        all([None::<bool>, Some(true)]);
        all(Some([true]));
    }

    fn words() {
        all(5u32);
        all(Some(5u32));
        all(None::<u32>);
        all(Some('x'));
        all(None::<char>);
        all(Some(1.5f64));
        all(1u64 << 60);
        all(Some(-1i128));
    }

    fn texts() {
        all("text");
        all(Some("text"));
        all(None::<&str>);
        all(Some(String::from("own")));
        all(None::<String>);
        all(vec![1u8, 2]);
        all(Some(Rc::new(Some(true))));
    }

    fn records() {
        all(Some(Two {
            a: false,
            b: Some(3),
        }));
        all(None::<Two>);
        all((true, 5u32));
        all(Shape::Line(0.5));
        all(Some(Shape::Named(String::from("s"))));
        all(None::<Shape>);
        all(Some(()));
        all(None::<()>);
        all(Ok::<bool, u8>(true));
        all(Err::<bool, u8>(4));
    }

    pub(super) const CASES: &[Case] = &[
        ("bools", bools),
        ("bytes", bytes),
        ("enums", enums),
        ("wrapped", wrapped),
        ("words", words),
        ("texts", texts),
        ("records", records),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(reads::CASES);
}
