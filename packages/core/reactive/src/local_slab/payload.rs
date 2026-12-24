//! [`ErasedPayload`]: the bytes of one slab slot, holding a value of any type behind a `*mut ()`.
//!
//! WASM and native targets keep values up to 32 bytes inside the slot and spill the rest to
//! a `Box`. The JavaScript backend (`nv_js_codegen`, set by `nativeview-web-pack`) always boxes: a
//! `String` or an `Rc` is a JavaScript value there and has no bytes to write into a word array,
//! while a box is just the object that holds it. Casting word storage to such a type would also
//! force the type into linear memory for the whole program.

/// Destroys the payload behind the pointer [`ErasedPayload::data_ptr`] returned for it.
pub(super) type DropFn = unsafe fn(*mut ());

unsafe fn drop_boxed<T>(ptr: *mut ()) {
    // SAFETY: `ptr` was allocated via `Box::into_raw(Box::new(value))` for type `T`.
    drop(unsafe { Box::from_raw(ptr.cast::<T>()) });
}

#[cfg(not(nv_js_codegen))]
mod storage {
    use core::mem::{MaybeUninit, align_of, needs_drop, size_of};

    use super::{DropFn, drop_boxed};

    const INLINE_WORDS: usize = 4;
    const INLINE_BYTES: usize = INLINE_WORDS * size_of::<u64>();

    /// Inline storage (`<= 32` bytes, align 8) or, in the first word, a pointer to a `Box<T>`.
    #[derive(Clone, Copy)]
    #[repr(C, align(8))]
    pub(in crate::local_slab) struct ErasedPayload([MaybeUninit<u64>; INLINE_WORDS]);

    unsafe fn drop_inline<T>(ptr: *mut ()) {
        // SAFETY: `ptr` points to a live, properly aligned `T` stored inline in `ErasedPayload`.
        unsafe { core::ptr::drop_in_place(ptr.cast::<T>()) };
    }

    impl ErasedPayload {
        pub(in crate::local_slab) const EMPTY: Self = Self([MaybeUninit::uninit(); INLINE_WORDS]);

        /// Moves `value` in. Returns the payload, whether it is boxed, and its destructor.
        #[inline]
        pub(in crate::local_slab) fn new<T: 'static>(value: T) -> (Self, bool, Option<DropFn>) {
            let mut this = Self::EMPTY;
            let words = this.0.as_mut_ptr();
            if size_of::<T>() <= INLINE_BYTES && align_of::<T>() <= align_of::<Self>() {
                // SAFETY: the words are aligned and large enough for a `T`.
                unsafe { words.cast::<T>().write(value) };
                (this, false, needs_drop::<T>().then_some(drop_inline::<T> as DropFn))
            } else {
                let raw = Box::into_raw(Box::new(value)).cast::<()>();
                // SAFETY: the words are aligned and large enough for one pointer.
                unsafe { words.cast::<*mut ()>().write(raw) };
                (this, true, Some(drop_boxed::<T>))
            }
        }

        /// The address of the value inside `*this`.
        ///
        /// # Safety
        /// `this` is live, holds a value, and `is_boxed` is what [`Self::new`] returned for it.
        #[inline(always)]
        pub(in crate::local_slab) unsafe fn data_ptr(this: *mut Self, is_boxed: bool) -> *mut () {
            if is_boxed {
                // SAFETY: the first word of a boxed payload holds the pointer to its `Box`.
                unsafe { *this.cast::<*mut ()>() }
            } else {
                this.cast::<()>()
            }
        }
    }
}

#[cfg(nv_js_codegen)]
mod storage {
    use super::{DropFn, drop_boxed};

    /// A pointer to the `Box<T>` that holds the value.
    #[derive(Clone, Copy)]
    pub(in crate::local_slab) struct ErasedPayload(*mut ());

    impl ErasedPayload {
        pub(in crate::local_slab) const EMPTY: Self = Self(core::ptr::null_mut());

        /// Moves `value` in. Returns the payload, whether it is boxed, and its destructor.
        #[inline]
        pub(in crate::local_slab) fn new<T: 'static>(value: T) -> (Self, bool, Option<DropFn>) {
            (Self(Box::into_raw(Box::new(value)).cast::<()>()), true, Some(drop_boxed::<T>))
        }

        /// The address of the value inside `*this`.
        ///
        /// # Safety
        /// `this` is live and holds a value.
        #[inline(always)]
        pub(in crate::local_slab) unsafe fn data_ptr(this: *mut Self, _is_boxed: bool) -> *mut () {
            // SAFETY: the caller guarantees `this` is live.
            unsafe { (*this).0 }
        }
    }
}

pub(super) use storage::ErasedPayload;
