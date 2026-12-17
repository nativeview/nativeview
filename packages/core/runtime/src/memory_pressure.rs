//! Lock-free cross-thread bridge forwarding [`nativeview_resources::MemoryPressureHub`]
//! broadcasts onto a surface's owner thread.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use nativeview_abi::MemoryPressureLevel;
use nativeview_resources::{MemoryTrimOutcome, MemoryTrimParticipant};

use crate::wake::WakeBridge;

/// Lock-free cross-thread bridge forwarding [`nativeview_resources::MemoryPressureHub`]
/// broadcasts onto a surface's owner thread via an atomic pending severity level and [`WakeBridge`].
pub(crate) struct SurfaceMemoryPressureSink {
    pending: AtomicU8,
    wake: Arc<WakeBridge>,
}

impl SurfaceMemoryPressureSink {
    pub(crate) fn new(wake: Arc<WakeBridge>) -> Self {
        Self {
            pending: AtomicU8::new(0),
            wake,
        }
    }

    #[inline]
    pub(crate) fn take_pending(&self) -> Option<MemoryPressureLevel> {
        let raw = self.pending.swap(0, Ordering::AcqRel);
        if raw == 0 {
            None
        } else {
            MemoryPressureLevel::try_from_u8(raw - 1)
        }
    }
}

impl MemoryTrimParticipant for SurfaceMemoryPressureSink {
    fn name(&self) -> &'static str {
        "surface-ui-bridge"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        let encoded = (level as u8).saturating_add(1);
        self.pending.fetch_max(encoded, Ordering::AcqRel);
        self.wake.trigger();
        MemoryTrimOutcome::default()
    }
}
