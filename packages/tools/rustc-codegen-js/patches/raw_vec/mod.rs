#![unstable(feature = "raw_vec_internals", reason = "unstable const warnings", issue = "none")]
#![cfg_attr(test, allow(dead_code))]

//! JS-native, per-type `RawVec<T, A>` for `rustc_codegen_js`.
//!
//! Eliminates upstream's non-generic `RawVecInner<Global>` struct so that a byte-backed
//! `Vec<ByteBacked>` never contaminates `Vec<ObjectModel>`, `VecDeque<T>`, or `String`
//! through whole-program `ByteSet` inline-containment propagation.
//!
//! For the default `Global` allocator, buffer lifecycle calls go through `rcgjs.vec.*` markers:
//! - Pass 1 (Object model, `T ∉ ByteSet`): direct JS `Array` (`{ buf: new Array(cap), off: 0 }`)
//!   with zero `WeakMap` registration and zero `*mut u8 -> *mut T` retype casts.
//! - ZST `T`: zero allocation, `capacity() == usize::MAX`.
//! - Pass 2 (Hybrid, `T ∈ ByteSet`): direct linear `ArrayBuffer` (`lin_alloc` / `lin_realloc` /
//!   `lin_dealloc`).
//! Custom `A: Allocator` implementations continue to allocate through `self.alloc`.

use core::marker::{Destruct, PhantomData};
use core::mem::{ManuallyDrop, MaybeUninit, SizedTypeProperties};
use core::panic::UnwindSafe;
use core::ptr::{self, NonNull};
use core::{cmp, hint};

#[cfg(not(no_global_oom_handling))]
use crate::alloc::handle_alloc_error;
use crate::alloc::{Allocator, Global, Layout};
use crate::boxed::Box;
use crate::collections::TryReserveError;
use crate::collections::TryReserveErrorKind::*;

#[cfg(not(no_global_oom_handling))]
#[cfg_attr(not(panic = "immediate-abort"), inline(never))]
const fn capacity_overflow() -> ! {
    panic!("capacity overflow");
}

enum AllocInit {
    Uninitialized,
    #[cfg(not(no_global_oom_handling))]
    Zeroed,
}

type Cap = core::num::niche_types::UsizeNoHighBit;

// SAFETY: 0 *definitely* is less than isize::MAX.
const ZERO_CAP: Cap = unsafe { Cap::new_unchecked(0) };

/// `Cap(cap)`, except if `T` is a ZST then `Cap::ZERO`.
///
/// # Safety: cap must be <= `isize::MAX`.
const unsafe fn new_cap<T>(cap: usize) -> Cap {
    if T::IS_ZST { ZERO_CAP } else { unsafe { Cap::new_unchecked(cap) } }
}

const fn min_non_zero_cap(size: usize) -> usize {
    if size == 1 {
        8
    } else if size <= 1024 {
        4
    } else {
        1
    }
}

// ---------------------------------------------------------------------------
// `rcgjs.vec.*` markers intercepted by `rustc_codegen_js` (Pass 1 & Pass 2)
// ---------------------------------------------------------------------------

#[cfg_attr(target_arch = "wasm32", unsafe(link_section = "rcgjs.vec.alloc"))]
#[inline(never)]
const unsafe fn vec_alloc<T>(_cap: usize) -> NonNull<T> {
    NonNull::dangling()
}

#[cfg_attr(target_arch = "wasm32", unsafe(link_section = "rcgjs.vec.alloc_zeroed"))]
#[inline(never)]
const unsafe fn vec_alloc_zeroed<T>(_cap: usize) -> NonNull<T> {
    NonNull::dangling()
}

#[cfg_attr(target_arch = "wasm32", unsafe(link_section = "rcgjs.vec.realloc_sized"))]
#[inline(never)]
const unsafe fn vec_realloc_sized<T>(
    ptr: NonNull<T>, _old_cap: usize, _new_cap: usize, _elem_size: usize, _elem_align: usize,
) -> NonNull<T> {
    ptr
}

