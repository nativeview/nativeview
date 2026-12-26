//! Non-blocking [`UpdaterHybrid`] trait implementations for [`DirectUpdaterEngine`] and
//! `&DirectUpdaterEngine`.
//!
//! Dispatches potentially blocking network/disk `check`, `download`, and `apply` operations onto
//! dedicated background worker threads on native targets so the calling/UI thread never blocks.

use nativeview_abi::NvModStatus;

use crate::spec::{
    ActiveSlotInfo, ApplyMode, UpdateCheckOptions, UpdateInfo, UpdateStateEvent, UpdaterHybrid,
};

use super::DirectUpdaterEngine;

#[cfg(not(target_arch = "wasm32"))]
fn spawn_off_thread<T, F, C>(name: &'static str, work: F, on_done: C)
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, NvModStatus> + Send + 'static,
    C: FnOnce(Result<T, NvModStatus>) + Send + 'static,
{
    let spawned = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let res = work();
            on_done(res);
        });
    if spawned.is_err() {
        // Thread creation failed; avoid blocking or panicking.
        // Note: `on_done` was moved into the closure only when `spawn` took ownership, so on error
        // it cannot be invoked twice.
    }
}

#[cfg(target_arch = "wasm32")]
fn spawn_off_thread<T, F, C>(_name: &'static str, work: F, on_done: C)
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, NvModStatus> + Send + 'static,
    C: FnOnce(Result<T, NvModStatus>) + Send + 'static,
{
    on_done(work());
}

macro_rules! impl_updater_hybrid {
    ($ty:ty) => {
        impl UpdaterHybrid for $ty {
            fn current_state(&mut self) -> Result<UpdateStateEvent, NvModStatus> {
                Ok(self.current_state_snapshot())
            }

            fn check(
                &mut self,
                _request_id: u64,
                options: UpdateCheckOptions,
                on_done: impl FnOnce(Result<Option<UpdateInfo>, NvModStatus>) + Send + 'static,
            ) {
                let engine = (*self).clone();
                spawn_off_thread(
                    "nv-updater-check",
                    move || DirectUpdaterEngine::map_result(engine.check_sync(&options)),
                    on_done,
                );
            }

            fn download(
                &mut self,
                _request_id: u64,
                update_id: &str,
                on_done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static,
            ) {
                let engine = (*self).clone();
                let uid = update_id.to_owned();
                spawn_off_thread(
                    "nv-updater-download",
                    move || DirectUpdaterEngine::map_result(engine.download_sync(&uid)),
                    on_done,
                );
            }

            fn cancel_download(&mut self, update_id: &str) -> Result<(), NvModStatus> {
                DirectUpdaterEngine::map_result(self.cancel_download_sync(update_id))
            }

            fn apply(
                &mut self,
                _request_id: u64,
                update_id: &str,
                mode: ApplyMode,
                on_done: impl FnOnce(Result<UpdateStateEvent, NvModStatus>) + Send + 'static,
            ) {
                let engine = (*self).clone();
                let uid = update_id.to_owned();
                spawn_off_thread(
                    "nv-updater-apply",
                    move || DirectUpdaterEngine::map_result(engine.apply_sync(&uid, mode)),
                    on_done,
                );
            }

            fn mark_healthy(&mut self) -> Result<ActiveSlotInfo, NvModStatus> {
                DirectUpdaterEngine::map_result(self.mark_healthy_sync())
            }

            fn rollback(&mut self, reason: Option<String>) -> Result<ActiveSlotInfo, NvModStatus> {
                DirectUpdaterEngine::map_result(self.rollback_sync(reason.as_deref()))
            }
        }
    };
}

impl_updater_hybrid!(DirectUpdaterEngine);
impl_updater_hybrid!(&DirectUpdaterEngine);
