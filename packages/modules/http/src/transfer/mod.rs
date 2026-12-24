//! Resumable disk downloads and streaming disk uploads with atomic temp-file finalization,
//! streaming SHA-256 verification, CBOR `resume_token` pause/resume (`Range` + `If-Range`
//! 206/200/416 handling), a journal for transfers that outlive the process, `ConflictPolicy`, and throttled `transfer_progress` / `transfer_state` events.

mod active;
mod journal;
mod restore;
pub mod resume;
mod serviced;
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
use crate::platform::service::SessionService;
use crate::spec::{
    DownloadRequest, HttpBodySource, HttpConflictPolicy, HttpMethod, HttpNetworkConstraints,
    HttpTransferMode, HttpTransferState, ResumeTransferRequest, TransferInfo, TransferStateEvent,
    UploadRequest, push_http_transfer_state,
};

use active::{ActiveTransfer, JournalSlot, is_finished};
use journal::{Job, Record};
pub(crate) use journal::{Journal, default_state_root};
pub use resume::ResumeToken;
use serviced::Detour;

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
    /// Service of the system for background transfers of this session.
    pub service: Option<SessionService>,
}

impl Owner {
    fn journal_for(&self, mode: &HttpTransferMode) -> Option<Arc<Journal>> {
        match mode {
            HttpTransferMode::Foreground => None,
            HttpTransferMode::Background(_) => self.journal.clone(),
        }
    }
}

/// How a download came about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    New,
    Resumed,
    /// Read from the journal. `received`: only the move to the destination may be missing.
    Restored {
        received: bool,
    },
}