#[cfg_attr(target_arch = "wasm32", unsafe(link_section = "rcgjs.vec.dealloc_sized"))]
#[inline(never)]
const unsafe fn vec_dealloc_sized<T>(
    _ptr: NonNull<T>, _cap: usize, _elem_size: usize, _elem_align: usize,
) {}

#[cfg_attr(target_arch = "wasm32", unsafe(link_section = "rcgjs.vec.ptr"))]
#[inline(never)]
const fn vec_ptr<T>(ptr: NonNull<T>) -> NonNull<T> {
    ptr
}

#[cfg_attr(target_arch = "wasm32", unsafe(link_section = "rcgjs.vec.from_raw"))]
#[inline(never)]
const unsafe fn vec_from_raw<T>(ptr: *mut T, _cap: usize) -> NonNull<T> {
    unsafe { NonNull::new_unchecked(ptr) }
}

/// Clears a popped element slot in JS-native `Vec<T>` storage (`a[len] = undefined`) so GC can
/// reclaim popped objects immediately. No-op for ZSTs and linear-memory `ByteSet` elements.
#[cfg_attr(target_arch = "wasm32", unsafe(link_section = "rcgjs.vec.clear_slot"))]
#[inline(never)]
pub(crate) unsafe fn clear_slot<T>(_ptr: *mut T) {}

// Compile-time specialization distinguishing `Global` from custom `Allocator` types.
#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
const trait IsGlobalAlloc {
    fn is_global() -> bool;
}

#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
const impl<A: Allocator> IsGlobalAlloc for A {
    #[inline(always)]
    default fn is_global() -> bool {
        false
    }
}

#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
const impl IsGlobalAlloc for Global {
    #[inline(always)]
    fn is_global() -> bool {
        true
    }
}

/// Per-type backing buffer for `Vec<T, A>`, `VecDeque<T, A>`, and `Box<[T], A>`.
///
/// Unlike upstream `alloc`, this type stores `ptr: NonNull<T>` directly without a shared
/// non-generic `RawVecInner<Global>` struct.
#[allow(missing_debug_implementations)]
pub(crate) struct RawVec<T, A: Allocator = Global> {
    ptr: NonNull<T>,
    cap: Cap,
    alloc: A,
    _marker: PhantomData<T>,
}

unsafe impl<T: Send, A: Allocator + Send> Send for RawVec<T, A> {}
unsafe impl<T: Sync, A: Allocator + Sync> Sync for RawVec<T, A> {}
impl<T: UnwindSafe, A: Allocator + UnwindSafe> UnwindSafe for RawVec<T, A> {}

impl<T> RawVec<T, Global> {
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self::new_in(Global)
    }

    #[cfg(not(any(no_global_oom_handling, test)))]
    #[must_use]
    #[inline]
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self::with_capacity_in(capacity, Global)
    }

    #[cfg(not(any(no_global_oom_handling, test)))]
    #[must_use]
    #[inline]
    pub(crate) fn with_capacity_zeroed(capacity: usize) -> Self {
        Self::with_capacity_zeroed_in(capacity, Global)
    }
}

