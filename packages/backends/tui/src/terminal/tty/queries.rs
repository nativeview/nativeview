//! Bounded terminal query tracking and exit/suspend reply draining.

use std::io;
use std::time::{Duration, Instant};

use super::super::input::{TerminalInput, VtInputDecoder};
use super::TtyRead;

/// Automatic expiry duration for tracked terminal queries so unsupported terminals that never
/// reply cannot stall clean exit or suspend.
pub const QUERY_EXPIRY: Duration = Duration::from_millis(150);

/// Default maximum wait when draining in-flight terminal query replies on clean exit / suspend.
pub const DEFAULT_QUERY_DRAIN_WAIT: Duration = Duration::from_millis(50);

/// Bounded extension applied when [`VtInputDecoder::is_mid_sequence`] is true at the drain deadline.
const QUERY_DRAIN_MID_SEQ_EXTEND: Duration = Duration::from_millis(25);

/// Hard upper bound for query draining including bounded mid-sequence extensions.
const QUERY_DRAIN_MAX_WAIT: Duration = Duration::from_millis(100);

#[derive(Debug, Default)]
pub(super) struct QueryTracker {
    last_query_sent: Option<Instant>,
    in_flight_queries: u32,
}

impl QueryTracker {
    #[inline]
    pub(super) fn note_query(&mut self) {
        self.note_queries_at(1, Instant::now());
    }

    #[inline]
    pub(super) fn note_queries(&mut self, count: u32) {
        self.note_queries_at(count, Instant::now());
    }

    #[inline]
    #[cfg(test)]
    pub(super) fn note_query_at(&mut self, now: Instant) {
        self.note_queries_at(1, now);
    }

    pub(super) fn note_queries_at(&mut self, count: u32, now: Instant) {
        if count == 0 {
            return;
        }
        self.expire_stale_at(now);
        self.in_flight_queries = self.in_flight_queries.saturating_add(count);
        self.last_query_sent = Some(now);
    }

    #[inline]
    pub(super) fn note_query_reply(&mut self) {
        self.note_query_reply_at(Instant::now());
    }

    pub(super) fn note_query_reply_at(&mut self, now: Instant) {
        self.expire_stale_at(now);
        self.in_flight_queries = self.in_flight_queries.saturating_sub(1);
        if self.in_flight_queries == 0 {
            self.last_query_sent = None;
        }
    }

    pub(super) fn expire_stale_at(&mut self, now: Instant) {
        if let Some(sent) = self.last_query_sent
            && now.saturating_duration_since(sent) > QUERY_EXPIRY
        {
            self.in_flight_queries = 0;
            self.last_query_sent = None;
        }
    }

    #[inline]
    pub(super) fn has_in_flight(&mut self) -> bool {
        self.has_in_flight_at(Instant::now())
    }

    pub(super) fn has_in_flight_at(&mut self, now: Instant) -> bool {
        self.expire_stale_at(now);
        self.in_flight_queries > 0
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.in_flight_queries = 0;
        self.last_query_sent = None;
    }
}

pub(super) fn drain_queries_with<F>(
    queries: &mut QueryTracker,
    decoder: &mut VtInputDecoder,
    max_wait: Duration,
    mut read_fn: F,
) where
    F: FnMut(&mut [u8], i32) -> io::Result<TtyRead>,
{
    let start = Instant::now();
    if !queries.has_in_flight_at(start) && !decoder.is_mid_sequence() {
        return;
    }
    let mut deadline = start + max_wait;
    let hard_deadline = start
        + max_wait
            .saturating_add(Duration::from_millis(50))
            .min(QUERY_DRAIN_MAX_WAIT)
            .max(max_wait);
    let mut read_buf = [0u8; 512];
    let mut decoded = Vec::new();

    loop {
        let now = Instant::now();
        if !queries.has_in_flight_at(now) && !decoder.is_mid_sequence() {
            break;
        }
        if now >= deadline {
            if decoder.is_mid_sequence() && now < hard_deadline {
                deadline = (now + QUERY_DRAIN_MID_SEQ_EXTEND).min(hard_deadline);
            } else {
                break;
            }
        }
        let rem_ms = deadline
            .saturating_duration_since(now)
            .as_millis()
            .clamp(1, 20) as i32;
        match read_fn(&mut read_buf, rem_ms) {
            Ok(TtyRead::Bytes(n)) => {
                decoder.feed(&read_buf[..n]);
                decoded.clear();
                decoder.drain_into(&mut decoded);
                let after = Instant::now();
                for ev in decoded.drain(..) {
                    if matches!(ev, TerminalInput::Probe(_) | TerminalInput::Osc52 { .. }) {
                        queries.note_query_reply_at(after);
                    }
                }
            }
            Ok(TtyRead::Timeout) => {}
            Ok(TtyRead::Eof) | Err(_) => break,
        }
    }
    queries.clear();
}
