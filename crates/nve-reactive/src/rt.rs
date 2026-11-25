//! The single-threaded runtime: slabs for signals, effects, scopes, handlers, parents and regions,
//! plus the per-surface frame writers. Every public API reaches it through [`with_rt`]; user code
//! (effects, handlers, view builders) never runs while the runtime is borrowed.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use crate::event::Handler;
use crate::frame::Frame;
use crate::view::{ParentSlot, RegionSlot};

pub(crate) type Id = u32;
pub(crate) const NONE: Id = u32::MAX;

/// Dense slab with free-list reuse and a per-index generation (for stale `Signal` handles).
pub(crate) struct Slab<T> {
    items: Vec<(u32, Option<T>)>,
    free: Vec<Id>,
}

impl<T> Slab<T> {
    pub const fn new() -> Self {
        Self { items: Vec::new(), free: Vec::new() }
    }
    pub fn insert(&mut self, v: T) -> (Id, u32) {
        if let Some(id) = self.free.pop() {
            let slot = &mut self.items[id as usize];
            slot.0 = slot.0.wrapping_add(1);
            slot.1 = Some(v);
            return (id, slot.0);
        }
        self.items.push((0, Some(v)));
        ((self.items.len() - 1) as Id, 0)
    }
    pub fn remove(&mut self, id: Id) -> Option<T> {
        let v = self.items.get_mut(id as usize)?.1.take();
        if v.is_some() {
            self.free.push(id);
        }
        v
    }
    pub fn get(&self, id: Id) -> Option<&T> {
        self.items.get(id as usize)?.1.as_ref()
    }
    pub fn get_mut(&mut self, id: Id) -> Option<&mut T> {
        self.items.get_mut(id as usize)?.1.as_mut()
    }
    pub fn get_gen(&self, id: Id, epoch: u32) -> Option<&T> {
        let slot = self.items.get(id as usize)?;
        if slot.0 == epoch { slot.1.as_ref() } else { None }
    }
    pub fn iter(&self) -> impl Iterator<Item = (Id, &T)> {
        self.items.iter().enumerate().filter_map(|(i, s)| Some((i as Id, s.1.as_ref()?)))
    }
    pub fn live(&self) -> usize {
        self.items.len() - self.free.len()
    }
}

pub(crate) struct SigSlot {
    /// `Rc<RefCell<T>>` behind `dyn Any`: readers clone the `Rc` and release the runtime borrow.
    pub val: Rc<dyn Any>,
    pub subs: Vec<Id>,
}

pub(crate) struct EffSlot {
    /// `None` while the effect runs (taken out so user code runs without a runtime borrow).
    pub f: Option<Box<dyn FnMut()>>,
    pub deps: Vec<Id>,
    pub scope: Id,
    pub alive: bool,
    pub queued: bool,
}

/// Everything a scope owns, disposed in reverse creation order.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owned {
    Scope(Id),
    Signal(Id),
    Effect(Id),
    /// A template instance: node ids `base..base + count`.
    Nodes(u32, u32),
    Handler(Id),
    Parent(Id),
    Region(Id),
}

pub(crate) struct ScopeSlot {
    pub parent: Id,
    pub surface: u16,
    pub items: Vec<Owned>,
}

pub(crate) struct Rt {
    pub sigs: Slab<SigSlot>,
    pub effs: Slab<EffSlot>,
    pub scopes: Slab<ScopeSlot>,
    pub handlers: Slab<Handler>,
    pub parents: Slab<ParentSlot>,
    pub regions: Slab<RegionSlot>,
    pub frames: Vec<Option<Frame>>,
    /// Effect currently tracking reads (`NONE` = untracked).
    pub observer: Id,
    /// Scope that owns everything created right now.
    pub owner: Id,
    pub queue: Vec<Id>,
    pub dirty_parents: Vec<Id>,
    pub next_node: u32,
    pub persist: crate::persist::Store,
    #[cfg(feature = "dev")]
    pub hot: crate::hot::Registry,
}

