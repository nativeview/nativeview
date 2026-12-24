//! Pure-Rust incremental Newline-Delimited JSON (NDJSON / JSON Lines) stream reader with
//! split-chunk handling, blank-line skipping, trailing-EOF flush, and strict line-length cap.

use std::collections::VecDeque;
use std::io::Read;

use crate::error::HttpError;
use crate::framing::downcast_http_io_err;

/// Default maximum NDJSON line length (`1 MiB`).
pub const DEFAULT_MAX_NDJSON_LINE_BYTES: usize = 1024 * 1024;

/// Incremental NDJSON byte-chunk parser.
#[derive(Debug, Clone)]
pub struct NdjsonParser {
    max_line_bytes: usize,
    buf: Vec<u8>,
    ready: VecDeque<String>,
    finished: bool,
}

impl Default for NdjsonParser {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_NDJSON_LINE_BYTES)
    }
}

impl NdjsonParser {
    /// Creates an [`NdjsonParser`] rejecting any single line exceeding `max_line_bytes`.
    #[must_use]
    pub fn new(max_line_bytes: usize) -> Self {
        Self {
            max_line_bytes: max_line_bytes.max(1),
            buf: Vec::new(),
            ready: VecDeque::new(),
            finished: false,
        }
    }

    /// Feeds raw bytes into the parser, queueing complete non-empty lines.
    pub fn push_bytes(&mut self, chunk: &[u8]) -> Result<(), HttpError> {
        let mut start = 0usize;
        for (idx, &b) in chunk.iter().enumerate() {
            if b == b'\n' {
                let seg = &chunk[start..idx];
                if self.buf.len().saturating_add(seg.len()) > self.max_line_bytes {
                    return Err(HttpError::ResponseTooLarge {
                        size: self.buf.len().saturating_add(seg.len()),
                        limit: self.max_line_bytes,
                    });
                }
                self.buf.extend_from_slice(seg);
                self.flush_line()?;
                start = idx + 1;
            }
        }
        if start < chunk.len() {
            let tail = &chunk[start..];
            if self.buf.len().saturating_add(tail.len()) > self.max_line_bytes {
                return Err(HttpError::ResponseTooLarge {
                    size: self.buf.len().saturating_add(tail.len()),
                    limit: self.max_line_bytes,
                });
            }
            self.buf.extend_from_slice(tail);
        }
        Ok(())
    }

    /// Flushes any trailing non-empty line at EOF (when input has no trailing `\n`).
    pub fn finish(&mut self) -> Result<(), HttpError> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        if !self.buf.is_empty() {
            self.flush_line()?;
        }
        Ok(())
    }

    /// Pops the next parsed NDJSON line string, if ready.
    pub fn next_line(&mut self) -> Option<String> {
        self.ready.pop_front()
    }

    fn flush_line(&mut self) -> Result<(), HttpError> {
        let trimmed_bytes = self.buf.strip_suffix(b"\r").unwrap_or(&self.buf);
        let text = match core::str::from_utf8(trimmed_bytes) {
            Ok(s) => s,
            Err(_) => {
                self.buf.clear();
                return Err(HttpError::MalformedResponse("non-UTF-8 NDJSON line".into()));
            }
        };
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            self.ready.push_back(trimmed.to_owned());
        }
        self.buf.clear();
        Ok(())
    }
}

/// Streaming NDJSON reader wrapping any [`Read`] source.
pub struct NdjsonStream<R: Read> {
    reader: R,
    parser: NdjsonParser,
    eof: bool,
    scratch: [u8; 4096],
}

impl<R: Read> NdjsonStream<R> {
    /// Creates an [`NdjsonStream`] over `reader` with `max_line_bytes` cap.
    #[must_use]
    pub fn new(reader: R, max_line_bytes: usize) -> Self {
        Self {
            reader,
            parser: NdjsonParser::new(max_line_bytes),
            eof: false,
            scratch: [0u8; 4096],
        }
    }

    /// Reads the next non-empty NDJSON line, returning `Ok(None)` on EOF.
    pub fn next_line(&mut self) -> Result<Option<String>, HttpError> {
        loop {
            if let Some(line) = self.parser.next_line() {
                return Ok(Some(line));
            }
            if self.eof {
                return Ok(None);
            }
            let n = self.reader.read(&mut self.scratch).map_err(|e| {
                downcast_http_io_err(&e).unwrap_or_else(|| HttpError::Io(e.to_string()))
            })?;
            if n == 0 {
                self.eof = true;
                self.parser.finish()?;
            } else {
                self.parser.push_bytes(&self.scratch[..n])?;
            }
        }
    }
}
