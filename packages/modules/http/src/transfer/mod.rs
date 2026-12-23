//! Resumable disk downloads and streaming disk uploads with atomic temp-file finalization,
//! streaming SHA-256 verification, CBOR `resume_token` pause/resume (`Range` + `If-Range`
//! 206/200/416 handling), `ConflictPolicy`, and throttled `transfer_progress` / `transfer_state` events.

pub mod resume;
mod worker;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;

use crate::client::HttpClient;
use crate::spec::{
    DownloadRequest, HttpBodySource, HttpConflictPolicy, HttpMethod, HttpTransferState,
    ResumeTransferRequest, TransferInfo, TransferProgress, TransferStateEvent, UploadRequest,
    push_http_transfer_progress, push_http_transfer_state,
};

pub use resume::ResumeToken;

use worker::{DownloadPlan, Report, Stop, default_temp_path, download, run_worker, upload};

/// Maximum tracked transfers retained across active + completed entries before pruning old finished entries.
const MAX_TRACKED_TRANSFERS: usize = 256;

struct ActiveTransfer {
    pub info: Mutex<TransferInfo>,
    pub pause_requested: AtomicBool,
    pub cancel_requested: AtomicBool,
    pub stop_io: Arc<AtomicBool>,
    pub temp_path: Mutex<Option<PathBuf>>,
    pub resume_token: Mutex<Option<Vec<u8>>>,
    /// Set once the worker has published its final or paused state.
    pub settled: Mutex<bool>,
    pub cv: Condvar,
    pub created_seq: u64,
}

impl ActiveTransfer {
    fn info(&self) -> MutexGuard<'_, TransferInfo> {
        self.info.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_state(&self, state: HttpTransferState, report: Report, error_message: Option<String>) {
        let transfer_id = {
            let mut info = self.info();
            info.state = state;
            if report.status.is_some() {
                info.status_code = report.status;
            }
            info.error_message = error_message.clone();
            info.transfer_id.clone()
        };
        let _ = push_http_transfer_state(TransferStateEvent {
            transfer_id,
            state,
            status_code: report.status,
            error_message,
            metrics: report.metrics,
        });
    }

    /// Publishes how the worker ended and releases anyone waiting for it.
    fn conclude(&self, result: Result<(), Stop>, report: Report) {
        let cancelled = self.cancel_requested.load(Ordering::Acquire);
        match result {
            Ok(()) => {
                self.take_temp_path();
                self.set_state(HttpTransferState::Completed, report, None);
            }
            Err(Stop::Interrupted(token))
                if self.pause_requested.load(Ordering::Acquire) && !cancelled =>
            {
                *self.resume_token.lock().unwrap_or_else(|e| e.into_inner()) =
                    token.and_then(|t| t.encode_cbor().ok());
                self.set_state(HttpTransferState::Paused, report, None);
            }
            Err(Stop::Interrupted(_)) => {
                self.remove_temp_file();
                self.set_state(HttpTransferState::Cancelled, report, None);
            }
            Err(Stop::Failed(message)) => {
                self.remove_temp_file();
                self.set_state(HttpTransferState::Failed, report, Some(message));
            }
        }
        *self.settled.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
        // A cancel that arrived while the pause was being published left the cleanup to us.
        if self.cancel_requested.load(Ordering::Acquire) {
            self.discard_paused();
        }
    }

