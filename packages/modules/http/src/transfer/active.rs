//! State of a single transfer and the transitions its worker and callers race for.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::spec::{
    HttpTransferState, TransferInfo, TransferProgress, TransferStateEvent,
    push_http_transfer_progress, push_http_transfer_state,
};

use crate::platform::service::TransferService;

use super::journal::{Journal, Record};
use super::resume::ResumeToken;
use super::worker::{Report, Stop};

pub(super) fn is_finished(state: HttpTransferState) -> bool {
    matches!(
        state,
        HttpTransferState::Completed | HttpTransferState::Failed | HttpTransferState::Cancelled
    )
}

/// One tracked transfer, shared by its worker and the callers controlling it.
pub(super) struct ActiveTransfer {
    pub(super) info: Mutex<TransferInfo>,
    pub(super) pause_requested: AtomicBool,
    pub(super) cancel_requested: AtomicBool,
    pub(super) stop_io: Arc<AtomicBool>,
    pub(super) temp_path: Mutex<Option<PathBuf>>,
    pub(super) resume_token: Mutex<Option<Vec<u8>>>,
    /// Set once the worker has published its final or paused state.
    pub(super) settled: Mutex<bool>,
    pub(super) cv: Condvar,
    pub(super) created_seq: u64,
    /// The process is ending: a background transfer stops, keeping its files and its record.
    pub(super) suspend_requested: AtomicBool,
    /// Present for background transfers.
    pub(super) journal: Option<JournalSlot>,
    /// Present while a service of the system may carry this transfer.
    pub(super) service: Option<Arc<dyn TransferService>>,
    pub(super) service_task: Mutex<Option<String>>,
}

pub(super) struct JournalSlot {
    pub(super) journal: Arc<Journal>,
    pub(super) record: Mutex<Record>,
}

impl ActiveTransfer {
    pub(super) fn info(&self) -> MutexGuard<'_, TransferInfo> {
        self.info.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn set_state(
        &self,
        state: HttpTransferState,
        report: Report,
        error_message: Option<String>,
    ) {
        let transfer_id = {
            let mut info = self.info();
            info.state = state;
            if report.status.is_some() {
                info.status_code = report.status;
            }
            info.error_message = error_message.clone();
            info.transfer_id.clone()
        };
        self.record();
        let _ = push_http_transfer_state(TransferStateEvent {
            transfer_id,
            state,
            status_code: report.status,
            error_message,
            metrics: report.metrics,
        });
    }

    /// Publishes how the worker ended and releases anyone waiting for it.
    pub(super) fn conclude(&self, result: Result<(), Stop>, report: Report) {
        let cancelled = self.cancel_requested.load(Ordering::Acquire);
        let suspended = self.is_background()
            && self.suspend_requested.load(Ordering::Acquire)
            && !self.pause_requested.load(Ordering::Acquire)
            && !cancelled;
        match result {
            Err(Stop::Interrupted(token)) if suspended => {
                if let Some(token) = token {
                    self.checkpoint(&token);
                }
            }
            Ok(()) => {
                self.take_temp_path();
                *self.resume_token.lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.set_state(HttpTransferState::Completed, report, None);
            }
            Err(Stop::Interrupted(token))
                if self.pause_requested.load(Ordering::Acquire) && !cancelled =>
            {
                // Without a new token the worker had not begun, and an earlier one still holds.
                if let Some(encoded) = token.and_then(|t| t.encode_cbor().ok()) {
                    *self.resume_token.lock().unwrap_or_else(|e| e.into_inner()) = Some(encoded);
                }
                self.set_state(HttpTransferState::Paused, report, None);
            }
            Err(Stop::Interrupted(_)) => {
                self.remove_temp_file();
                self.set_state(HttpTransferState::Cancelled, report, None);
            }
            Err(Stop::Failed(message)) => {
                self.remove_temp_file();
                *self.resume_token.lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.set_state(HttpTransferState::Failed, report, Some(message));
            }
        }
        *self.settled.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
        // A cancel that arrived while a pause or suspension was being published left the cleanup
        // to us.
        if self.cancel_requested.load(Ordering::Acquire) {
            self.discard_unfinished();
        }
    }

    pub(super) fn is_background(&self) -> bool {
        self.journal.is_some()
    }

