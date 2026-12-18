//! Universal owned-or-borrowed byte buffer ABI (`NvOwnedBuf`, `NvBufReleaseFn`) and
//! single-allocation refcounted backing (`NvSharedBytes`) for zero-copy cross-language handoff.
//!
//! - When `NvOwnedBuf::release` is `Some(fn)`, ownership has been transferred to the receiver,
//!   which MUST invoke `release(release_ctx)` once done reading (synchronously or from another
//!   thread / GC finalizer). Because `NvBufReleaseFn` takes a single `*mut c_void` token, it
//!   matches Dart's `NativeFinalizerFunction` directly with zero wrapper allocations or thunks.
//! - When `NvOwnedBuf::release` is `None`, `(ptr, len)` is borrowed strictly for the duration of
//!   the callback and must not be freed by the receiver.

use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::atomic::{fence, AtomicUsize, Ordering};

use nativeview_abi_macros::NvAbi;

nativeview_abi_macros::abi_callbacks! {
    pub(crate) const OWNED_BUF_ABI_CALLBACKS;

    /// Releases an owned byte buffer transferred via [`NvOwnedBuf`].
    ///
    /// Takes a single opaque `token` pointer (`NvOwnedBuf::release_ctx`), matching Dart's
    /// `NativeFinalizerFunction` (`void (*)(void*)`) and C/C++/Swift/FFM direct invocation.
    pub type NvBufReleaseFn = unsafe extern "C" fn(token: *mut c_void);
}

/// Owned-or-borrowed byte buffer transferred across host completion and event callbacks.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 32)]
pub struct NvOwnedBuf {
    /// Pointer to the first byte (nullable when `len == 0`).
    #[nativeview_abi(offset64 = 0)]
    pub ptr: *const u8,
    /// Byte length of the payload.
    #[nativeview_abi(offset64 = 8)]
    pub len: usize,
    /// Release function when ownership is transferred (`None` = borrowed for callback duration).
    #[nativeview_abi(offset64 = 16)]
    pub release: Option<NvBufReleaseFn>,
    /// Opaque token passed to `release(release_ctx)` when releasing an owned buffer.
    #[nativeview_abi(offset64 = 24)]
    pub release_ctx: *mut c_void,
}

// SAFETY: Plain C buffer transfer descriptor; owned payloads use thread-safe release callbacks
// (`NvSharedBytes` atomic refcount or uniquely moved `Box<Vec<u8>>`).
unsafe impl Send for NvOwnedBuf {}
// SAFETY: Shared references only inspect pointer/length metadata; ownership release consumes value.
unsafe impl Sync for NvOwnedBuf {}

