//! Unified type-erased chunked refcounted slab storage for non-flat Rust values
//! (`LocalSignal<T>` and `StoredValue<T>`), plus first-class rehydration (`Rehydrate` and
//! `use_local_from`).
//!
//! A single [`LocalArenas`] owns `chunks: Vec<Rc<ErasedChunk>>` (`CHUNK = 64` slots per chunk)
//! and one shared `free_list: Rc<RefCell<Vec<u32>>>` referenced weakly (`Weak`) from every
//! [`ErasedChunk`]:
//! - Values `<= 32` bytes with `align <= 8` (`String`, `Vec`, `Rc`, `Option<String>`, primitives,
//!   handles) are stored inline inside the chunk slot with **0 per-signal heap allocations**;
//!   larger or over-aligned values spill to a single `Box` on creation and incur **0 allocations**
//!   on steady-state reads, writes, and `set()`. The JavaScript backend boxes every value
//!   ([`payload`]).
//! - Growing `chunks` never moves existing `ErasedChunk` allocations (stable slot addresses).
//! - [`ReadGuard<T>`] wraps a non-generic [`ReadGuardRaw`] holding `Rc<ErasedChunk>`, so
//!   `ReadGuard<T>::drop`, `WriteGuardRaw::drop`, and `DeferredSlotDrop::run` are 100%
//!   non-generic (zero per-type slab/chunk monomorphizations or vtables).
//! - Exclusive `with_mut` uses [`WriteGuardRaw`] (`borrow_count = -1`), catching `dispose_scope`
//!   during `with_mut` (`borrow_count != 0` -> `pending_drop = true`) and running deferred drop
//!   on exit or unwind.

use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::ops::Deref;
use std::cell::{Cell, RefCell, UnsafeCell};
use std::rc::{Rc, Weak};

use crate::ids::ReactiveError;
use crate::signal::{LocalSignal, Signal};
use crate::state_slab::FlatState;

mod payload;

use payload::{DropFn, ErasedPayload};

/// Fixed number of slots per refcounted chunk.
pub const CHUNK: usize = 64;

/// Panic-safe type-erased initializer transferring a value `T` into [`LocalArenas::insert_raw`].
///
/// If dropped before being moved into a slot (e.g. scope-alive assertion panic), `Drop` runs the
/// matching inline or boxed destructor without leaking.
pub(crate) struct RawSlotInit {
    payload: ErasedPayload,
    is_boxed: bool,
    drop_fn: Option<DropFn>,
}

impl RawSlotInit {
    #[inline]
    pub(crate) fn new<T: 'static>(value: T) -> Self {
        let (payload, is_boxed, drop_fn) = ErasedPayload::new(value);
        Self { payload, is_boxed, drop_fn }
    }
}

impl Drop for RawSlotInit {
    fn drop(&mut self) {
        if let Some(drop_fn) = self.drop_fn.take() {
            // SAFETY: the value was never moved into a slot, so `payload` still holds it.
            let ptr = unsafe { ErasedPayload::data_ptr(&raw mut self.payload, self.is_boxed) };
            // SAFETY: `ptr` points to the live initialized payload matching `drop_fn`.
            unsafe { drop_fn(ptr) };
        }
    }
}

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

struct ErasedSlot {
    payload: UnsafeCell<ErasedPayload>,
    /// `0` = unborrowed; `> 0` = active shared read borrows (`<= i32::MAX`); `-1` = exclusive write.
    borrow_count: Cell<i32>,
    occupied: Cell<bool>,
    pending_drop: Cell<bool>,
    is_boxed: Cell<bool>,
    drop_fn: Cell<Option<DropFn>>,
}

impl ErasedSlot {
    const fn empty() -> Self {
        Self {
            payload: UnsafeCell::new(ErasedPayload::EMPTY),
            borrow_count: Cell::new(0),
            occupied: Cell::new(false),
            pending_drop: Cell::new(false),
            is_boxed: Cell::new(false),
            drop_fn: Cell::new(None),
        }
    }

    /// The address of the value in this occupied slot.
    #[inline(always)]
    fn data_ptr(&self) -> *mut () {
        // SAFETY: callers only ask for occupied slots, and `insert_raw` set `is_boxed` with the
        // payload.
        unsafe { ErasedPayload::data_ptr(self.payload.get(), self.is_boxed.get()) }
    }
}

