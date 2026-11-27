//! Hosted application variant enum (`SessionApp`) for [`crate::session::WebAppSession`].

#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
use nve_abi::{native_events_to_direct, NveEventBatchRef};
use nve_abi::{FrameId, NativeEvent, NveHostCallbacks};
#[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
use nve_dioxus::DioxusSurface;
#[cfg(any(feature = "app-studio", feature = "app-kitchen-sink"))]
use nve_engine::NveApp;
use nve_engine::{BackendApplyStats, BackendError, StoreBackend};
#[cfg(feature = "app-kitchen-sink")]
use nve_example_kitchen_sink::{KitchenSinkModule, KITCHEN_SINK_STATE_VERSION};
#[cfg(feature = "scene-view")]
use nve_store::ChangeSet;
use nve_store::NodeStore;
#[cfg(feature = "app-studio")]
use nve_studio_workspace::{StudioWorkspaceModule, STUDIO_SNAPSHOT_SCHEMA_VERSION};

pub(crate) enum SessionApp {
    #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
    Dioxus(Box<DioxusSurface>),
    #[cfg(feature = "app-studio")]
    Studio(Box<StudioWorkspaceModule>),
    #[cfg(feature = "app-kitchen-sink")]
    KitchenSink(Box<KitchenSinkModule>),
}

impl SessionApp {
    pub(crate) fn app_slug(&self) -> Option<&'static str> {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(_) => None,
            #[cfg(feature = "app-studio")]
            Self::Studio(_) => Some("studio"),
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(_) => Some("kitchen-sink"),
        }
    }

    pub(crate) fn schema_version(&self) -> u32 {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(_) => 1,
            #[cfg(feature = "app-studio")]
            Self::Studio(_) => STUDIO_SNAPSHOT_SCHEMA_VERSION,
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(_) => KITCHEN_SINK_STATE_VERSION,
        }
    }

    pub(crate) fn commit_to_timed<B: StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<(u64, BackendApplyStats), BackendError> {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(surface) => surface.commit_to_timed(frame_id, backend),
            #[cfg(feature = "app-studio")]
            Self::Studio(module) => module.commit_to_timed(frame_id, backend),
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(module) => module.commit_to_timed(frame_id, backend),
        }
    }

    pub(crate) fn store(&self) -> &NodeStore {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(surface) => surface.store(),
            #[cfg(feature = "app-studio")]
            Self::Studio(module) => module.surface().store(),
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(module) => module.surface().store(),
        }
    }

    #[cfg(feature = "dev")]
    pub(crate) fn store_mut(&mut self) -> &mut NodeStore {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(surface) => surface.store_mut(),
            #[cfg(feature = "app-studio")]
            Self::Studio(module) => module.surface_mut().store_mut(),
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(module) => module.surface_mut().store_mut(),
        }
    }

    #[cfg(feature = "scene-view")]
    pub(crate) fn last_changes(&self) -> &ChangeSet {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(surface) => surface.last_changes(),
            #[cfg(feature = "app-studio")]
            Self::Studio(module) => module.surface().last_changes(),
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(module) => module.surface().last_changes(),
        }
    }

    #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
    pub(crate) fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        match self {
            Self::Dioxus(surface) => surface.poll_work(waker),
            #[cfg(feature = "app-studio")]
            Self::Studio(_) => false,
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(_) => false,
        }
    }

    pub(crate) fn dispatch_events(&mut self, events: &[NativeEvent]) -> bool {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(surface) => surface.dispatch_events(events),
            #[cfg(feature = "app-studio")]
            Self::Studio(module) => {
                let mut direct = Vec::with_capacity(events.len());
                native_events_to_direct(events, &mut direct);
                // SAFETY: `direct` borrows directly from `events`, which outlives this call.
                module.dispatch_events(unsafe { NveEventBatchRef::from_slice(&direct) })
            }
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(module) => {
                let mut direct = Vec::with_capacity(events.len());
                native_events_to_direct(events, &mut direct);
                // SAFETY: `direct` borrows directly from `events`, which outlives this call.
                module.dispatch_events(unsafe { NveEventBatchRef::from_slice(&direct) })
            }
        }
    }

    pub(crate) fn snapshot_state(&mut self) -> Option<Vec<u8>> {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(_) => None,
            #[cfg(feature = "app-studio")]
            Self::Studio(module) => Some(module.snapshot_state().to_vec()),
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(module) => Some(module.snapshot_state().to_vec()),
        }
    }

    #[cfg_attr(
        not(any(feature = "app-studio", feature = "app-kitchen-sink")),
        allow(unused_variables)
    )]
    pub(crate) fn try_restore_state(&mut self, bytes: &[u8]) -> bool {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(_) => false,
            #[cfg(feature = "app-studio")]
            Self::Studio(module) => module.try_restore_state(bytes),
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(module) => module.try_restore_state(bytes),
        }
    }

    #[cfg_attr(
        not(any(feature = "app-studio", feature = "app-kitchen-sink")),
        allow(unused_variables)
    )]
    pub(crate) fn bind_host(&mut self, callbacks: Option<NveHostCallbacks>) -> bool {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(_) => false,
            #[cfg(feature = "app-studio")]
            Self::Studio(module) => module.bind_host_sync(callbacks),
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(module) => {
                module.bind_host(callbacks);
                false
            }
        }
    }

    #[cfg_attr(
        not(any(feature = "app-studio", feature = "app-kitchen-sink")),
        allow(unused_variables)
    )]
    pub(crate) fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        match self {
            #[cfg(any(not(target_arch = "wasm32"), feature = "app-issues"))]
            Self::Dioxus(_) => false,
            #[cfg(feature = "app-studio")]
            Self::Studio(module) => module.dispatch_host_events(batch),
            #[cfg(feature = "app-kitchen-sink")]
            Self::KitchenSink(module) => module.dispatch_host_events(batch),
        }
    }
}
