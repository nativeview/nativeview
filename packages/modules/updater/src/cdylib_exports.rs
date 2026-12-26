//! Loadable per-module `cdylib` Direct-FFI exports for `nativeview-updater`.
//!
//! Uses the shared production engine factory (`build_production_engine_or_failed`) rather than an
//! empty `DirectUpdaterEngine::default()`.

#[cfg(not(target_arch = "wasm32"))]
mod native_exports {
    use std::sync::Arc;

    use nativeview_abi::{NvModStatus, RustServiceHandle};

    use crate::config::build_production_engine_or_failed;
    use crate::direct::DirectUpdaterEngine;
    use crate::runtime_service::updater_runtime_service;
    use crate::spec::{
        ActiveSlotInfo, ApplyMode, UpdateCheckOptions, UpdateInfo, UpdateStateEvent, UpdaterHybrid,
    };

    fn build_runtime_handle() -> RustServiceHandle {
        updater_runtime_service()
    }

    nativeview_abi::export_rust_module_runtime!(
        register = nv_mod_updater_register_runtime,
        unregister = nv_mod_updater_unregister_runtime,
        reregister = nv_mod_updater_reregister_runtime,
        factory = build_runtime_handle,
    );

    /// Direct-FFI updater service exported via `export_updater_direct!`.
    pub struct NativeUpdaterService(Arc<DirectUpdaterEngine>);

    impl Default for NativeUpdaterService {
        fn default() -> Self {
            Self(build_production_engine_or_failed())
        }
    }

    impl UpdaterHybrid for NativeUpdaterService {
        fn current_state(&mut self) -> Result<UpdateStateEvent, NvModStatus> {
            (&*self.0).current_state()
        }

        fn check(
            &mut self,
            request_id: u64,
            options: UpdateCheckOptions,
            on_done: impl FnOnce(Result<Option<UpdateInfo>, NvModStatus>) + Send + 'static,
        ) {
            (&*self.0).check(request_id, options, on_done);
        }

        fn download(
            &mut self,
            request_id: u64,
            update_id: &str,
            on_done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static,
        ) {
            (&*self.0).download(request_id, update_id, on_done);
        }

        fn cancel_download(&mut self, update_id: &str) -> Result<(), NvModStatus> {
            (&*self.0).cancel_download(update_id)
        }

        fn apply(
            &mut self,
            request_id: u64,
            update_id: &str,
            mode: ApplyMode,
            on_done: impl FnOnce(Result<UpdateStateEvent, NvModStatus>) + Send + 'static,
        ) {
            (&*self.0).apply(request_id, update_id, mode, on_done);
        }

        fn mark_healthy(&mut self) -> Result<ActiveSlotInfo, NvModStatus> {
            (&*self.0).mark_healthy()
        }

        fn rollback(&mut self, reason: Option<String>) -> Result<ActiveSlotInfo, NvModStatus> {
            (&*self.0).rollback(reason)
        }
    }

    export_updater_direct!(NativeUpdaterService);
}
