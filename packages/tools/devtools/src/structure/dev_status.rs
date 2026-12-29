//! Live `HotPatchMsg::DevStatus` polling, verification pill state, and rollback banner handling.

use std::rc::Rc;

use nativeview_abi::DurationUs;
use nativeview_reactive::untrack;
use nativeview_view::{FrameJob, FrameRank, FrameShare, FrameStep, MountCx, register_frame_job};

use crate::state::DevToolsState;

const DEV_STATUS_POLL_INTERVAL_MS: u32 = 250;

struct DevStatusPollJob {
    state: DevToolsState,
}

impl FrameJob for DevStatusPollJob {
    fn rank(&self) -> FrameRank {
        FrameRank::Background
    }

    fn share(&self) -> FrameShare {
        FrameShare {
            budget_us: DurationUs(500),
            max_steps: 1,
        }
    }

    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        self.state.poll_dev_statuses_once();
        if let Some(handle) = untrack(|| self.state.source.structure.dev_status_job.get()) {
            handle.request_after(DEV_STATUS_POLL_INTERVAL_MS);
        }
        FrameStep::Done
    }
}

impl DevToolsState {
    pub(crate) fn has_dev_status_channel(&self) -> bool {
        let cb = self.callbacks();
        cb.has_dev_status_channel || cb.poll_dev_statuses.is_some()
    }

    pub(crate) fn poll_dev_statuses_once(&self) {
        if let Some(poller) = self.callbacks().poll_dev_statuses.as_ref() {
            for msg in poller() {
                self.report_dev_status(&msg, false);
            }
        }
    }

    /// Registers surface-scoped frame jobs for stationary hover-expand and remote `DevStatus` polling.
    pub(crate) fn install_structure_frame_jobs(&self) {
        self.install_hover_expand_job();
        if self.callbacks().poll_dev_statuses.is_some()
            && let Some(handle) = register_frame_job(DevStatusPollJob {
                state: self.clone(),
            })
        {
            handle.request_after(DEV_STATUS_POLL_INTERVAL_MS);
            self.source
                .structure
                .dev_status_job
                .set(Some(Rc::new(handle)));
        }
    }

    /// Reports a background verification or rollback status from `nv dev` (`HotPatchMsg::DevStatus`).
    pub fn report_dev_status(&self, message: &str, is_error: bool) {
        let trimmed = message.trim();
        let has = |needle: &str| nativeview_abi::contains_ignore_ascii_case(trimmed, needle);
        let is_rollback = has("rolled back") || has("rollback");
        let detected_error = is_error
            || is_rollback
            || has("check failed")
            || has("build failed")
            || has("failed:");
        if detected_error {
            self.source.structure.verifying.set(false);
            self.status_note.set(None);
            self.source
                .structure
                .rollback_banner
                .set(Some(trimmed.to_owned()));
            self.status_error.set(Some(trimmed.to_owned()));
            if is_rollback {
                self.refresh();
            }
            return;
        }
        if trimmed.is_empty()
            || has("passed")
            || has("verified")
            || has("ready")
            || trimmed.eq_ignore_ascii_case("ok")
        {
            self.source.structure.verifying.set(false);
            if has("passed") || has("verified") || trimmed.eq_ignore_ascii_case("ok") {
                self.source.structure.rollback_banner.set(None);
                self.status_note.set(None);
            }
        } else if has("verif") || has("check") || has("build") {
            self.source.structure.verifying.set(true);
            // The action strip already renders the calm `"Verifying…"` pill, so do not
            // duplicate transient verification messages into the Inspector's green status banner.
            return;
        }
        if !trimmed.is_empty()
            && !has("passed")
            && !has("verified")
            && !trimmed.eq_ignore_ascii_case("ok")
        {
            self.status_note.set(Some(trimmed.to_owned()));
        }
    }

    /// Dismisses the structural rollback/error explanation banner.
    pub fn dismiss_rollback_banner(&self) {
        self.source.structure.rollback_banner.set(None);
    }

    /// Current rollback/error banner message, if any.
    pub fn rollback_banner(&self) -> Option<String> {
        self.source.structure.rollback_banner.get()
    }

    /// Whether a background structural verification or rebuild is active.
    pub fn is_verifying(&self) -> bool {
        self.source.structure.verifying.get()
    }
}
