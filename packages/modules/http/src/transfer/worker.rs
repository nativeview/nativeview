//! Download and upload bodies run on the worker threads of [`super::TransferManager`].

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::client::{ExchangeKind, HttpClient};
use crate::error::HttpError;
use crate::framing::clamp_len;
use crate::policy::{PROGRESS_MIN_BYTES_DELTA, PROGRESS_MIN_INTERVAL_MS};
use crate::spec::{
    HttpConflictPolicy, HttpHeader, HttpMethod, HttpRequest, HttpResponseHead,
    HttpTransactionMetrics, HttpTransferState, UploadRequest,
};
use crate::streaming::HttpResponseStream;

use super::active::ActiveTransfer;
use super::resume::ResumeToken;

const TRANSFER_BUF_BYTES: usize = 32 * 1024;

/// What to download; where to continue is the business of its [`ResumeToken`].
pub(super) struct DownloadPlan {
    pub method: HttpMethod,
    pub headers: Vec<HttpHeader>,
    pub conflict_policy: HttpConflictPolicy,
    pub expected_sha256: Option<Vec<u8>>,
    pub timeout_ms: u32,
    /// A previous run received the whole file and stopped before or while moving it.
    pub received: bool,
}

pub(super) fn default_temp_path(dest_path: &str, transfer_id: &str, nonce: u64) -> PathBuf {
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
    PathBuf::from(format!("{dest_path}.nvpart.{safe_id}.{nonce}"))
}

pub(super) struct ProgressThrottle {
    last_emit_at: Option<Instant>,
    last_emit_bytes: u64,
    min_interval: Duration,
    min_delta: u64,
}

impl ProgressThrottle {
    pub(super) fn new(initial_bytes: u64) -> Self {
        Self {
            last_emit_at: None,
            last_emit_bytes: initial_bytes,
            min_interval: Duration::from_millis(u64::from(PROGRESS_MIN_INTERVAL_MS)),
            min_delta: u64::from(PROGRESS_MIN_BYTES_DELTA),
        }
    }

    pub(super) fn should_emit(&mut self, current_bytes: u64, force: bool) -> bool {
        if force
            || self
                .last_emit_at
                .is_none_or(|t| t.elapsed() >= self.min_interval)
            || current_bytes.saturating_sub(self.last_emit_bytes) >= self.min_delta
        {
            self.last_emit_at = Some(Instant::now());
            self.last_emit_bytes = current_bytes;
            true
        } else {
            false
        }
    }
}

/// Response details attached to the final transfer state, filled in as they become known.
#[derive(Default)]
pub(super) struct Report {
    pub status: Option<u16>,
    pub metrics: Option<HttpTransactionMetrics>,
}

/// Why a transfer stopped before completing.
pub(super) enum Stop {
    /// Interrupted by a pause or cancel request; downloads carry the token to continue from here.
    Interrupted(Option<Box<ResumeToken>>),
    Failed(String),
}

impl Stop {
    fn failed(err: impl core::fmt::Display) -> Self {
        Self::Failed(err.to_string())
    }
}

/// Runs a transfer body on its worker thread and publishes the resulting state exactly once.
pub(super) fn run_worker(
    entry: &ActiveTransfer,
    begin: Option<Duration>,
    body: impl FnOnce(&mut Report) -> Result<(), Stop>,
) {
    if begin.is_some_and(|delay| !entry.sleep(delay)) {
        entry.conclude(Err(Stop::Interrupted(None)), Report::default());
        return;
    }
    entry.set_state(HttpTransferState::Running, Report::default(), None);
    let mut report = Report::default();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(&mut report)))
        .unwrap_or_else(|_| Err(Stop::Failed("transfer worker panicked".into())));
    entry.conclude(result, report);
}

/// Longest time a background transfer keeps trying to reach its server, as on Apple platforms.
const MAX_OFFLINE: Duration = Duration::from_secs(7 * 86_400);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);
/// Bounds on what a background download repeats after the process was killed.
const CHECKPOINT_BYTES: u64 = 4 * 1024 * 1024;
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(2);

