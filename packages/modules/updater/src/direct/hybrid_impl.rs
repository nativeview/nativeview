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
pub(crate) fn spawn_off_thread_with<T, F, C, S>(name: &'static str, work: F, on_done: C, spawner: S)
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, NvModStatus> + Send + 'static,
    C: FnOnce(Result<T, NvModStatus>) + Send + 'static,
    S: FnOnce(String, Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()>,
{
    let done_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(on_done)));
    let worker_done = std::sync::Arc::clone(&done_slot);
    let task: Box<dyn FnOnce() + Send + 'static> = Box::new(move || {
        let res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
            Ok(r) => r,
            Err(_) => Err(NvModStatus::InternalError),
        };
        if let Some(cb) = worker_done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            cb(res);
        }
    });
    if spawner(name.to_owned(), task).is_err()
        && let Some(cb) = done_slot.lock().unwrap_or_else(|e| e.into_inner()).take()
    {
        cb(Err(NvModStatus::InternalError));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_off_thread<T, F, C>(name: &'static str, work: F, on_done: C)
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, NvModStatus> + Send + 'static,
    C: FnOnce(Result<T, NvModStatus>) + Send + 'static,
{
    spawn_off_thread_with(name, work, on_done, |thread_name, task| {
        std::thread::Builder::new()
            .name(thread_name)
            .spawn(task)
            .map(|_| ())
    });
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn spawn_failure_always_completes_on_done_with_internal_error() {
        let got: Arc<Mutex<Option<Result<u32, NvModStatus>>>> = Arc::new(Mutex::new(None));
        let got_cb = Arc::clone(&got);
        spawn_off_thread_with(
            "nv-test-fail",
            || Ok(42u32),
            move |res| {
                *got_cb.lock().unwrap() = Some(res);
            },
            |_name, _task| Err(std::io::Error::other("EAGAIN: thread limit")),
        );
        assert_eq!(*got.lock().unwrap(), Some(Err(NvModStatus::InternalError)));
    }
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