impl NvOwnedBuf {
    /// Empty borrowed buffer with zero allocations.
    pub const EMPTY: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
        release: None,
        release_ctx: std::ptr::null_mut(),
    };

    /// Wraps a borrowed byte slice with zero allocations and zero copies.
    #[inline]
    pub const fn borrowed(bytes: &[u8]) -> Self {
        if bytes.is_empty() {
            Self::EMPTY
        } else {
            Self {
                ptr: bytes.as_ptr(),
                len: bytes.len(),
                release: None,
                release_ctx: std::ptr::null_mut(),
            }
        }
    }

    /// Returns `true` when ownership was transferred to the receiver (`release.is_some()`).
    #[inline]
    pub const fn is_owned(&self) -> bool {
        self.release.is_some()
    }

    /// Validates `(ptr, len)` and borrows it as a Rust byte slice.
    ///
    /// # Safety
    /// When `len > 0`, `ptr` must remain readable for `len` bytes for the lifetime `'a`.
    #[inline]
    pub unsafe fn try_as_slice<'a>(&self) -> Option<&'a [u8]> {
        if self.len == 0 {
            return Some(&[]);
        }
        if self.ptr.is_null() || self.len > isize::MAX as usize {
            return None;
        }
        // SAFETY: Caller guarantees `ptr` is valid for `len` bytes (`<= isize::MAX`).
        Some(unsafe { std::slice::from_raw_parts(self.ptr, self.len) })
    }

    /// Releases this buffer immediately if owned (`release.is_some()`); no-op if borrowed.
    ///
    /// # Safety
    /// Must be called at most once for an owned `NvOwnedBuf`.
    #[inline]
    pub unsafe fn release_now(self) {
        if let Some(rel) = self.release {
            // SAFETY: Ownership was transferred; caller releases exactly once.
            unsafe { rel(self.release_ctx) };
        }
    }

    /// Guarantees an owned buffer that outlives the current callback frame.
    ///
    /// - If already owned (`release.is_some()`) or empty (`len == 0`), returns `self` **unchanged**
    ///   with **zero allocations and zero copies**.
    /// - Only if borrowed (`release.is_none()`) and non-empty does it promote the bytes into a
    ///   single-allocation [`NvSharedBytes`].
    ///
    /// # Safety
    /// When `self` is borrowed and `len > 0`, `ptr` must be valid for `len` bytes during this call.
    /// Ensures this buffer is owned (`release != NULL` or empty).
    ///
    /// - If already owned (`release.is_some()`), returns `Some(self)` with **0 allocations and 0 copies**.
    /// - If empty (`len == 0`), releases any backing and returns `Some(Self::EMPTY)`.
    /// - If borrowed (`release.is_none()`), copies into a single-allocation [`NvSharedBytes`],
    ///   returning `None` on out-of-memory rather than silently truncating or aborting.
    ///
    /// # Safety
    /// If borrowed (`release.is_none()`) and `len > 0`, `(ptr, len)` must be valid and readable.
    #[inline]
    pub unsafe fn try_into_owned(self) -> Option<Self> {
        if self.len == 0 {
            // SAFETY: Release any owned empty backing if present.
            unsafe { self.release_now() };
            return Some(Self::EMPTY);
        }
        if self.release.is_some() {
            return Some(self);
        }
        // SAFETY: Caller guarantees borrowed `(ptr, len)` is readable during this call.
        let bytes = unsafe { self.try_as_slice() }?;
        NvSharedBytes::try_from_slice(bytes).map(NvSharedBytes::into_owned_buf)
    }

    /// Ensures this buffer is owned (`release != NULL` or empty).
    ///
    /// - If already owned (`release.is_some()`), returns `self` with **0 allocations and 0 copies**.
    /// - If empty (`len == 0`), releases any backing and returns `Self::EMPTY`.
    /// - If borrowed (`release.is_none()`), copies once into a single-allocation [`NvSharedBytes`].
    ///
    /// # Safety
    /// If borrowed (`release.is_none()`) and `len > 0`, `(ptr, len)` must be valid and readable.
    #[inline]
    pub unsafe fn into_owned(self) -> Self {
        if self.len == 0 {
            // SAFETY: Release any owned empty backing if present.
            unsafe { self.release_now() };
            return Self::EMPTY;
        }
        if self.release.is_some() {
            return self;
        }
        // SAFETY: Caller guarantees borrowed `(ptr, len)` is readable during this call.
        let Some(bytes) = (unsafe { self.try_as_slice() }) else {
            return Self::EMPTY;
        };
        NvSharedBytes::from_slice(bytes).into_owned_buf()
    }

    /// Transfers ownership of a `Vec<u8>` without copying its payload bytes.
    #[inline]
    pub fn from_vec(vec: Vec<u8>) -> Self {
        if vec.is_empty() {
            return Self::EMPTY;
        }
        let boxed = Box::into_raw(Box::new(vec));
        // SAFETY: `boxed` was just allocated by `Box::into_raw`.
        let (ptr, len) = unsafe { ((*boxed).as_ptr(), (*boxed).len()) };
        Self {
            ptr,
            len,
            release: Some(nv_buf_release_boxed_vec),
            release_ctx: boxed.cast::<c_void>(),
        }
    }

    /// Recovers the original `Vec<u8>` with zero payload copy if this buffer came from
    /// [`Self::from_vec`] (or is empty), otherwise returns `Err(self)` unchanged.
    #[inline]
    pub fn try_into_vec(self) -> Result<Vec<u8>, Self> {
        if self.len == 0 && self.release.is_none() {
            return Ok(Vec::new());
        }
        if let Some(rel) = self.release
            && std::ptr::fn_addr_eq(rel, nv_buf_release_boxed_vec as NvBufReleaseFn)
            && !self.release_ctx.is_null()
        {
            // SAFETY: `release_ctx` was produced by `Self::from_vec` via `Box::into_raw`.
            let boxed = unsafe { Box::from_raw(self.release_ctx.cast::<Vec<u8>>()) };
            return Ok(*boxed);
        }
        Err(self)
    }
}