/// Runs a download from `token` on. A background download outlives lost connections.
pub(super) fn download(
    client: &HttpClient,
    entry: &ActiveTransfer,
    plan: &DownloadPlan,
    mut token: ResumeToken,
    report: &mut Report,
) -> Result<(), Stop> {
    if plan.received
        && let Some(moved) = finish_interrupted_move(plan, &token)
    {
        return moved.map_err(Stop::Failed);
    }
    let mut outage = Outage::new(entry);
    loop {
        let before = token.bytes_written;
        match download_once(client, entry, plan, &mut token, report) {
            Ok(()) => {
                entry.mark_received(&token);
                return finalize_file(plan, &token).map_err(Stop::Failed);
            }
            Err(DownloadError::Http(HttpError::Cancelled)) => {
                return Err(Stop::Interrupted(Some(Box::new(token))));
            }
            Err(DownloadError::File(message)) => return Err(Stop::Failed(message)),
            Err(DownloadError::Http(err)) => {
                if token.bytes_written > before {
                    outage = Outage::new(entry);
                }
                entry.checkpoint(&token);
                match outage.wait_out(&err) {
                    Err(Stop::Interrupted(_)) => {
                        return Err(Stop::Interrupted(Some(Box::new(token))));
                    }
                    other => other?,
                }
            }
        }
    }
}

/// Lets a background transfer outlast lost connections, trying again at growing intervals.
struct Outage<'a> {
    entry: &'a ActiveTransfer,
    since: Option<Instant>,
    delay: Duration,
}

impl<'a> Outage<'a> {
    fn new(entry: &'a ActiveTransfer) -> Self {
        Self {
            entry,
            since: None,
            delay: Duration::from_millis(500),
        }
    }

    /// Returns once the next attempt is due, or why there is none.
    fn wait_out(&mut self, err: &HttpError) -> Result<(), Stop> {
        let lost_connection = matches!(err, HttpError::Io(_) | HttpError::Timeout(_));
        if !lost_connection
            || !self.entry.is_background()
            || self.since.get_or_insert_with(Instant::now).elapsed() >= MAX_OFFLINE
        {
            return Err(Stop::failed(err));
        }
        self.entry.set_state(
            HttpTransferState::WaitingForConnectivity,
            Report::default(),
            None,
        );
        if !self.entry.sleep(self.delay) {
            return Err(Stop::Interrupted(None));
        }
        self.delay = (self.delay * 2).min(MAX_RETRY_DELAY);
        self.entry
            .set_state(HttpTransferState::Running, Report::default(), None);
        Ok(())
    }
}

fn download_once(
    client: &HttpClient,
    entry: &ActiveTransfer,
    plan: &DownloadPlan,
    token: &mut ResumeToken,
    report: &mut Report,
) -> Result<(), DownloadError> {
    if plan.conflict_policy == HttpConflictPolicy::FailIfExists
        && Path::new(&token.dest_path).exists()
    {
        return Err(DownloadError::File(DEST_EXISTS.to_owned()));
    }
    if token.if_range_validator().is_none() {
        // Nothing proves that the rest would belong to the same version of the file.
        token.bytes_written = 0;
    }
    let mut stream = client.open_exchange(
        &download_request(plan, token),
        Arc::clone(&entry.stop_io),
        ExchangeKind::Transfer,
        None,
    )?;
    report.status = Some(stream.head().status);
    let result = download_body(entry, plan, &mut stream, token);
    report.metrics = Some(stream.finish_metrics());
    result
}

const DEST_EXISTS: &str = "destination file already exists";

enum DownloadError {
    Http(HttpError),
    File(String),
}

impl From<HttpError> for DownloadError {
    fn from(err: HttpError) -> Self {
        Self::Http(err)
    }
}

impl DownloadError {
    fn file(action: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |err| Self::File(format!("failed {action} download file: {err}"))
    }
}

fn download_request(plan: &DownloadPlan, token: &ResumeToken) -> HttpRequest {
    let mut headers = plan.headers.clone();
    let mut push = |name: &str, value: String| {
        headers.push(HttpHeader {
            name: name.to_owned(),
            value,
        });
    };
    if !plan
        .headers
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("accept-encoding"))
    {
        push("Accept-Encoding", "identity".to_owned());
    }
    if token.bytes_written > 0 {
        push("Range", format!("bytes={}-", token.bytes_written));
        if let Some(validator) = token.if_range_validator() {
            push("If-Range", validator.to_owned());
        }
    }
    let mut req = HttpRequest::get(&token.url);
    req.method = plan.method;
    req.headers = headers;
    req.timeout_ms = plan.timeout_ms;
    req.follow_redirects = true;
    req
}

