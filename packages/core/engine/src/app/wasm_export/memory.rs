//! Memory pressure inside a guest. No system tells a guest that its memory runs out: the host only
//! refuses to grow it, and that ends the guest. So the guest watches its own linear memory.
//!
//! Linear memory never shrinks. What was freed is used again before it grows, so growing means
//! that everything in it is in use, and the views that are kept but not shown are the first to go.

use nativeview_abi::{MemoryPressureLevel, DEFAULT_GUEST_MEMORY_BYTES};

/// Growth above this many bytes asks for half of what can be given back.
const MODERATE_BYTES: usize = DEFAULT_GUEST_MEMORY_BYTES / 8 * 3;
/// Growth above this many bytes asks for all of it. Half of the memory has to be enough for the
/// page that leaves and the one that comes, which exist at the same time.
const CRITICAL_BYTES: usize = DEFAULT_GUEST_MEMORY_BYTES / 2;

/// Notices that linear memory grew, and how serious that is.
#[derive(Debug, Default)]
pub(super) struct MemoryWatch {
    seen: usize,
    pending: Option<MemoryPressureLevel>,
}

impl MemoryWatch {
    /// Compares `bytes` of linear memory with the last call; `true` if memory has to be given back.
    pub(super) fn observe(&mut self, bytes: usize) -> bool {
        if bytes > self.seen {
            self.seen = bytes;
            self.pending = if bytes > CRITICAL_BYTES {
                Some(MemoryPressureLevel::Critical)
            } else if bytes > MODERATE_BYTES {
                Some(MemoryPressureLevel::Moderate)
            } else {
                None
            };
        }
        self.pending.is_some()
    }

    /// The level to pass on to the app, once for each growth.
    pub(super) fn take(&mut self) -> Option<MemoryPressureLevel> {
        self.pending.take()
    }
}

/// Bytes of linear memory of this guest (`0` outside of WebAssembly, where the system watches).
pub(super) fn linear_memory_bytes() -> usize {
    #[cfg(target_arch = "wasm32")]
    {
        core::arch::wasm32::memory_size(0) * 65_536
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_growth_above_the_bounds_raises_pressure() {
        let mut watch = MemoryWatch::default();
        for bytes in [0, 1, MODERATE_BYTES] {
            assert!(!watch.observe(bytes), "{bytes}");
            assert_eq!(watch.take(), None);
        }
        assert!(watch.observe(MODERATE_BYTES + 1));
        assert_eq!(watch.take(), Some(MemoryPressureLevel::Moderate));
        assert!(!watch.observe(MODERATE_BYTES + 1), "the same size again is no growth");
        assert!(watch.observe(CRITICAL_BYTES));
        assert_eq!(watch.take(), Some(MemoryPressureLevel::Moderate));
        assert!(watch.observe(CRITICAL_BYTES + 1));
        assert_eq!(watch.take(), Some(MemoryPressureLevel::Critical));
        assert_eq!(watch.take(), None, "once for each growth");
        assert!(watch.observe(DEFAULT_GUEST_MEMORY_BYTES));
        assert_eq!(watch.take(), Some(MemoryPressureLevel::Critical));
    }

    #[test]
    fn pressure_waits_until_it_is_taken_and_the_highest_wins() {
        let mut watch = MemoryWatch::default();
        assert!(watch.observe(MODERATE_BYTES + 1));
        assert!(watch.observe(MODERATE_BYTES + 1), "still to be given back");
        assert!(watch.observe(CRITICAL_BYTES + 1));
        assert_eq!(watch.take(), Some(MemoryPressureLevel::Critical));
    }
}