/// Non-generic refcounted fixed-size chunk of `CHUNK` type-erased slots.
pub(crate) struct ErasedChunk {
    base_index: u32,
    slots: [ErasedSlot; CHUNK],
    free_list: Weak<RefCell<Vec<u32>>>,
}

impl ErasedChunk {
    fn new(base_index: u32, free_list: Weak<RefCell<Vec<u32>>>) -> Self {
        Self {
            base_index,
            slots: [const { ErasedSlot::empty() }; CHUNK],
            free_list,
        }
    }

    /// Finalizes a deferred drop once `borrow_count` reaches `0` and `pending_drop` is set.
    fn drop_slot_payload(&self, offset: usize) {
        let slot = &self.slots[offset];
        // CRITICAL: clear `occupied` and take `drop_fn` BEFORE invoking `drop_fn` so if `T::drop`
        // panics, `ErasedChunk::drop` will NEVER double-drop this slot!
        slot.occupied.set(false);
        let drop_fn = slot.drop_fn.replace(None);
        let ptr = slot.data_ptr();
        let _recycle = RecycleOnExit {
            free_list: &self.free_list,
            global_idx: self.base_index + offset as u32,
        };
        if let Some(f) = drop_fn {
            // SAFETY: `occupied` was true, `borrow_count` just hit 0 (zero live references), and
            // `occupied`/`drop_fn` have already been cleared so this value is dropped at most once.
            unsafe { f(ptr) };
        }
    }

    /// Attempts to acquire a shared [`ReadGuardRaw`] for `offset`.
    pub(crate) fn try_read(self: &Rc<Self>, offset: usize) -> Result<ReadGuardRaw, ReactiveError> {
        let slot = &self.slots[offset];
        if !slot.occupied.get() || slot.pending_drop.get() {
            return Err(ReactiveError::Disposed);
        }
        let count = slot.borrow_count.get();
        if count < 0 || count == i32::MAX {
            return Err(ReactiveError::BorrowConflict);
        }
        slot.borrow_count.set(count + 1);
        Ok(ReadGuardRaw {
            chunk: Rc::clone(self),
            offset,
        })
    }

    /// Attempts to acquire an exclusive [`WriteGuardRaw`] for `offset`.
    pub(crate) fn try_write(self: &Rc<Self>, offset: usize) -> Result<WriteGuardRaw, ReactiveError> {
        let slot = &self.slots[offset];
        if !slot.occupied.get() || slot.pending_drop.get() {
            return Err(ReactiveError::Disposed);
        }
        if slot.borrow_count.get() != 0 {
            return Err(ReactiveError::BorrowConflict);
        }
        slot.borrow_count.set(-1);
        Ok(WriteGuardRaw {
            chunk: Rc::clone(self),
            offset,
        })
    }
}

impl Drop for ErasedChunk {
    fn drop(&mut self) {
        for slot in &mut self.slots {
            if slot.occupied.replace(false)
                && let Some(f) = slot.drop_fn.replace(None)
            {
                let ptr = slot.data_ptr();
                // SAFETY: `ErasedChunk` is being dropped with unique ownership and `occupied` was true.
                unsafe { f(ptr) };
            }
        }
    }
}

/// Non-generic shared borrow guard into an [`ErasedChunk`] slot (0 heap allocations).
pub(crate) struct ReadGuardRaw {
    chunk: Rc<ErasedChunk>,
    offset: usize,
}

impl ReadGuardRaw {
    #[inline(always)]
    pub(crate) fn data_ptr(&self) -> *const () {
        self.chunk.slots[self.offset].data_ptr().cast_const()
    }
}

impl Drop for ReadGuardRaw {
    fn drop(&mut self) {
        let slot = &self.chunk.slots[self.offset];
        let next = slot.borrow_count.get() - 1;
        slot.borrow_count.set(next);
        if next == 0 && slot.pending_drop.replace(false) {
            self.chunk.drop_slot_payload(self.offset);
        }
    }
}

/// Sound shared borrow guard into a chunked [`LocalSignal<T>`] / [`crate::StoredValue<T>`] slot.
///
/// Holds an `Rc<ErasedChunk>` (via non-generic [`ReadGuardRaw`]) so it remains 100% sound even if
/// the owning scope is disposed or the entire [`crate::ReactiveRuntime`] is dropped while this
/// guard is still alive.
pub struct ReadGuard<T> {
    raw: ReadGuardRaw,
    _marker: PhantomData<*const T>,
}

