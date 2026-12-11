//! DevTools component provenance helpers of [`ReactiveSurface`] (`feature = "devtools"`).

use crate::devtools::ComponentTrace;

use super::ReactiveSurface;

impl ReactiveSurface {
    /// Borrows the surface's [`ComponentTrace`] provenance index, if active.
    #[inline]
    pub fn component_trace(&self) -> Option<&ComponentTrace> {
        self.component_trace.as_deref()
    }

    /// Enables or disables component provenance tracking on this surface.
    pub fn set_component_trace_enabled(&mut self, enabled: bool) {
        if enabled {
            if self.component_trace.is_none() {
                self.component_trace = Some(Box::new(ComponentTrace::new()));
            }
        } else {
            self.component_trace = None;
        }
    }
}
