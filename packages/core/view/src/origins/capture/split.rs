//! Splitting reactive `Prop` / `OptProp` / `TextProp` / `OptTextProp` values into an untouched
//! original, a repeatable factory closure, and (for `Prop`/`OptProp`) a lazy reactive reader
//! without eagerly evaluating `Derived` closures.

use std::borrow::Cow;
use std::rc::Rc;

use crate::prop::{OptProp, OptTextProp, Prop, TextProp};

#[allow(clippy::type_complexity)]
pub(super) fn split_prop_with_reader<T: Clone + 'static>(
    prop: Prop<T>,
) -> (Prop<T>, Rc<dyn Fn() -> Prop<T>>, Rc<dyn Fn() -> T>) {
    match prop {
        Prop::Static(v) => {
            let copy_rep = v.clone();
            let copy_read = v.clone();
            (
                Prop::Static(v),
                Rc::new(move || Prop::Static(copy_rep.clone())),
                Rc::new(move || copy_read.clone()),
            )
        }
        Prop::Signal(sig) => (
            Prop::Signal(sig),
            Rc::new(move || Prop::Signal(sig)),
            Rc::new(move || sig.get()),
        ),
        Prop::Derived(f) => {
            let shared: Rc<dyn Fn() -> T> = Rc::from(f);
            let f1 = Rc::clone(&shared);
            let orig = Prop::Derived(Box::new(move || f1()));
            let shared_rep = Rc::clone(&shared);
            let repeater: Rc<dyn Fn() -> Prop<T>> = Rc::new(move || {
                let f2 = Rc::clone(&shared_rep);
                Prop::Derived(Box::new(move || f2()))
            });
            (orig, repeater, shared)
        }
    }
}

#[allow(clippy::type_complexity)]
pub(super) fn split_opt_prop_with_reader<T: Clone + 'static>(
    prop: OptProp<T>,
) -> (OptProp<T>, Rc<dyn Fn() -> OptProp<T>>, Rc<dyn Fn() -> Option<T>>) {
    match prop {
        OptProp::Static(v) => {
            let copy_rep = v.clone();
            let copy_read = v.clone();
            (
                OptProp::Static(v),
                Rc::new(move || OptProp::Static(copy_rep.clone())),
                Rc::new(move || copy_read.clone()),
            )
        }
        OptProp::Signal(sig) => (
            OptProp::Signal(sig),
            Rc::new(move || OptProp::Signal(sig)),
            Rc::new(move || sig.get()),
        ),
        OptProp::SignalSome(sig) => (
            OptProp::SignalSome(sig),
            Rc::new(move || OptProp::SignalSome(sig)),
            Rc::new(move || Some(sig.get())),
        ),
        OptProp::Derived(f) => {
            let shared: Rc<dyn Fn() -> Option<T>> = Rc::from(f);
            let f1 = Rc::clone(&shared);
            let orig = OptProp::Derived(Box::new(move || f1()));
            let shared_rep = Rc::clone(&shared);
            let repeater: Rc<dyn Fn() -> OptProp<T>> = Rc::new(move || {
                let f2 = Rc::clone(&shared_rep);
                OptProp::Derived(Box::new(move || f2()))
            });
            (orig, repeater, shared)
        }
    }
}

