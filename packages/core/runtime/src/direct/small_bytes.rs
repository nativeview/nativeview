//! Small-buffer-optimized byte storage (`SmallBytes<N>`) for Direct-First completions and push
//! events: payloads up to `N` bytes (default `64`) stay inline on the stack/ring with **zero heap
//! allocations**, spilling to refcounted `Arc<[u8]>` so multi-surface fan-out and retained replay
//! share large buffers with O(1) clones and zero extra copies.

use core::fmt;
use core::ops::Deref;
use std::sync::Arc;

/// Inline-first byte container: stores up to `N` bytes inline (0 heap allocations) and spills to
/// `Arc<[u8]>` when `len > N` (1 allocation, zero-copy `Clone`).
#[derive(Clone)]
pub struct SmallBytes<const N: usize = 64> {
    inner: SmallBytesInner<N>,
}

#[derive(Clone)]
enum SmallBytesInner<const N: usize> {
    Inline { count: u8, data: [u8; N] },
    Heap(Arc<[u8]>),
}

impl<const N: usize> SmallBytes<N> {
    /// Empty inline buffer (zero allocations).
    pub const EMPTY: Self = Self {
        inner: SmallBytesInner::Inline {
            count: 0,
            data: [0u8; N],
        },
    };

    /// Copies `bytes` inline when `bytes.len() <= N`, otherwise into one shared `Arc<[u8]>`.
    #[inline]
    pub fn from_slice(bytes: &[u8]) -> Self {
        const {
            assert!(N <= u8::MAX as usize, "SmallBytes inline capacity must fit u8");
        }
        if bytes.len() <= N {
            let mut data = [0u8; N];
            data[..bytes.len()].copy_from_slice(bytes);
            Self {
                inner: SmallBytesInner::Inline {
                    count: bytes.len() as u8,
                    data,
                },
            }
        } else {
            Self {
                inner: SmallBytesInner::Heap(Arc::from(bytes)),
            }
        }
    }

    /// Borrows the stored bytes as a contiguous slice.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.inner {
            SmallBytesInner::Inline { count, data } => &data[..usize::from(*count)],
            SmallBytesInner::Heap(shared) => shared,
        }
    }

    /// Returns the number of stored bytes.
    #[inline]
    pub fn len(&self) -> usize {
        match &self.inner {
            SmallBytesInner::Inline { count, .. } => usize::from(*count),
            SmallBytesInner::Heap(shared) => shared.len(),
        }
    }

    /// Returns `true` if zero bytes are stored.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns `true` when stored inline without a heap allocation.
    #[inline]
    pub const fn is_inline(&self) -> bool {
        matches!(self.inner, SmallBytesInner::Inline { .. })
    }
}

impl<const N: usize> Default for SmallBytes<N> {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl<const N: usize> Deref for SmallBytes<N> {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl<const N: usize> AsRef<[u8]> for SmallBytes<N> {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl<const N: usize> PartialEq for SmallBytes<N> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> Eq for SmallBytes<N> {}

impl<const N: usize> fmt::Debug for SmallBytes<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmallBytes")
            .field("inline", &self.is_inline())
            .field("len", &self.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::SmallBytes;

    #[test]
    fn inline_boundary_and_arc_spill_zero_copy_clone() {
        let empty = SmallBytes::<64>::from_slice(&[]);
        assert!(empty.is_inline());
        assert!(empty.is_empty());

        let exact = [0xABu8; 64];
        let inline = SmallBytes::<64>::from_slice(&exact);
        assert!(inline.is_inline());
        assert_eq!(inline.as_slice(), &exact);

        let spilled = SmallBytes::<64>::from_slice(&[0xCDu8; 65]);
        assert!(!spilled.is_inline());
        let cloned = spilled.clone();
        assert_eq!(spilled.as_slice().as_ptr(), cloned.as_slice().as_ptr());
        assert_eq!(cloned.as_slice(), &[0xCDu8; 65]);
    }
}