impl<T> ReadGuard<T> {
    #[inline(always)]
    pub(crate) const fn from_raw(raw: ReadGuardRaw) -> Self {
        Self {
            raw,
            _marker: PhantomData,
        }
    }
}

impl<T> Deref for ReadGuard<T> {
    type Target = T;

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        // SAFETY: Caller verified `TypeId::of::<T>()` before constructing `ReadGuard<T>`, and
        // `ReadGuardRaw` holds `borrow_count > 0` on an occupied slot until dropped.
        unsafe { &*self.raw.data_ptr().cast::<T>() }
    }
}

/// Non-generic RAII exclusive borrow guard (`borrow_count == -1`) used by `with_mut` and `set`.
pub(crate) struct WriteGuardRaw {
    chunk: Rc<ErasedChunk>,
    offset: usize,
}

impl WriteGuardRaw {
    #[inline(always)]
    pub(crate) fn data_ptr_mut(&mut self) -> *mut () {
        self.chunk.slots[self.offset].data_ptr()
    }
}

impl Drop for WriteGuardRaw {
    fn drop(&mut self) {
        let slot = &self.chunk.slots[self.offset];
        slot.borrow_count.set(0);
        if slot.pending_drop.replace(false) {
            self.chunk.drop_slot_payload(self.offset);
        }
    }
}

/// Handle representing a slot payload whose `Drop` must execute outside all runtime borrows.
///
/// Holds a direct `Rc<ErasedChunk>` (zero trait-object vtable, zero heap allocations).
pub(crate) struct DeferredSlotDrop {
    chunk: Rc<ErasedChunk>,
    offset: usize,
}

impl DeferredSlotDrop {
    #[inline]
    pub(crate) fn run(self) {
        let slot = &self.chunk.slots[self.offset];
        let next = slot.borrow_count.get() - 1;
        slot.borrow_count.set(next);
        if next == 0 && slot.pending_drop.replace(false) {
            self.chunk.drop_slot_payload(self.offset);
        }
    }
}

/// Unified non-generic chunked slab arena owned by [`crate::ReactiveRuntime`].
#[derive(Default)]
pub(crate) struct LocalArenas {
    chunks: Vec<Rc<ErasedChunk>>,
    free_list: Rc<RefCell<Vec<u32>>>,
    next_slot: u32,
}

impl LocalArenas {
    pub(crate) fn new() -> Self {
        Self {
            chunks: Vec::new(),
            free_list: Rc::new(RefCell::new(Vec::new())),
            next_slot: 0,
        }
    }

    pub(crate) fn insert_raw(&mut self, init: RawSlotInit) -> u32 {
        let global_idx = if let Some(recycled) = self.free_list.borrow_mut().pop() {
            recycled
        } else {
            let idx = self.next_slot;
            self.next_slot = idx.checked_add(1).expect("LocalSlab slot limit exceeded");
            let chunk_idx = (idx as usize) / CHUNK;
            if chunk_idx >= self.chunks.len() {
                let base = u32::try_from(chunk_idx * CHUNK).expect("LocalSlab base overflow");
                let weak_fl = Rc::downgrade(&self.free_list);
                self.chunks.push(Rc::new(ErasedChunk::new(base, weak_fl)));
            }
            idx
        };

        let chunk_idx = (global_idx as usize) / CHUNK;
        let offset = (global_idx as usize) % CHUNK;
        let slot = &self.chunks[chunk_idx].slots[offset];
        debug_assert!(!slot.occupied.get());
        debug_assert_eq!(slot.borrow_count.get(), 0);

        let init = ManuallyDrop::new(init);
        // SAFETY: Slot is unoccupied with zero borrows; copying `init.payload` transfers ownership
        // into the slot while `ManuallyDrop` suppresses `RawSlotInit::drop`.
        unsafe { *slot.payload.get() = init.payload };
        slot.is_boxed.set(init.is_boxed);
        slot.drop_fn.set(init.drop_fn);
        slot.pending_drop.set(false);
        slot.occupied.set(true);
        global_idx
    }

    #[inline]
    pub(crate) fn get_chunk(&self, global_idx: u32) -> Option<(Rc<ErasedChunk>, usize)> {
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
        Some(DeferredSlotDrop {
            chunk: Rc::clone(chunk),
            offset,
        })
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
