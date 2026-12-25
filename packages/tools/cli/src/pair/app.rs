//! [`PairedApp`] abstraction and [`PairedHotApp`] dynamic `cdylib` implementation for `nv pair`.

use std::borrow::Cow;
use std::path::Path;

use nativeview_abi::{DispatchResult, FrameId, NvMapEntry, SurfaceId, ValidatedEvents};
use nv_runtime::{CoreHostServices, ManagedHotApp};

/// Runtime abstraction over a live NV app hosted by [`crate::pair::PairSession`].
pub(crate) trait PairedApp {
    fn render(&mut self, frame_id: FrameId) -> Cow<'_, [u8]>;
    /// The app's full dispatch outcome. [`PairSession`] renders on [`DispatchResult::is_dirty`]
    /// and never routes the close request: the paired host owns the scene, and the Web pair
    /// client's browser close watchers close the overlay natively, reporting the bridged `close`
    /// upstream ([INV:close-request-single-path]).
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> DispatchResult;
    /// Delivers an `NvHostEventBatch` (the paired host's window state: host environment,
    /// insets), returning `true` when the app must re-render.
    fn dispatch_host_events(&mut self, _batch: &[u8]) -> bool {
        false
    }
    fn set_props(&mut self, _entries: &[NvMapEntry]) -> bool {
        false
    }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }
    fn reload(&mut self, _dylib_path: &Path) -> Result<u64, String> {
        Ok(1)
    }
    fn reload_with_remap(&mut self, dylib_path: &Path, _place_remap: &[u8]) -> Result<u64, String> {
        self.reload(dylib_path)
    }
    fn drain_direct_events(&mut self) -> bool {
        false
    }
}

/// The hot-reloadable `cdylib` behind `nv pair`, on the same managed lifecycle as the retained hosts.
pub(crate) struct PairedHotApp(ManagedHotApp);

impl PairedHotApp {
    pub(crate) fn load(dylib_path: &Path, surface_id: SurfaceId) -> Result<Self, String> {
        let mut app = ManagedHotApp::load(dylib_path, surface_id)
            .map_err(|e| format!("load {}: {e}", dylib_path.display()))?;
        app.bind_host_services(Some(CoreHostServices::new()));
        Ok(Self(app))
    }
}

impl PairedApp for PairedHotApp {
    fn render(&mut self, frame_id: FrameId) -> Cow<'_, [u8]> {
        Cow::Borrowed(self.0.render(frame_id))
    }
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> DispatchResult {
        let dirty = self.0.dispatch_events(events);
        DispatchResult::from_parts(dirty, self.0.take_close_request(), self.0.take_key_outcome())
    }
    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.0.dispatch_host_batch(batch)
    }
    fn set_props(&mut self, entries: &[NvMapEntry]) -> bool {
        self.0.set_props(entries)
    }
    fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        self.0.apply_hot_patch(patch)
    }
    fn reload(&mut self, dylib_path: &Path) -> Result<u64, String> {
        self.reload_with_remap(dylib_path, &[])
    }
    fn reload_with_remap(&mut self, dylib_path: &Path, place_remap: &[u8]) -> Result<u64, String> {
        let surface_id = self.0.surface_id();
        self.0
            .reload_with_generation_remap(dylib_path, surface_id, 0, place_remap)
            .map_err(|e| format!("cdylib hot-swap failed: {e}"))
    }
    fn drain_direct_events(&mut self) -> bool {
        self.0.drain_direct_host_events()
    }
}