    /// Updates the persistent record from the current state.
    pub(super) fn record(&self) {
        let Some(slot) = &self.journal else {
            return;
        };
        let info = self.info().clone();
        let mut record = slot.record.lock().unwrap_or_else(|e| e.into_inner());
        if info.state == HttpTransferState::Cancelled {
            slot.journal.remove(&record.transfer_id);
            return;
        }
        record.update(&info, self.token());
        record.service_task = self.service_task();
        // A full disk must not stop the transfer; it only loses the ability to outlive the process.
        let _ = slot.journal.write(&record);
    }

    /// Records how far a background download got.
    pub(super) fn checkpoint(&self, token: &ResumeToken) {
        if self.is_background()
            && let Ok(encoded) = token.encode_cbor()
        {
            *self.resume_token.lock().unwrap_or_else(|e| e.into_inner()) = Some(encoded);
            self.record();
        }
    }

    /// Records that only the move to the destination is left, so that a run interrupted there does
    /// not mistake its own finished file for somebody else's.
    pub(super) fn mark_received(&self, token: &ResumeToken) {
        if let Some(slot) = &self.journal {
            slot.record
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .received = true;
            self.checkpoint(token);
            slot.journal.sync();
        }
    }

    /// Waits unless the transfer is interrupted; returns whether it waited to the end.
    pub(super) fn sleep(&self, duration: Duration) -> bool {
        let end = Instant::now() + duration;
        while !self.stop_io.load(Ordering::Acquire) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
        false
    }

    pub(super) fn service_task(&self) -> Option<String> {
        self.service_task
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Asks the service, which is another process; the caller must not hold a lock.
    fn cancel_service_task(&self, is_upload: bool) {
        if let Some(service) = &self.service
            && let Some(task) = self.service_task()
            && let Some(task) = service.find(&task, is_upload)
        {
            task.cancel();
        }
    }

    /// Continues a download in this process that the service had or refused. The service may still
    /// hold or delete its partial file, so the download starts over in another one.
    pub(super) fn leave_service(&self, token: &mut ResumeToken) {
        self.cancel_service_task(false);
        self.set_service_task(None);
        let abandoned = std::mem::take(&mut token.temp_path);
        token.temp_path = format!("{abandoned}.own");
        token.service_task = None;
        token.bytes_written = 0;
        (token.etag, token.last_modified) = (None, None);
        *self.lock_temp_path() = Some(PathBuf::from(&token.temp_path));
        let _ = std::fs::remove_file(abandoned);
        self.checkpoint(token);
    }

    pub(super) fn set_service_task(&self, task: Option<String>) {
        *self.service_task.lock().unwrap_or_else(|e| e.into_inner()) = task;
    }

    pub(super) fn token(&self) -> Option<Vec<u8>> {
        self.resume_token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(super) fn lock_temp_path(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.temp_path.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn take_temp_path(&self) -> Option<PathBuf> {
        self.lock_temp_path().take()
    }

    pub(super) fn remove_temp_file(&self) {
        if let Some(path) = self.take_temp_path() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Turns a settled transfer that could still continue, because it was paused or suspended, into a
    /// cancelled one, deleting its partial file.
    pub(super) fn discard_unfinished(&self) {
        let is_upload = {
            let mut info = self.info();
            if is_finished(info.state) {
                return;
            }
            info.state = HttpTransferState::Cancelled;
            info.is_upload
        };
        self.cancel_service_task(is_upload);
        self.remove_temp_file();
        *self.resume_token.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.set_state(HttpTransferState::Cancelled, Report::default(), None);
    }

    pub(super) fn update_progress(&self, bytes: u64, total: Option<u64>, emit_event: bool) {
        let transfer_id = {
            let mut info = self.info();
            info.bytes_transferred = bytes;
            if total.is_some() {
                info.total_bytes = total;
            }
            info.transfer_id.clone()
        };
        if emit_event {
            let _ = push_http_transfer_progress(TransferProgress {
                transfer_id,
                bytes_transferred: bytes,
                total_bytes: total,
            });
        }
    }

    pub(super) fn wait_settled(&self, deadline: Instant) {
        let settled = self.settled.lock().unwrap_or_else(|e| e.into_inner());
        let timeout = deadline.saturating_duration_since(Instant::now());
        drop(
            self.cv
                .wait_timeout_while(settled, timeout, |settled| !*settled),
        );
    }

    pub(super) fn cancel_now(&self) {
        self.cancel_requested.store(true, Ordering::Release);
        self.stop_io.store(true, Ordering::Release);
        if *self.settled.lock().unwrap_or_else(|e| e.into_inner()) {
            self.discard_unfinished();
        }
    }
}
