//! Incremental HTTP/1.1 response reader with pull-based decompression, keep-alive connection reuse,
//! and per-phase [`HttpTransactionMetrics`].

use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::client::hop::Carrier;
use crate::error::HttpError;
use crate::framing::{
    BodyFraming, BodyState, COMPRESSED_BODY_SLACK_BYTES, ContentEncoding, Decoder, IoGuard, RawCap,
    clamp_len, wrap_http_io_err,
};
use crate::session::metrics::MetricsTracker;
use crate::spec::{HttpResponse, HttpResponseHead, HttpTransactionMetrics};

/// Limits applied while the response body is read.
pub(crate) struct BodyLimits {
    pub cancel: Arc<AtomicBool>,
    pub deadline: Instant,
    pub idle_timeout: Option<Duration>,
    /// See [`IoGuard::paused`].
    pub paused: Option<Arc<AtomicBool>>,
    pub max_output_bytes: Option<u64>,
}

/// Response body reader owning its connection until the body is drained.
struct OwnedBody {
    carrier: Option<Carrier>,
    state: BodyState,
    limits: BodyLimits,
}

impl OwnedBody {
    /// Takes the connection when the body was drained cleanly enough to reuse it.
    fn take_reusable(&mut self) -> Option<Carrier> {
        let mut carrier = self.carrier.take()?;
        self.state
            .finish(&mut carrier, self.limits.guard())
            .then_some(carrier)
    }
}

impl BodyLimits {
    fn guard(&self) -> IoGuard<'_> {
        IoGuard {
            cancel: &self.cancel,
            deadline: self.deadline,
            idle_timeout: self.idle_timeout,
            paused: self.paused.as_deref(),
        }
    }
}

impl Read for OwnedBody {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // Drained streams never read again, so a missing connection means an earlier failure.
        let Some(carrier) = self.carrier.as_mut() else {
            return Err(wrap_http_io_err(HttpError::Io(
                "HTTP response stream already failed".into(),
            )));
        };
        self.state
            .read(carrier, buf, self.limits.guard())
            .map_err(wrap_http_io_err)
    }
}

/// Owned incremental response stream returned by [`crate::HttpClient::open_response_stream`].
///
/// Reads response payload chunks lazily via pull-based decoders without buffering the body in
/// memory. When drained cleanly to EOF on a keep-alive connection, the underlying socket is
/// returned to the pool of its client.
pub struct HttpResponseStream {
    head: HttpResponseHead,
    body: Decoder<OwnedBody>,
    /// Whether the connection may carry another request once the body was read.
    reusable: bool,
    eof_reached: bool,
    decoded_bytes: u64,
    metrics: MetricsTracker,
    read_started: bool,
    from_cache: bool,
}

impl HttpResponseStream {
    pub(crate) fn new(
        head: HttpResponseHead,
        carrier: Carrier,
        reusable: bool,
        framing: BodyFraming,
        encoding: ContentEncoding,
        limits: BodyLimits,
        metrics: MetricsTracker,
    ) -> Self {
        let eof_reached = framing == BodyFraming::Empty
            || (framing == BodyFraming::Fixed(0) && encoding == ContentEncoding::Identity);
        let body = OwnedBody {
            carrier: Some(carrier),
            state: BodyState::new(
                framing,
                // Compressed input that decodes to nothing must not evade the output limit.
                limits.max_output_bytes.map(|max| RawCap {
                    cap: max.saturating_add(COMPRESSED_BODY_SLACK_BYTES),
                    report_limit: usize::try_from(max).unwrap_or(usize::MAX),
                }),
            ),
            limits,
        };
        let mut this = Self {
            head,
            body: Decoder::new(encoding, body),
            reusable,
            eof_reached,
            decoded_bytes: 0,
            metrics,
            read_started: false,
            from_cache: false,
        };
        if this.eof_reached {
            this.release_conn();
        }
        this
    }

