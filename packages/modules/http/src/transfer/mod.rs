//! Resumable disk downloads and streaming disk uploads with atomic temp-file rename,
//! streaming SHA-256 verification, CBOR `resume_token` pause/resume (`Range` + `If-Range`
//! 206/200 handling), `ConflictPolicy`, and throttled `transfer_progress` / `transfer_state` events.

pub mod resume;
mod worker;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;

use crate::client::HttpClient;
use crate::spec::{
    DownloadRequest, HttpBodySource, HttpConflictPolicy, HttpMethod, HttpTransferState,
    ResumeTransferRequest, TransferInfo, TransferProgress, TransferStateEvent, UploadRequest,
    push_http_transfer_progress, push_http_transfer_state,
};

pub use resume::ResumeToken;

use worker::{DownloadPlan, default_temp_path, run_download_worker, run_upload_worker};

pub(super) struct ActiveTransfer {
    pub info: Mutex<TransferInfo>,
    pub pause_requested: AtomicBool,
    pub cancel_requested: Arc<AtomicBool>,
    pub resume_token: Mutex<Option<Vec<u8>>>,
    pub finished_or_paused: Mutex<bool>,
    pub cv: Condvar,
}

impl ActiveTransfer {
    pub(super) fn set_state(
        &self,
        state: HttpTransferState,
        status_code: Option<u16>,
        error_message: Option<String>,
        metrics: Option<crate::spec::HttpTransactionMetrics>,
    ) {
        let transfer_id = {
            let mut info = self.info.lock().unwrap_or_else(|e| e.into_inner());
            info.state = state;
            if status_code.is_some() {
                info.status_code = status_code;
            }
            info.error_message = error_message.clone();
            info.transfer_id.clone()
        };
        let _ = push_http_transfer_state(TransferStateEvent {
            transfer_id,
            state,
            status_code,
            error_message,
            metrics,
        });
        if matches!(
            state,
            HttpTransferState::Paused
                | HttpTransferState::Completed
                | HttpTransferState::Failed
                | HttpTransferState::Cancelled
        ) {
            let mut done = self
                .finished_or_paused
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *done = true;
            self.cv.notify_all();
        }
    }

