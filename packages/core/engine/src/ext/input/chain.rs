//! [`InputChain`]: the ordered, kind-masked hook registry behind every input extension point.

use std::cell::RefCell;

use nativeview_abi::ValidatedEvent;

use super::{Disposition, InputKinds};

/// Handle of a registered hook (for [`InputChain::remove`]); ids grow with registration order.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InputHookId(u64);

struct Slot<T: ?Sized> {
    id: InputHookId,
    kinds: InputKinds,
    /// `None` while the hook runs through [`InputChain::run_shared`].
    hook: Option<Box<T>>,
}

/// Hooks in registration order (ascending [`InputHookId`]). Steady-state dispatch never
/// allocates; an empty chain is one branch, a non-matching entry one AND.
pub struct InputChain<T: ?Sized> {
    /// The id the next [`InputChain::push`] hands out.
    next_id: InputHookId,
    slots: Vec<Slot<T>>,
}

impl<T: ?Sized> Default for InputChain<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: ?Sized> InputChain<T> {
    pub const fn new() -> Self {
        Self { next_id: InputHookId(0), slots: Vec::new() }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` when any registered slot satisfies `pred` (a hook currently executing
    /// through [`Self::run_shared`] counts as active).
    #[inline]
    pub fn any_hook(&self, mut pred: impl FnMut(&T) -> bool) -> bool {
        self.slots
            .iter()
            .any(|s| s.hook.as_deref().is_none_or(&mut pred))
    }

    /// Registers `hook` for the event kinds in `kinds`, after every hook already registered.
    pub fn push(&mut self, kinds: InputKinds, hook: Box<T>) -> InputHookId {
        let id = self.next_id;
        self.next_id = InputHookId(id.0 + 1);
        self.slots.push(Slot { id, kinds, hook: Some(hook) });
        id
    }

    /// Unregisters `id`. `None` when unknown; `Some(None)` while it runs through
    /// [`Self::run_shared`] (it drops once it returns). Callers holding a `RefCell` borrow drop
    /// the returned hook after releasing it.
    pub fn remove(&mut self, id: InputHookId) -> Option<Option<Box<T>>> {
        let pos = self.slots.binary_search_by_key(&id, |s| s.id).ok()?;
        Some(self.slots.remove(pos).hook)
    }

    /// Runs `call` on each hook whose kinds contain `ev`'s interaction kind, in order, until one
    /// consumes it; returns that disposition (or [`Disposition::PassThrough`]).
    #[inline]
    pub fn run(
        &mut self,
        ev: &ValidatedEvent<'_>,
        mut call: impl FnMut(&mut T) -> Disposition,
    ) -> Disposition {
        if self.slots.is_empty() {
            return Disposition::PassThrough;
        }
        let Some(kind) = ev.interaction() else {
            return Disposition::PassThrough;
        };
        for slot in &mut self.slots {
            if let Some(hook) = slot.hook.as_mut().filter(|_| slot.kinds.contains(kind)) {
                let disposition = call(hook);
                if disposition.is_consumed() {
                    return disposition;
                }
            }
        }
        Disposition::PassThrough
    }

    /// [`Self::run`] without holding a borrow of `cell` while a hook runs, so hooks may register
    /// or remove hooks or dispatch again: a nested dispatch skips the hooks already running,
    /// hooks added meanwhile run after the current one, and a hook removed while it runs drops
    /// once it returns (outside any borrow).
    pub fn run_shared(
        cell: &RefCell<Self>,
        ev: &ValidatedEvent<'_>,
        mut call: impl FnMut(&mut T) -> Disposition,
    ) -> Disposition {
        if cell.try_borrow().is_ok_and(|chain| chain.slots.is_empty()) {
            return Disposition::PassThrough;
        }
        let Some(kind) = ev.interaction() else {
            return Disposition::PassThrough;
        };
        let mut after = None;
        loop {
            let next = cell
                .try_borrow_mut()
                .ok()
                .and_then(|mut chain| chain.take_next(after, kind));
            let Some((id, mut hook)) = next else {
                return Disposition::PassThrough;
            };
            let disposition = call(&mut hook);
            let removed = match cell.try_borrow_mut() {
                Ok(mut chain) => chain.restore(id, hook),
                Err(_) => Some(hook),
            };
            drop(removed);
            if disposition.is_consumed() {
                return disposition;
            }
            after = Some(id);
        }
    }

    fn take_next(
        &mut self,
        after: Option<InputHookId>,
        kind: nativeview_abi::InteractionEvent,
    ) -> Option<(InputHookId, Box<T>)> {
        let start = after.map_or(0, |a| self.slots.partition_point(|s| s.id <= a));
        self.slots[start..].iter_mut().find_map(|s| {
            if !s.kinds.contains(kind) {
                return None;
            }
            Some((s.id, s.hook.take()?))
        })
    }

    /// Puts a ran hook back; hands it back when it was removed meanwhile.
    fn restore(&mut self, id: InputHookId, hook: Box<T>) -> Option<Box<T>> {
        match self.slots.binary_search_by_key(&id, |s| s.id) {
            Ok(pos) if self.slots[pos].hook.is_none() => {
                self.slots[pos].hook = Some(hook);
                None
            }
            _ => Some(hook),
        }
    }
}