/// Validates scheduling options and returns how long to wait before starting. Restrictions this
/// engine cannot observe are refused rather than ignored.
fn begin_time(
    owner: &Owner,
    mode: &HttpTransferMode,
    constraints: Option<&HttpNetworkConstraints>,
    serviced: bool,
) -> Result<Option<Duration>, NvModStatus> {
    if constraints.is_some_and(HttpNetworkConstraints::restricts) {
        return Err(NvModStatus::Unsupported);
    }
    let HttpTransferMode::Background(options) = mode else {
        return Ok(None);
    };
    if owner.journal.is_none()
        || (options.requires_unmetered && !serviced)
        || options.requires_charging
    {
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

fn needs_unmetered(mode: &HttpTransferMode) -> bool {
    matches!(mode, HttpTransferMode::Background(options) if options.requires_unmetered)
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
            service_task: None,
        };
        self.run_download(owner, id, req, token, Origin::New)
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
        let request = DownloadRequest {
            transfer_id: Some(id.clone()),
            url: token.url.clone(),
            method: HttpMethod::Get,
            headers: req.headers,
            dest_path: token.dest_path.clone(),
            conflict_policy: req.conflict_policy,
            expected_sha256: req.expected_sha256,
            mode: req.mode,
            constraints: req.constraints,
            timeout_ms: req.timeout_ms,
        };
        self.run_download(owner, id, request, token, Origin::Resumed)
    }

    fn run_download(
        &self,
        owner: Owner,
        transfer_id: String,
        mut req: DownloadRequest,
        mut token: ResumeToken,
        origin: Origin,
    ) -> Result<String, NvModStatus> {
        // The engine decides where to continue.
        req.headers.retain(|h| {
            !h.name.eq_ignore_ascii_case("range") && !h.name.eq_ignore_ascii_case("if-range")
        });
        if req
            .expected_sha256
            .as_ref()
            .is_some_and(|sha| sha.len() != 32)
        {
            return Err(NvModStatus::InvalidArg);
        }
        let received = matches!(origin, Origin::Restored { received: true });
        if !received
            && req.conflict_policy == HttpConflictPolicy::FailIfExists
            && Path::new(&token.dest_path).exists()
        {
            return Err(NvModStatus::InvalidArg);
        }
        let on_disk = std::fs::metadata(&token.temp_path).map_or(0, |m| m.len());
        token.bytes_written = token.bytes_written.min(on_disk);
        let service = owner.service.clone().filter(|s| s.carries_download(&req));
        let begin = begin_time(
            &owner,
            &req.mode,
            req.constraints.as_ref(),
            service.is_some(),
        )?;
        let unmetered_only = needs_unmetered(&req.mode);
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
            received,
        };
        let entry = self.new_entry(
            info,
            Some(PathBuf::from(&token.temp_path)),
            owner.journal_for(&req.mode),
            // Also when it only has to end what the service had begun.
            owner.service.as_ref(),
            || Job::Download(req),
        )?;
        let had_service_task = token.service_task.is_some();
        entry.set_service_task(token.service_task.take());
        if let Some(slot) = &entry.journal {
            slot.record
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .received = received;
            *entry.resume_token.lock().unwrap_or_else(|e| e.into_inner()) =
                token.encode_cbor().ok();
        }
        self.register_transfer(&entry, origin != Origin::New)?;
        if service.is_none() && had_service_task {
            // For example because it became a foreground transfer.
            entry.leave_service(&mut token);
        }
        let client = owner.client;
        self.spawn(
            transfer_id,
            entry,
            begin,
            move |entry, report| match &service {
                Some(service) => {
                    match serviced::download(
                        service,
                        entry,
                        &plan,
                        unmetered_only,
                        &mut token,
                        report,
                    ) {
                        Err(Detour::Refused) => {
                            entry.leave_service(&mut token);
                            download(&client, entry, &plan, token, report)
                        }
                        Err(Detour::Stop(stop)) => Err(stop),
                        Ok(()) => Ok(()),
                    }
                }
                None => download(&client, entry, &plan, token, report),
            },
        )
    }

    pub(crate) fn start_upload(
        &self,
        owner: Owner,
        req: UploadRequest,
    ) -> Result<String, NvModStatus> {
        self.run_upload(owner, req, None)
    }

    /// `service_task`: the task of the system's service that already carries this upload.
    fn run_upload(
        &self,
        owner: Owner,
        req: UploadRequest,
        service_task: Option<String>,
    ) -> Result<String, NvModStatus> {
        if matches!(req.body, HttpBodySource::Stream) {
            return Err(NvModStatus::InvalidArg);
        }
        let service = owner
            .service
            .clone()
            .filter(|s| s.carries_upload(&req).is_some());
        if service_task.is_some() && service.is_none() && !is_repeatable(req.method) {
            // The service was carrying it and may have finished; sending it here could repeat it.
            return Err(NvModStatus::Unsupported);
        }
        let begin = begin_time(
            &owner,
            &req.mode,
            req.constraints.as_ref(),
            service.is_some(),
        )?;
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
        let journal = owner.journal_for(&req.mode);
        let entry = self.new_entry(info, None, journal, service.as_ref(), || {
            Job::Upload(req.clone())
        })?;
        entry.set_service_task(service_task);
        self.register_transfer(&entry, false)?;
        let client = owner.client;
        self.spawn(
            transfer_id,
            entry,
            begin,
            move |entry, report| match service
                .as_ref()
                .and_then(|s| Some((s, s.carries_upload(&req)?)))
            {
                Some((service, path)) => {
                    let unmetered_only = needs_unmetered(&req.mode);
                    match serviced::upload(service, entry, &req, path, unmetered_only, report) {
                        Err(Detour::Refused) => {
                            entry.set_service_task(None);
                            entry.record();
                            upload(&client, entry, req, report)
                        }
                        Err(Detour::Stop(stop)) => Err(stop),
                        Ok(()) => Ok(()),
                    }
                }
                None => upload(&client, entry, req, report),
            },
        )
    }

    fn new_entry(
        &self,
        info: TransferInfo,
        temp_path: Option<PathBuf>,
        journal: Option<Arc<Journal>>,
        service: Option<&SessionService>,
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
        Ok(self.build_entry(info, temp_path, slot, service))
    }

    fn build_entry(
        &self,
        info: TransferInfo,
        temp_path: Option<PathBuf>,
        journal: Option<JournalSlot>,
        service: Option<&SessionService>,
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
            service: service.map(|session| Arc::clone(&session.service)),
            service_task: Mutex::new(None),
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
            forget(&transfer_id, &entry);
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
                forget(&id, &previous);
            }
            if let Some(finished) = map.insert(transfer_id.clone(), Arc::clone(entry)) {
                forget(&transfer_id, &finished);
            }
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

    /// Cancels what a session was transferring. Results of a background session that nobody has
    /// acknowledged stay in its journal, which can be opened again at once.
    pub(crate) fn close_session(&self, session_id: u64, journal: Option<&Journal>) {
        let mut owned = Vec::new();
        self.lock_transfers().retain(|_, entry| {
            let keep = entry.info().session_id != session_id;
            if !keep {
                owned.push(Arc::clone(entry));
            }
            keep
        });
        let mut unfinished = Vec::new();
        for entry in owned {
            let (id, finished) = {
                let info = entry.info();
                (info.transfer_id.clone(), is_finished(info.state))
            };
            if !finished {
                entry.cancel_now();
                unfinished.push(id);
            }
        }
        if let Some(journal) = journal {
            journal.close(unfinished.iter().map(String::as_str));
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
            if let Some(slot) = &entry.journal {
                slot.journal.close(std::iter::empty());
            }
        }
    }
}

/// Removes the persistent record of a transfer that is no longer tracked.
fn forget(transfer_id: &str, entry: &ActiveTransfer) {
    if let Some(slot) = &entry.journal {
        slot.journal.remove(transfer_id);
    }
}

fn prune_finished_transfers(map: &mut HashMap<String, Arc<ActiveTransfer>>, target_len: usize) {
    let mut finished: Vec<(String, u64)> = map
        .iter()
        .filter(|(_, entry)| is_finished(entry.info().state))
        .map(|(id, entry)| (id.clone(), entry.created_seq))
        .collect();
    finished.sort_by_key(|(_, seq)| *seq);
    for (k, _) in finished {
        if map.len() <= target_len {
            break;
        }
        if let Some(entry) = map.remove(&k) {
            forget(&k, &entry);
        }
    }
}
