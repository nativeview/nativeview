//! Opt-out chunked refcounted slab storage for non-flat Rust values (`LocalSignal<T>` and
//! `StoredValue<T>`), plus first-class rehydration (`Rehydrate` and `use_local_from`).
//!
//! Each `Slab<T>` owns `chunks: Vec<Rc<Chunk<T>>>` (`CHUNK = 64` slots per chunk) and one shared
//! `free_list: Rc<RefCell<Vec<u32>>>` referenced weakly (`Weak`) from every `Chunk<T>`:
//! - Growing `chunks` never moves existing `Chunk<T>` allocations (stable slot addresses).
//! - [`ReadGuard<T>`] holds an `Rc<Chunk<T>>`, checks `borrow_count < i32::MAX`, and on `Drop`
//!   checks `borrow_count == 0 && pending_drop.replace(false)` -> `occupied.set(false)` FIRST ->
//!   `assume_init_drop()` -> `Weak::upgrade()` free-list push.
//! - Exclusive `with_mut` uses an internal `WriteBorrowGuard<T>` (`borrow_count = -1`), catching
//!   `dispose_scope` during `with_mut` (`borrow_count != 0` -> `pending_drop = true`) and running
//!   the exact same safe deferred drop on exit or unwind!

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell, UnsafeCell};
use std::mem::MaybeUninit;
use std::ops::Deref;
use std::rc::{Rc, Weak};

use rustc_hash::FxHashMap;

use crate::ids::ReactiveError;
use crate::signal::{LocalSignal, Signal};
use crate::state_slab::FlatState;

/// Fixed number of slots per refcounted chunk.
pub const CHUNK: usize = 64;

/// RAII helper ensuring a vacated slot index is pushed back to `free_list` even if `T::drop` panics.
struct RecycleOnExit<'a> {
    free_list: &'a Weak<RefCell<Vec<u32>>>,
    global_idx: u32,
}

impl Drop for RecycleOnExit<'_> {
    fn drop(&mut self) {
        if let Some(fl) = self.free_list.upgrade() {
            fl.borrow_mut().push(self.global_idx);
        }
    }
}

struct ChunkSlot<T> {
    /// `0` = unborrowed; `> 0` = active shared read borrows (`<= i32::MAX`); `-1` = exclusive write.
    borrow_count: Cell<i32>,
    occupied: Cell<bool>,
    pending_drop: Cell<bool>,
    value: UnsafeCell<MaybeUninit<T>>,
}

impl<T> ChunkSlot<T> {
    const fn empty() -> Self {
        Self {
            borrow_count: Cell::new(0),
            occupied: Cell::new(false),
            pending_drop: Cell::new(false),
            value: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }
}

/// Refcounted fixed-size chunk of `CHUNK` slots with a `Weak` link back to its slab's free-list.
pub(crate) struct Chunk<T> {
    base_index: u32,
    slots: [ChunkSlot<T>; CHUNK],
    free_list: Weak<RefCell<Vec<u32>>>,
}

impl<T> Chunk<T> {
    fn new(base_index: u32, free_list: Weak<RefCell<Vec<u32>>>) -> Self {
        Self {
            base_index,
            slots: [const { ChunkSlot::empty() }; CHUNK],
            free_list,
        }
    }

    /// Finalizes a deferred drop once `borrow_count` reaches `0` and `pending_drop` is set.
    #[inline]
    fn drop_slot_payload(&self, offset: usize) {
        let slot = &self.slots[offset];
        // CRITICAL: clear `occupied` BEFORE `assume_init_drop` so if `T::drop` panics,
        // `Chunk::drop` will NEVER double-drop this slot!
        slot.occupied.set(false);
        let _recycle = RecycleOnExit {
            free_list: &self.free_list,
            global_idx: self.base_index + offset as u32,
        };
        // SAFETY: `occupied` was true, `borrow_count` just hit 0 (zero live references), and
        // `occupied` has already been cleared so this value is dropped at most once.
        unsafe { (*slot.value.get()).assume_init_drop() };
    }

    /// Attempts to acquire a shared [`ReadGuard<T>`] for `offset`.
    pub(crate) fn try_read(self: &Rc<Self>, offset: usize) -> Result<ReadGuard<T>, ReactiveError> {
        let slot = &self.slots[offset];
        if !slot.occupied.get() || slot.pending_drop.get() {
            return Err(ReactiveError::Disposed);
        }
        let count = slot.borrow_count.get();
        if count < 0 || count == i32::MAX {
            return Err(ReactiveError::BorrowConflict);
        }
        slot.borrow_count.set(count + 1);
        Ok(ReadGuard {
            chunk: Rc::clone(self),
            offset,
        })
    }

