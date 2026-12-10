//! [`DriverWaker`]: how app-side motion state (queued commands, motion values set from event
//! handlers) asks the frame driver that runs it for its next frame.

use nativeview_engine::{SlotWaker, TickHookWaker};

/// Wake handle of the frame driver running a motion hook: a [`SlotWaker`] from an in-process
/// `SurfaceRuntime`, or the [`TickHookWaker`] a native host's runtime hands an app-registered
/// hook ([`crate::install_tick_hooks`]).
#[derive(Debug, Clone)]
pub enum DriverWaker {
    /// In-process `SurfaceRuntime` slot.
    Slot(SlotWaker),
    /// Runtime slot of a hook registered over the C ABI; valid until that hook is dropped, so its
    /// owner unbinds it before then.
    Hook(TickHookWaker),
}

impl DriverWaker {
    /// Schedules the driver's next frame.
    #[inline]
    pub fn wake(&self) {
        match self {
            Self::Slot(w) => w.wake(),
            Self::Hook(w) => w.wake(),
        }
    }
}

impl From<SlotWaker> for DriverWaker {
    #[inline]
    fn from(waker: SlotWaker) -> Self {
        Self::Slot(waker)
    }
}

impl From<TickHookWaker> for DriverWaker {
    #[inline]
    fn from(waker: TickHookWaker) -> Self {
        Self::Hook(waker)
    }
}
