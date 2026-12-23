//! Resumable disk downloads and streaming disk uploads with atomic temp-file finalization,
//! streaming SHA-256 verification, CBOR `resume_token` pause/resume (`Range` + `If-Range`
//! 206/200/416 handling), a journal for transfers that outlive the process, `ConflictPolicy`, and throttled `transfer_progress` / `transfer_state` events.

mod active;
mod journal;
pub mod resume;
mod worker;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nativeview_abi::NvModStatus;

use crate::cache::store::now_unix_ms;
use crate::client::HttpClient;
use crate::framing::is_idempotent_method;
use crate::spec::{
    DownloadRequest, HttpBodySource, HttpConflictPolicy, HttpMethod, HttpNetworkConstraints,
    HttpTransferMode, HttpTransferState, ResumeTransferRequest, TransferInfo, TransferStateEvent,
    UploadRequest, push_http_transfer_state,
};

use active::{ActiveTransfer, JournalSlot};
use journal::{Job, Record};
pub(crate) use journal::{Journal, default_state_root};
pub use resume::ResumeToken;

use worker::{DownloadPlan, Report, Stop, default_temp_path, download, run_worker, upload};

/// Maximum tracked transfers retained across active + completed entries before pruning old finished entries.
const MAX_TRACKED_TRANSFERS: usize = 256;

/// The session a transfer runs in.
#[derive(Clone)]
pub(crate) struct Owner {
    pub session_id: u64,
    pub client: Arc<HttpClient>,
    /// Present when the session has a background identifier.
    pub journal: Option<Arc<Journal>>,
}

impl Owner {
    fn journal_for(&self, mode: &HttpTransferMode) -> Option<Arc<Journal>> {
        match mode {
            HttpTransferMode::Foreground => None,
            HttpTransferMode::Background(_) => self.journal.clone(),
        }
    }
}

/// Validates scheduling options and returns how long to wait before starting. Restrictions this
/// engine cannot observe are refused rather than ignored.
fn begin_time(
    owner: &Owner,
    mode: &HttpTransferMode,
    constraints: Option<&HttpNetworkConstraints>,
) -> Result<Option<Duration>, NvModStatus> {
    if constraints.is_some_and(HttpNetworkConstraints::restricts) {
        return Err(NvModStatus::Unsupported);
    }
    let HttpTransferMode::Background(options) = mode else {
        return Ok(None);
    };
    if owner.journal.is_none() || options.requires_unmetered || options.requires_charging {
        return Err(NvModStatus::Unsupported);
    }
    Ok(options
        .earliest_begin_unix_ms
        .and_then(|at| u64::try_from(at.saturating_sub(now_unix_ms())).ok())
        .map(Duration::from_millis))
}

/// Whether sending the request again after an unknown outcome is safe (RFC 9110 §9.2.2).
fn is_repeatable(method: HttpMethod) -> bool {
    is_idempotent_method(method.as_str())
}