pub(super) fn split_text_prop(prop: TextProp) -> (TextProp, Rc<dyn Fn() -> TextProp>) {
    match prop {
        TextProp::Static(c) => {
            let copy = c.clone();
            (TextProp::Static(c), Rc::new(move || TextProp::Static(copy.clone())))
        }
        TextProp::SignalFlat(s) => (TextProp::SignalFlat(s), Rc::new(move || TextProp::SignalFlat(s))),
        TextProp::SignalString(s) => {
            (TextProp::SignalString(s), Rc::new(move || TextProp::SignalString(s)))
        }
        TextProp::SignalCow(s) => (TextProp::SignalCow(s), Rc::new(move || TextProp::SignalCow(s))),
        TextProp::SignalStaticStr(s) => {
            (TextProp::SignalStaticStr(s), Rc::new(move || TextProp::SignalStaticStr(s)))
        }
        TextProp::MemoString(m) => {
            (TextProp::MemoString(m), Rc::new(move || TextProp::MemoString(m)))
        }
        TextProp::MemoCow(m) => (TextProp::MemoCow(m), Rc::new(move || TextProp::MemoCow(m))),
        TextProp::MemoStaticStr(m) => {
            (TextProp::MemoStaticStr(m), Rc::new(move || TextProp::MemoStaticStr(m)))
        }
        TextProp::Derived(f) => {
            let shared: Rc<dyn Fn() -> Cow<'static, str>> = Rc::from(f);
            let f1 = Rc::clone(&shared);
            let orig = TextProp::Derived(Box::new(move || f1()));
            let repeater: Rc<dyn Fn() -> TextProp> = Rc::new(move || {
                let f2 = Rc::clone(&shared);
                TextProp::Derived(Box::new(move || f2()))
            });
            (orig, repeater)
        }
    }
}

pub(super) fn split_opt_text_prop(prop: OptTextProp) -> (OptTextProp, Rc<dyn Fn() -> OptTextProp>) {
    match prop {
        OptTextProp::Static(c) => {
            let copy = c.clone();
            (OptTextProp::Static(c), Rc::new(move || OptTextProp::Static(copy.clone())))
        }
        OptTextProp::SignalFlat(s) => {
            (OptTextProp::SignalFlat(s), Rc::new(move || OptTextProp::SignalFlat(s)))
        }
        OptTextProp::SignalString(s) => {
            (OptTextProp::SignalString(s), Rc::new(move || OptTextProp::SignalString(s)))
        }
        OptTextProp::SignalOptString(s) => {
            (OptTextProp::SignalOptString(s), Rc::new(move || OptTextProp::SignalOptString(s)))
        }
        OptTextProp::SignalCow(s) => {
            (OptTextProp::SignalCow(s), Rc::new(move || OptTextProp::SignalCow(s)))
        }
        OptTextProp::SignalOptCow(s) => {
            (OptTextProp::SignalOptCow(s), Rc::new(move || OptTextProp::SignalOptCow(s)))
        }
        OptTextProp::SignalStaticStr(s) => {
            (OptTextProp::SignalStaticStr(s), Rc::new(move || OptTextProp::SignalStaticStr(s)))
        }
        OptTextProp::SignalOptStaticStr(s) => (
            OptTextProp::SignalOptStaticStr(s),
            Rc::new(move || OptTextProp::SignalOptStaticStr(s)),
        ),
        OptTextProp::MemoString(m) => {
            (OptTextProp::MemoString(m), Rc::new(move || OptTextProp::MemoString(m)))
        }
        OptTextProp::MemoOptString(m) => {
            (OptTextProp::MemoOptString(m), Rc::new(move || OptTextProp::MemoOptString(m)))
        }
        OptTextProp::MemoCow(m) => {
            (OptTextProp::MemoCow(m), Rc::new(move || OptTextProp::MemoCow(m)))
        }
        OptTextProp::MemoOptCow(m) => {
            (OptTextProp::MemoOptCow(m), Rc::new(move || OptTextProp::MemoOptCow(m)))
        }
        OptTextProp::MemoStaticStr(m) => {
            (OptTextProp::MemoStaticStr(m), Rc::new(move || OptTextProp::MemoStaticStr(m)))
        }
        OptTextProp::MemoOptStaticStr(m) => (
            OptTextProp::MemoOptStaticStr(m),
            Rc::new(move || OptTextProp::MemoOptStaticStr(m)),
        ),
        OptTextProp::Derived(f) => {
            let shared: Rc<dyn Fn() -> Option<Cow<'static, str>>> = Rc::from(f);
            let f1 = Rc::clone(&shared);
            let orig = OptTextProp::Derived(Box::new(move || f1()));
            let repeater: Rc<dyn Fn() -> OptTextProp> = Rc::new(move || {
                let f2 = Rc::clone(&shared);
                OptTextProp::Derived(Box::new(move || f2()))
            });
            (orig, repeater)
        }
    }
}
