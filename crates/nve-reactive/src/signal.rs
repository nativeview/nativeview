//! Signals, memos, effects and ownership scopes.
//!
//! Push-based with frame batching: `set` only queues dependent effects; they run in [`flush`]
//! (called by `Surface::render`), so N writes in one event handler cost one effect run each.
//! A `Memo` read pulls its own effect first when it is queued, so handlers never see a stale memo.
//! Effects that read no signal on their first run are discarded at once (static slots cost no
//! runtime memory, like Solid's compiled expressions).

use std::cell::RefCell;
use std::marker::PhantomData;
use std::ops::{AddAssign, SubAssign};
use std::rc::Rc;

use crate::rt::{with_rt, EffSlot, Id, Owned, SigSlot, NONE};

/// `Copy` handle to a reactive value owned by the scope that created it.
pub struct Signal<T> {
    pub(crate) id: Id,
    pub(crate) epoch: u32,
    _t: PhantomData<fn() -> T>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Signal<T> {}

/// Creates a signal owned by the current scope.
pub fn signal<T: 'static>(value: T) -> Signal<T> {
    let val: Rc<dyn std::any::Any> = Rc::new(RefCell::new(value));
    let (id, epoch) = with_rt(|rt| {
        let (id, epoch) = rt.sigs.insert(SigSlot { val, subs: Vec::new() });
        rt.own(Owned::Signal(id));
        (id, epoch)
    });
    Signal { id, epoch, _t: PhantomData }
}

/// Non-generic: registers the read with the running effect and returns the value cell.
fn read_cell(id: Id, epoch: u32, track: bool) -> Rc<dyn std::any::Any> {
    with_rt(|rt| {
        let obs = rt.observer;
        let slot = rt.sigs.get_gen(id, epoch).expect("signal used after its scope was disposed");
        let val = Rc::clone(&slot.val);
        if track && obs != NONE && !slot.subs.contains(&obs) {
            rt.sigs.get_mut(id).unwrap().subs.push(obs);
            if let Some(e) = rt.effs.get_mut(obs) {
                e.deps.push(id);
            }
        }
        val
    })
}

impl<T: 'static> Signal<T> {
    #[inline]
    fn cell(self, track: bool) -> Rc<dyn std::any::Any> {
        read_cell(self.id, self.epoch, track)
    }

    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        let c = self.cell(true);
        let r = f(&c.downcast_ref::<RefCell<T>>().unwrap().borrow());
        r
    }
    pub fn with_untracked<R>(self, f: impl FnOnce(&T) -> R) -> R {
        let c = self.cell(false);
        let r = f(&c.downcast_ref::<RefCell<T>>().unwrap().borrow());
        r
    }
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }
    pub fn get_untracked(self) -> T
    where
        T: Clone,
    {
        self.with_untracked(T::clone)
    }
    pub fn update(self, f: impl FnOnce(&mut T)) {
        let c = self.cell(false);
        f(&mut c.downcast_ref::<RefCell<T>>().unwrap().borrow_mut());
        with_rt(|rt| rt.queue_subs(self.id));
    }
    pub fn set(self, v: T) {
        self.update(|slot| *slot = v);
    }
    /// `true` while the owning scope is alive.
    pub fn is_alive(self) -> bool {
        with_rt(|rt| rt.sigs.get_gen(self.id, self.epoch).is_some())
    }
}

impl<T: AddAssign + 'static> AddAssign<T> for Signal<T> {
    fn add_assign(&mut self, rhs: T) {
        self.update(|v| *v += rhs);
    }
}
impl<T: SubAssign + 'static> SubAssign<T> for Signal<T> {
    fn sub_assign(&mut self, rhs: T) {
        self.update(|v| *v -= rhs);
    }
}

/// Derived value recomputed when its inputs change; dependents are notified only on `!=`.
pub struct Memo<T> {
    sig: Signal<Option<T>>,
    eff: Id,
}
impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Memo<T> {}

pub fn memo<T: PartialEq + 'static>(mut f: impl FnMut() -> T + 'static) -> Memo<T> {
    let sig = signal::<Option<T>>(None);
    let eff = create_effect(
        Box::new(move || {
            let v = f();
            if sig.with_untracked(|old| old.as_ref() != Some(&v)) {
                sig.set(Some(v));
            }
        }),
        true,
    );
    Memo { sig, eff }
}

impl<T: 'static> Memo<T> {
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        pull(self.eff);
        self.sig.with(|v| f(v.as_ref().expect("memo computed")))
    }
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }
}

/// Runs a queued effect now (memo pull).
fn pull(eff: Id) {
    if with_rt(|rt| rt.effs.get(eff).is_some_and(|e| e.queued && e.f.is_some())) {
        run_effect(eff);
    }
}

/// Creates and immediately runs an effect. With `keep_static == false` an effect that read no
/// signal is discarded after this first run.
pub(crate) fn create_effect(f: Box<dyn FnMut()>, keep_static: bool) -> Id {
    let id = with_rt(|rt| {
        let scope = rt.owner;
        let (id, _) = rt.effs.insert(EffSlot { f: Some(f), deps: Vec::new(), scope, alive: true, queued: false });
        id
    });
    run_effect(id);
    with_rt(|rt| {
        let keep = keep_static || rt.effs.get(id).is_some_and(|e| !e.deps.is_empty());
        if keep {
            rt.own(Owned::Effect(id));
        } else {
            rt.dispose_effect(id);
        }
    });
    id
}

/// A user effect: re-runs whenever a signal it read changes.
pub fn effect(f: impl FnMut() + 'static) {
    create_effect(Box::new(f), true);
}

pub(crate) fn run_effect(id: Id) {
    let Some((mut f, prev)) = with_rt(|rt| {
        rt.unsubscribe(id);
        let e = rt.effs.get_mut(id)?;
        e.queued = false;
        let f = e.f.take()?;
        let prev = (rt.observer, rt.owner);
        rt.observer = id;
        rt.owner = e.scope;
        Some((f, prev))
    }) else {
        return;
    };
    f();
    with_rt(|rt| {
        (rt.observer, rt.owner) = prev;
        match rt.effs.get_mut(id) {
            Some(e) if e.alive => e.f = Some(f),
            Some(_) => {
                rt.effs.remove(id);
            }
            None => {}
        }
    });
}

/// Runs every queued effect until the graph is quiet, then writes changed child lists.
pub fn flush() {
    loop {
        let next = with_rt(|rt| if rt.queue.is_empty() { None } else { Some(std::mem::take(&mut rt.queue)) });
        let Some(batch) = next else { break };
        for e in batch {
            if with_rt(|rt| rt.effs.get(e).is_some_and(|s| s.queued)) {
                run_effect(e);
            }
        }
    }
    crate::view::write_dirty_parents();
}

/// Runs `f` without tracking signal reads.
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    let prev = with_rt(|rt| std::mem::replace(&mut rt.observer, NONE));
    let r = f();
    with_rt(|rt| rt.observer = prev);
    r
}

/// Ownership scope handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope(pub(crate) Id);

/// Runs `f` in a new child scope of the current owner; disposing the scope frees everything
/// created inside (signals, effects, handlers, nodes).
pub fn scope<R>(f: impl FnOnce() -> R) -> (Scope, R) {
    let (id, prev) = with_rt(|rt| {
        let surface = rt.surface();
        let id = rt.new_scope(surface);
        (id, std::mem::replace(&mut rt.owner, id))
    });
    let r = f();
    with_rt(|rt| rt.owner = prev);
    (Scope(id), r)
}

pub fn dispose(s: Scope) {
    with_rt(|rt| rt.dispose_scope(s.0));
}