unsafe extern "C" fn nv_buf_release_boxed_vec(token: *mut c_void) {
    if !token.is_null() {
        // SAFETY: Matches `Box::into_raw(Box::new(vec))` in `NvOwnedBuf::from_vec`.
        drop(unsafe { Box::from_raw(token.cast::<Vec<u8>>()) });
    }
}

/// RAII Rust guard owning an [`NvOwnedBuf`] so dropping without handing it off never leaks.
pub struct OwnedBufGuard(NvOwnedBuf);

impl OwnedBufGuard {
    /// Takes ownership of `buf`.
    #[inline]
    pub const fn new(buf: NvOwnedBuf) -> Self {
        Self(buf)
    }

    /// Borrows the underlying slice.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: Guard owns `self.0` (or wraps an empty buffer).
        unsafe { self.0.try_as_slice() }.unwrap_or(&[])
    }

    /// Releases guard responsibility and returns the raw [`NvOwnedBuf`] for FFI transfer.
    #[inline]
    pub fn into_raw(self) -> NvOwnedBuf {
        let me = ManuallyDrop::new(self);
        me.0
    }
}

impl Drop for OwnedBufGuard {
    fn drop(&mut self) {
        // SAFETY: Guard uniquely owns `self.0` until `into_raw`.
        unsafe { self.0.release_now() };
    }
}

#[repr(C)]
struct SharedHeader {
    refs: AtomicUsize,
    len: usize,
    cap: usize,
}

const HEADER_SIZE: usize = std::mem::size_of::<SharedHeader>();
const HEADER_ALIGN: usize = std::mem::align_of::<SharedHeader>();

#[inline]
fn shared_layout(cap: usize) -> Option<Layout> {
    let total = HEADER_SIZE.checked_add(cap)?;
    Layout::from_size_align(total, HEADER_ALIGN).ok()
}

unsafe extern "C" fn nv_shared_bytes_release(token: *mut c_void) {
    if token.is_null() {
        return;
    }
    let header_ptr = token.cast::<SharedHeader>();
    // SAFETY: `token` points to a live `SharedHeader` allocated by `NvSharedBytes`.
    let prev = unsafe { (*header_ptr).refs.fetch_sub(1, Ordering::Release) };
    if prev == 1 {
        fence(Ordering::Acquire);
        // SAFETY: Last reference; `cap` was stored immutably at allocation time.
        let cap = unsafe { (*header_ptr).cap };
        if let Some(layout) = shared_layout(cap) {
            // SAFETY: Matches `alloc(layout)` in `NvSharedBytes::from_slice`.
            unsafe { dealloc(header_ptr.cast::<u8>(), layout) };
        }
    }
}

/// Single-allocation, atomically reference-counted immutable byte buffer that converts to
/// [`NvOwnedBuf`] (with a 1-arg [`NvBufReleaseFn`]) in **0 allocations and 0 copies**.
pub struct NvSharedBytes {
    header: *mut SharedHeader,
}

// SAFETY: Payload bytes are immutable after construction and `refs` is an `AtomicUsize`.
unsafe impl Send for NvSharedBytes {}
// SAFETY: Payload bytes are immutable after construction and `refs` is an `AtomicUsize`.
unsafe impl Sync for NvSharedBytes {}

impl Default for NvSharedBytes {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl NvSharedBytes {
    /// Empty shared byte buffer (zero allocations).
    pub const EMPTY: Self = Self {
        header: std::ptr::null_mut(),
    };