    /// Attempts to acquire an exclusive [`WriteBorrowGuard<T>`] for `offset`.
    pub(crate) fn try_write(
        self: &Rc<Self>,
        offset: usize,
    ) -> Result<WriteBorrowGuard<T>, ReactiveError> {
        let slot = &self.slots[offset];
        if !slot.occupied.get() || slot.pending_drop.get() {
            return Err(ReactiveError::Disposed);
        }
        if slot.borrow_count.get() != 0 {
            return Err(ReactiveError::BorrowConflict);
        }
        slot.borrow_count.set(-1);
        Ok(WriteBorrowGuard {
            chunk: Rc::clone(self),
            offset,
        })
    }
}

impl<T> Drop for Chunk<T> {
    fn drop(&mut self) {
        for slot in &mut self.slots {
            if slot.occupied.replace(false) {
                // SAFETY: `Chunk` is being dropped with unique ownership and `occupied` was true.
                unsafe { slot.value.get_mut().assume_init_drop() };
            }
        }
    }
}

/// Sound shared borrow guard into a chunked [`LocalSignal<T>`] / [`crate::StoredValue<T>`] slot.
///
/// Holds an `Rc<Chunk<T>>` so it remains 100% sound even if the owning scope is disposed or the
/// entire [`crate::ReactiveRuntime`] is dropped while this guard is still alive.
pub struct ReadGuard<T> {
    chunk: Rc<Chunk<T>>,
    offset: usize,
}

impl<T> Deref for ReadGuard<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &Self::Target {
        let slot = &self.chunk.slots[self.offset];
        // SAFETY: `ReadGuard` holds `borrow_count > 0` on an occupied slot, preventing mutation
        // or premature drop until `self` is dropped.
        unsafe { (*slot.value.get()).assume_init_ref() }
    }
}

impl<T> Drop for ReadGuard<T> {
    fn drop(&mut self) {
        let slot = &self.chunk.slots[self.offset];
        let next = slot.borrow_count.get() - 1;
        slot.borrow_count.set(next);
        if next == 0 && slot.pending_drop.replace(false) {
            self.chunk.drop_slot_payload(self.offset);
        }
    }
}

/// RAII exclusive borrow guard (`borrow_count == -1`) used internally by `with_mut` and `set`.
pub(crate) struct WriteBorrowGuard<T> {
    chunk: Rc<Chunk<T>>,
    offset: usize,
}

impl<T> WriteBorrowGuard<T> {
    #[inline]
    pub(crate) fn get_mut(&mut self) -> &mut T {
        let slot = &self.chunk.slots[self.offset];
        // SAFETY: `WriteBorrowGuard` exclusively owns `borrow_count == -1` on an occupied slot.
        unsafe { (*slot.value.get()).assume_init_mut() }
    }
}

impl<T> Drop for WriteBorrowGuard<T> {
    fn drop(&mut self) {
        let slot = &self.chunk.slots[self.offset];
        slot.borrow_count.set(0);
        if slot.pending_drop.replace(false) {
            self.chunk.drop_slot_payload(self.offset);
        }
    }
}

/// Type-erased chunk handle coercing an already-allocated `Rc<Chunk<T>>` with **0 heap
/// allocations**, allowing `dispose_scope` Phase 3 to drop `T` strictly outside all runtime
/// borrows and enabling non-generic erased reads across `LocalSignal`/`StoredValue`/`ReadSignal`/
/// `CopyProp`.
pub(crate) trait ErasedChunk {
    fn finish_drop(&self, offset: usize);
    fn try_with_erased(
        &self,
        offset: usize,
        f: &mut dyn FnMut(*const ()),
    ) -> Result<(), ReactiveError>;
}

/// Stack-local shared borrow guard for [`ErasedChunk::try_with_erased`]; the caller owns an
/// `Rc<dyn ErasedChunk>` on the stack for the duration of the call, guaranteeing chunk liveness
/// even across re-entrant scope disposal or runtime drop with 0 extra refcount ops.
struct StackReadGuard<'a, T> {
    chunk: &'a Chunk<T>,
    offset: usize,
}

