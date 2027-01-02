//! Bounded off-thread guest preparation. Surface attachment stays on the owner thread.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_guest_wasm::{
    LoadedGuestBundle, ManifestLoader, NormalizedTargetUrl, OriginId, PermissionStore, WasmGuestApp, WasmGuestLimits,
};
use nativeview_reactive::SharedSignal;
use nativeview_resources::{
    ResourceGeneration, ResourceWorkerConfig, ResourceWorkerJob, ResourceWorkerPool,
};
use nv_runtime::SurfaceRuntimeRef;

use super::session::prepare_guest;
use super::{
    fire_wake, CompanionController, CompanionError, CompanionMode, ReloadSource, WakeSlot,
};
use crate::ui::create_loading_app;

type PreparedGuest = Result<(LoadedGuestBundle, WasmGuestApp), CompanionError>;

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct Pending {
    url: String,
    canonical_origin: String,
    reload_source: ReloadSource,
    cancelled: CancelOnDrop,
    ready: Option<PreparedGuest>,
}

enum LoadSource {
    Network { url: String, revalidate: bool },
    Preloaded(Box<LoadedGuestBundle>),
}

struct LoadJob {
    source: LoadSource,
    cancelled: Arc<AtomicBool>,
    ready: SharedSignal<bool>,
    primary: SurfaceRuntimeRef,
    limits: WasmGuestLimits,
    allow_local_dev: bool,
    permissions: Arc<PermissionStore>,
    cache_dir: Option<PathBuf>,
}

#[derive(Default)]
struct LoadState {
    generation: u64,
    pending: Option<Pending>,
}

pub(super) struct NetworkLoads {
    state: Arc<Mutex<LoadState>>,
    worker: ResourceWorkerPool<(), LoadJob>,
}

impl NetworkLoads {
    pub(super) fn new(loader: Arc<ManifestLoader>, wake_callback: WakeSlot) -> Self {
        let state = Arc::new(Mutex::new(LoadState::default()));
        let results = Arc::clone(&state);
        let worker = ResourceWorkerPool::new(
            ResourceWorkerConfig {
                name_prefix: "nv-companion-load",
                max_queue_cap: 1,
                worker_count: Some(1),
            },
            move |job: ResourceWorkerJob<(), LoadJob>| {
                let job = job.payload;
                if job.cancelled.load(Ordering::Relaxed) {
                    return false;
                }
                let outcome = nativeview_engine::app::catch_unwind_with(
                    || {
                        let bundle = match job.source {
                            LoadSource::Network { url, revalidate } => {
                                loader.load_for_url_cancellable(&url, &job.cancelled, revalidate)?
                            }
                            LoadSource::Preloaded(bundle) => *bundle,
                        };
                        if job.cancelled.load(Ordering::Relaxed) {
                            return Err(CompanionError::Manifest(nativeview_http::HttpError::Cancelled.to_string()));
                        }
                        let guest = prepare_guest(
                            &bundle,
                            &job.primary,
                            job.limits,
                            job.allow_local_dev,
                            job.permissions,
                            job.cache_dir.as_deref(),
                        )?;
                        Ok((bundle, guest))
                    },
                    |_| (),
                )
                .unwrap_or_else(|()| Err(CompanionError::GuestLoad("guest preparation failed unexpectedly".to_owned())));
                {
                    let mut state = results.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(pending) = state.pending.as_mut().filter(|pending| {
                        Arc::ptr_eq(&pending.cancelled.0, &job.cancelled) && job.primary.is_alive()
                    }) else {
                        return false;
                    };
                    pending.ready = Some(outcome);
                }
                // Signal a visible change to the loading view, wake the surface, and fire any
                // host bridge wake callback immediately so GTK/Windows don't wait for a poll timer.
                job.ready.set(true);
                job.primary.wake();
                fire_wake(&wake_callback);
                false
            },
        );
        Self { state, worker }
    }

