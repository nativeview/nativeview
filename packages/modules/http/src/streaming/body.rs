//! Zero-RAM-buffering request body streaming (`Bytes`, disk `File` slices, lazy `Multipart`
//! assembly directly from disk, and chunked push `Stream`).

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nativeview_hash::xxh64;

use crate::error::HttpError;
use crate::framing::{check_cancel_or_deadline, map_io_err};
use crate::spec::{HttpBodySource, HttpHeader, HttpMultipartPart, HttpMultipartSource};
use crate::url::{validate_header_name, validate_header_value};

const STREAM_IO_BUF_SIZE: usize = 16 * 1024;
static BOUNDARY_SEQ: AtomicU64 = AtomicU64::new(1);

/// Bounded push-channel feeding chunks from `write_stream_chunk` into an outgoing HTTP/1.1
/// `Transfer-Encoding: chunked` request body.
pub(crate) struct UploadChunkChannel {
    state: Mutex<UploadChannelState>,
    cv: Condvar,
    max_queued_bytes: usize,
}

struct UploadChannelState {
    queue: VecDeque<Vec<u8>>,
    queued_bytes: usize,
    eof: bool,
    closed: bool,
}

impl UploadChunkChannel {
    pub(crate) fn new(max_queued_bytes: usize) -> Self {
        Self {
            state: Mutex::new(UploadChannelState {
                queue: VecDeque::new(),
                queued_bytes: 0,
                eof: false,
                closed: false,
            }),
            cv: Condvar::new(),
            max_queued_bytes: max_queued_bytes.max(16 * 1024),
        }
    }

    pub(crate) fn push(&self, data: Vec<u8>, eof: bool) -> Result<(), HttpError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while !st.closed && !st.eof && !data.is_empty() && st.queued_bytes >= self.max_queued_bytes
        {
            st = self.cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        if st.closed {
            return Err(HttpError::Cancelled);
        }
        if st.eof {
            return Err(HttpError::InvalidRequest(
                "cannot write chunk after stream EOF".into(),
            ));
        }
        if !data.is_empty() {
            st.queued_bytes = st.queued_bytes.saturating_add(data.len());
            st.queue.push_back(data);
        }
        if eof {
            st.eof = true;
        }
        self.cv.notify_all();
        Ok(())
    }

    pub(crate) fn close(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.closed = true;
        st.queue.clear();
        st.queued_bytes = 0;
        self.cv.notify_all();
    }

    pub(crate) fn pop_next(
        &self,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<Option<Vec<u8>>, HttpError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if cancel.load(Ordering::Acquire) || st.closed {
                return Err(HttpError::Cancelled);
            }
            if let Some(chunk) = st.queue.pop_front() {
                st.queued_bytes = st.queued_bytes.saturating_sub(chunk.len());
                self.cv.notify_all();
                return Ok(Some(chunk));
            }
            if st.eof {
                return Ok(None);
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(HttpError::Timeout(
                    "HTTP streaming request body timed out waiting for chunk".into(),
                ));
            };
            let wait = rem.min(std::time::Duration::from_millis(50));
            let (guard, _) = self
                .cv
                .wait_timeout(st, wait)
                .unwrap_or_else(|e| e.into_inner());
            st = guard;
        }
    }
}

/// Prepared request body plan resolved before writing HTTP/1.1 request headers.
pub(crate) enum PreparedBody<'a> {
    Empty,
    Bytes(&'a [u8]),
    File {
        path: String,
        offset: u64,
        len: u64,
    },
    Multipart {
        boundary: String,
        parts: Vec<PreparedPart>,
        total_len: u64,
    },
    ChunkedStream(Arc<UploadChunkChannel>),
}

pub(crate) struct PreparedPart {
    header_bytes: Vec<u8>,
    source: PreparedPartSource,
}

enum PreparedPartSource {
    Bytes(Vec<u8>),
    File { path: String, offset: u64, len: u64 },
}

impl<'a> PreparedBody<'a> {
    /// Returns the exact `Content-Length` if known ahead of time (`None` for chunked push streams).
    #[must_use]
    pub(crate) fn content_length(&self) -> Option<u64> {
        match self {
            Self::Empty => Some(0),
            Self::Bytes(b) => Some(b.len() as u64),
            Self::File { len, .. } => Some(*len),
            Self::Multipart { total_len, .. } => Some(*total_len),
            Self::ChunkedStream(_) => None,
        }
    }

