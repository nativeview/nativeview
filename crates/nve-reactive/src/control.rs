//! Control-flow regions: `if` (branch switch), keyed `for` (row reuse by key) and dynamic
//! children. Each region owns one child scope per branch/row; switching disposes it, which
//! removes its nodes, effects and handlers.

use std::cell::RefCell;
use std::rc::Rc;

use crate::signal::{create_effect, dispose, scope, signal, untrack, Memo, Scope, Signal};
use crate::view::{new_region, set_region, Part, View};

/// `if`/`else if`/`else` region: `cond` returns the branch index, `build` renders it.
/// The branch is rebuilt only when the index changes.
#[doc(hidden)]
pub fn show(cond: impl FnMut() -> u32 + 'static, build: impl FnMut(u32) -> View + 'static) -> View {
    show_core(Box::new(cond), Box::new(build))
}

fn show_core(mut cond: Box<dyn FnMut() -> u32>, mut build: Box<dyn FnMut(u32) -> View>) -> View {
    let rid = new_region();
    let mut cur = u32::MAX;
    let mut live: Option<Scope> = None;
    create_effect(
        Box::new(move || {
            let b = cond();
            if b == cur {
                return;
            }
            cur = b;
            untrack(|| {
                if let Some(s) = live.take() {
                    dispose(s);
                }
                let (s, v) = scope(|| build(b));
                live = Some(s);
                set_region(rid, v.0);
            });
        }),
        false,
    );
    View(vec![Part::region(rid)])
}

/// Dynamic child: rebuilt whenever a signal read by `f` changes.
#[doc(hidden)]
pub fn dynamic(f: impl FnMut() -> View + 'static) -> View {
    dynamic_core(Box::new(f))
}

fn dynamic_core(mut f: Box<dyn FnMut() -> View>) -> View {
    let rid = new_region();
    let mut live: Option<Scope> = None;
    create_effect(
        Box::new(move || {
            if let Some(s) = live.take() {
                dispose(s);
            }
            let (s, v) = scope(&mut f);
            live = Some(s);
            set_region(rid, v.0);
        }),
        false,
    );
    View(vec![Part::region(rid)])
}

/// Source of a keyed list: a signal/memo of a `Vec`, a closure, or a plain `Vec` (static).
pub trait ListSource: 'static {
    type Item: 'static;
    fn items(&mut self) -> Vec<Self::Item>;
}

impl<T: Clone + 'static> ListSource for Signal<Vec<T>> {
    type Item = T;
    fn items(&mut self) -> Vec<T> {
        self.get()
    }
}
impl<T: Clone + 'static> ListSource for Memo<Vec<T>> {
    type Item = T;
    fn items(&mut self) -> Vec<T> {
        self.get()
    }
}
impl<T: Clone + 'static> ListSource for Vec<T> {
    type Item = T;
    fn items(&mut self) -> Vec<T> {
        self.clone()
    }
}
impl<T: 'static, F: FnMut() -> Vec<T> + 'static> ListSource for F {
    type Item = T;
    fn items(&mut self) -> Vec<T> {
        self()
    }
}

/// Row identity for keyed lists (64-bit; strings are FNV-1a hashed).
pub trait Key {
    fn key(&self) -> u64;
}
macro_rules! int_key {
    ($($t:ty),*) => {$(impl Key for $t { #[inline] fn key(&self) -> u64 { *self as u64 } })*};
}
int_key!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize, char, bool);
impl Key for str {
    fn key(&self) -> u64 {
        fnv64(self.as_bytes())
    }
}
impl Key for String {
    fn key(&self) -> u64 {
        fnv64(self.as_bytes())
    }
}
impl<T: Key + ?Sized> Key for &T {
    fn key(&self) -> u64 {
        (**self).key()
    }
}
impl<A: Key, B: Key> Key for (A, B) {
    fn key(&self) -> u64 {
        self.0.key().rotate_left(29) ^ self.1.key().wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }
}

pub fn fnv64(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in b {
        h = (h ^ x as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

struct Row {
    key: u64,
    scope: Scope,
    parts: Vec<Part>,
    index: Signal<usize>,
}

/// Keyed `for` region. Rows are matched by key (O(n) for in-order and near-in-order updates:
/// each lookup starts after the previous hit), kept rows keep their nodes, scope and state, and
/// only get their `index` signal updated. New keys build rows; vanished keys dispose them.
///
/// The generic part only adapts the item type: `fetch` reads the source (tracked) into a shared
/// slot vector and returns the keys, `build` takes item `i` out of it. The diff is non-generic.
#[doc(hidden)]
pub fn each<S: ListSource>(
    mut src: S,
    key: impl Fn(&S::Item) -> u64 + 'static,
    mut row: impl FnMut(S::Item, Signal<usize>) -> View + 'static,
) -> View {
    let items: Rc<RefCell<Vec<Option<S::Item>>>> = Rc::default();
    let fetched = Rc::clone(&items);
    each_core(
        Box::new(move |keys: &mut Vec<u64>| {
            let v = src.items();
            keys.clear();
            keys.extend(v.iter().map(&key));
            *fetched.borrow_mut() = v.into_iter().map(Some).collect();
        }),
        Box::new(move |i, index| {
            let item = items.borrow_mut()[i].take().unwrap();
            row(item, index)
        }),
    )
}

type FetchFn = Box<dyn FnMut(&mut Vec<u64>)>;
type RowFn = Box<dyn FnMut(usize, Signal<usize>) -> View>;

fn each_core(mut fetch: FetchFn, mut row: RowFn) -> View {
    let rid = new_region();
    let mut rows: Vec<Option<Row>> = Vec::new();
    let mut keys = Vec::new();
    create_effect(
        Box::new(move || {
            fetch(&mut keys);
            untrack(|| {
                let mut next: Vec<Option<Row>> = Vec::with_capacity(keys.len());
                let mut hint = 0usize;
                for (i, &k) in keys.iter().enumerate() {
                    let n = rows.len();
                    let found = (0..n).map(|d| (hint + d) % n).find(|&j| rows[j].as_ref().is_some_and(|r| r.key == k));
                    let r = match found {
                        Some(j) => {
                            hint = j + 1;
                            let r = rows[j].take().unwrap();
                            if r.index.get_untracked() != i {
                                r.index.set(i);
                            }
                            r
                        }
                        None => {
                            let (scope, (index, view)) = scope(|| {
                                let index = signal(i);
                                (index, row(i, index))
                            });
                            Row { key: k, scope, parts: view.0, index }
                        }
                    };
                    next.push(Some(r));
                }
                for r in rows.drain(..).flatten() {
                    dispose(r.scope);
                }
                rows = next;
                let parts = rows.iter().flatten().flat_map(|r| r.parts.iter().copied()).collect();
                set_region(rid, parts);
            });
        }),
        false,
    );
    View(vec![Part::region(rid)])
}