fn unix_nanos() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64)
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
            // Partial files outlive the process, so names must not repeat across runs.
            temp_nonce: AtomicU64::new(unix_nanos()),
            created_seq: AtomicU64::new(1),
            transfers: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn alloc_transfer_id(&self, supplied: Option<String>, prefix: &str) -> String {
        if let Some(id) = supplied.filter(|id| !id.trim().is_empty()) {
            return id;
        }
        loop {
            let n = self.next_id.fetch_add(1, Ordering::Relaxed);
            let id = format!("{prefix}-{n}");
            // Transfers restored from a journal keep the ids of the previous run.
            if !self.lock_transfers().contains_key(&id) {
                return id;
            }
        }
    }

    pub(crate) fn start_download(
        &self,
        owner: Owner,
        req: DownloadRequest,
    ) -> Result<String, NvModStatus> {
        if req.dest_path.trim().is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let id = self.alloc_transfer_id(req.transfer_id.clone(), "dl");
        let nonce = self.temp_nonce.fetch_add(1, Ordering::Relaxed);
        let token = ResumeToken {
            url: req.url.clone(),
            etag: None,
            last_modified: None,
            bytes_written: 0,
            temp_path: default_temp_path(&req.dest_path, &id, nonce)
                .to_string_lossy()
                .into_owned(),
            dest_path: req.dest_path.clone(),
            total_bytes: None,
        };
        self.run_download(owner, id, req, token, false)
    }

    pub(crate) fn resume_transfer(
        &self,
        owner: Owner,
        req: ResumeTransferRequest,
    ) -> Result<String, NvModStatus> {
        let mut token =
            ResumeToken::decode_cbor(&req.resume_token).map_err(|_| NvModStatus::Codec)?;
        if let Some(dest) = req.dest_path {
            token.dest_path = dest;
        }
        let id = self.alloc_transfer_id(req.transfer_id, "dl");
        let mut headers = req.headers;
        headers.retain(|h| {
            !h.name.eq_ignore_ascii_case("range") && !h.name.eq_ignore_ascii_case("if-range")
        });
        let request = DownloadRequest {
            transfer_id: Some(id.clone()),
            url: token.url.clone(),
            method: HttpMethod::Get,
            headers,
            dest_path: token.dest_path.clone(),
            conflict_policy: req.conflict_policy,
            expected_sha256: req.expected_sha256,
            mode: req.mode,
            constraints: req.constraints,
            timeout_ms: req.timeout_ms,
        };
        self.run_download(owner, id, request, token, true)
    }

    fn run_download(
        &self,
        owner: Owner,
        transfer_id: String,
        req: DownloadRequest,
        mut token: ResumeToken,
        resumed: bool,
    ) -> Result<String, NvModStatus> {
        if req
            .expected_sha256
            .as_ref()
            .is_some_and(|sha| sha.len() != 32)
        {
            return Err(NvModStatus::InvalidArg);
        }
        if req.conflict_policy == HttpConflictPolicy::FailIfExists
            && Path::new(&token.dest_path).exists()
        {
            return Err(NvModStatus::InvalidArg);
        }
        let on_disk = std::fs::metadata(&token.temp_path).map_or(0, |m| m.len());
        token.bytes_written = token.bytes_written.min(on_disk);
        let begin = begin_time(&owner, &req.mode, req.constraints.as_ref())?;
        let info = TransferInfo {
            transfer_id: transfer_id.clone(),
            session_id: owner.session_id,
            url: token.url.clone(),
            is_upload: false,
            state: HttpTransferState::Queued,
            bytes_transferred: token.bytes_written,
            total_bytes: token.total_bytes,
            dest_path: Some(token.dest_path.clone()),
            status_code: None,
            error_message: None,
        };
        let plan = DownloadPlan {
            method: req.method,
            headers: req.headers.clone(),
            conflict_policy: req.conflict_policy,
            expected_sha256: req.expected_sha256.clone(),
            timeout_ms: req.timeout_ms,
        };
        let entry = self.new_entry(
            info,
            Some(PathBuf::from(&token.temp_path)),
            owner.journal_for(&req.mode),
            || Job::Download(req),
        )?;
        if entry.is_background() {
            *entry.resume_token.lock().unwrap_or_else(|e| e.into_inner()) =
                token.encode_cbor().ok();
        }
        self.register_transfer(&entry, resumed)?;
        let client = owner.client;
        self.spawn(transfer_id, entry, begin, move |entry, report| {
            download(&client, entry, &plan, token, report)
        })
    }

    pub(crate) fn start_upload(
        &self,
        owner: Owner,
        req: UploadRequest,
    ) -> Result<String, NvModStatus> {
        if matches!(req.body, HttpBodySource::Stream) {
            return Err(NvModStatus::InvalidArg);
        }
        let begin = begin_time(&owner, &req.mode, req.constraints.as_ref())?;
        let transfer_id = self.alloc_transfer_id(req.transfer_id.clone(), "ul");
        let info = TransferInfo {
            transfer_id: transfer_id.clone(),
            session_id: owner.session_id,
            url: req.url.clone(),
            is_upload: true,
            state: HttpTransferState::Queued,
            bytes_transferred: 0,
            total_bytes: None,
            dest_path: None,
            status_code: None,
            error_message: None,
        };
        let entry = self.new_entry(info, None, owner.journal_for(&req.mode), || {
            Job::Upload(req.clone())
        })?;
        self.register_transfer(&entry, false)?;
        let client = owner.client;
        self.spawn(transfer_id, entry, begin, move |entry, report| {
            upload(&client, entry, req, report)
        })
    }

    /// Continues the transfers recorded by an earlier run of the application.
    pub(crate) fn restore(&self, owner: &Owner) {
        let Some(journal) = &owner.journal else {
            return;
        };
        for record in journal.load() {
            let Some(job) = record.job() else {
                // Written by an incompatible version; nothing can continue it.
                journal.remove(&record.transfer_id);
                continue;
            };
            let id = record.transfer_id.clone();
            let token = record
                .resume_token
                .as_deref()
                .and_then(|t| ResumeToken::decode_cbor(t).ok());
            let queued = record.state() == HttpTransferState::Queued;
            match (job, token) {
                (Job::Download(req), Some(token)) if queued => {
                    let failed = self.restored_info(owner, &record, &Job::Download(req.clone()));
                    if let Err(status) = self.run_download(owner.clone(), id, req, token, true) {
                        self.restore_settled(journal, record, failed, Some(status));
                    }
                }
                (Job::Upload(req), _) if queued && is_repeatable(req.method) => {
                    let failed = self.restored_info(owner, &record, &Job::Upload(req.clone()));
                    let req = UploadRequest {
                        transfer_id: Some(id),
                        ..req
                    };
                    if let Err(status) = self.start_upload(owner.clone(), req) {
                        self.restore_settled(journal, record, failed, Some(status));
                    }
                }
                (job, _) => {
                    let info = self.restored_info(owner, &record, &job);
                    self.restore_settled(journal, record, info, None);
                }
            }
        }
    }

    fn restored_info(&self, owner: &Owner, record: &Record, job: &Job) -> TransferInfo {
        let (url, dest_path) = match job {
            Job::Download(req) => (req.url.clone(), Some(req.dest_path.clone())),
            Job::Upload(req) => (req.url.clone(), None),
        };
        TransferInfo {
            transfer_id: record.transfer_id.clone(),
            session_id: owner.session_id,
            url,
            is_upload: matches!(job, Job::Upload(_)),
            state: record.state(),
            bytes_transferred: record.bytes_transferred,
            total_bytes: record.total_bytes,
            dest_path,
            status_code: record.status_code,
            error_message: record.error_message.clone(),
        }
    }

    /// Lists a transfer that needs no worker: finished, paused, or impossible to continue.
    fn restore_settled(
        &self,
        journal: &Arc<Journal>,
        record: Record,
        mut info: TransferInfo,
        failure: Option<NvModStatus>,
    ) {
        if info.state == HttpTransferState::Queued {
            info.state = HttpTransferState::Failed;
            info.error_message = Some(match failure {
                Some(status) => format!("could not continue after a restart: {status:?}"),
                None => "interrupted; repeating the request could apply it twice".to_owned(),
            });
        }
        let temp_path = record
            .resume_token
            .as_deref()
            .filter(|_| info.state == HttpTransferState::Paused)
            .and_then(|t| ResumeToken::decode_cbor(t).ok())
            .map(|t| PathBuf::from(t.temp_path));
        let token = record.resume_token.clone();
        let entry = self.build_entry(
            info,
            temp_path,
            Some(JournalSlot {
                journal: Arc::clone(journal),
                record: Mutex::new(record),
            }),
        );
        *entry.resume_token.lock().unwrap_or_else(|e| e.into_inner()) = token;
        *entry.settled.lock().unwrap_or_else(|e| e.into_inner()) = true;
        entry.record();
        let id = entry.info().transfer_id.clone();
        self.lock_transfers().entry(id).or_insert(entry);
    }

    /// Forgets the finished transfers of a background session once the app has taken note of them.
    pub(crate) fn acknowledge(&self, session_id: u64) {
        self.lock_transfers().retain(|id, entry| {
            let info = entry.info();
            let finished = matches!(
                info.state,
                HttpTransferState::Completed | HttpTransferState::Failed
            );
            let forget = info.session_id == session_id && finished;
            if forget && let Some(slot) = &entry.journal {
                slot.journal.remove(id);
            }
            !forget
        });
    }

    fn new_entry(
        &self,
        info: TransferInfo,
        temp_path: Option<PathBuf>,
        journal: Option<Arc<Journal>>,
        job: impl FnOnce() -> Job,
    ) -> Result<Arc<ActiveTransfer>, NvModStatus> {
        let slot = journal
            .map(|journal| {
                Record::new(&info.transfer_id, &job()).map(|record| JournalSlot {
                    journal,
                    record: Mutex::new(record),
                })
            })
            .transpose()?;
        Ok(self.build_entry(info, temp_path, slot))
    }

    fn build_entry(
        &self,
        info: TransferInfo,
        temp_path: Option<PathBuf>,
        journal: Option<JournalSlot>,
    ) -> Arc<ActiveTransfer> {
        Arc::new(ActiveTransfer {
            info: Mutex::new(info),
            pause_requested: AtomicBool::new(false),
            cancel_requested: AtomicBool::new(false),
            suspend_requested: AtomicBool::new(false),
            stop_io: Arc::new(AtomicBool::new(false)),
            temp_path: Mutex::new(temp_path),
            resume_token: Mutex::new(None),
            settled: Mutex::new(false),
            cv: Condvar::new(),
            created_seq: self.created_seq.fetch_add(1, Ordering::Relaxed),
            journal,
        })
    }

    fn spawn(
        &self,
        transfer_id: String,
        entry: Arc<ActiveTransfer>,
        begin: Option<Duration>,
        body: impl FnOnce(&ActiveTransfer, &mut Report) -> Result<(), Stop> + Send + 'static,
    ) -> Result<String, NvModStatus> {
        let worker = Arc::clone(&entry);
        let spawned = std::thread::Builder::new()
            .name("nv-http-transfer".to_owned())
            .spawn(move || run_worker(&worker, begin, |report| body(&worker, report)));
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
        entry: &Arc<ActiveTransfer>,
        allow_replace_paused: bool,
    ) -> Result<(), NvModStatus> {
        let transfer_id = entry.info().transfer_id.clone();
        let temp_path_key = entry.lock_temp_path().clone();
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
            if let Some((id, previous)) =
                owner.and_then(|(id, _)| Some((id.clone(), map.remove(&id)?)))
            {
                previous.take_temp_path();
                if let Some(slot) = &previous.journal {
                    slot.journal.remove(&id);
                }
            }
            map.insert(transfer_id.clone(), Arc::clone(entry));
        }

        let _ = push_http_transfer_state(TransferStateEvent {
            transfer_id,
            state: HttpTransferState::Queued,
            status_code: None,
            error_message: None,
            metrics: None,
        });
        // Only now: a rejected request must not touch the record of the transfer it collided with.
        entry.record();
        Ok(())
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

        entry.wait_settled(Instant::now() + Duration::from_secs(5));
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

    /// Stops everything when the engine goes away. Background transfers keep their files and
    /// records so that the next run can continue them.
    pub(crate) fn shut_down(&self) {
        let entries = self.snapshot();
        for entry in &entries {
            if entry.is_background() {
                entry.suspend_requested.store(true, Ordering::Release);
                entry.stop_io.store(true, Ordering::Release);
            } else {
                entry.cancel_now();
            }
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        for entry in entries.iter().filter(|e| e.is_background()) {
            entry.wait_settled(deadline);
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
