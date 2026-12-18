//! Stack-or-heap byte buffer ([`ResponseBuf`]) keeping synchronous host replies
//! `<= FFI_STACK_BUF_SIZE` (4 KiB) inline without heap allocation or 4 KiB stack zero-fill.

use std::fmt;
use std::mem::MaybeUninit;
use std::ops::Deref;

/// 4 KiB inline response buffer capacity avoiding heap allocation on the synchronous FFI fast path.
pub const FFI_STACK_BUF_SIZE: usize = 4096;

#[allow(clippy::large_enum_variant)]
enum ResponseBufInner {
    Inline {
        buf: [MaybeUninit<u8>; FFI_STACK_BUF_SIZE],
        len: usize,
    },
    Heap(Vec<u8>),
}

/// Stack-or-heap byte buffer returned by synchronous host service invocations.
///
/// Responses of `<= 4096` bytes stay inline with zero heap allocation and initialize only the
/// written prefix (`buf[..len]`), avoiding a 4 KiB `memset` on every small reply; larger payloads
/// fall back to a heap `Vec<u8>`. Implements `Deref<Target = [u8]>` so callers read bytes directly.
pub struct ResponseBuf {
    inner: ResponseBufInner,
}

impl ResponseBuf {
    /// Creates an empty zero-allocation [`ResponseBuf`].
    #[inline]
    pub const fn empty() -> Self {
        Self {
            inner: ResponseBufInner::Heap(Vec::new()),
        }
    }

    /// Creates an uninitialized inline [`ResponseBuf`] (`len == 0`) with zero heap allocation and
    /// zero 4 KiB stack `memset`, ready to be written directly by an FFI `invoke` callback.
    #[inline]
    pub const fn new_inline_uninit() -> Self {
        Self {
            inner: ResponseBufInner::Inline {
                buf: [MaybeUninit::uninit(); FFI_STACK_BUF_SIZE],
                len: 0,
            },
        }
    }

    /// Borrows the raw uninitialized 4 KiB inline storage for in-place FFI writes.
    /// Returns `None` if this buffer is heap-backed.
    #[inline]
    pub fn as_uninit_mut(&mut self) -> Option<&mut [MaybeUninit<u8>]> {
        match &mut self.inner {
            ResponseBufInner::Inline { buf, .. } => Some(buf.as_mut_slice()),
            ResponseBufInner::Heap(_) => None,
        }
    }

    /// Sets the initialized prefix length of an inline [`ResponseBuf`] after writing directly into
    /// [`Self::as_uninit_mut`].
    ///
    /// # Safety
    ///
    /// `self` must be inline (`is_inline() == true`), `new_len` must be `<= FFI_STACK_BUF_SIZE`,
    /// and the first `new_len` bytes of the inline buffer must have been initialized.
    #[inline]
    pub unsafe fn set_inline_len(&mut self, new_len: usize) {
        debug_assert!(new_len <= FFI_STACK_BUF_SIZE);
        if let ResponseBufInner::Inline { len, .. } = &mut self.inner {
            *len = new_len.min(FFI_STACK_BUF_SIZE);
        }
    }

    /// Wraps an already heap-allocated `Vec<u8>` without copying.
    #[inline]
    pub const fn from_vec(bytes: Vec<u8>) -> Self {
        Self {
            inner: ResponseBufInner::Heap(bytes),
        }
    }

    /// Copies `bytes` into an inline stack buffer when `<= 4096` bytes (zero heap allocation and
    /// zero tail `memset`), or allocates a `Vec<u8>` otherwise.
    #[inline]
    pub fn from_slice_or_vec(bytes: &[u8]) -> Self {
        if bytes.len() <= FFI_STACK_BUF_SIZE {
            let mut buf = [MaybeUninit::<u8>::uninit(); FFI_STACK_BUF_SIZE];
            // SAFETY: `bytes.len() <= FFI_STACK_BUF_SIZE`, source and destination do not overlap,
            // and `MaybeUninit<u8>` has identical size and alignment to `u8`.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    bytes.as_ptr(),
                    buf.as_mut_ptr().cast::<u8>(),
                    bytes.len(),
                );
            }
            Self {
                inner: ResponseBufInner::Inline {
                    buf,
                    len: bytes.len(),
                },
            }
        } else {
            Self {
                inner: ResponseBufInner::Heap(bytes.to_vec()),
            }
        }
    }

    /// Returns `true` if the payload is stored inline without a heap allocation.
    #[inline]
    pub const fn is_inline(&self) -> bool {
        matches!(self.inner, ResponseBufInner::Inline { .. })
    }

    /// Borrows the response payload bytes as a slice.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.inner {
            ResponseBufInner::Inline { buf, len } => {
                // SAFETY: Every constructor initializes `buf[..*len]` and clamps `*len <= FFI_STACK_BUF_SIZE`.
                unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), *len) }
            }
            ResponseBufInner::Heap(v) => v.as_slice(),
        }
    }

    /// Converts this response buffer into an owned `Vec<u8>`.
    #[inline]
    pub fn into_vec(self) -> Vec<u8> {
        match self.inner {
            ResponseBufInner::Inline { .. } => self.as_slice().to_vec(),
            ResponseBufInner::Heap(v) => v,
        }
    }
}

impl Clone for ResponseBuf {
    #[inline]
    fn clone(&self) -> Self {
        match &self.inner {
            ResponseBufInner::Inline { .. } => Self::from_slice_or_vec(self.as_slice()),
            ResponseBufInner::Heap(v) => Self::from_vec(v.clone()),
        }
    }
}

impl Deref for ResponseBuf {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl AsRef<[u8]> for ResponseBuf {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl fmt::Debug for ResponseBuf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl PartialEq for ResponseBuf {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for ResponseBuf {}

impl PartialEq<[u8]> for ResponseBuf {
    #[inline]
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<&[u8]> for ResponseBuf {
    #[inline]
    fn eq(&self, other: &&[u8]) -> bool {
        self.as_slice() == *other
    }
}

impl<const N: usize> PartialEq<[u8; N]> for ResponseBuf {
    #[inline]
    fn eq(&self, other: &[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<&[u8; N]> for ResponseBuf {
    #[inline]
    fn eq(&self, other: &&[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<Vec<u8>> for ResponseBuf {
    #[inline]
    fn eq(&self, other: &Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl From<Vec<u8>> for ResponseBuf {
    #[inline]
    fn from(v: Vec<u8>) -> Self {
        Self::from_vec(v)
    }
}

impl From<ResponseBuf> for Vec<u8> {
    #[inline]
    fn from(buf: ResponseBuf) -> Self {
        buf.into_vec()
    }
}
