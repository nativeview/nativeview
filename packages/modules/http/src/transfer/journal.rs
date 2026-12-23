//! On-disk record of a background session's transfers, from which they continue after the process
//! ended.
//!
//! Each transfer has one file, replaced atomically. Requests may carry credentials, so the
//! directory is only accessible to its owner.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use minicbor::{Decode, Encode};
use nativeview_abi::NvModStatus;
use nativeview_abi::codec::{ByteReader, ByteWriter, NvDecode, NvEncode};
use nativeview_hash::xxh64;

use crate::spec::{DownloadRequest, HttpTransferState, TransferInfo, UploadRequest};

const RECORD_EXTENSION: &str = "transfer";

/// The request a journaled transfer was started with.
pub(super) enum Job {
    Download(DownloadRequest),
    Upload(UploadRequest),
}

/// Persistent form of one transfer.
#[derive(Debug, Clone, Encode, Decode)]
pub(super) struct Record {
    #[n(0)]
    pub transfer_id: String,
    #[n(1)]
    is_upload: bool,
    /// Wire encoding of the request.
    #[n(2)]
    request: Vec<u8>,
    #[n(3)]
    state: u8,
    #[n(4)]
    pub resume_token: Option<Vec<u8>>,
    #[n(5)]
    pub bytes_transferred: u64,
    #[n(6)]
    pub total_bytes: Option<u64>,
    #[n(7)]
    pub status_code: Option<u16>,
    #[n(8)]
    pub error_message: Option<String>,
}

impl Record {
    pub(super) fn new(transfer_id: &str, job: &Job) -> Result<Self, NvModStatus> {
        let mut w = ByteWriter::new();
        let is_upload = match job {
            Job::Download(req) => req.encode(&mut w).map(|()| false),
            Job::Upload(req) => req.encode(&mut w).map(|()| true),
        }
        .map_err(|_| NvModStatus::Codec)?;
        Ok(Self {
            transfer_id: transfer_id.to_owned(),
            is_upload,
            request: w.into_bytes(),
            state: HttpTransferState::Queued as u8,
            resume_token: None,
            bytes_transferred: 0,
            total_bytes: None,
            status_code: None,
            error_message: None,
        })
    }

    pub(super) fn update(&mut self, info: &TransferInfo, resume_token: Option<Vec<u8>>) {
        self.state = info.state as u8;
        self.resume_token = resume_token;
        self.bytes_transferred = info.bytes_transferred;
        self.total_bytes = info.total_bytes;
        self.status_code = info.status_code;
        self.error_message.clone_from(&info.error_message);
    }

    pub(super) fn job(&self) -> Option<Job> {
        let mut r = ByteReader::new(&self.request);
        let job = if self.is_upload {
            Job::Upload(UploadRequest::decode(&mut r).ok()?)
        } else {
            Job::Download(DownloadRequest::decode(&mut r).ok()?)
        };
        r.finish().ok()?;
        Some(job)
    }

    /// The recorded state; one that was in progress counts as queued.
    pub(super) fn state(&self) -> HttpTransferState {
        [
            HttpTransferState::Paused,
            HttpTransferState::Completed,
            HttpTransferState::Failed,
        ]
        .into_iter()
        .find(|state| *state as u8 == self.state)
        .unwrap_or(HttpTransferState::Queued)
    }
}

/// Journal of one background session, held exclusively while the session is open.
#[derive(Debug)]
pub(crate) struct Journal {
    dir: PathBuf,
    background_session_id: String,
    tmp_nonce: AtomicU64,
    _lock: File,
}

impl Journal {
    /// Opens the journal of `background_session_id` below `root`. Fails with `InvalidArg` while
    /// another session or process has it open.
    pub(crate) fn open(root: &Path, background_session_id: &str) -> Result<Self, NvModStatus> {
        if background_session_id.trim().is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let name = xxh64(background_session_id.as_bytes(), 0x4E56_4854_4A4E_4C31);
        let dir = root.join(format!("{name:016x}"));
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir).map_err(|_| NvModStatus::IoError)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("lock"))
            .map_err(|_| NvModStatus::IoError)?;
        lock.try_lock().map_err(|_| NvModStatus::InvalidArg)?;
        Ok(Self {
            dir,
            background_session_id: background_session_id.to_owned(),
            tmp_nonce: AtomicU64::new(1),
            _lock: lock,
        })
    }

    pub(crate) fn background_session_id(&self) -> &str {
        &self.background_session_id
    }

    /// Reads every intact record, in no particular order.
    pub(super) fn load(&self) -> Vec<Record> {
        let Ok(dir) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        dir.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == RECORD_EXTENSION))
            .filter_map(|e| std::fs::read(e.path()).ok())
            .filter_map(|bytes| minicbor::decode::<Record>(&bytes).ok())
            .collect()
    }

    fn path(&self, transfer_id: &str) -> PathBuf {
        let name = xxh64(transfer_id.as_bytes(), 0x4E56_4854_5846_4552);
        self.dir.join(format!("{name:016x}.{RECORD_EXTENSION}"))
    }

    pub(super) fn write(&self, record: &Record) -> std::io::Result<()> {
        let bytes = minicbor::to_vec(record).map_err(std::io::Error::other)?;
        let nonce = self.tmp_nonce.fetch_add(1, Ordering::Relaxed);
        let tmp = self.dir.join(format!("{nonce}.tmp"));
        let mut file = File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_data()?;
        drop(file);
        std::fs::rename(&tmp, self.path(&record.transfer_id))
    }

    pub(super) fn remove(&self, transfer_id: &str) {
        let _ = std::fs::remove_file(self.path(transfer_id));
    }
}

/// Where background transfers of this application are recorded by default; `None` where the
/// operating system runs them itself.
pub(crate) fn default_state_root() -> Option<PathBuf> {
    let base = if cfg!(target_os = "linux") {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state")))?
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
    } else {
        return None;
    };
    let app = std::env::current_exe().ok()?;
    Some(base.join("nativeview/http").join(app.file_stem()?))
}