impl<T> Drop for StackReadGuard<'_, T> {
    fn drop(&mut self) {
        let slot = &self.chunk.slots[self.offset];
        let next = slot.borrow_count.get() - 1;
        slot.borrow_count.set(next);
        if next == 0 && slot.pending_drop.replace(false) {
            self.chunk.drop_slot_payload(self.offset);
        }
    }
}

impl<T: 'static> ErasedChunk for Chunk<T> {
    fn finish_drop(&self, offset: usize) {
        let slot = &self.slots[offset];
        let next = slot.borrow_count.get() - 1;
        slot.borrow_count.set(next);
        if next == 0 && slot.pending_drop.replace(false) {
            self.drop_slot_payload(offset);
        }
    }

    fn try_with_erased(
        &self,
        offset: usize,
        f: &mut dyn FnMut(*const ()),
    ) -> Result<(), ReactiveError> {
        let slot = &self.slots[offset];
        if !slot.occupied.get() || slot.pending_drop.get() {
            return Err(ReactiveError::Disposed);
        }
        let count = slot.borrow_count.get();
        if count < 0 || count == i32::MAX {
            return Err(ReactiveError::BorrowConflict);
        }
        slot.borrow_count.set(count + 1);
        let _guard = StackReadGuard {
            chunk: self,
            offset,
        };
        // SAFETY: `StackReadGuard` holds `borrow_count > 0` on an occupied slot until exit.
        let val_ref = unsafe { (*slot.value.get()).assume_init_ref() };
        f(core::ptr::from_ref(val_ref).cast::<()>());
        Ok(())
    }
}

/// Handle representing a slot payload whose `Drop` must execute outside all runtime borrows.
pub(crate) struct DeferredSlotDrop {
    chunk: Rc<dyn ErasedChunk>,
    offset: usize,
}

impl DeferredSlotDrop {
    #[inline]
    pub(crate) fn run(self) {
        self.chunk.finish_drop(self.offset);
    }
}

/// Typed chunked slab owning `Vec<Rc<Chunk<T>>>` and one `Rc<RefCell<Vec<u32>>>` free-list.
pub(crate) struct Slab<T: 'static> {
    chunks: Vec<Rc<Chunk<T>>>,
    free_list: Rc<RefCell<Vec<u32>>>,
    next_slot: u32,
}

impl<T: 'static> Slab<T> {
    fn new() -> Self {
        Self {
            chunks: Vec::new(),
            free_list: Rc::new(RefCell::new(Vec::new())),
            next_slot: 0,
        }
    }

    pub(crate) fn insert(&mut self, value: T) -> u32 {
        let global_idx = if let Some(recycled) = self.free_list.borrow_mut().pop() {
            recycled
        } else {
            let idx = self.next_slot;
            self.next_slot = idx.checked_add(1).expect("LocalSlab slot limit exceeded");
            let chunk_idx = (idx as usize) / CHUNK;
            if chunk_idx >= self.chunks.len() {
                let base = u32::try_from(chunk_idx * CHUNK).expect("LocalSlab base overflow");
                let weak_fl = Rc::downgrade(&self.free_list);
                self.chunks.push(Rc::new(Chunk::new(base, weak_fl)));
            }
            idx
        };

        let chunk_idx = (global_idx as usize) / CHUNK;
        let offset = (global_idx as usize) % CHUNK;
        let slot = &self.chunks[chunk_idx].slots[offset];
        debug_assert!(!slot.occupied.get());
        debug_assert_eq!(slot.borrow_count.get(), 0);
        // SAFETY: Slot is freshly allocated or recycled and unoccupied with zero borrows.
        unsafe { (*slot.value.get()).write(value) };
        slot.pending_drop.set(false);
        slot.occupied.set(true);
        global_idx
    }

    #[inline]
    pub(crate) fn get_chunk(&self, global_idx: u32) -> Option<(Rc<Chunk<T>>, usize)> {
        let chunk_idx = (global_idx as usize) / CHUNK;
        let offset = (global_idx as usize) % CHUNK;
        let chunk = self.chunks.get(chunk_idx)?;
        Some((Rc::clone(chunk), offset))
    }

    /// Marks `global_idx` for disposal:
    /// - If actively borrowed (`borrow_count != 0`, catching both `> 0` and `-1`), sets
    ///   `pending_drop = true` and returns `None` so the active guard drops it on exit.
    /// - If unborrowed (`borrow_count == 0`), pins `borrow_count = 1`, sets `pending_drop = true`,
    ///   and returns `Some(DeferredSlotDrop)` so caller runs `T::drop` strictly outside all
    ///   runtime borrows with **0 extra heap allocations**.
    pub(crate) fn mark_remove(&mut self, global_idx: u32) -> Option<DeferredSlotDrop> {
        let chunk_idx = (global_idx as usize) / CHUNK;
        let offset = (global_idx as usize) % CHUNK;
        let chunk = self.chunks.get(chunk_idx)?;
        let slot = &chunk.slots[offset];
        if !slot.occupied.get() {
            return None;
        }
        slot.pending_drop.set(true);
        if slot.borrow_count.get() != 0 {
            return None;
        }
        slot.borrow_count.set(1);
        let cloned: Rc<Chunk<T>> = Rc::clone(chunk);
        let erased: Rc<dyn ErasedChunk> = cloned;
        Some(DeferredSlotDrop {
            chunk: erased,
            offset,
        })
    }
}

