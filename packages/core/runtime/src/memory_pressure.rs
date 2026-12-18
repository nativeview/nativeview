//! Lock-free cross-thread bridge forwarding [`nativeview_resources::MemoryPressureHub`]
//! broadcasts onto a surface's owner thread.

use std::sync::Arc;

use nativeview_abi::{MemoryPressureLevel, PendingMemoryPressure};
use nativeview_resources::{MemoryTrimOutcome, MemoryTrimParticipant};

use crate::wake::WakeBridge;

/// Lock-free cross-thread bridge forwarding [`nativeview_resources::MemoryPressureHub`]
/// broadcasts onto a surface's owner thread via an atomic pending severity level and [`WakeBridge`].
pub(crate) struct SurfaceMemoryPressureSink {
    pending: PendingMemoryPressure,
    wake: Arc<WakeBridge>,
}

impl SurfaceMemoryPressureSink {
    pub(crate) fn new(wake: Arc<WakeBridge>) -> Self {
        Self {
            pending: PendingMemoryPressure::new(),
            wake,
        }
    }

    #[inline]
    pub(crate) fn take_pending(&self) -> Option<MemoryPressureLevel> {
        self.pending.take()
    }
}

impl MemoryTrimParticipant for SurfaceMemoryPressureSink {
    fn name(&self) -> &'static str {
        "surface-ui-bridge"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        self.pending.raise(level);
        self.wake.trigger();
        MemoryTrimOutcome::default()
    }
}
