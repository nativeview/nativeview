//! The CRM of [`nativeview_demos`] as an app of its own. It has the whole window, on phones as on computers.

use nativeview_abi::SurfaceId;
use nativeview_app::{ReactiveAppSpec, ReactiveSurfaceApp};
use nativeview_engine::TickHookRegistrar;
use nativeview_motion::MotionValues;
use nativeview_ui::UiProvider;
use nativeview_view::ReactiveSurface;

/// The CRM in a window.
pub struct Crm;

impl ReactiveAppSpec for Crm {
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
        ReactiveSurface::new(surface_id, || {
            nativeview_motion::value::provide_motion_values(MotionValues::global());
            UiProvider::builder().children(nativeview_demos::demos::crm::view()).build()
        })
    }

    fn install_tick_hooks(_: &mut ReactiveSurface, hooks: &mut TickHookRegistrar<'_>) {
        let _ = nativeview_motion::install_tick_hooks(hooks, MotionValues::global());
    }
}

/// What native hosts load.
pub type CrmApp = ReactiveSurfaceApp<Crm>;

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(CrmApp);

#[cfg(target_arch = "wasm32")]
nativeview_engine::export_nv_wasm_app!(CrmApp);