#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
#[rustfmt::skip]
const impl<T, A: [const] Allocator + [const] Destruct> RawVec<T, A> {
    #[cfg(not(no_global_oom_handling))]
    #[inline]
    pub(crate) fn with_capacity_in(capacity: usize, alloc: A) -> Self {
        match Self::try_allocate_in(capacity, AllocInit::Uninitialized, alloc) {
            Ok(this) => {
                unsafe {
                    hint::assert_unchecked(!this.needs_to_grow(0, capacity));
                }
                this
            }
            Err(err) => handle_error(err),
        }
    }

    #[cfg(not(no_global_oom_handling))]
    #[inline(always)]
    pub(crate) fn grow_one(&mut self) {
        self.grow_one_inner(size_of::<T>(), align_of::<T>());
    }

    #[cfg(not(no_global_oom_handling))]
    #[inline(never)]
    fn grow_one_inner(&mut self, elem_size: usize, elem_align: usize) {
        if let Err(err) = self.grow_amortized_inner(self.cap.as_inner(), 1, elem_size, elem_align) {
            handle_error(err);
        }
    }

    #[inline(always)]
    fn try_allocate_in(
        capacity: usize,
        init: AllocInit,
        alloc: A,
    ) -> Result<Self, TryReserveError> {
        if matches!(init, AllocInit::Uninitialized) {
            Self::try_allocate_uninit_inner(capacity, alloc, size_of::<T>(), align_of::<T>())
        } else {
            Self::try_allocate_zeroed_inner(capacity, alloc)
        }
    }

    #[inline(never)]
    fn try_allocate_uninit_inner(
        capacity: usize, alloc: A, elem_size: usize, elem_align: usize,
    ) -> Result<Self, TryReserveError> {
        let layout = check_layout_sized(capacity, elem_size, elem_align)?;
        if layout.size() == 0 {
            return Ok(Self { ptr: NonNull::dangling(), cap: ZERO_CAP, alloc, _marker: PhantomData });
        }
        let ptr = if <A as IsGlobalAlloc>::is_global() {
            unsafe { vec_alloc::<T>(capacity) }
        } else {
            match alloc.allocate(layout) {
                Ok(ptr) => ptr.cast::<T>(),
                Err(_) => return Err(AllocError { layout, non_exhaustive: () }.into()),
            }
        };
        Ok(Self { ptr, cap: unsafe { Cap::new_unchecked(capacity) }, alloc, _marker: PhantomData })
    }

    fn try_allocate_zeroed_inner(capacity: usize, alloc: A) -> Result<Self, TryReserveError> {
        let layout = check_layout(capacity, T::LAYOUT)?;

        if layout.size() == 0 {
            return Ok(Self::new_in(alloc));
        }

        let ptr = if <A as IsGlobalAlloc>::is_global() {
            #[cfg(not(no_global_oom_handling))]
            {
                unsafe { vec_alloc_zeroed::<T>(capacity) }
            }
            #[cfg(no_global_oom_handling)]
            {
                unsafe { vec_alloc::<T>(capacity) }
            }
        } else {
            #[cfg(not(no_global_oom_handling))]
            let result = alloc.allocate_zeroed(layout);
            #[cfg(no_global_oom_handling)]
            let result = alloc.allocate(layout);
            match result {
                Ok(ptr) => ptr.cast::<T>(),
                Err(_) => return Err(AllocError { layout, non_exhaustive: () }.into()),
            }
        };

        Ok(Self {
            ptr,
            cap: unsafe { Cap::new_unchecked(capacity) },
            alloc,
            _marker: PhantomData,
        })
    }

    #[inline(never)]
    fn grow_amortized_inner(
        &mut self, len: usize, additional: usize, elem_size: usize, elem_align: usize,
    ) -> Result<(), TryReserveError> {
        let cap = calc_grow_amortized(self.cap.as_inner(), len, additional, elem_size)?;
        let ptr = self.finish_grow_inner(cap, elem_size, elem_align)?;
        self.ptr = ptr;
        self.cap = unsafe { Cap::new_unchecked(cap) };
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn finish_grow_inner(
        &self, cap: usize, elem_size: usize, elem_align: usize,
    ) -> Result<NonNull<T>, TryReserveError> {
        let new_layout = check_layout_sized(cap, elem_size, elem_align)?;
        if <A as IsGlobalAlloc>::is_global() {
            let old_cap = self.cap.as_inner();
            let ptr = if old_cap == 0 {
                unsafe { vec_alloc::<T>(cap) }
            } else {
                unsafe { vec_realloc_sized::<T>(self.ptr, old_cap, cap, elem_size, elem_align) }
            };
            return Ok(ptr);
        }

        let memory = if let Some((ptr, old_layout)) = self.current_memory_sized(elem_size, elem_align) {
            debug_assert!(old_layout.align() == new_layout.align());
            unsafe {
                hint::assert_unchecked(old_layout.align() == new_layout.align());
                self.alloc.grow(ptr, old_layout, new_layout)
            }
        } else {
            self.alloc.allocate(new_layout)
        };

        memory
            .map(NonNull::cast)
            .map_err(const |_| AllocError { layout: new_layout, non_exhaustive: () }.into())
    }

    #[inline]
    fn current_memory_sized(&self, elem_size: usize, elem_align: usize) -> Option<(NonNull<u8>, Layout)> {
        if elem_size == 0 || self.cap.as_inner() == 0 {
            None
        } else {
            unsafe {
                let alloc_size = elem_size.unchecked_mul(self.cap.as_inner());
                let layout = Layout::from_size_align_unchecked(alloc_size, elem_align);
                Some((self.ptr.cast(), layout))
            }
        }
    }
}

impl<T, A: Allocator> RawVec<T, A> {
    #[cfg(not(no_global_oom_handling))]
    pub(crate) const MIN_NON_ZERO_CAP: usize = min_non_zero_cap(size_of::<T>());

    #[inline]
    pub(crate) const fn new_in(alloc: A) -> Self {
        const { assert!(T::LAYOUT.size() % T::LAYOUT.align() == 0) };
        Self { ptr: NonNull::dangling(), cap: ZERO_CAP, alloc, _marker: PhantomData }
    }

    #[inline]
    pub(crate) fn try_with_capacity_in(capacity: usize, alloc: A) -> Result<Self, TryReserveError> {
        Self::try_allocate_in(capacity, AllocInit::Uninitialized, alloc)
    }

    #[cfg(not(no_global_oom_handling))]
    #[inline]
    pub(crate) fn with_capacity_zeroed_in(capacity: usize, alloc: A) -> Self {
        match Self::try_allocate_in(capacity, AllocInit::Zeroed, alloc) {
            Ok(res) => res,
            Err(err) => handle_error(err),
        }
    }

    pub(crate) unsafe fn into_box(self, len: usize) -> Box<[MaybeUninit<T>], A> {
        debug_assert!(
            len <= self.capacity(),
            "`len` must be smaller than or equal to `self.capacity()`"
        );

        let me = ManuallyDrop::new(self);
        let slice = me.ptr().cast::<MaybeUninit<T>>().cast_slice(len);
        unsafe { Box::from_raw_in(slice, ptr::read(&me.alloc)) }
    }

    #[inline]
    pub(crate) const unsafe fn from_raw_parts_in(ptr: *mut T, capacity: usize, alloc: A) -> Self {
        unsafe {
            let cap = new_cap::<T>(capacity);
            let ptr = if !T::IS_ZST {
                vec_from_raw(ptr, cap.as_inner())
            } else {
                NonNull::new_unchecked(ptr)
            };
            Self { ptr, cap, alloc, _marker: PhantomData }
        }
    }

    #[inline]
    #[rustc_const_unstable(feature = "const_heap", issue = "79597")]
    pub(crate) const unsafe fn from_nonnull_in(ptr: NonNull<T>, capacity: usize, alloc: A) -> Self {
        unsafe {
            let cap = new_cap::<T>(capacity);
            let ptr = if !T::IS_ZST { vec_from_raw(ptr.as_ptr(), cap.as_inner()) } else { ptr };
            Self { ptr, cap, alloc, _marker: PhantomData }
        }
    }

    #[inline]
    pub(crate) const fn ptr(&self) -> *mut T {
        self.non_null().as_ptr()
    }

    #[inline]
    pub(crate) const fn non_null(&self) -> NonNull<T> {
        vec_ptr(self.ptr)
    }

    #[inline]
    pub(crate) const fn capacity(&self) -> usize {
        if T::IS_ZST { usize::MAX } else { self.cap.as_inner() }
    }

    #[inline]
    pub(crate) const fn allocator(&self) -> &A {
        &self.alloc
    }

    #[inline]
    const fn needs_to_grow(&self, len: usize, additional: usize) -> bool {
        additional > self.capacity().wrapping_sub(len)
    }

    #[cfg(not(no_global_oom_handling))]
    #[inline(always)]
    pub(crate) fn reserve(&mut self, len: usize, additional: usize) {
        if self.needs_to_grow(len, additional) {
            self.do_reserve_and_handle_inner(len, additional, size_of::<T>(), align_of::<T>());
        }
    }

    #[cfg(not(no_global_oom_handling))]
    #[cold]
    #[inline(never)]
    fn do_reserve_and_handle_inner(
        &mut self, len: usize, additional: usize, elem_size: usize, elem_align: usize,
    ) {
        if let Err(err) = self.grow_amortized_inner(len, additional, elem_size, elem_align) {
            handle_error(err);
        }
    }

    #[inline(always)]
    pub(crate) fn try_reserve(
        &mut self,
        len: usize,
        additional: usize,
    ) -> Result<(), TryReserveError> {
        if self.needs_to_grow(len, additional) {
            self.grow_amortized_inner(len, additional, size_of::<T>(), align_of::<T>())?;
        }
        unsafe {
            hint::assert_unchecked(!self.needs_to_grow(len, additional));
        }
        Ok(())
    }

    #[cfg(not(no_global_oom_handling))]
    #[inline(always)]
    pub(crate) fn reserve_exact(&mut self, len: usize, additional: usize) {
        if let Err(err) = self.try_reserve_exact(len, additional) {
            handle_error(err);
        }
    }

    #[inline(always)]
    pub(crate) fn try_reserve_exact(
        &mut self,
        len: usize,
        additional: usize,
    ) -> Result<(), TryReserveError> {
        if self.needs_to_grow(len, additional) {
            self.grow_exact_inner(len, additional, size_of::<T>(), align_of::<T>())?;
        }
        unsafe {
            hint::assert_unchecked(!self.needs_to_grow(len, additional));
        }
        Ok(())
    }

    #[inline(never)]
    fn grow_exact_inner(
        &mut self, len: usize, additional: usize, elem_size: usize, elem_align: usize,
    ) -> Result<(), TryReserveError> {
        let cap = calc_grow_exact(len, additional, elem_size)?;
        let ptr = self.finish_grow_inner(cap, elem_size, elem_align)?;
        self.ptr = ptr;
        self.cap = unsafe { Cap::new_unchecked(cap) };
        Ok(())
    }

    #[cfg(not(no_global_oom_handling))]
    #[inline(always)]
    pub(crate) fn shrink_to_fit(&mut self, cap: usize) {
        if let Err(err) = self.shrink(cap) {
            handle_error(err);
        }
    }

    #[inline(always)]
    pub(crate) fn try_shrink_to_fit(&mut self, cap: usize) -> Result<(), TryReserveError> {
        self.shrink(cap)
    }

    #[inline(always)]
    fn shrink(&mut self, cap: usize) -> Result<(), TryReserveError> {
        assert!(cap <= self.capacity(), "Tried to shrink to a larger capacity");
        self.shrink_unchecked_inner(cap, size_of::<T>(), align_of::<T>())
    }

    #[inline(never)]
    fn shrink_unchecked_inner(
        &mut self,
        cap: usize,
        elem_size: usize,
        elem_align: usize,
    ) -> Result<(), TryReserveError> {
        if elem_size == 0 || self.cap.as_inner() == 0 {
            return Ok(());
        }

        if <A as IsGlobalAlloc>::is_global() {
            let old_cap = self.cap.as_inner();
            if cap == 0 {
                unsafe { vec_dealloc_sized::<T>(self.ptr, old_cap, elem_size, elem_align) };
                self.ptr = NonNull::dangling();
                self.cap = ZERO_CAP;
            } else {
                self.ptr = unsafe {
                    vec_realloc_sized::<T>(self.ptr, old_cap, cap, elem_size, elem_align)
                };
                self.cap = unsafe { Cap::new_unchecked(cap) };
            }
            return Ok(());
        }

        let Some((ptr, layout)) = self.current_memory_sized(elem_size, elem_align) else {
            return Ok(());
        };
        if cap == 0 {
            unsafe { self.alloc.deallocate(ptr, layout) };
            self.ptr = NonNull::dangling();
            self.cap = ZERO_CAP;
        } else {
            let new_ptr = unsafe {
                let new_size = elem_size.unchecked_mul(cap);
                let new_layout = Layout::from_size_align_unchecked(new_size, layout.align());
                self.alloc
                    .shrink(ptr, layout, new_layout)
                    .map_err(|_| AllocError { layout: new_layout, non_exhaustive: () })?
            };
            self.ptr = new_ptr.cast();
            self.cap = unsafe { Cap::new_unchecked(cap) };
        }
        Ok(())
    }
}

#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
const impl<T, A: [const] Allocator + [const] Destruct> RawVec<T, A> {
    #[inline(never)]
    fn drop_inner(&mut self, elem_size: usize, elem_align: usize) {
        if elem_size == 0 || self.cap.as_inner() == 0 {
            return;
        }
        if <A as IsGlobalAlloc>::is_global() {
            unsafe { vec_dealloc_sized::<T>(self.ptr, self.cap.as_inner(), elem_size, elem_align) };
        } else if let Some((ptr, layout)) = self.current_memory_sized(elem_size, elem_align) {
            unsafe { self.alloc.deallocate(ptr, layout) };
        }
    }
}

#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
const unsafe impl<#[may_dangle] T, A: [const] Allocator + [const] Destruct> Drop for RawVec<T, A> {
    #[inline(always)]
    fn drop(&mut self) {
        if T::IS_ZST {
            return;
        }
        self.drop_inner(size_of::<T>(), align_of::<T>());
    }
}