    /// Returns the auto-generated `Content-Type` header value for `Multipart` bodies, if any.
    #[must_use]
    pub(crate) fn auto_content_type(&self) -> Option<String> {
        match self {
            Self::Multipart { boundary, .. } => {
                Some(format!("multipart/form-data; boundary={boundary}"))
            }
            _ => None,
        }
    }

    /// Returns `true` when this body uses `Transfer-Encoding: chunked`.
    #[must_use]
    pub(crate) fn is_chunked(&self) -> bool {
        matches!(self, Self::ChunkedStream(_))
    }

    /// Resolves `inline_body` and optional `source` into a validated [`PreparedBody`].
    pub(crate) fn prepare(
        inline_body: &'a [u8],
        source: Option<&'a HttpBodySource>,
        upload_channel: Option<Arc<UploadChunkChannel>>,
    ) -> Result<Self, HttpError> {
        if !inline_body.is_empty() && source.is_some() {
            return Err(HttpError::InvalidRequest(
                "HttpRequest cannot set both non-empty `body` and `body_source`".into(),
            ));
        }
        match source {
            None => {
                if inline_body.is_empty() {
                    Ok(Self::Empty)
                } else {
                    Ok(Self::Bytes(inline_body))
                }
            }
            Some(HttpBodySource::Empty) => Ok(Self::Empty),
            Some(HttpBodySource::Bytes(b)) => {
                if b.is_empty() {
                    Ok(Self::Empty)
                } else {
                    Ok(Self::Bytes(b.as_slice()))
                }
            }
            Some(HttpBodySource::File {
                path,
                offset,
                length,
            }) => {
                let len = resolve_file_slice_len(path, *offset, *length)?;
                Ok(Self::File {
                    path: path.clone(),
                    offset: *offset,
                    len,
                })
            }
            Some(HttpBodySource::Multipart { boundary, parts }) => {
                prepare_multipart(boundary.as_deref(), parts)
            }
            Some(HttpBodySource::Stream) => {
                let ch = upload_channel.ok_or_else(|| {
                    HttpError::InvalidRequest(
                        "HttpBodySource::Stream requires `open_stream` + `write_stream_chunk`"
                            .into(),
                    )
                })?;
                Ok(Self::ChunkedStream(ch))
            }
        }
    }