    /// Streams a stored response as if it came from the network.
    pub(crate) fn from_cache(
        stored: HttpResponse,
        limits: BodyLimits,
        metrics: MetricsTracker,
    ) -> Self {
        let head = HttpResponseHead {
            status: stored.status,
            headers: stored.headers,
            final_url: stored.final_url,
            protocol: stored.protocol,
        };
        let framing = BodyFraming::Fixed(stored.body.len() as u64);
        let mut this = Self::new(
            head,
            Carrier::Stored(io::Cursor::new(stored.body)),
            false,
            framing,
            ContentEncoding::Identity,
            limits,
            metrics,
        );
        this.from_cache = true;
        this
    }

    /// Returns the parsed response status, headers, final URL, and protocol.
    #[must_use]
    pub fn head(&self) -> &HttpResponseHead {
        &self.head
    }

    /// Returns the deadline by which the body must be fully read.
    #[must_use]
    pub(crate) fn deadline(&self) -> Instant {
        self.body.get_ref().limits.deadline
    }

    /// Time that passes while `paused` is set does not count against the read timeout.
    pub(crate) fn stop_idle_clock_while(&mut self, paused: Arc<AtomicBool>) {
        self.body.get_mut().limits.paused = Some(paused);
    }

    /// Returns cumulative raw wire body bytes received so far.
    #[must_use]
    pub fn wire_bytes(&self) -> u64 {
        self.body.get_ref().state.wire_bytes()
    }

    /// Returns cumulative decoded body bytes delivered so far.
    #[must_use]
    pub const fn decoded_bytes(&self) -> u64 {
        self.decoded_bytes
    }

    /// Builds final [`HttpTransactionMetrics`] after the stream completes or terminates.
    #[must_use]
    pub fn finish_metrics(&self) -> HttpTransactionMetrics {
        self.metrics
            .finish(self.wire_bytes(), self.decoded_bytes, self.from_cache)
    }

    /// Reads the next chunk of decoded response bytes directly into `buf` (returns `Ok(0)` at EOF).
    ///
    /// Pull-based decompression bounds per-call output strictly to `buf.len()` and enforces
    /// `max_output_bytes` without buffering unbounded decompressed payloads in memory.
    pub fn read_chunk(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        if buf.is_empty() {
            return Ok(0);
        }
        if !self.read_started {
            self.read_started = true;
            self.metrics.mark_body_read_start();
        }
        if self.eof_reached {
            return Ok(0);
        }

        // Probe one byte past the cap so an oversized body is detected without delivering it.
        let cap = self.body.get_ref().limits.max_output_bytes;
        let want = cap.map_or(buf.len(), |cap| {
            clamp_len(
                cap.saturating_sub(self.decoded_bytes).saturating_add(1),
                buf.len(),
            )
        });
        match self.body.read_decoded(&mut buf[..want]) {
            Ok(0) => {
                self.eof_reached = true;
                self.metrics.mark_body_read_end();
                self.release_conn();
                Ok(0)
            }
            Ok(n) => {
                self.decoded_bytes = self.decoded_bytes.saturating_add(n as u64);
                if let Some(cap) = cap
                    && self.decoded_bytes > cap
                {
                    self.body.get_mut().carrier = None;
                    return Err(HttpError::ResponseTooLarge {
                        size: usize::try_from(self.decoded_bytes).unwrap_or(usize::MAX),
                        limit: usize::try_from(cap).unwrap_or(usize::MAX),
                    });
                }
                Ok(n)
            }
            Err(err) => {
                self.body.get_mut().carrier = None;
                Err(err)
            }
        }
    }

    /// Returns a cleanly drained connection to its pool and closes any other.
    fn release_conn(&mut self) {
        let body = self.body.get_mut();
        if !self.reusable {
            body.carrier = None;
        } else if let Some(carrier) = body.take_reusable() {
            carrier.recycle();
        }
    }
}

impl Read for HttpResponseStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_chunk(buf).map_err(wrap_http_io_err)
    }
}
