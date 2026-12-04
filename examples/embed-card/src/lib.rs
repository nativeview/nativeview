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

use nativeview_abi::{NodeId, NvIntrinsicSize, NvSizeConstraints, SurfaceId, TimestampUs};
use nativeview_app::{HostEventEmitter, HostProps, ReactiveAppSpec, ReactiveSurfaceApp};
use nativeview_engine::NvApp;
use nativeview_reactive::{ScopeId, Signal, in_scope, provide_context, try_use_context};
use nativeview_view::ReactiveSurface;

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

/// [`ReactiveAppSpec`] wiring [`EmbedCardView`] with intrinsic card measurement.
pub struct EmbedCardAppSpec;

impl ReactiveAppSpec for EmbedCardAppSpec {
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
        let surface = ReactiveSurface::new(surface_id, EmbedCardView::new);
        surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                provide_context(EmbedCardState {
                    count: Signal::new(0),
                    last_host_count: Arc::new(AtomicI32::new(0)),
                });
            });
        });
        surface
    }

    fn on_props_changed(surface: &mut ReactiveSurface, host_props: &HostProps) {
        let next_count = host_props
            .decode_bin(EmbedCardProps::decode_props_bin)
            .map(|p| p.count)
            .unwrap_or(0);
        surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                if let Some(state) = try_use_context::<EmbedCardState>()
                    && state.last_host_count.swap(next_count, Ordering::AcqRel) != next_count
                {
                    state.count.set(next_count);
                }
            });
        });
    }

    fn on_command(surface: &mut ReactiveSurface, name: &str, _payload: &[u8]) -> bool {
        if name != "reset_count" && name != "resetCount" {
            return false;
        }
        surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                if let Some(state) = try_use_context::<EmbedCardState>() {
                    state.count.set(0);
                }
                if let Some(em) = try_use_context::<HostEventEmitter>() {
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
        });
        true
    }

    fn measure(surface: &mut ReactiveSurface, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        let props = surface
            .run_in_runtime(|| {
                in_scope(ScopeId::ROOT, || {
                    try_use_context::<HostProps>()
                        .and_then(|hp| hp.decode_bin(EmbedCardProps::decode_props_bin).ok())
                })
            })
            .unwrap_or_default();
        let rows = if props.tags.is_empty() {
            0.0
        } else {
            1.0 + ((props.tags.len() - 1) / 3) as f32
        };
        let pref_h = BASE_CARD_HEIGHT + rows * TAGS_ROW_HEIGHT;
        NvIntrinsicSize {
            width: clamp_axis(INTRINSIC_CARD_WIDTH, constraints.min_w, constraints.max_w),
            height: clamp_axis(pref_h, constraints.min_h, constraints.max_h),
        }
    }
}

/// Host-agnostic `NvApp` implementation exported by `libembed_card.{dylib,so,dll,a}`.
pub type EmbedCardNvApp = ReactiveSurfaceApp<EmbedCardAppSpec>;

/// Constructs a standalone [`EmbedCardNvApp`] for static hosts and headless integration tests.
#[must_use]
pub fn create_embed_card_app(surface_id: SurfaceId) -> EmbedCardNvApp {
    EmbedCardNvApp::create(surface_id)
}

#[cfg(all(feature = "cdylib-export", not(target_arch = "wasm32")))]
mod cdylib_export {
    nativeview_engine::export_nv_app!(super::EmbedCardNvApp);
}