    /// Fallible version of [`Self::from_slice`] returning `None` on layout overflow or OOM.
    #[inline]
    pub fn try_from_slice(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return Some(Self::EMPTY);
        }
        let cap = bytes.len();
        let layout = shared_layout(cap)?;
        // SAFETY: `layout.size() >= HEADER_SIZE > 0`.
        let raw = unsafe { alloc(layout) };
        if raw.is_null() {
            return None;
        }
        let header = raw.cast::<SharedHeader>();
        // SAFETY: `header` is freshly allocated and aligned to `HEADER_ALIGN`.
        unsafe {
            header.write(SharedHeader {
                refs: AtomicUsize::new(1),
                len: cap,
                cap,
            });
            let data = raw.add(HEADER_SIZE);
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, cap);
        }
        Some(Self { header })
    }

    /// Copies `bytes` into a single `[SharedHeader | bytes]` allocation.
    /// Empty slices allocate nothing (`Self::EMPTY`).
    #[inline]
    pub fn from_slice(bytes: &[u8]) -> Self {
        if bytes.is_empty() {
            return Self::EMPTY;
        }
        let cap = bytes.len();
        let layout = shared_layout(cap).expect("NvSharedBytes layout overflow");
        // SAFETY: `layout.size() >= HEADER_SIZE > 0`.
        let raw = unsafe { alloc(layout) };
        if raw.is_null() {
            handle_alloc_error(layout);
        }
        let header = raw.cast::<SharedHeader>();
        // SAFETY: `raw` is aligned to `HEADER_ALIGN` and has `HEADER_SIZE + cap` writable bytes.
        unsafe {
            header.write(SharedHeader {
                refs: AtomicUsize::new(1),
                len: cap,
                cap,
            });
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), raw.add(HEADER_SIZE), cap);
        }
        Self { header }
    }

    /// Returns the payload byte slice.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        if self.header.is_null() {
            return &[];
        }
        // SAFETY: Non-null `header` is live while `self` holds a refcount.
        unsafe {
            let len = (*self.header).len;
            let data = self.header.cast::<u8>().add(HEADER_SIZE);
            std::slice::from_raw_parts(data, len)
        }
    }

    /// Returns the byte length.
    #[inline]
    pub fn len(&self) -> usize {
        if self.header.is_null() {
            0
        } else {
            // SAFETY: Non-null `header` is live while `self` holds a refcount.
            unsafe { (*self.header).len }
        }
    }

    /// Returns `true` when empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Moves ownership into an [`NvOwnedBuf`] with **0 allocations and 0 copies**.
    #[inline]
    pub fn into_owned_buf(self) -> NvOwnedBuf {
        let me = ManuallyDrop::new(self);
        if me.header.is_null() {
            return NvOwnedBuf::EMPTY;
        }
        // SAFETY: Non-null `header` is live; ownership transfers to `NvOwnedBuf`.
        let (ptr, len) = unsafe {
            let len = (*me.header).len;
            let ptr = me.header.cast::<u8>().add(HEADER_SIZE);
            (ptr as *const u8, len)
        };
        NvOwnedBuf {
            ptr,
            len,
            release: Some(nv_shared_bytes_release),
            release_ctx: me.header.cast::<c_void>(),
        }
    }

    /// Increments the refcount and returns an owned [`NvOwnedBuf`] with **0 allocations and 0 copies**.
    #[inline]
    pub fn to_owned_buf(&self) -> NvOwnedBuf {
        self.clone().into_owned_buf()
    }
}

impl Clone for NvSharedBytes {
    #[inline]
    fn clone(&self) -> Self {
        if !self.header.is_null() {
            // SAFETY: `self` holds at least 1 refcount; relaxed increment matches `Arc::clone`.
            let prev = unsafe { (*self.header).refs.fetch_add(1, Ordering::Relaxed) };
            if prev > (isize::MAX as usize) {
                std::process::abort();
            }
        }
        Self {
            header: self.header,
        }
    }
}

impl Drop for NvSharedBytes {
    #[inline]
    fn drop(&mut self) {
        if !self.header.is_null() {
            // SAFETY: Decrements the refcount owned by `self`.
            unsafe { nv_shared_bytes_release(self.header.cast::<c_void>()) };
        }
    }
}

impl PartialEq for NvSharedBytes {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for NvSharedBytes {}

impl std::fmt::Debug for NvSharedBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NvSharedBytes")
            .field("len", &self.len())
            .finish()
    }
}