    pub(super) fn update_progress(&self, bytes: u64, total: Option<u64>, emit_event: bool) {
        let transfer_id = {
            let mut info = self.info.lock().unwrap_or_else(|e| e.into_inner());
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
}

/// Manages foreground and background file downloads/uploads across HTTP sessions.
pub(crate) struct TransferManager {
    next_id: AtomicU64,
    transfers: Arc<Mutex<HashMap<String, Arc<ActiveTransfer>>>>,
}

impl Default for TransferManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TransferManager {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            transfers: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn alloc_transfer_id(&self, supplied: Option<String>, prefix: &str) -> String {
        match supplied {
            Some(id) if !id.trim().is_empty() => id,
            _ => {
                let n = self.next_id.fetch_add(1, Ordering::Relaxed);
                format!("{prefix}-{n}")
            }
        }
    }

    pub(crate) fn start_download(
        &self,
        session_id: u64,
        client: Arc<HttpClient>,
        req: DownloadRequest,
    ) -> Result<String, NvModStatus> {
        if req.dest_path.trim().is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        if let Some(ref sha) = req.expected_sha256
            && sha.len() != 32
        {
            return Err(NvModStatus::InvalidArg);
        }
        if req.conflict_policy == HttpConflictPolicy::FailIfExists
            && Path::new(&req.dest_path).exists()
        {
            return Err(NvModStatus::InvalidArg);
        }

        let transfer_id = self.alloc_transfer_id(req.transfer_id.clone(), "dl");
        let temp_path = default_temp_path(&req.dest_path, &transfer_id);
        let initial_offset = if req.conflict_policy == HttpConflictPolicy::ResumeIfCompatible {
            std::fs::metadata(&temp_path).map_or(0, |m| m.len())
        } else {
            0
        };

        let entry = self.register_transfer(TransferInfo {
            transfer_id: transfer_id.clone(),
            session_id,
            url: req.url.clone(),
            is_upload: false,
            state: HttpTransferState::Queued,
            bytes_transferred: initial_offset,
            total_bytes: None,
            dest_path: Some(req.dest_path.clone()),
            status_code: None,
            error_message: None,
        });

        let task_entry = Arc::clone(&entry);
        let spawn_res = std::thread::Builder::new()
            .name(format!("nv-http-dl-{transfer_id}"))
            .spawn(move || {
                run_download_worker(
                    client,
                    task_entry,
                    DownloadPlan {
                        url: req.url,
                        method: req.method,
                        headers: req.headers,
                        dest_path: PathBuf::from(req.dest_path),
                        temp_path,
                        conflict_policy: req.conflict_policy,
                        expected_sha256: req.expected_sha256,
                        timeout_ms: req.timeout_ms,
                        resume_from: initial_offset,
                        if_range: None,
                        prior_etag: None,
                        prior_last_modified: None,
                    },
                );
            });
        if spawn_res.is_err() {
            self.transfers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&transfer_id);
            return Err(NvModStatus::InternalError);
        }
        Ok(transfer_id)
    }

    pub(crate) fn resume_transfer(
        &self,
        session_id: u64,
        client: Arc<HttpClient>,
        req: ResumeTransferRequest,
    ) -> Result<String, NvModStatus> {
        let token = ResumeToken::decode_cbor(&req.resume_token).map_err(|_| NvModStatus::Codec)?;
        if let Some(ref sha) = req.expected_sha256
            && sha.len() != 32
        {
            return Err(NvModStatus::InvalidArg);
        }
        let dest_path = req
            .dest_path
            .clone()
            .unwrap_or_else(|| token.dest_path.clone());
        if req.conflict_policy == HttpConflictPolicy::FailIfExists
            && Path::new(&dest_path).exists()
        {
            return Err(NvModStatus::InvalidArg);
        }

        let temp_path = PathBuf::from(&token.temp_path);
        let actual_temp_len = std::fs::metadata(&temp_path).map_or(0, |m| m.len());
        let resume_from = token.bytes_written.min(actual_temp_len);
        let transfer_id = self.alloc_transfer_id(req.transfer_id.clone(), "dl");

        let entry = self.register_transfer(TransferInfo {
            transfer_id: transfer_id.clone(),
            session_id,
            url: token.url.clone(),
            is_upload: false,
            state: HttpTransferState::Queued,
            bytes_transferred: resume_from,
            total_bytes: token.total_bytes,
            dest_path: Some(dest_path.clone()),
            status_code: None,
            error_message: None,
        });

        let task_entry = Arc::clone(&entry);
        let if_range = token.if_range_validator().map(str::to_owned);
        let spawn_res = std::thread::Builder::new()
            .name(format!("nv-http-resume-{transfer_id}"))
            .spawn(move || {
                run_download_worker(
                    client,
                    task_entry,
                    DownloadPlan {
                        url: token.url,
                        method: HttpMethod::Get,
                        headers: req.headers,
                        dest_path: PathBuf::from(dest_path),
                        temp_path,
                        conflict_policy: req.conflict_policy,
                        expected_sha256: req.expected_sha256,
                        timeout_ms: req.timeout_ms,
                        resume_from,
                        if_range,
                        prior_etag: token.etag,
                        prior_last_modified: token.last_modified,
                    },
                );
            });
        if spawn_res.is_err() {
            self.transfers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&transfer_id);
            return Err(NvModStatus::InternalError);
        }
        Ok(transfer_id)
    }