thread_local! {
    static RT: RefCell<Rt> = const { RefCell::new(Rt {
        sigs: Slab::new(),
        effs: Slab::new(),
        scopes: Slab::new(),
        handlers: Slab::new(),
        parents: Slab::new(),
        regions: Slab::new(),
        frames: Vec::new(),
        observer: NONE,
        owner: NONE,
        queue: Vec::new(),
        dirty_parents: Vec::new(),
        // NodeId 1 is the host root (`nve_abi::ROOT_NODE_ID`).
        next_node: 2,
        persist: crate::persist::Store::new(),
        #[cfg(feature = "dev")]
        hot: crate::hot::Registry::new(),
    }) };
}

#[inline]
pub(crate) fn with_rt<R>(f: impl FnOnce(&mut Rt) -> R) -> R {
    RT.with(|rt| f(&mut rt.borrow_mut()))
}

impl Rt {
    pub fn own(&mut self, item: Owned) {
        if let Some(s) = self.scopes.get_mut(self.owner) {
            s.items.push(item);
        }
    }

    pub fn surface(&self) -> u16 {
        self.scopes.get(self.owner).map_or(0, |s| s.surface)
    }

    /// Frame writer of the surface that owns the current scope.
    pub fn frame(&mut self) -> &mut Frame {
        let i = self.surface() as usize;
        self.frames[i].as_mut().expect("surface frame")
    }

    pub fn new_scope(&mut self, surface: u16) -> Id {
        let parent = self.owner;
        let (id, _) = self.scopes.insert(ScopeSlot { parent, surface, items: Vec::new() });
        if parent != NONE {
            self.own(Owned::Scope(id));
        }
        id
    }

    pub fn queue_subs(&mut self, sig: Id) {
        let Some(s) = self.sigs.get(sig) else { return };
        for &e in &s.subs {
            if let Some(eff) = self.effs.get_mut(e)
                && !eff.queued
            {
                eff.queued = true;
                self.queue.push(e);
            }
        }
    }

    pub fn unsubscribe(&mut self, eff: Id) {
        let deps = match self.effs.get_mut(eff) {
            Some(e) => std::mem::take(&mut e.deps),
            None => return,
        };
        for d in deps {
            if let Some(s) = self.sigs.get_mut(d) {
                s.subs.retain(|&x| x != eff);
            }
        }
    }

    /// Disposes a scope and everything it owns; node removals are written into its surface frame.
    pub fn dispose_scope(&mut self, id: Id) {
        let Some(scope) = self.scopes.remove(id) else { return };
        if let Some(p) = self.scopes.get_mut(scope.parent) {
            p.items.retain(|&o| o != Owned::Scope(id));
        }
        let surface = scope.surface as usize;
        for item in scope.items.into_iter().rev() {
            match item {
                Owned::Scope(s) => self.dispose_scope(s),
                Owned::Signal(s) => {
                    self.sigs.remove(s);
                }
                Owned::Effect(e) => self.dispose_effect(e),
                Owned::Nodes(base, count) => {
                    #[cfg(feature = "dev")]
                    self.hot.forget(base);
                    if let Some(f) = self.frames.get_mut(surface).and_then(Option::as_mut) {
                        for n in base..base + count {
                            f.remove(n);
                        }
                    }
                }
                Owned::Handler(h) => {
                    self.handlers.remove(h);
                }
                Owned::Parent(p) => {
                    self.parents.remove(p);
                }
                Owned::Region(r) => {
                    self.regions.remove(r);
                }
            }
        }
    }

    pub fn dispose_effect(&mut self, e: Id) {
        self.unsubscribe(e);
        let running = match self.effs.get_mut(e) {
            Some(slot) => {
                slot.alive = false;
                slot.f.is_none()
            }
            None => return,
        };
        // A running effect is freed by `run_effect` once its closure returns.
        if !running {
            self.effs.remove(e);
        }
    }
}

/// Live object counts, for leak tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub signals: usize,
    pub effects: usize,
    pub scopes: usize,
    pub handlers: usize,
    pub regions: usize,
}

pub fn stats() -> Stats {
    with_rt(|rt| Stats {
        signals: rt.sigs.live(),
        effects: rt.effs.live(),
        scopes: rt.scopes.live(),
        handlers: rt.handlers.live(),
        regions: rt.regions.live(),
    })
}
