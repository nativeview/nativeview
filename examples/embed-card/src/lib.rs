//! Shared embeddable NVE component crate demonstrating the full Option A contract:
//! `#[nve_hybrid_spec]` + `#[nve_hybrid_view]`, `NveApp` + `export_nve_app!` for native hosts
//! (iOS RN Fabric / NitroUI, Android RN Fabric / NitroUI, macOS/Linux/Windows), and
//! `wasm-bindgen` `mount_nve_component` for Web (`--features web`).

pub mod spec;
mod ui;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nve_abi::{NveIntrinsicSize, NveSizeConstraints, SurfaceId};
use nve_dioxus::{DioxusAppSpec, DioxusSurface, DioxusSurfaceApp, HostProps};
use nve_engine::NveApp;

pub use spec::{
    CardBadge, EmbedCardOnIncrementEvent, EmbedCardOnTagSelectEvent, EmbedCardProps, ThemeTone,
};
pub use ui::EmbedCardView;

const INTRINSIC_CARD_WIDTH: f32 = 340.0;
const BASE_CARD_HEIGHT: f32 = 136.0;
const TAGS_ROW_HEIGHT: f32 = 36.0;

fn clamp_axis(preferred: f32, min: f32, max: f32) -> f32 {
    let lo = if min.is_finite() && min > 0.0 { min } else { 0.0 };
    let hi = if max.is_finite() && max > 0.0 { max.max(lo) } else { f32::INFINITY };
    preferred.clamp(lo, hi)
}

/// [`DioxusAppSpec`] wiring [`EmbedCardView`] with intrinsic card measurement.
pub struct EmbedCardAppSpec;

impl DioxusAppSpec for EmbedCardAppSpec {
    fn create_surface(surface_id: SurfaceId) -> DioxusSurface {
        DioxusSurface::new(surface_id, EmbedCardView)
    }

    fn measure(surface: &mut DioxusSurface, constraints: NveSizeConstraints) -> NveIntrinsicSize {
        let props = surface
            .in_root_scope(dioxus_core::try_consume_context::<HostProps>)
            .and_then(|hp| hp.decode_view_props(EmbedCardProps::decode_props).ok())
            .unwrap_or_default();
        let rows = if props.tags.is_empty() { 0.0 } else { 1.0 + ((props.tags.len() - 1) / 3) as f32 };
        let pref_h = BASE_CARD_HEIGHT + rows * TAGS_ROW_HEIGHT;
        NveIntrinsicSize {
            width: clamp_axis(INTRINSIC_CARD_WIDTH, constraints.min_w, constraints.max_w),
            height: clamp_axis(pref_h, constraints.min_h, constraints.max_h),
        }
    }
}

/// Host-agnostic `NveApp` implementation exported by `libembed_card.{dylib,so,dll,a}`.
pub type EmbedCardNveApp = DioxusSurfaceApp<EmbedCardAppSpec>;

/// Constructs a standalone [`EmbedCardNveApp`] for static hosts and headless integration tests.
#[must_use]
pub fn create_embed_card_app(surface_id: SurfaceId) -> EmbedCardNveApp {
    EmbedCardNveApp::create(surface_id)
}

#[cfg(all(feature = "cdylib-export", not(target_arch = "wasm32")))]
mod cdylib_export {
    nve_engine::export_nve_app!(super::EmbedCardNveApp);
}