/// Writes the response body to the temporary file, keeping `token` in step with the bytes on disk.
fn download_body(
    entry: &ActiveTransfer,
    plan: &DownloadPlan,
    stream: &mut HttpResponseStream,
    token: &mut ResumeToken,
) -> Result<(), DownloadError> {
    let head = stream.head();
    let status = head.status;
    if !(200..300).contains(&status) {
        let reason = if status == 416 {
            " Range Not Satisfiable"
        } else {
            ""
        };
        return Err(DownloadError::File(format!("HTTP {status}{reason}")));
    }
    let content_length = head
        .header("content-length")
        .and_then(|v| v.trim().parse::<u64>().ok());
    let total_bytes = if status == 206 {
        let (start, total) = parse_content_range(head).ok_or_else(|| {
            DownloadError::File("HTTP 206 missing or invalid Content-Range header".into())
        })?;
        if start != token.bytes_written {
            return Err(DownloadError::File(format!(
                "HTTP 206 Content-Range start {start} does not match expected resume offset {}",
                token.bytes_written
            )));
        }
        if let (Some(prior), Some(etag)) = (&token.etag, head.header("etag"))
            && prior != etag
        {
            return Err(DownloadError::File(
                "HTTP 206 continues a different version of the file".into(),
            ));
        }
        if let (Some(total), Some(prior)) = (total, token.total_bytes)
            && total != prior
        {
            return Err(DownloadError::File(format!(
                "HTTP 206 Content-Range total {total} does not match the {prior} bytes expected"
            )));
        }
        total
            .or(token.total_bytes)
            .or_else(|| content_length.map(|len| len.saturating_add(start)))
    } else {
        // The server ignored the range, so the representation starts over.
        token.bytes_written = 0;
        token.etag = None;
        token.last_modified = None;
        content_length
    };
    if let Some(etag) = head.header("etag") {
        token.etag = Some(etag.to_owned());
    }
    if let Some(last_modified) = head.header("last-modified") {
        token.last_modified = Some(last_modified.to_owned());
    }
    token.total_bytes = total_bytes;

    if let Some(parent) = Path::new(&token.dest_path).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(DownloadError::file("creating directory for"))?;
    }
    let mut file = open_download_temp_file(Path::new(&token.temp_path), token.bytes_written)
        .map_err(DownloadError::file("opening"))?;
    let mut hasher = plan.expected_sha256.as_ref().map(|_| Sha256::new());
    if let Some(ref mut h) = hasher {
        hash_existing_prefix(&mut file, token.bytes_written, h)
            .map_err(DownloadError::file("verifying"))?;
    }

    let mut throttle = ProgressThrottle::new(token.bytes_written);
    entry.update_progress(token.bytes_written, total_bytes, true);
    let (mut saved_bytes, mut saved_at) = (token.bytes_written, Instant::now());
    let mut buf = [0u8; TRANSFER_BUF_BYTES];
    loop {
        let n = stream.read_chunk(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(DownloadError::file("writing"))?;
        if let Some(ref mut h) = hasher {
            h.update(&buf[..n]);
        }
        token.bytes_written = token.bytes_written.saturating_add(n as u64);
        let emit = throttle.should_emit(token.bytes_written, false);
        entry.update_progress(token.bytes_written, total_bytes, emit);
        if entry.is_background()
            && (token.bytes_written - saved_bytes >= CHECKPOINT_BYTES
                || saved_at.elapsed() >= CHECKPOINT_INTERVAL)
        {
            // Data first: the record must never promise bytes that are not on disk.
            file.sync_data().map_err(DownloadError::file("syncing"))?;
            entry.checkpoint(token);
            (saved_bytes, saved_at) = (token.bytes_written, Instant::now());
        }
    }
    // A server may answer a range request with less than was asked for.
    if let Some(total) = total_bytes
        && token.bytes_written != total
    {
        return Err(DownloadError::File(format!(
            "download ended after {} of {total} bytes",
            token.bytes_written
        )));
    }
    file.sync_data().map_err(DownloadError::file("syncing"))?;

    if let (Some(expected), Some(h)) = (&plan.expected_sha256, hasher)
        && h.finalize().as_slice() != expected.as_slice()
    {
        return Err(DownloadError::File(
            "download SHA-256 integrity mismatch".into(),
        ));
    }
    entry.update_progress(
        token.bytes_written,
        total_bytes.or(Some(token.bytes_written)),
        true,
    );
    Ok(())
}

/// Moves the finished temporary file to its destination, honoring the conflict policy atomically.
pub(super) fn finalize_file(plan: &DownloadPlan, token: &ResumeToken) -> Result<(), String> {
    let (temp, dest) = (Path::new(&token.temp_path), Path::new(&token.dest_path));
    let result = match plan.conflict_policy {
        HttpConflictPolicy::Overwrite | HttpConflictPolicy::ResumeIfCompatible => {
            std::fs::rename(temp, dest)
        }
        HttpConflictPolicy::FailIfExists => match std::fs::hard_link(temp, dest) {
            Ok(()) => std::fs::remove_file(temp),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Err(err),
            // Filesystems without hard links (exFAT, some network mounts): claim the name first,
            // then replace the empty claim.
            Err(_) => OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dest)
                .and_then(|claim| {
                    // Windows refuses to replace a file that is still open.
                    drop(claim);
                    std::fs::rename(temp, dest).inspect_err(|_| {
                        let _ = std::fs::remove_file(dest);
                    })
                }),
        },
    };
    result.map_err(|err| {
        if err.kind() == io::ErrorKind::AlreadyExists {
            DEST_EXISTS.to_owned()
        } else {
            format!("failed finalizing download file: {err}")
        }
    })
}