    fn token(&self) -> Option<Vec<u8>> {
        self.resume_token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn lock_temp_path(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.temp_path.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn take_temp_path(&self) -> Option<PathBuf> {
        self.lock_temp_path().take()
    }

    fn remove_temp_file(&self) {
        if let Some(path) = self.take_temp_path() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Turns a paused transfer into a cancelled one, deleting its partial file.
    fn discard_paused(&self) {
        {
            let mut info = self.info();
            if info.state != HttpTransferState::Paused {
                return;
            }
            info.state = HttpTransferState::Cancelled;
        }
        self.remove_temp_file();
        *self.resume_token.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.set_state(HttpTransferState::Cancelled, Report::default(), None);
    }

    fn update_progress(&self, bytes: u64, total: Option<u64>, emit_event: bool) {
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

    fn cancel_now(&self) {
        self.cancel_requested.store(true, Ordering::Release);
        self.stop_io.store(true, Ordering::Release);
        if *self.settled.lock().unwrap_or_else(|e| e.into_inner()) {
            self.discard_paused();
        }
    }
}

/// Manages foreground and background file downloads/uploads across HTTP sessions.
pub(crate) struct TransferManager {
    next_id: AtomicU64,
    temp_nonce: AtomicU64,
    created_seq: AtomicU64,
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
            temp_nonce: AtomicU64::new(1),
            created_seq: AtomicU64::new(1),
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
        let nonce = self.temp_nonce.fetch_add(1, Ordering::Relaxed);
        let temp_path = default_temp_path(&req.dest_path, &transfer_id, nonce);

        let entry = self.register_transfer(
            TransferInfo {
                transfer_id: transfer_id.clone(),
                session_id,
                url: req.url.clone(),
                is_upload: false,
                state: HttpTransferState::Queued,
                bytes_transferred: 0,
                total_bytes: None,
                dest_path: Some(req.dest_path.clone()),
                status_code: None,
                error_message: None,
            },
            Some(temp_path.clone()),
            false,
        )?;

        let plan = DownloadPlan {
            url: req.url,
            method: req.method,
            headers: req.headers,
            dest_path: PathBuf::from(req.dest_path),
            temp_path,
            conflict_policy: req.conflict_policy,
            expected_sha256: req.expected_sha256,
            timeout_ms: req.timeout_ms,
            resume_from: 0,
            prior_etag: None,
            prior_last_modified: None,
            prior_total_bytes: None,
        };
        self.spawn(transfer_id, entry, move |entry, report| {
            download(&client, entry, &plan, report)
        })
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
        if req.conflict_policy == HttpConflictPolicy::FailIfExists && Path::new(&dest_path).exists()
        {
            return Err(NvModStatus::InvalidArg);
        }

        let temp_path = PathBuf::from(&token.temp_path);
        let actual_temp_len = std::fs::metadata(&temp_path).map_or(0, |m| m.len());
        let resume_from = token.bytes_written.min(actual_temp_len);
        let transfer_id = self.alloc_transfer_id(req.transfer_id.clone(), "dl");

        let entry = self.register_transfer(
            TransferInfo {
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
            },
            Some(temp_path.clone()),
            true,
        )?;

        let mut headers = req.headers;
        headers.retain(|h| {
            !h.name.eq_ignore_ascii_case("range") && !h.name.eq_ignore_ascii_case("if-range")
        });
        let plan = DownloadPlan {
            url: token.url,
            method: HttpMethod::Get,
            headers,
            dest_path: PathBuf::from(dest_path),
            temp_path,
            conflict_policy: req.conflict_policy,
            expected_sha256: req.expected_sha256,
            timeout_ms: req.timeout_ms,
            resume_from,
            prior_etag: token.etag,
            prior_last_modified: token.last_modified,
            prior_total_bytes: token.total_bytes,
        };
        self.spawn(transfer_id, entry, move |entry, report| {
            download(&client, entry, &plan, report)
        })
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
        let entry = self.register_transfer(
            TransferInfo {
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
            },
            None,
            false,
        )?;

        self.spawn(transfer_id, entry, move |entry, report| {
            upload(&client, entry, req, report)
        })
    }

    fn spawn(
        &self,
        transfer_id: String,
        entry: Arc<ActiveTransfer>,
        body: impl FnOnce(&ActiveTransfer, &mut Report) -> Result<(), Stop> + Send + 'static,
    ) -> Result<String, NvModStatus> {
        let worker = Arc::clone(&entry);
        let spawned = std::thread::Builder::new()
            .name("nv-http-transfer".to_owned())
            .spawn(move || run_worker(&worker, |report| body(&worker, report)));
        if spawned.is_err() {
            // The partial file, if any, stays on disk: the caller still holds its token.
            self.lock_transfers().remove(&transfer_id);
            return Err(NvModStatus::InternalError);
        }
        Ok(transfer_id)
    }

    fn lock_transfers(&self) -> MutexGuard<'_, HashMap<String, Arc<ActiveTransfer>>> {
        self.transfers.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn find(&self, transfer_id: &str) -> Result<Arc<ActiveTransfer>, NvModStatus> {
        self.lock_transfers()
            .get(transfer_id)
            .cloned()
            .ok_or(NvModStatus::NotFound)
    }

    fn snapshot(&self) -> Vec<Arc<ActiveTransfer>> {
        self.lock_transfers().values().cloned().collect()
    }

    fn register_transfer(
        &self,
        info: TransferInfo,
        temp_path: Option<PathBuf>,
        allow_replace_paused: bool,
    ) -> Result<Arc<ActiveTransfer>, NvModStatus> {
        let transfer_id = info.transfer_id.clone();
        let temp_path_key = temp_path.clone();
        let seq = self.created_seq.fetch_add(1, Ordering::Relaxed);
        let entry = Arc::new(ActiveTransfer {
            info: Mutex::new(info),
            pause_requested: AtomicBool::new(false),
            cancel_requested: AtomicBool::new(false),
            stop_io: Arc::new(AtomicBool::new(false)),
            temp_path: Mutex::new(temp_path),
            resume_token: Mutex::new(None),
            settled: Mutex::new(false),
            cv: Condvar::new(),
            created_seq: seq,
        });

        {
            let mut map = self.lock_transfers();
            // Two workers must never write one partial file; a paused owner hands it over.
            let owner = temp_path_key.as_ref().and_then(|path| {
                map.iter().find_map(|(id, other)| {
                    (other.lock_temp_path().as_ref() == Some(path))
                        .then(|| (id.clone(), other.info().state))
                })
            });
            if matches!(&owner, Some((_, state)) if *state != HttpTransferState::Paused) {
                return Err(NvModStatus::InvalidArg);
            }
            if let Some(existing) = map.get(&transfer_id) {
                let state = existing.info().state;
                let is_conflict = match state {
                    HttpTransferState::Queued
                    | HttpTransferState::Running
                    | HttpTransferState::WaitingForConnectivity => true,
                    HttpTransferState::Paused => !allow_replace_paused,
                    HttpTransferState::Completed
                    | HttpTransferState::Failed
                    | HttpTransferState::Cancelled => false,
                };
                if is_conflict {
                    return Err(NvModStatus::InvalidArg);
                }
            }
            if map.len() >= MAX_TRACKED_TRANSFERS {
                prune_finished_transfers(&mut map, MAX_TRACKED_TRANSFERS - 1);
            }
            if map.len() >= MAX_TRACKED_TRANSFERS && !map.contains_key(&transfer_id) {
                return Err(NvModStatus::IoError);
            }
            if let Some(previous) = owner.and_then(|(id, _)| map.remove(&id)) {
                previous.take_temp_path();
            }
            map.insert(transfer_id.clone(), Arc::clone(&entry));
        }

        let _ = push_http_transfer_state(TransferStateEvent {
            transfer_id,
            state: HttpTransferState::Queued,
            status_code: None,
            error_message: None,
            metrics: None,
        });
        Ok(entry)
    }

    pub(crate) fn pause_transfer(&self, transfer_id: &str) -> Result<Option<Vec<u8>>, NvModStatus> {
        let entry = self.find(transfer_id)?;
        {
            let info = entry.info();
            if info.is_upload {
                return Err(NvModStatus::Unsupported);
            }
            // Already paused: answer at once, also from within the event reporting it.
            if info.state == HttpTransferState::Paused {
                return Ok(entry.token());
            }
        }
        entry.pause_requested.store(true, Ordering::Release);
        entry.stop_io.store(true, Ordering::Release);

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut done = entry.settled.lock().unwrap_or_else(|e| e.into_inner());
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
        drop(done);
        // A cancel may have won: its partial file is gone, and with it the token.
        let paused = entry.info().state == HttpTransferState::Paused;
        Ok(if paused { entry.token() } else { None })
    }

    pub(crate) fn cancel_transfer(&self, transfer_id: &str) -> Result<(), NvModStatus> {
        let entry = self.find(transfer_id)?;
        entry.cancel_now();
        Ok(())
    }

    pub(crate) fn list_transfers(&self, session_id: u64) -> Vec<TransferInfo> {
        self.snapshot()
            .iter()
            .map(|entry| entry.info().clone())
            .filter(|info| info.session_id == session_id)
            .collect()
    }

    pub(crate) fn cancel_session(&self, session_id: u64) {
        for entry in self.snapshot() {
            let owned = entry.info().session_id == session_id;
            if owned {
                entry.cancel_now();
            }
        }
    }

    pub(crate) fn cancel_all(&self) {
        for entry in self.snapshot() {
            entry.cancel_now();
        }
    }
}

fn prune_finished_transfers(map: &mut HashMap<String, Arc<ActiveTransfer>>, target_len: usize) {
    let mut finished: Vec<(String, u64)> = map
        .iter()
        .filter_map(|(k, v)| {
            let st = v.info().state;
            matches!(
                st,
                HttpTransferState::Completed
                    | HttpTransferState::Failed
                    | HttpTransferState::Cancelled
            )
            .then(|| (k.clone(), v.created_seq))
        })
        .collect();
    finished.sort_by_key(|(_, seq)| *seq);
    for (k, _) in finished {
        if map.len() <= target_len {
            break;
        }
        map.remove(&k);
    }
}
