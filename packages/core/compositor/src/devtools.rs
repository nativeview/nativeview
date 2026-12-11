//! DevTools Timeline animation-inspection helpers on [`CompositorFrameHookList`] (`devtools` feature).

use nativeview_engine::devtools::ActiveAnimationInfo;

use crate::CompositorFrameHookList;

impl CompositorFrameHookList {
    /// Collects live active animations reported by every registered [`crate::CompositorFrameHook`].
    pub fn collect_active_animations(&self) -> Vec<ActiveAnimationInfo> {
        let mut out = Vec::new();
        for (_, hook) in &self.hooks {
            hook.collect_active_animations(&mut out);
        }
        out
    }
}