/// Completes the move a previous run was interrupted in; `None` when the file has to be downloaded
/// again.
pub(super) fn finish_interrupted_move(
    plan: &DownloadPlan,
    token: &ResumeToken,
) -> Option<Result<(), String>> {
    let (temp, dest) = (Path::new(&token.temp_path), Path::new(&token.dest_path));
    match (temp.exists(), dest.exists()) {
        (false, moved) => moved.then_some(Ok(())),
        // Linked under both names, or replaced by an equal file.
        (true, true) if same_contents(temp, dest).unwrap_or(false) => {
            let _ = std::fs::remove_file(temp);
            Some(Ok(()))
        }
        // Our own claim on the name, made where hard links are missing.
        (true, true) if std::fs::metadata(dest).is_ok_and(|m| m.is_file() && m.len() == 0) => {
            Some(std::fs::rename(temp, dest).map_err(|err| err.to_string()))
        }
        (true, _) => Some(finalize_file(plan, token)),
    }
}

fn same_contents(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let mut left = [0u8; TRANSFER_BUF_BYTES];
    let mut right = [0u8; TRANSFER_BUF_BYTES];
    loop {
        let n = a.read(&mut left)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
    }
}

/// Opens the partial file positioned at `offset`, discarding anything beyond it.
fn open_download_temp_file(path: &Path, offset: u64) -> io::Result<File> {
    let mut file = OpenOptions::new()
        .create(offset == 0)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    file.set_len(offset)?;
    file.seek(SeekFrom::Start(offset))?;
    Ok(file)
}

pub(super) fn hash_existing_prefix(
    file: &mut File,
    len: u64,
    hasher: &mut Sha256,
) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    let mut rem = len;
    let mut buf = [0u8; TRANSFER_BUF_BYTES];
    while rem > 0 {
        let want = clamp_len(rem, buf.len());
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

/// Parses `Content-Range: bytes <start>-<end>/<total|*>` into `(start, total)`.
fn parse_content_range(head: &HttpResponseHead) -> Option<(u64, Option<u64>)> {
    let (unit, rest) = head
        .header("content-range")?
        .trim()
        .split_once(char::is_whitespace)?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range, total) = rest.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let start = start.trim().parse::<u64>().ok()?;
    let end = end.trim().parse::<u64>().ok()?;
    let total = match total.trim() {
        "*" => None,
        total => Some(total.parse::<u64>().ok()?),
    };
    (start <= end && total.is_none_or(|total| end < total)).then_some((start, total))
}

pub(super) fn upload(
    client: &HttpClient,
    entry: &ActiveTransfer,
    req: UploadRequest,
    report: &mut Report,
) -> Result<(), Stop> {
    let mut http_req = HttpRequest::get(&req.url);
    http_req.method = req.method;
    http_req.headers = req.headers;
    http_req.body_source = Some(req.body);
    http_req.timeout_ms = req.timeout_ms;
    http_req.follow_redirects = false;

    let mut outage = Outage::new(entry);
    let (resp, sent) = loop {
        let mut throttle = ProgressThrottle::new(0);
        let mut sent = 0u64;
        let mut on_progress = |now_sent: u64, total: Option<u64>| {
            sent = now_sent;
            let emit = throttle.should_emit(now_sent, false);
            entry.update_progress(now_sent, total, emit);
        };
        let result = client.execute_buffered(
            &http_req,
            &entry.stop_io,
            ExchangeKind::Transfer,
            Some(&mut on_progress),
        );
        match result {
            Ok(resp) => break (resp, sent),
            Err(HttpError::Cancelled) => return Err(Stop::Interrupted(None)),
            // The server may have applied the request before the connection broke.
            Err(err) if !super::is_repeatable(req.method) => return Err(Stop::failed(err)),
            Err(err) => outage.wait_out(&err)?,
        }
    };
    report.status = Some(resp.status);
    report.metrics = resp.metrics;
    entry.update_progress(sent, Some(sent), true);
    if (200..300).contains(&resp.status) {
        Ok(())
    } else {
        Err(Stop::Failed(format!("HTTP {}", resp.status)))
    }
}
