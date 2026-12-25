//! [`UpdaterHybrid`] trait implementations for [`DirectUpdaterEngine`] and `&DirectUpdaterEngine`.

use nativeview_abi::NvModStatus;

use crate::spec::{
    ActiveSlotInfo, ApplyMode, UpdateCheckOptions, UpdateInfo, UpdateStateEvent, UpdaterHybrid,
};

use super::DirectUpdaterEngine;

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
                let res = DirectUpdaterEngine::map_result(self.check_sync(&options));
                on_done(res);
            }

            fn download(
                &mut self,
                _request_id: u64,
                update_id: &str,
                on_done: impl FnOnce(Result<String, NvModStatus>) + Send + 'static,
            ) {
                let res = DirectUpdaterEngine::map_result(self.download_sync(update_id));
                on_done(res);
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
                let res = DirectUpdaterEngine::map_result(self.apply_sync(update_id, mode));
                on_done(res);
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