    pub(crate) fn start_upload(
        &self,
        session_id: u64,
        client: Arc<HttpClient>,
        req: UploadRequest,
    ) -> Result<String, NvModStatus> {
        if matches!(req.body, HttpBodySource::Stream) {
            return Err(NvModStatus::InvalidArg);
        }
        let transfer_id = self.alloc_transfer_id(req.transfer_id.clone(), "ul");
        let entry = self.register_transfer(TransferInfo {
            transfer_id: transfer_id.clone(),
            session_id,
            url: req.url.clone(),
            is_upload: true,
            state: HttpTransferState::Queued,
            bytes_transferred: 0,
            total_bytes: None,
            dest_path: None,
            status_code: None,
            error_message: None,
        });

        let task_entry = Arc::clone(&entry);
        let spawn_res = std::thread::Builder::new()
            .name(format!("nv-http-ul-{transfer_id}"))
            .spawn(move || {
                run_upload_worker(client, task_entry, req);
            });
        if spawn_res.is_err() {
            self.transfers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&transfer_id);
            return Err(NvModStatus::InternalError);
        }
        Ok(transfer_id)
    }

    fn register_transfer(&self, info: TransferInfo) -> Arc<ActiveTransfer> {
        let transfer_id = info.transfer_id.clone();
        let entry = Arc::new(ActiveTransfer {
            info: Mutex::new(info),
            pause_requested: AtomicBool::new(false),
            cancel_requested: Arc::new(AtomicBool::new(false)),
            resume_token: Mutex::new(None),
            finished_or_paused: Mutex::new(false),
            cv: Condvar::new(),
        });
        self.transfers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(transfer_id.clone(), Arc::clone(&entry));
        let _ = push_http_transfer_state(TransferStateEvent {
            transfer_id,
            state: HttpTransferState::Queued,
            status_code: None,
            error_message: None,
            metrics: None,
        });
        entry
    }

    pub(crate) fn pause_transfer(&self, transfer_id: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        let entry = {
            let map = self.transfers.lock().unwrap_or_else(|e| e.into_inner());
            map.get(transfer_id).cloned()
        };
        let Some(entry) = entry else {
            return Err(NvModStatus::NotFound);
        };
        entry.pause_requested.store(true, Ordering::Release);

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut done = entry
            .finished_or_paused
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while !*done {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next, _) = entry
                .cv
                .wait_timeout(done, rem.min(Duration::from_millis(50)))
                .unwrap_or_else(|e| e.into_inner());
            done = next;
        }
        let token = entry
            .resume_token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        Ok(token)
    }

    pub(crate) fn cancel_transfer(&self, transfer_id: &str) -> Result<(), NvModStatus> {
        let entry = {
            let map = self.transfers.lock().unwrap_or_else(|e| e.into_inner());
            map.get(transfer_id).cloned()
        };
        let Some(entry) = entry else {
            return Err(NvModStatus::NotFound);
        };
        entry.cancel_requested.store(true, Ordering::Release);
        entry.pause_requested.store(false, Ordering::Release);
        Ok(())
    }

    pub(crate) fn list_transfers(&self, session_id: u64) -> Vec<TransferInfo> {
        let entries: Vec<Arc<ActiveTransfer>> = {
            let map = self.transfers.lock().unwrap_or_else(|e| e.into_inner());
            map.values().cloned().collect()
        };
        let mut out = Vec::new();
        for e in entries {
            let info = e.info.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if info.session_id == session_id {
                out.push(info);
            }
        }
        out
    }

    pub(crate) fn cancel_session(&self, session_id: u64) {
        let entries: Vec<Arc<ActiveTransfer>> = {
            let map = self.transfers.lock().unwrap_or_else(|e| e.into_inner());
            map.values().cloned().collect()
        };
        for e in entries {
            let matches = e.info.lock().unwrap_or_else(|e| e.into_inner()).session_id == session_id;
            if matches {
                e.cancel_requested.store(true, Ordering::Release);
            }
        }
    }

    pub(crate) fn cancel_all(&self) {
        let entries: Vec<Arc<ActiveTransfer>> = {
            let map = self.transfers.lock().unwrap_or_else(|e| e.into_inner());
            map.values().cloned().collect()
        };
        for e in entries {
            e.cancel_requested.store(true, Ordering::Release);
        }
    }
}
