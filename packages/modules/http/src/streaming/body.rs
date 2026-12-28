//! Zero-RAM-buffering request body streaming (`Bytes`, disk `File` slices, lazy `Multipart`
//! assembly directly from disk, and chunked push `Stream`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_hash::xxh64;

use crate::error::HttpError;
use crate::framing::{IoGuard, clamp_len, into_http_err};
use crate::spec::{HttpBodySource, HttpHeader, HttpMultipartPart, HttpMultipartSource};
use crate::url::{validate_header_name, validate_header_value};

pub(crate) use super::upload_channel::UploadChunkChannel;

const STREAM_IO_BUF_SIZE: usize = 16 * 1024;
static BOUNDARY_SEQ: AtomicU64 = AtomicU64::new(1);

/// Prepared request body plan resolved before writing HTTP/1.1 request headers.
pub(crate) enum PreparedBody<'a> {
    Empty,
    Bytes(&'a [u8]),
    File {
        file: Mutex<File>,
        path: String,
        offset: u64,
        len: u64,
    },
    Multipart {
        boundary: String,
        parts: Vec<PreparedPart<'a>>,
        total_len: u64,
    },
    ChunkedStream(Arc<UploadChunkChannel>),
}

pub(crate) struct PreparedPart<'a> {
    header_bytes: Vec<u8>,
    source: PreparedPartSource<'a>,
}