    /// Streams the prepared body directly into `writer` without buffering files in RAM, returning
    /// total wire payload bytes written and invoking optional `on_progress(bytes_written)`.
    pub(crate) fn write_to<W: Write>(
        &self,
        writer: &mut W,
        cancel: &AtomicBool,
        deadline: Instant,
        mut on_progress: Option<&mut dyn FnMut(u64)>,
    ) -> Result<u64, HttpError> {
        let mut written_total = 0u64;
        match self {
            Self::Empty => Ok(0),
            Self::Bytes(bytes) => {
                if !bytes.is_empty() {
                    check_cancel_or_deadline(cancel, deadline)?;
                    writer
                        .write_all(bytes)
                        .map_err(|e| map_io_err(e, cancel, deadline))?;
                    written_total = bytes.len() as u64;
                    if let Some(cb) = on_progress.as_mut() {
                        cb(written_total);
                    }
                }
                Ok(written_total)
            }
            Self::File { path, offset, len } => stream_file_slice(
                writer,
                path,
                *offset,
                *len,
                cancel,
                deadline,
                &mut written_total,
                &mut on_progress,
            )
            .map(|()| written_total),
            Self::Multipart {
                boundary, parts, ..
            } => {
                for part in parts {
                    check_cancel_or_deadline(cancel, deadline)?;
                    writer
                        .write_all(&part.header_bytes)
                        .map_err(|e| map_io_err(e, cancel, deadline))?;
                    written_total = written_total.saturating_add(part.header_bytes.len() as u64);
                    match &part.source {
                        PreparedPartSource::Bytes(b) => {
                            if !b.is_empty() {
                                writer
                                    .write_all(b)
                                    .map_err(|e| map_io_err(e, cancel, deadline))?;
                                written_total = written_total.saturating_add(b.len() as u64);
                                if let Some(cb) = on_progress.as_mut() {
                                    cb(written_total);
                                }
                            }
                        }
                        PreparedPartSource::File { path, offset, len } => {
                            stream_file_slice(
                                writer,
                                path,
                                *offset,
                                *len,
                                cancel,
                                deadline,
                                &mut written_total,
                                &mut on_progress,
                            )?;
                        }
                    }
                    writer
                        .write_all(b"\r\n")
                        .map_err(|e| map_io_err(e, cancel, deadline))?;
                    written_total = written_total.saturating_add(2);
                }
                let closing = format!("--{boundary}--\r\n");
                writer
                    .write_all(closing.as_bytes())
                    .map_err(|e| map_io_err(e, cancel, deadline))?;
                written_total = written_total.saturating_add(closing.len() as u64);
                if let Some(cb) = on_progress.as_mut() {
                    cb(written_total);
                }
                Ok(written_total)
            }
            Self::ChunkedStream(ch) => {
                while let Some(chunk) = ch.pop_next(cancel, deadline)? {
                    if chunk.is_empty() {
                        continue;
                    }
                    let hdr = format!("{:x}\r\n", chunk.len());
                    writer
                        .write_all(hdr.as_bytes())
                        .map_err(|e| map_io_err(e, cancel, deadline))?;
                    writer
                        .write_all(&chunk)
                        .map_err(|e| map_io_err(e, cancel, deadline))?;
                    writer
                        .write_all(b"\r\n")
                        .map_err(|e| map_io_err(e, cancel, deadline))?;
                    writer
                        .flush()
                        .map_err(|e| map_io_err(e, cancel, deadline))?;
                    written_total = written_total
                        .saturating_add(hdr.len() as u64)
                        .saturating_add(chunk.len() as u64)
                        .saturating_add(2);
                    if let Some(cb) = on_progress.as_mut() {
                        cb(written_total);
                    }
                }
                writer
                    .write_all(b"0\r\n\r\n")
                    .map_err(|e| map_io_err(e, cancel, deadline))?;
                written_total = written_total.saturating_add(5);
                Ok(written_total)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stream_file_slice<W: Write>(
    writer: &mut W,
    path: &str,
    offset: u64,
    len: u64,
    cancel: &AtomicBool,
    deadline: Instant,
    written_total: &mut u64,
    on_progress: &mut Option<&mut dyn FnMut(u64)>,
) -> Result<(), HttpError> {
    if len == 0 {
        return Ok(());
    }
    let mut file = File::open(path)
        .map_err(|e| HttpError::Io(format!("failed to open upload file '{path}': {e}")))?;
    if offset > 0 {
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| HttpError::Io(format!("failed to seek upload file '{path}': {e}")))?;
    }
    let mut remaining = len;
    let mut buf = [0u8; STREAM_IO_BUF_SIZE];
    while remaining > 0 {
        check_cancel_or_deadline(cancel, deadline)?;
        let want = (remaining as usize).min(buf.len());
        let n = file
            .read(&mut buf[..want])
            .map_err(|e| HttpError::Io(format!("failed reading upload file '{path}': {e}")))?;
        if n == 0 {
            return Err(HttpError::Io(format!(
                "unexpected EOF while streaming upload file '{path}'"
            )));
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| map_io_err(e, cancel, deadline))?;
        remaining -= n as u64;
        *written_total = written_total.saturating_add(n as u64);
        if let Some(cb) = on_progress.as_mut() {
            cb(*written_total);
        }
    }
    Ok(())
}

fn resolve_file_slice_len(path: &str, offset: u64, length: Option<u64>) -> Result<u64, HttpError> {
    if path.is_empty() {
        return Err(HttpError::InvalidRequest("file body path must not be empty".into()));
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| HttpError::Io(format!("failed to stat upload file '{path}': {e}")))?;
    if !meta.is_file() {
        return Err(HttpError::InvalidRequest(format!(
            "upload source '{path}' is not a regular file"
        )));
    }
    let file_len = meta.len();
    if offset > file_len {
        return Err(HttpError::InvalidRequest(format!(
            "file offset {offset} exceeds file size {file_len} for '{path}'"
        )));
    }
    let avail = file_len - offset;
    match length {
        Some(requested) if requested > avail => Err(HttpError::InvalidRequest(format!(
            "file slice length {requested} exceeds remaining {avail} bytes for '{path}'"
        ))),
        Some(requested) => Ok(requested),
        None => Ok(avail),
    }
}

fn generate_boundary() -> String {
    let seq = BOUNDARY_SEQ.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u128, |d| d.as_nanos());
    let mut seed = [0u8; 24];
    seed[..8].copy_from_slice(&seq.to_le_bytes());
    seed[8..24].copy_from_slice(&now.to_le_bytes());
    let h1 = xxh64(&seed, 0x4E56_4D50_424E_4431);
    let h2 = xxh64(&seed, 0x4E56_4D50_424E_4432);
    format!("----NativeViewBoundary{h1:016x}{h2:016x}")
}

fn validate_boundary(b: &str) -> Result<(), HttpError> {
    if b.is_empty() || b.len() > 70 {
        return Err(HttpError::InvalidRequest(
            "multipart boundary must be 1..=70 ASCII characters".into(),
        ));
    }
    if b.bytes()
        .any(|c| c < 0x20 || c > 0x7E || c == b'\r' || c == b'\n' || c == b'"')
    {
        return Err(HttpError::InvalidRequest(
            "multipart boundary contains illegal characters".into(),
        ));
    }
    Ok(())
}

fn escape_quoted_param(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("%22"),
            '\r' => out.push_str("%0D"),
            '\n' => out.push_str("%0A"),
            '\0' => {}
            other => out.push(other),
        }
    }
    out
}

