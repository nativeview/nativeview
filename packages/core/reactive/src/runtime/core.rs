//! Internal slot tables and dependency-graph push/pull helpers owned by `ReactiveRuntime`.

use std::any::{Any, TypeId};
use std::collections::VecDeque;
use std::rc::Rc;

use crate::boundary::CapturedError;
use crate::effect::{EffectSlot, WaveKey};
use crate::executor::TaskExecutor;
use crate::ids::{
    next_gen, CallbackId, DepId, DerivedPropId, EffectSlotId, FieldId, InlineSubSet, InlineVec,
    LocalId, MemoId, ObserverId, ReactiveError, RuntimeId, ScopeId, SlotId, StoredId, TriggerId,
};
use crate::local_slab::{DeferredSlotDrop, ErasedChunk, LocalArenas};
use crate::memo::{MemoSlot, MemoState};
use crate::scope::ScopeTree;
use crate::store::FieldEntry;
use crate::wave_queue::WaveQueue;

pub(crate) struct FlatDepSlot {
    pub(crate) generation: u32,
    pub(crate) live: bool,
    pub(crate) version: u64,
    pub(crate) subs: InlineSubSet,
}

pub(crate) struct LocalEntry {
    pub(crate) generation: u32,
    pub(crate) live: bool,
    pub(crate) version: u64,
    pub(crate) subs: InlineSubSet,
    pub(crate) owner_scope: ScopeId,
    pub(crate) type_id: TypeId,
    pub(crate) slab_slot: u32,
}

pub(crate) struct StoredEntry {
    pub(crate) generation: u32,
    pub(crate) live: bool,
    pub(crate) owner_scope: ScopeId,
    pub(crate) type_id: TypeId,
    pub(crate) slab_slot: u32,
}

pub(crate) struct TriggerSlot {
    pub(crate) generation: u32,
    pub(crate) live: bool,
    pub(crate) version: u64,
    pub(crate) subs: InlineSubSet,
    pub(crate) owner_scope: ScopeId,
}

trait DepSlot {
    fn is_live_gen(&self, generation: u32) -> bool;
    fn version(&self) -> u64;
    fn subs(&self) -> &InlineSubSet;
    fn subs_mut(&mut self) -> &mut InlineSubSet;
}

macro_rules! impl_dep_slot {
    ($ty:ty) => {
        impl DepSlot for $ty {
            #[inline(always)]
            fn is_live_gen(&self, generation: u32) -> bool {
                self.live && self.generation == generation
            }
            #[inline(always)]
            fn version(&self) -> u64 {
                self.version
            }
            #[inline(always)]
            fn subs(&self) -> &InlineSubSet {
                &self.subs
            }
            #[inline(always)]
            fn subs_mut(&mut self) -> &mut InlineSubSet {
                &mut self.subs
            }
        }
    };
}

impl_dep_slot!(FlatDepSlot);
impl_dep_slot!(LocalEntry);
impl_dep_slot!(TriggerSlot);
impl_dep_slot!(MemoSlot);

#[inline(always)]
fn live_dep<S: DepSlot>(slots: &[S], index: u32, generation: u32) -> Option<&S> {
    slots
        .get(index as usize)
        .filter(|s| s.is_live_gen(generation))
}

#[inline(always)]
fn live_dep_mut<S: DepSlot>(slots: &mut [S], index: u32, generation: u32) -> Option<&mut S> {
    slots
        .get_mut(index as usize)
        .filter(|s| s.is_live_gen(generation))
}

pub(crate) struct CallbackSlot {
    pub(crate) generation: u32,
    pub(crate) live: bool,
    pub(crate) owner_scope: ScopeId,
    pub(crate) func: Option<Rc<dyn Any>>,
}

pub(crate) trait ErasedDerivedProp: Any {
    fn value_type_id(&self) -> TypeId;
    fn eval_erased(&self, f: &mut dyn FnMut(*const ()));
}

pub(crate) struct DerivedPropSlot {
    pub(crate) generation: u32,
    pub(crate) live: bool,
    pub(crate) owner_scope: ScopeId,
    pub(crate) func: Option<Rc<dyn ErasedDerivedProp>>,
}

pub(crate) struct ObserverFrame {
    pub(crate) deps: Vec<(DepId, u64)>,
}

