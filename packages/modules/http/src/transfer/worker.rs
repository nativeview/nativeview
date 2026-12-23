//! Download and upload execution workers for [`super::TransferManager`].

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::client::HttpClient;
use crate::error::HttpError;
use crate::policy::{PROGRESS_MIN_BYTES_DELTA, PROGRESS_MIN_INTERVAL_MS};
use crate::spec::{
    HttpConflictPolicy, HttpHeader, HttpMethod, HttpRequest, HttpTransferState, UploadRequest,
};

use super::ActiveTransfer;
use super::resume::ResumeToken;

const TRANSFER_BUF_BYTES: usize = 32 * 1024;

pub(super) struct DownloadPlan {
    pub url: String,
    pub method: HttpMethod,
    pub headers: Vec<HttpHeader>,
    pub dest_path: PathBuf,
    pub temp_path: PathBuf,
    pub conflict_policy: HttpConflictPolicy,
    pub expected_sha256: Option<Vec<u8>>,
    pub timeout_ms: u32,
    pub resume_from: u64,
    pub if_range: Option<String>,
    pub prior_etag: Option<String>,
    pub prior_last_modified: Option<String>,
}

pub(super) fn default_temp_path(dest_path: &str, transfer_id: &str) -> PathBuf {
    let safe_id: String = transfer_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    PathBuf::from(format!("{dest_path}.nvpart.{safe_id}"))
}

struct ProgressThrottle {
    last_emit_at: Instant,
    last_emit_bytes: u64,
    min_interval: Duration,
    min_delta: u64,
}

impl ProgressThrottle {
    fn new(initial_bytes: u64) -> Self {
        Self {
            last_emit_at: Instant::now() - Duration::from_secs(1),
            last_emit_bytes: initial_bytes,
            min_interval: Duration::from_millis(u64::from(PROGRESS_MIN_INTERVAL_MS)),
            min_delta: u64::from(PROGRESS_MIN_BYTES_DELTA),
        }
    }

    fn should_emit(&mut self, current_bytes: u64, force: bool) -> bool {
        if force
            || self.last_emit_at.elapsed() >= self.min_interval
            || current_bytes.saturating_sub(self.last_emit_bytes) >= self.min_delta
        {
            self.last_emit_at = Instant::now();
            self.last_emit_bytes = current_bytes;
            true
        } else {
            false
        }
    }
}