enum PreparedPartSource<'a> {
    Bytes(&'a [u8]),
    File {
        file: Mutex<File>,
        path: String,
        offset: u64,
        len: u64,
    },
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
                let (file, len) = open_and_resolve_file_slice(path, *offset, *length)?;
                Ok(Self::File {
                    file: Mutex::new(file),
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
        guard: IoGuard<'_>,
        on_progress: Option<&mut dyn FnMut(u64)>,
    ) -> Result<u64, HttpError> {
        self.write_impl(writer, guard, on_progress, true)
    }

    /// Streams raw unframed payload bytes (used by HTTP/2 `DATA` framing, where `ChunkedStream`
    /// carries raw body chunks instead of HTTP/1.1 hex chunk delimiters).
    pub(crate) fn write_raw_to<W: Write>(
        &self,
        writer: &mut W,
        guard: IoGuard<'_>,
        on_progress: Option<&mut dyn FnMut(u64)>,
    ) -> Result<u64, HttpError> {
        self.write_impl(writer, guard, on_progress, false)
    }

    fn write_impl<W: Write>(
        &self,
        writer: &mut W,
        guard: IoGuard<'_>,
        mut on_progress: Option<&mut dyn FnMut(u64)>,
        chunk_frame_stream: bool,
    ) -> Result<u64, HttpError> {
        let mut written_total = 0u64;
        match self {
            Self::Empty => Ok(0),
            Self::Bytes(bytes) => {
                if !bytes.is_empty() {
                    guard.check()?;
                    writer.write_all(bytes).map_err(into_http_err)?;
                    written_total = bytes.len() as u64;
                    if let Some(cb) = on_progress.as_mut() {
                        cb(written_total);
                    }
                }
                Ok(written_total)
            }
            Self::File {
                file,
                path,
                offset,
                len,
            } => stream_file_slice(
                writer,
                file,
                path,
                *offset,
                *len,
                guard,
                &mut written_total,
                &mut on_progress,
            )
            .map(|()| written_total),
            Self::Multipart {
                boundary, parts, ..
            } => {
                for part in parts {
                    guard.check()?;
                    writer
                        .write_all(&part.header_bytes)
                        .map_err(into_http_err)?;
                    written_total = written_total.saturating_add(part.header_bytes.len() as u64);
                    match &part.source {
                        PreparedPartSource::Bytes(b) => {
                            if !b.is_empty() {
                                writer.write_all(b).map_err(into_http_err)?;
                                written_total = written_total.saturating_add(b.len() as u64);
                                if let Some(cb) = on_progress.as_mut() {
                                    cb(written_total);
                                }
                            }
                        }
                        PreparedPartSource::File {
                            file,
                            path,
                            offset,
                            len,
                        } => {
                            stream_file_slice(
                                writer,
                                file,
                                path,
                                *offset,
                                *len,
                                guard,
                                &mut written_total,
                                &mut on_progress,
                            )?;
                        }
                    }
                    writer.write_all(b"\r\n").map_err(into_http_err)?;
                    written_total = written_total.saturating_add(2);
                }
                let closing = format!("--{boundary}--\r\n");
                writer
                    .write_all(closing.as_bytes())
                    .map_err(into_http_err)?;
                written_total = written_total.saturating_add(closing.len() as u64);
                if let Some(cb) = on_progress.as_mut() {
                    cb(written_total);
                }
                Ok(written_total)
            }
            Self::ChunkedStream(ch) => {
                while let Some(chunk) = ch.pop_next(guard)? {
                    if chunk.is_empty() {
                        continue;
                    }
                    if chunk_frame_stream {
                        let hdr = format!("{:x}\r\n", chunk.len());
                        writer.write_all(hdr.as_bytes()).map_err(into_http_err)?;
                        writer.write_all(&chunk).map_err(into_http_err)?;
                        writer.write_all(b"\r\n").map_err(into_http_err)?;
                        writer.flush().map_err(into_http_err)?;
                        written_total = written_total
                            .saturating_add(hdr.len() as u64)
                            .saturating_add(chunk.len() as u64)
                            .saturating_add(2);
                    } else {
                        writer.write_all(&chunk).map_err(into_http_err)?;
                        writer.flush().map_err(into_http_err)?;
                        written_total = written_total.saturating_add(chunk.len() as u64);
                    }
                    if let Some(cb) = on_progress.as_mut() {
                        cb(written_total);
                    }
                }
                if chunk_frame_stream {
                    writer.write_all(b"0\r\n\r\n").map_err(into_http_err)?;
                    written_total = written_total.saturating_add(5);
                }
                Ok(written_total)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stream_file_slice<W: Write>(
    writer: &mut W,
    file_mutex: &Mutex<File>,
    path: &str,
    offset: u64,
    len: u64,
    guard: IoGuard<'_>,
    written_total: &mut u64,
    on_progress: &mut Option<&mut dyn FnMut(u64)>,
) -> Result<(), HttpError> {
    if len == 0 {
        return Ok(());
    }
    let mut file = file_mutex.lock().unwrap_or_else(|e| e.into_inner());
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| HttpError::Io(format!("failed to seek upload file '{path}': {e}")))?;
    let mut remaining = len;
    let mut buf = [0u8; STREAM_IO_BUF_SIZE];
    while remaining > 0 {
        guard.check()?;
        let want = clamp_len(remaining, buf.len());
        let n = file
            .read(&mut buf[..want])
            .map_err(|e| HttpError::Io(format!("failed reading upload file '{path}': {e}")))?;
        if n == 0 {
            return Err(HttpError::Io(format!(
                "unexpected EOF while streaming upload file '{path}'"
            )));
        }
        writer.write_all(&buf[..n]).map_err(into_http_err)?;
        remaining -= n as u64;
        *written_total = written_total.saturating_add(n as u64);
        if let Some(cb) = on_progress.as_mut() {
            cb(*written_total);
        }
    }
    Ok(())
}

fn open_and_resolve_file_slice(
    path: &str,
    offset: u64,
    length: Option<u64>,
) -> Result<(File, u64), HttpError> {
    if path.is_empty() {
        return Err(HttpError::InvalidRequest(
            "file body path must not be empty".into(),
        ));
    }
    let file = File::open(path)
        .map_err(|e| HttpError::Io(format!("failed to open upload file '{path}': {e}")))?;
    let meta = file
        .metadata()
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
    let resolved = match length {
        Some(requested) if requested > avail => {
            return Err(HttpError::InvalidRequest(format!(
                "file slice length {requested} exceeds remaining {avail} bytes for '{path}'"
            )));
        }
        Some(requested) => requested,
        None => avail,
    };
    Ok((file, resolved))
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
    if b.bytes().any(|c| !(0x20..=0x7E).contains(&c) || c == b'"') {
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
    parts: &'a [HttpMultipartPart],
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
            HttpMultipartSource::Bytes(b) => {
                (b.len() as u64, PreparedPartSource::Bytes(b.as_slice()))
            }
            HttpMultipartSource::File {
                path,
                offset,
                length,
            } => {
                let (file, len) = open_and_resolve_file_slice(path, *offset, *length)?;
                (
                    len,
                    PreparedPartSource::File {
                        file: Mutex::new(file),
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