trait AnySlab {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn get_erased_chunk(&self, global_idx: u32) -> Option<(Rc<dyn ErasedChunk>, usize)>;
    fn mark_remove_erased(&mut self, global_idx: u32) -> Option<DeferredSlotDrop>;
}

impl<T: 'static> AnySlab for Slab<T> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn get_erased_chunk(&self, global_idx: u32) -> Option<(Rc<dyn ErasedChunk>, usize)> {
        let (chunk, off) = self.get_chunk(global_idx)?;
        Some((chunk as Rc<dyn ErasedChunk>, off))
    }

    fn mark_remove_erased(&mut self, global_idx: u32) -> Option<DeferredSlotDrop> {
        self.mark_remove(global_idx)
    }
}

/// Collection of per-type chunked [`Slab<T>`]s owned by [`crate::ReactiveRuntime`].
#[derive(Default)]
pub(crate) struct LocalArenas {
    slabs: FxHashMap<TypeId, Box<dyn AnySlab>>,
}

impl LocalArenas {
    pub(crate) fn new() -> Self {
        Self {
            slabs: FxHashMap::default(),
        }
    }

    pub(crate) fn insert<T: 'static>(&mut self, value: T) -> u32 {
        let tid = TypeId::of::<T>();
        let slab = self
            .slabs
            .entry(tid)
            .or_insert_with(|| Box::new(Slab::<T>::new()));
        let typed = slab
            .as_any_mut()
            .downcast_mut::<Slab<T>>()
            .expect("LocalArenas TypeId mismatch");
        typed.insert(value)
    }

    #[inline]
    pub(crate) fn get_any(&self, tid: TypeId) -> Option<&dyn Any> {
        self.slabs.get(&tid).map(|slab| slab.as_any())
    }

    #[inline]
    pub(crate) fn get_erased_chunk(
        &self,
        tid: TypeId,
        global_idx: u32,
    ) -> Option<(Rc<dyn ErasedChunk>, usize)> {
        self.slabs.get(&tid)?.get_erased_chunk(global_idx)
    }

    #[inline]
    pub(crate) fn mark_remove(&mut self, tid: TypeId, global_idx: u32) -> Option<DeferredSlotDrop> {
        let slab = self.slabs.get_mut(&tid)?;
        slab.mark_remove_erased(global_idx)
    }
}

/// Trait for non-flat ephemeral runtime objects (e.g. Fenwick trees, controllers, drivers)
/// reconstructed deterministically from a flat [`FlatState`] source stored in [`crate::StateSlab`].
pub trait Rehydrate: Sized + 'static {
    /// Canonical flat state representation persisted in [`crate::StateSlab`].
    type Source: FlatState;

    /// Reconstructs `Self` from a zero-copy view of its canonical flat state.
    fn rehydrate(view: <Self::Source as FlatState>::View<'_>) -> Self;
}

/// Constructs a scope-owned [`LocalSignal<T>`] by reading `flat_sig`'s zero-copy view untracked
/// and invoking `init` — enabling zero-codec rehydration after cold restore or Tier-2 hot-reload.
pub fn use_local_from<S: FlatState, T: 'static>(
    flat_sig: Signal<S>,
    init: impl FnOnce(S::View<'_>) -> T,
) -> LocalSignal<T> {
    let val = flat_sig.peek_view(init);
    LocalSignal::new(val)
}

/// Constructs a scope-owned [`LocalSignal<T>`] using [`Rehydrate::rehydrate`] on `flat_sig`.
pub fn use_rehydrated<T: Rehydrate>(flat_sig: Signal<T::Source>) -> LocalSignal<T> {
    use_local_from(flat_sig, T::rehydrate)
}
