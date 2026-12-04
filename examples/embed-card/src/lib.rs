//! Shared embeddable NV component crate demonstrating the full Option A contract:
//! `#[nativeview_hybrid_spec]` + `#[nv_hybrid_view]`, `NvApp` + `export_nv_app!` for native hosts
//! (iOS RN Fabric / NitroUI, Android RN Fabric / NitroUI, macOS/Linux/Windows), and
//! `wasm-bindgen` `mount_nv_component` for Web (`--features web`).

pub mod spec;
mod ui;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use dioxus_core::ScopeId;
use dioxus_signals::{Signal, WritableExt};
use nativeview_abi::{NodeId, NvIntrinsicSize, NvSizeConstraints, SurfaceId, TimestampUs};
use nativeview_dioxus::{DioxusAppSpec, DioxusSurface, DioxusSurfaceApp, HostEventEmitter, HostProps};
use nativeview_engine::NvApp;

pub use spec::{
    CardBadge, EmbedCardOnIncrementEvent, EmbedCardOnTagSelectEvent, EmbedCardProps, ThemeTone,
    emit_embed_card_on_increment,
};
pub use ui::EmbedCardView;

/// Root-scoped reactive counter state updated outside render by [`EmbedCardAppSpec`].
#[derive(Clone)]
pub(crate) struct EmbedCardState {
    pub count: Signal<i32>,
    last_host_count: Arc<AtomicI32>,
}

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
        let mut surface = DioxusSurface::new(surface_id, EmbedCardView);
        surface.in_root_scope(|| {
            dioxus_core::provide_context(EmbedCardState {
                count: Signal::new_in_scope(0, ScopeId::ROOT),
                last_host_count: Arc::new(AtomicI32::new(0)),
            });
        });
        surface
    }

    fn on_props_changed(surface: &mut DioxusSurface, host_props: &HostProps) {
        let next_count = host_props
            .decode_bin(EmbedCardProps::decode_props_bin)
            .map(|p| p.count)
            .unwrap_or(0);
        surface.in_root_scope(|| {
            if let Some(mut state) = dioxus_core::try_consume_context::<EmbedCardState>()
                && state.last_host_count.swap(next_count, Ordering::AcqRel) != next_count
            {
                state.count.set(next_count);
            }
        });
    }

    fn on_command(surface: &mut DioxusSurface, name: &str, _payload: &[u8]) -> bool {
        if name != "reset_count" && name != "resetCount" {
            return false;
        }
        surface.in_root_scope(|| {
            if let Some(mut state) = dioxus_core::try_consume_context::<EmbedCardState>() {
                state.count.set(0);
            }
            if let Some(em) = dioxus_core::try_consume_context::<HostEventEmitter>() {
                em.with_batch(|buf| {
                    let _ = emit_embed_card_on_increment(
                        SurfaceId::ROOT,
                        NodeId::ROOT,
                        TimestampUs(0),
                        0,
                        "reset".to_owned(),
                        buf,
                    );
                });
            }
        });
        true
    }

    fn measure(surface: &mut DioxusSurface, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        let props = surface
            .in_root_scope(dioxus_core::try_consume_context::<HostProps>)
            .and_then(|hp| hp.decode_bin(EmbedCardProps::decode_props_bin).ok())
            .unwrap_or_default();
        let rows = if props.tags.is_empty() { 0.0 } else { 1.0 + ((props.tags.len() - 1) / 3) as f32 };
        let pref_h = BASE_CARD_HEIGHT + rows * TAGS_ROW_HEIGHT;
        NvIntrinsicSize {
            width: clamp_axis(INTRINSIC_CARD_WIDTH, constraints.min_w, constraints.max_w),
            height: clamp_axis(pref_h, constraints.min_h, constraints.max_h),
        }
    }
}

/// Host-agnostic `NvApp` implementation exported by `libembed_card.{dylib,so,dll,a}`.
pub type EmbedCardNvApp = DioxusSurfaceApp<EmbedCardAppSpec>;

/// Constructs a standalone [`EmbedCardNvApp`] for static hosts and headless integration tests.
#[must_use]
pub fn create_embed_card_app(surface_id: SurfaceId) -> EmbedCardNvApp {
    EmbedCardNvApp::create(surface_id)
}

#[cfg(all(feature = "cdylib-export", not(target_arch = "wasm32")))]
mod cdylib_export {
    nativeview_engine::export_nv_app!(super::EmbedCardNvApp);
}
