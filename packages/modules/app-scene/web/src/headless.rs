//! SSR / headless browser realization: no `window`. Progress is a no-op and other operations return `Unsupported`.

use nativeview_abi::NvModStatus;
use nativeview_app_scene::spec::AppSceneBackend as Browser;
use nativeview_app_scene::{
    AppPresence, AppSceneCapabilities, DisplayInfo, FlyoutReanchorSpec, SceneState, ScreenRect,
    SurfaceOpenSpec,
};

/// Browser realization of a host without a DOM (SSR, native tests of web hosts): reports no
/// capabilities and realizes nothing, without panicking.
#[derive(Debug, Default, Clone, Copy)]
pub struct HeadlessBrowser;

const NONE: AppSceneCapabilities = AppSceneCapabilities {
    supports_multi_surface: false,
    supports_accessory_mode: false,
    supports_anchored_flyout: false,
    supports_status_item_anchor: false,
    supports_global_positioning: false,
    supports_sheet: false,
    supports_pip: false,
    supports_backdrop_material: false,
    supports_app_badge: false,
    reserved0: 0,
    reserved1: 0,
    reserved2: 0,
};

impl Browser for HeadlessBrowser {
    fn capabilities(&self) -> Result<AppSceneCapabilities, NvModStatus> {
        Ok(NONE)
    }
    fn set_app_presence(&self, _presence: AppPresence) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_app_badge(&self, _label: Option<String>) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_app_progress(&self, _progress: nativeview_app_scene::AppProgress) -> Result<(), NvModStatus> {
        Ok(())
    }

    fn request_app_quit(&self) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn open_surface(&self, _spec: SurfaceOpenSpec) -> Result<u32, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn toggle_surface(&self, _spec: SurfaceOpenSpec) -> Result<Option<u32>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn close_surface(&self, _surface_id: u32, _force: bool) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn focus_surface(&self, _surface_id: u32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_surface_title(&self, _surface_id: u32, _title: &str) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_surface_bounds(&self, _surface_id: u32, _bounds: ScreenRect) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn set_surface_state(&self, _surface_id: u32, _state: SceneState) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn reanchor_flyout(&self, _spec: FlyoutReanchorSpec) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn respond_close_request(&self, _surface_id: u32, _allow: bool) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn list_displays(&self) -> Result<Vec<DisplayInfo>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
}