pub(crate) struct RuntimeCore {
    pub(crate) scopes: ScopeTree,
    pub(crate) flat_deps: Vec<FlatDepSlot>,
    pub(crate) pending_free_flat: Vec<SlotId>,
    pub(crate) local_arenas: LocalArenas,
    pub(crate) local_entries: Vec<LocalEntry>,
    pub(crate) free_local: VecDeque<u32>,
    pub(crate) stored_entries: Vec<StoredEntry>,
    pub(crate) free_stored: VecDeque<u32>,
    pub(crate) triggers: Vec<TriggerSlot>,
    pub(crate) free_triggers: VecDeque<u32>,
    pub(crate) memos: Vec<MemoSlot>,
    pub(crate) free_memos: VecDeque<u32>,
    pub(crate) effects: Vec<EffectSlot>,
    pub(crate) free_effects: VecDeque<u32>,
    pub(crate) callbacks: Vec<CallbackSlot>,
    pub(crate) free_callbacks: VecDeque<u32>,
    pub(crate) derived_props: Vec<DerivedPropSlot>,
    pub(crate) free_derived_props: VecDeque<u32>,
    pub(crate) fields: Vec<FieldEntry>,
    pub(crate) free_fields: VecDeque<u32>,
    pub(crate) observer_stack: Vec<ObserverFrame>,
    pub(crate) dep_scratch_pool: Vec<Vec<(DepId, u64)>>,
    pub(crate) current_wave: WaveQueue,
    pub(crate) next_wave: Vec<WaveKey>,
    pub(crate) is_flushing: bool,
    /// Counts the flushes.
    pub(crate) flush: u32,
    pub(crate) next_creation_order: u64,
    pub(crate) push_epoch: u64,
    pub(crate) propagate_stack: Vec<MemoId>,
    pub(crate) notify_obs_scratch: Vec<ObserverId>,
    pub(crate) external_dirty: bool,
    pub(crate) post_mount_hooks: Vec<(ScopeId, Box<dyn FnOnce()>)>,
    pub(crate) end_of_wave_hook: Option<Rc<std::cell::RefCell<dyn FnMut()>>>,
    pub(crate) executor: TaskExecutor,
    pub(crate) unhandled_error: Option<CapturedError>,
    #[cfg(feature = "devtools")]
    pub(crate) devtools: crate::devtools::ReactiveDevToolsState,
}

impl RuntimeCore {
    pub(crate) fn new(runtime_id: RuntimeId) -> Self {
        let mut dep_scratch_pool = Vec::with_capacity(8);
        for _ in 0..4 {
            dep_scratch_pool.push(Vec::with_capacity(8));
        }
        Self {
            scopes: ScopeTree::new(runtime_id),
            flat_deps: Vec::new(),
            pending_free_flat: Vec::new(),
            local_arenas: LocalArenas::new(),
            local_entries: Vec::new(),
            free_local: VecDeque::new(),
            stored_entries: Vec::new(),
            free_stored: VecDeque::new(),
            triggers: Vec::new(),
            free_triggers: VecDeque::new(),
            memos: Vec::new(),
            free_memos: VecDeque::new(),
            effects: Vec::new(),
            free_effects: VecDeque::new(),
            callbacks: Vec::new(),
            free_callbacks: VecDeque::new(),
            derived_props: Vec::new(),
            free_derived_props: VecDeque::new(),
            fields: Vec::new(),
            free_fields: VecDeque::new(),
            observer_stack: Vec::with_capacity(8),
            dep_scratch_pool,
            current_wave: WaveQueue::with_capacity(32),
            next_wave: Vec::with_capacity(32),
            is_flushing: false,
            flush: 0,
            next_creation_order: 1,
            push_epoch: 0,
            propagate_stack: Vec::with_capacity(16),
            notify_obs_scratch: Vec::with_capacity(16),
            external_dirty: false,
            post_mount_hooks: Vec::new(),
            end_of_wave_hook: None,
            executor: TaskExecutor::new(),
            unhandled_error: None,
            #[cfg(feature = "devtools")]
            devtools: crate::devtools::ReactiveDevToolsState::default(),
        }
    }

    #[inline]
    pub(crate) fn register_flat_dep(&mut self, id: SlotId) {
        let idx = id.index as usize;
        if idx >= self.flat_deps.len() {
            self.flat_deps.resize_with(idx + 1, || FlatDepSlot {
                generation: 0,
                live: false,
                version: 0,
                subs: InlineSubSet::new(),
            });
        }
        let slot = &mut self.flat_deps[idx];
        slot.generation = id.generation;
        slot.live = true;
        slot.version = slot.version.wrapping_add(1).max(1);
        slot.subs.clear();
    }

    #[inline]
    pub(crate) fn bump_flat_dep_and_push(&mut self, id: SlotId) {
        if let Some(slot) = self.flat_deps.get_mut(id.index as usize)
            && slot.live
            && slot.generation == id.generation
        {
            slot.version = slot.version.wrapping_add(1);
            self.push_dirty_from_dep(DepId::Flat(id));
        }
    }