#[cfg(not(no_global_oom_handling))]
#[cold]
#[optimize(size)]
#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
const fn handle_error(e: TryReserveError) -> ! {
    match e.kind() {
        CapacityOverflow => capacity_overflow(),
        AllocError { layout, .. } => handle_alloc_error(layout),
    }
}

#[inline(never)]
#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
const fn check_layout(cap: usize, elem_layout: Layout) -> Result<Layout, TryReserveError> {
    debug_assert!(elem_layout.size() == elem_layout.pad_to_align().size());
    elem_layout.repeat_packed(cap).map_err(const |_| CapacityOverflow.into())
}

#[inline(never)]
#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
const fn check_layout_sized(cap: usize, elem_size: usize, elem_align: usize) -> Result<Layout, TryReserveError> {
    let elem_layout = unsafe { Layout::from_size_align_unchecked(elem_size, elem_align) };
    check_layout(cap, elem_layout)
}

#[inline(never)]
#[rustc_const_unstable(feature = "const_heap", issue = "79597")]
const fn calc_grow_amortized(
    old_cap: usize, len: usize, additional: usize, elem_size: usize,
) -> Result<usize, TryReserveError> {
    if elem_size == 0 {
        return Err(CapacityOverflow.into());
    }
    let Some(required_cap) = len.checked_add(additional) else {
        return Err(CapacityOverflow.into());
    };
    let cap = cmp::max(old_cap * 2, required_cap);
    Ok(cmp::max(min_non_zero_cap(elem_size), cap))
}

#[inline(never)]
fn calc_grow_exact(len: usize, additional: usize, elem_size: usize) -> Result<usize, TryReserveError> {
    if elem_size == 0 {
        return Err(CapacityOverflow.into());
    }
    len.checked_add(additional).ok_or(CapacityOverflow.into())
}