pub(super) fn run_download_worker(
    client: Arc<HttpClient>,
    entry: Arc<ActiveTransfer>,
    plan: DownloadPlan,
) {
    entry.set_state(HttpTransferState::Running, None, None, None);

    if plan.conflict_policy == HttpConflictPolicy::FailIfExists && plan.dest_path.exists() {
        entry.set_state(
            HttpTransferState::Failed,
            None,
            Some("destination file already exists".into()),
            None,
        );
        return;
    }

    let mut headers = plan.headers.clone();
    if !headers
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("accept-encoding"))
    {
        headers.push(HttpHeader {
            name: "Accept-Encoding".to_owned(),
            value: "identity".to_owned(),
        });
    }
    if plan.resume_from > 0 {
        headers.retain(|h| {
            !h.name.eq_ignore_ascii_case("range") && !h.name.eq_ignore_ascii_case("if-range")
        });
        headers.push(HttpHeader {
            name: "Range".to_owned(),
            value: format!("bytes={}-", plan.resume_from),
        });
        if let Some(ref validator) = plan.if_range {
            headers.push(HttpHeader {
                name: "If-Range".to_owned(),
                value: validator.clone(),
            });
        }
    }

    let mut req = HttpRequest::get(&plan.url);
    req.method = plan.method;
    req.headers = headers;
    req.timeout_ms = plan.timeout_ms;
    req.follow_redirects = true;

    let mut stream = match client.open_response_stream_internal(
        &req,
        Arc::clone(&entry.cancel_requested),
        None,
        true,
    ) {
        Ok(s) => s,
        Err(HttpError::Cancelled) => {
            let _ = std::fs::remove_file(&plan.temp_path);
            entry.set_state(HttpTransferState::Cancelled, None, None, None);
            return;
        }
        Err(err) => {
            entry.set_state(
                HttpTransferState::Failed,
                None,
                Some(err.to_string()),
                None,
            );
            return;
        }
    };

    let status = stream.head().status;
    if !(200..300).contains(&status) {
        let metrics = stream.finish_metrics();
        entry.set_state(
            HttpTransferState::Failed,
            Some(status),
            Some(format!("HTTP {status}")),
            Some(metrics),
        );
        return;
    }

    let etag = stream
        .head()
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("etag"))
        .map(|h| h.value.clone())
        .or_else(|| plan.prior_etag.clone());
    let last_modified = stream
        .head()
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("last-modified"))
        .map(|h| h.value.clone())
        .or_else(|| plan.prior_last_modified.clone());
    let content_length = stream
        .head()
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("content-length"))
        .and_then(|h| h.value.trim().parse::<u64>().ok());

    let resumed_206 = status == 206 && plan.resume_from > 0;
    let total_bytes = if resumed_206 {
        parse_content_range_total(&stream.head().headers)
            .or_else(|| content_length.map(|cl| cl.saturating_add(plan.resume_from)))
    } else {
        content_length
    };

    if let Some(parent) = plan.dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }

    let mut file = match open_download_temp_file(&plan.temp_path, resumed_206, plan.resume_from) {
        Ok(f) => f,
        Err(err) => {
            entry.set_state(
                HttpTransferState::Failed,
                Some(status),
                Some(err.to_string()),
                None,
            );
            return;
        }
    };

    let mut bytes_written: u64 = if resumed_206 { plan.resume_from } else { 0 };
    let mut hasher = plan.expected_sha256.as_ref().map(|_| Sha256::new());
    if let Some(ref mut h) = hasher
        && bytes_written > 0
        && let Err(err) = hash_existing_prefix(&mut file, bytes_written, h)
    {
        entry.set_state(
            HttpTransferState::Failed,
            Some(status),
            Some(err.to_string()),
            None,
        );
        return;
    }

    let mut throttle = ProgressThrottle::new(bytes_written);
    entry.update_progress(bytes_written, total_bytes, true);

    let mut buf = [0u8; TRANSFER_BUF_BYTES];
    loop {
        if entry.cancel_requested.load(Ordering::Acquire) {
            drop(file);
            let _ = std::fs::remove_file(&plan.temp_path);
            let metrics = stream.finish_metrics();
            entry.set_state(HttpTransferState::Cancelled, Some(status), None, Some(metrics));
            return;
        }
        if entry.pause_requested.load(Ordering::Acquire) {
            let _ = file.flush();
            drop(file);
            let token = ResumeToken {
                url: plan.url.clone(),
                etag: etag.clone(),
                last_modified: last_modified.clone(),
                bytes_written,
                temp_path: plan.temp_path.to_string_lossy().into_owned(),
                dest_path: plan.dest_path.to_string_lossy().into_owned(),
                total_bytes,
            };
            if let Ok(encoded) = token.encode_cbor() {
                *entry.resume_token.lock().unwrap_or_else(|e| e.into_inner()) = Some(encoded);
            }
            let metrics = stream.finish_metrics();
            entry.set_state(HttpTransferState::Paused, Some(status), None, Some(metrics));
            return;
        }

        match stream.read_chunk(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if let Err(err) = file.write_all(&buf[..n]) {
                    drop(file);
                    let _ = std::fs::remove_file(&plan.temp_path);
                    entry.set_state(
                        HttpTransferState::Failed,
                        Some(status),
                        Some(format!("failed writing download file: {err}")),
                        None,
                    );
                    return;
                }
                if let Some(ref mut h) = hasher {
                    h.update(&buf[..n]);
                }
                bytes_written = bytes_written.saturating_add(n as u64);
                let emit = throttle.should_emit(bytes_written, false);
                entry.update_progress(bytes_written, total_bytes, emit);
            }
            Err(HttpError::Cancelled) => {
                drop(file);
                let _ = std::fs::remove_file(&plan.temp_path);
                let metrics = stream.finish_metrics();
                entry.set_state(HttpTransferState::Cancelled, Some(status), None, Some(metrics));
                return;
            }
            Err(err) => {
                drop(file);
                let metrics = stream.finish_metrics();
                entry.set_state(
                    HttpTransferState::Failed,
                    Some(status),
                    Some(err.to_string()),
                    Some(metrics),
                );
                return;
            }
        }
    }

    if let Err(err) = file.flush().and_then(|()| file.sync_data()) {
        drop(file);
        let _ = std::fs::remove_file(&plan.temp_path);
        entry.set_state(
            HttpTransferState::Failed,
            Some(status),
            Some(format!("failed syncing download file: {err}")),
            None,
        );
        return;
    }
    drop(file);

    if let (Some(expected), Some(h)) = (&plan.expected_sha256, hasher) {
        let actual: [u8; 32] = h.finalize().into();
        if actual.as_slice() != expected.as_slice() {
            let _ = std::fs::remove_file(&plan.temp_path);
            let metrics = stream.finish_metrics();
            entry.set_state(
                HttpTransferState::Failed,
                Some(status),
                Some("download SHA-256 integrity mismatch".into()),
                Some(metrics),
            );
            return;
        }
    }

    if plan.conflict_policy == HttpConflictPolicy::FailIfExists && plan.dest_path.exists() {
        let _ = std::fs::remove_file(&plan.temp_path);
        entry.set_state(
            HttpTransferState::Failed,
            Some(status),
            Some("destination file already exists".into()),
            None,
        );
        return;
    }

    if let Err(err) = std::fs::rename(&plan.temp_path, &plan.dest_path) {
        let _ = std::fs::remove_file(&plan.temp_path);
        entry.set_state(
            HttpTransferState::Failed,
            Some(status),
            Some(format!("failed finalizing download file: {err}")),
            None,
        );
        return;
    }

    entry.update_progress(bytes_written, total_bytes.or(Some(bytes_written)), true);
    let metrics = stream.finish_metrics();
    entry.set_state(HttpTransferState::Completed, Some(status), None, Some(metrics));
}