fn prepare_multipart<'a>(
    explicit_boundary: Option<&str>,
    parts: &[HttpMultipartPart],
) -> Result<PreparedBody<'a>, HttpError> {
    let boundary = match explicit_boundary {
        Some(b) => {
            validate_boundary(b)?;
            b.to_owned()
        }
        None => generate_boundary(),
    };

    let mut prepared_parts = Vec::with_capacity(parts.len());
    let mut total_len = 0u64;

    for part in parts {
        if part.name.is_empty() {
            return Err(HttpError::InvalidRequest(
                "multipart part name must not be empty".into(),
            ));
        }
        let mut hdr = Vec::with_capacity(128);
        let _ = write!(hdr, "--{boundary}\r\n");
        let escaped_name = escape_quoted_param(&part.name);
        if let Some(ref filename) = part.filename {
            let escaped_file = escape_quoted_param(filename);
            let _ = write!(
                hdr,
                "Content-Disposition: form-data; name=\"{escaped_name}\"; filename=\"{escaped_file}\"\r\n"
            );
        } else {
            let _ = write!(
                hdr,
                "Content-Disposition: form-data; name=\"{escaped_name}\"\r\n"
            );
        }
        if let Some(ref ct) = part.content_type {
            validate_header_value(ct)?;
            let _ = write!(hdr, "Content-Type: {ct}\r\n");
        }
        for HttpHeader { name, value } in &part.headers {
            validate_header_name(name)?;
            validate_header_value(value)?;
            if name.eq_ignore_ascii_case("content-disposition")
                || (part.content_type.is_some() && name.eq_ignore_ascii_case("content-type"))
            {
                continue;
            }
            let _ = write!(hdr, "{name}: {value}\r\n");
        }
        hdr.extend_from_slice(b"\r\n");

        let (part_len, src) = match &part.source {
            HttpMultipartSource::Bytes(b) => (b.len() as u64, PreparedPartSource::Bytes(b.clone())),
            HttpMultipartSource::File {
                path,
                offset,
                length,
            } => {
                let len = resolve_file_slice_len(path, *offset, *length)?;
                (
                    len,
                    PreparedPartSource::File {
                        path: path.clone(),
                        offset: *offset,
                        len,
                    },
                )
            }
        };

        total_len = total_len
            .checked_add(hdr.len() as u64)
            .and_then(|v| v.checked_add(part_len))
            .and_then(|v| v.checked_add(2))
            .ok_or_else(|| HttpError::InvalidRequest("multipart payload length overflow".into()))?;

        prepared_parts.push(PreparedPart {
            header_bytes: hdr,
            source: src,
        });
    }

    let closing_len = (boundary.len() + 6) as u64; // `--<boundary>--\r\n`
    total_len = total_len
        .checked_add(closing_len)
        .ok_or_else(|| HttpError::InvalidRequest("multipart payload length overflow".into()))?;

    Ok(PreparedBody::Multipart {
        boundary,
        parts: prepared_parts,
        total_len,
    })
}