    fn enqueue(
        &self,
        url: String,
        canonical_origin: String,
        reload_source: ReloadSource,
        payload: LoadJob,
    ) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.generation = state.generation.wrapping_add(1).max(1);
        let generation = state.generation;
        state.pending = Some(Pending {
            url,
            canonical_origin,
            reload_source,
            cancelled: CancelOnDrop(Arc::clone(&payload.cancelled)),
            ready: None,
        });
        self.worker.enqueue(ResourceWorkerJob {
            key: (),
            generation: ResourceGeneration(generation),
            frame_epoch: generation,
            payload,
        });
    }

    pub(super) fn cancel(&self) -> bool {
        let pending = self.state.lock().unwrap_or_else(|e| e.into_inner()).pending.take();
        pending.is_some()
    }

    fn take_ready(&self) -> Option<(String, String, ReloadSource, PreparedGuest)> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.pending.as_ref()?.ready.as_ref()?;
        let Pending {
            url,
            canonical_origin,
            reload_source,
            ready,
            ..
        } = state.pending.take()?;
        Some((url, canonical_origin, reload_source, ready?))
    }
}

impl Drop for NetworkLoads {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl CompanionController {
    pub(super) fn start_network_load(
        self: &Arc<Self>,
        target: NormalizedTargetUrl,
        revalidate: bool,
    ) -> Result<(), CompanionError> {
        let url = target.full_url.clone();
        let reload_source = ReloadSource::NetworkUrl(url.clone());
        self.start_async_load(
            url.clone(),
            target.canonical_origin,
            reload_source,
            LoadSource::Network { url, revalidate },
        )
    }

    pub(super) fn start_bundle_load(
        self: &Arc<Self>,
        url: String,
        bundle: LoadedGuestBundle,
    ) -> Result<(), CompanionError> {
        let canonical_origin = bundle.canonical_origin.clone();
        let reload_source = ReloadSource::InMemoryBundle {
            url: url.clone(),
            bundle: Box::new(bundle.clone()),
        };
        self.start_async_load(
            url,
            canonical_origin,
            reload_source,
            LoadSource::Preloaded(Box::new(bundle)),
        )
    }

    fn start_async_load(
        self: &Arc<Self>,
        url: String,
        canonical_origin: String,
        reload_source: ReloadSource,
        source: LoadSource,
    ) -> Result<(), CompanionError> {
        let primary = self.primary_ref()?;
        if self.mode() == CompanionMode::Loading(url.clone()) {
            return Ok(());
        }
        let ready = SharedSignal::new(false);
        let loading = create_loading_app(primary.surface_id(), Arc::clone(self), ready.clone());
        primary.attach_app(Box::new(loading))?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.mode = CompanionMode::Loading(url.clone());
            inner.active_telemetry = None;
            inner.reload_source = Some(reload_source.clone());
        }
        self.guest_active.store(false, Ordering::Release);
        self.network_loads.enqueue(
            url,
            canonical_origin,
            reload_source,
            LoadJob {
                source,
                cancelled: Arc::new(AtomicBool::new(false)),
                ready,
                primary,
                limits: self.config.guest_limits,
                allow_local_dev: self.config.allow_local_dev,
                permissions: Arc::clone(&self.permissions),
                cache_dir: self.config.data_root.as_ref().map(|r| r.join("cache")),
            },
        );
        self.bump_revision();
        Ok(())
    }

    pub(super) fn finish_network_load(self: &Arc<Self>) -> Result<bool, CompanionError> {
        let Some((url, canonical_origin, reload, ready)) = self.network_loads.take_ready() else {
            return Ok(false);
        };
        let outcome = ready.and_then(|(bundle, guest)| {
            self.attach_prepared_guest(&url, bundle, reload.clone(), guest)
        });
        if let Err(ref err) = outcome {
            let (title, detail, origin) = if let CompanionError::Manifest(detail) = err {
                ("Unable to Load Origin", detail.clone(), None)
            } else {
                (
                    "Failed to Start App",
                    err.to_string(),
                    Some(OriginId::from_canonical_origin(&canonical_origin)),
                )
            };
            self.enter_error_recovery(
                title,
                detail,
                Some(url),
                origin,
                Some(reload),
                None,
            );
        }
        outcome.map(|()| true)
    }
}