    #[inline]
    pub(crate) fn dispose_flat_dep(&mut self, id: SlotId) {
        if let Some(slot) = self.flat_deps.get_mut(id.index as usize)
            && slot.live
            && slot.generation == id.generation
        {
            slot.live = false;
            slot.generation = next_gen(slot.generation);
            slot.subs.clear();
        }
    }

    #[inline]
    pub(crate) fn take_dep_scratch(&mut self) -> Vec<(DepId, u64)> {
        if let Some(mut v) = self.dep_scratch_pool.pop() {
            v.clear();
            v
        } else {
            Vec::with_capacity(8)
        }
    }

    #[inline]
    pub(crate) fn return_dep_scratch(&mut self, mut v: Vec<(DepId, u64)>) {
        v.clear();
        if self.dep_scratch_pool.len() < 16 {
            self.dep_scratch_pool.push(v);
        }
    }

    #[inline]
    pub(crate) fn dep_version(&self, dep: DepId) -> u64 {
        match dep {
            DepId::Flat(id) => live_dep(&self.flat_deps, id.index, id.generation).map_or(0, DepSlot::version),
            DepId::Local(id) => live_dep(&self.local_entries, id.index, id.generation).map_or(0, DepSlot::version),
            DepId::Trigger(id) => live_dep(&self.triggers, id.index, id.generation).map_or(0, DepSlot::version),
            DepId::Memo(id) => live_dep(&self.memos, id.index, id.generation).map_or(0, DepSlot::version),
        }
    }

    #[inline]
    fn dep_subs_mut(&mut self, dep: DepId) -> Option<&mut InlineSubSet> {
        match dep {
            DepId::Flat(id) => live_dep_mut(&mut self.flat_deps, id.index, id.generation).map(DepSlot::subs_mut),
            DepId::Local(id) => live_dep_mut(&mut self.local_entries, id.index, id.generation).map(DepSlot::subs_mut),
            DepId::Trigger(id) => live_dep_mut(&mut self.triggers, id.index, id.generation).map(DepSlot::subs_mut),
            DepId::Memo(id) => live_dep_mut(&mut self.memos, id.index, id.generation).map(DepSlot::subs_mut),
        }
    }

    #[inline]
    pub(crate) fn subscribe_dep(&mut self, dep: DepId, obs: ObserverId) {
        if let Some(subs) = self.dep_subs_mut(dep) {
            subs.insert(obs);
        }
    }

    #[inline]
    pub(crate) fn unsubscribe_dep(&mut self, dep: DepId, obs: ObserverId) {
        if let Some(subs) = self.dep_subs_mut(dep) {
            subs.remove(obs);
        }
    }

    /// Resolves a live `LocalSignal` (`stored == false`) or `StoredValue` (`stored == true`)
    /// slot to its backing `(ErasedChunk, offset)` after verifying generation and `TypeId`.
    #[inline]
    pub(crate) fn arena_chunk_for(
        &self,
        index: u32,
        generation: u32,
        expected_type: TypeId,
        stored: bool,
    ) -> Result<(Rc<ErasedChunk>, usize), ReactiveError> {
        let (type_id, slab_slot) = if stored {
            let e = self
                .stored_entries
                .get(index as usize)
                .filter(|e| e.live && e.generation == generation)
                .ok_or(ReactiveError::Disposed)?;
            (e.type_id, e.slab_slot)
        } else {
            let e = self
                .local_entries
                .get(index as usize)
                .filter(|e| e.live && e.generation == generation)
                .ok_or(ReactiveError::Disposed)?;
            (e.type_id, e.slab_slot)
        };
        if type_id != expected_type {
            return Err(ReactiveError::TypeMismatch);
        }
        self.local_arenas
            .get_chunk(slab_slot)
            .ok_or(ReactiveError::Disposed)
    }

    #[inline]
    pub(crate) fn record_read(&mut self, dep: DepId) {
        if let Some(frame) = self.observer_stack.last_mut()
            && !frame.deps.iter().any(|(d, _)| *d == dep)
        {
            let ver = self.dep_version(dep);
            if let Some(frame) = self.observer_stack.last_mut() {
                frame.deps.push((dep, ver));
            }
        }
    }