fn open_download_temp_file(path: &Path, append_from_offset: bool, offset: u64) -> io::Result<File> {
    if append_from_offset {
        let mut f = OpenOptions::new().read(true).write(true).open(path)?;
        f.set_len(offset)?;
        f.seek(SeekFrom::Start(offset))?;
        Ok(f)
    } else {
        OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(path)
    }
}

fn hash_existing_prefix(file: &mut File, len: u64, hasher: &mut Sha256) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    let mut rem = len;
    let mut buf = [0u8; TRANSFER_BUF_BYTES];
    while rem > 0 {
        let want = (rem as usize).min(buf.len());
        let n = file.read(&mut buf[..want])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "partial file truncated before expected resume offset",
            ));
        }
        hasher.update(&buf[..n]);
        rem -= n as u64;
    }
    file.seek(SeekFrom::Start(len))?;
    Ok(())
}

fn parse_content_range_total(headers: &[HttpHeader]) -> Option<u64> {
    let val = headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("content-range"))?
        .value
        .trim();
    let (_, total_str) = val.rsplit_once('/')?;
    if total_str == "*" {
        return None;
    }
    total_str.trim().parse::<u64>().ok()
}

pub(super) fn run_upload_worker(
    client: Arc<HttpClient>,
    entry: Arc<ActiveTransfer>,
    req: UploadRequest,
) {
    entry.set_state(HttpTransferState::Running, None, None, None);

    let mut http_req = HttpRequest::get(&req.url);
    http_req.method = req.method;
    http_req.headers = req.headers;
    http_req.body_source = Some(req.body);
    http_req.timeout_ms = req.timeout_ms;
    http_req.follow_redirects = false;

    let mut throttle = ProgressThrottle::new(0);
    let progress_entry = Arc::clone(&entry);
    let mut on_progress = move |sent: u64, total: Option<u64>| {
        let emit = throttle.should_emit(sent, false);
        progress_entry.update_progress(sent, total, emit);
    };

    match client.send_cancellable_with_upload_progress(
        &http_req,
        &entry.cancel_requested,
        Some(&mut on_progress),
    ) {
        Ok(resp) => {
            let final_bytes = resp.metrics.as_ref().map_or(0, |m| m.request_wire_bytes);
            entry.update_progress(final_bytes, Some(final_bytes), true);
            if (200..300).contains(&resp.status) {
                entry.set_state(
                    HttpTransferState::Completed,
                    Some(resp.status),
                    None,
                    resp.metrics,
                );
            } else {
                entry.set_state(
                    HttpTransferState::Failed,
                    Some(resp.status),
                    Some(format!("HTTP {}", resp.status)),
                    resp.metrics,
                );
            }
        }
        Err(HttpError::Cancelled) => {
            entry.set_state(HttpTransferState::Cancelled, None, None, None);
        }
        Err(err) => {
            entry.set_state(
                HttpTransferState::Failed,
                None,
                Some(err.to_string()),
                None,
            );
        }
    }
}