    /// Push phase (0 heap allocs in steady state): marks direct subscriber `Memo`s `Dirty`,
    /// transitive `Memo`s `Check` (upgrading `Clean -> Check` without downgrading `Dirty`),
    /// visits every reachable `Memo` once per push via `visit_epoch`, and re-queues reachable
    /// `Effect`s even when intermediate memos were already `Check`/`Dirty`.
    pub(crate) fn push_dirty_from_dep(&mut self, dep: DepId) {
        #[cfg(feature = "devtools")]
        self.devtools.record_cause(dep);
        self.notify_obs_scratch.clear();
        let subs = match dep {
            DepId::Flat(id) => live_dep(&self.flat_deps, id.index, id.generation).map(DepSlot::subs),
            DepId::Local(id) => live_dep(&self.local_entries, id.index, id.generation).map(DepSlot::subs),
            DepId::Trigger(id) => live_dep(&self.triggers, id.index, id.generation).map(DepSlot::subs),
            DepId::Memo(id) => live_dep(&self.memos, id.index, id.generation).map(DepSlot::subs),
        };
        if let Some(subs) = subs {
            subs.copy_into(&mut self.notify_obs_scratch);
        }

        self.push_epoch = self.push_epoch.wrapping_add(1);
        if self.push_epoch == 0 {
            self.push_epoch = 1;
            for m in &mut self.memos {
                m.visit_epoch = 0;
            }
        }
        let epoch = self.push_epoch;

        self.propagate_stack.clear();
        let direct_len = self.notify_obs_scratch.len();
        for i in 0..direct_len {
            let obs = self.notify_obs_scratch[i];
            match obs {
                ObserverId::Effect(eid) => self.mark_effect_dirty(eid, false),
                ObserverId::Memo(mid) => {
                    if let Some(m) = self.memos.get_mut(mid.index as usize)
                        && m.live
                        && m.generation == mid.generation
                        && m.state != MemoState::Evaluating
                    {
                        m.state = MemoState::Dirty;
                        if m.visit_epoch != epoch {
                            m.visit_epoch = epoch;
                            if !m.subs.is_empty() {
                                self.propagate_stack.push(mid);
                            }
                        }
                    }
                }
            }
        }

        while let Some(mid) = self.propagate_stack.pop() {
            self.notify_obs_scratch.clear();
            if let Some(m) = self.memos.get(mid.index as usize)
                && m.live
                && m.generation == mid.generation
            {
                m.subs.copy_into(&mut self.notify_obs_scratch);
            }
            let sub_len = self.notify_obs_scratch.len();
            for i in 0..sub_len {
                let obs = self.notify_obs_scratch[i];
                match obs {
                    ObserverId::Effect(eid) => self.mark_effect_dirty(eid, false),
                    ObserverId::Memo(child_mid) => {
                        if let Some(cm) = self.memos.get_mut(child_mid.index as usize)
                            && cm.live
                            && cm.generation == child_mid.generation
                            && cm.state != MemoState::Evaluating
                        {
                            if cm.state == MemoState::Clean {
                                cm.state = MemoState::Check;
                            }
                            if cm.visit_epoch != epoch {
                                cm.visit_epoch = epoch;
                                if !cm.subs.is_empty() {
                                    self.propagate_stack.push(child_mid);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[inline]
    pub(crate) fn mark_effect_dirty(&mut self, eid: EffectSlotId, is_newly_created: bool) {
        let Some(slot) = self.effects.get_mut(eid.index as usize) else {
            return;
        };
        if !slot.live || slot.generation != eid.generation {
            return;
        }
        slot.dirty = true;
        slot.dirty_count = slot.dirty_count.wrapping_add(1);
        let owner = slot.owner_scope;
        if !self.scopes.is_active(owner) || self.scopes.is_faulted(owner) {
            return;
        }
        if slot.queued {
            return;
        }
        slot.queued = true;
        let key = WaveKey {
            scope_depth: slot.scope_depth,
            creation_order: slot.creation_order,
            effect_id: eid,
        };
        if self.is_flushing && !is_newly_created {
            self.next_wave.push(key);
        } else {
            self.current_wave.push(key);
        }
    }

    /// Clears `faulted` across `root`'s subtree and re-enqueues any live, active, unfaulted
    /// `dirty && !queued` effects that were dirtied while faulted (matching `activate_scope_inner`).
    pub(crate) fn clear_subtree_faults(&mut self, root: ScopeId) {
        let mut dirty_effects: InlineVec<EffectSlotId, 16> = InlineVec::new();
        self.scopes.clear_subtree_faults(root, &mut dirty_effects);
        let is_flushing = self.is_flushing;
        dirty_effects.drain_fifo(|eid| {
            let Some(slot) = self.effects.get(eid.index as usize) else {
                return;
            };
            if !slot.live
                || slot.generation != eid.generation
                || !slot.dirty
                || slot.queued
                || !self.scopes.is_active(slot.owner_scope)
                || self.scopes.is_faulted(slot.owner_scope)
            {
                return;
            }
            let slot = &mut self.effects[eid.index as usize];
            slot.queued = true;
            let key = WaveKey {
                scope_depth: slot.scope_depth,
                creation_order: slot.creation_order,
                effect_id: eid,
            };
            if is_flushing {
                self.next_wave.push(key);
            } else {
                self.current_wave.push(key);
            }
        });
    }

    /// Reconciles `old_deps` against `new_deps` for `obs`, returning the unused `Vec` to
    /// `dep_scratch_pool` with **0 allocations** in the unchanged-deps steady state.
    pub(crate) fn commit_observer_deps(
        &mut self,
        obs: ObserverId,
        old_deps: &mut Vec<(DepId, u64)>,
        mut new_deps: Vec<(DepId, u64)>,
    ) {
        if old_deps.len() == new_deps.len()
            && old_deps
                .iter()
                .zip(new_deps.iter())
                .all(|((a, _), (b, _))| a == b)
        {
            for (dst, (_, ver)) in old_deps.iter_mut().zip(new_deps.iter()) {
                dst.1 = *ver;
            }
            self.return_dep_scratch(new_deps);
            return;
        }

        for &(old_dep, _) in old_deps.iter() {
            if !new_deps.iter().any(|(d, _)| *d == old_dep) {
                self.unsubscribe_dep(old_dep, obs);
            }
        }
        for &(new_dep, _) in new_deps.iter() {
            if !old_deps.iter().any(|(d, _)| *d == new_dep) {
                self.subscribe_dep(new_dep, obs);
            }
        }
        core::mem::swap(old_deps, &mut new_deps);
        self.return_dep_scratch(new_deps);
    }

    pub(crate) fn dispose_local_entry(&mut self, id: LocalId) -> Option<DeferredSlotDrop> {
        let entry = self.local_entries.get_mut(id.index as usize)?;
        if !entry.live || entry.generation != id.generation {
            return None;
        }
        entry.live = false;
        entry.generation = next_gen(entry.generation);
        entry.subs.clear();
        let slab_slot = entry.slab_slot;
        self.free_local.push_back(id.index);
        self.local_arenas.mark_remove(slab_slot)
    }

    pub(crate) fn dispose_stored_entry(&mut self, id: StoredId) -> Option<DeferredSlotDrop> {
        let entry = self.stored_entries.get_mut(id.index as usize)?;
        if !entry.live || entry.generation != id.generation {
            return None;
        }
        entry.live = false;
        entry.generation = next_gen(entry.generation);
        let slab_slot = entry.slab_slot;
        self.free_stored.push_back(id.index);
        self.local_arenas.mark_remove(slab_slot)
    }

    pub(crate) fn dispose_trigger_slot(&mut self, id: TriggerId) {
        if let Some(slot) = self.triggers.get_mut(id.index as usize)
            && slot.live
            && slot.generation == id.generation
        {
            slot.live = false;
            slot.generation = next_gen(slot.generation);
            slot.subs.clear();
            self.free_triggers.push_back(id.index);
        }
    }

    pub(crate) fn dispose_callback_slot(&mut self, id: CallbackId) -> Option<Rc<dyn Any>> {
        let slot = self.callbacks.get_mut(id.index as usize)?;
        if !slot.live || slot.generation != id.generation {
            return None;
        }
        slot.live = false;
        slot.generation = next_gen(slot.generation);
        self.free_callbacks.push_back(id.index);
        slot.func.take()
    }

    pub(crate) fn dispose_derived_prop(&mut self, id: DerivedPropId) -> Option<Rc<dyn Any>> {
        let slot = self.derived_props.get_mut(id.index as usize)?;
        if !slot.live || slot.generation != id.generation {
            return None;
        }
        slot.live = false;
        slot.generation = next_gen(slot.generation);
        self.free_derived_props.push_back(id.index);
        slot.func.take().map(|rc| rc as Rc<dyn Any>)
    }

    pub(crate) fn dispose_field_entry(&mut self, id: FieldId) -> Option<Rc<dyn Any>> {
        let slot = self.fields.get_mut(id.index as usize)?;
        if !slot.live || slot.generation != id.generation {
            return None;
        }
        slot.live = false;
        slot.generation = next_gen(slot.generation);
        self.free_fields.push_back(id.index);
        slot.reader.take().map(|rc| rc as Rc<dyn Any>)
    }

    #[inline]
    pub(crate) fn has_dirty_work(&self) -> bool {
        !self.current_wave.is_empty()
            || !self.next_wave.is_empty()
            || self.external_dirty
            || !self.post_mount_hooks.is_empty()
    }
}
