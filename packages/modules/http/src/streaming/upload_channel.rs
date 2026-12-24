//! Strict-FIFO bounded push channel for streaming HTTP/1.1 chunked request uploads
//! (`write_stream_chunk`), preserving chunk ordering without per-chunk OS thread spawning.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;

use crate::error::HttpError;
use crate::framing::IoGuard;

const MAX_PENDING_CHUNK_WRITES: usize = 1024;

pub(crate) type ChunkDoneFn = Box<dyn FnOnce(Result<(), NvModStatus>) + Send>;

struct PendingChunkWrite {
    data: Vec<u8>,
    eof: bool,
    on_done: ChunkDoneFn,
}

/// Bounded strict-FIFO push-channel feeding chunks from `write_stream_chunk` into an outgoing
/// HTTP/1.1 `Transfer-Encoding: chunked` request body without spawning per-chunk threads.
pub(crate) struct UploadChunkChannel {
    state: Mutex<UploadChannelState>,
    cv: Condvar,
    max_queued_bytes: usize,
}

struct UploadChannelState {
    queue: VecDeque<Vec<u8>>,
    waiters: VecDeque<PendingChunkWrite>,
    queued_bytes: usize,
    eof: bool,
    eof_scheduled: bool,
    closed: bool,
}

impl UploadChunkChannel {
    pub(crate) fn new(max_queued_bytes: usize) -> Self {
        Self {
            state: Mutex::new(UploadChannelState {
                queue: VecDeque::new(),
                waiters: VecDeque::new(),
                queued_bytes: 0,
                eof: false,
                eof_scheduled: false,
                closed: false,
            }),
            cv: Condvar::new(),
            max_queued_bytes: max_queued_bytes.max(16 * 1024),
        }
    }

    /// Enqueues `(data, eof)` in strict FIFO order. Completes `on_done` immediately when buffer
    /// capacity is available, or queues it in FIFO order until drained (never spawning a thread).
    pub(crate) fn write_async(&self, data: Vec<u8>, eof: bool, on_done: ChunkDoneFn) {
        let immediate_result = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.closed {
                Some(Err(NvModStatus::Cancelled))
            } else if st.eof || st.eof_scheduled {
                Some(Err(NvModStatus::InvalidArg))
            } else if st.waiters.is_empty()
                && (data.is_empty() || st.queued_bytes < self.max_queued_bytes)
            {
                if !data.is_empty() {
                    st.queued_bytes = st.queued_bytes.saturating_add(data.len());
                    st.queue.push_back(data);
                }
                if eof {
                    st.eof = true;
                    st.eof_scheduled = true;
                }
                self.cv.notify_all();
                Some(Ok(()))
            } else if st.waiters.len() >= MAX_PENDING_CHUNK_WRITES {
                Some(Err(NvModStatus::IoError))
            } else {
                if eof {
                    st.eof_scheduled = true;
                }
                st.waiters
                    .push_back(PendingChunkWrite { data, eof, on_done });
                self.cv.notify_all();
                return;
            }
        };
        if let Some(res) = immediate_result {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_done(res)));
        }
    }

    pub(crate) fn close(&self) {
        let drained: Vec<ChunkDoneFn> = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.closed = true;
            st.queue.clear();
            st.queued_bytes = 0;
            let waiters = st.waiters.drain(..).map(|w| w.on_done).collect();
            self.cv.notify_all();
            waiters
        };
        for cb in drained {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                cb(Err(NvModStatus::Cancelled));
            }));
        }
    }

    fn promote_waiters(st: &mut UploadChannelState, max_queued_bytes: usize) -> Vec<ChunkDoneFn> {
        let mut ready = Vec::new();
        while let Some(front) = st.waiters.front() {
            if !front.data.is_empty() && st.queued_bytes >= max_queued_bytes {
                break;
            }
            if let Some(w) = st.waiters.pop_front() {
                if !w.data.is_empty() {
                    st.queued_bytes = st.queued_bytes.saturating_add(w.data.len());
                    st.queue.push_back(w.data);
                }
                if w.eof {
                    st.eof = true;
                }
                ready.push(w.on_done);
            }
        }
        ready
    }

    pub(crate) fn pop_next(&self, guard: IoGuard<'_>) -> Result<Option<Vec<u8>>, HttpError> {
        loop {
            let (outcome, callbacks) = {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let mut ready = Self::promote_waiters(&mut st, self.max_queued_bytes);
                if guard.cancel.load(Ordering::Acquire) || st.closed {
                    st.closed = true;
                    st.queue.clear();
                    st.queued_bytes = 0;
                    let cancelled: Vec<ChunkDoneFn> =
                        st.waiters.drain(..).map(|w| w.on_done).collect();
                    (Some(Err(HttpError::Cancelled)), (ready, cancelled))
                } else if let Some(chunk) = st.queue.pop_front() {
                    st.queued_bytes = st.queued_bytes.saturating_sub(chunk.len());
                    ready.extend(Self::promote_waiters(&mut st, self.max_queued_bytes));
                    self.cv.notify_all();
                    (Some(Ok(Some(chunk))), (ready, Vec::new()))
                } else if st.eof {
                    (Some(Ok(None)), (ready, Vec::new()))
                } else {
                    let rem = guard.deadline.saturating_duration_since(Instant::now());
                    let timed_out = rem.is_zero().then(|| {
                        Err(HttpError::Timeout(
                            "HTTP streaming request body timed out waiting for chunk".into(),
                        ))
                    });
                    if timed_out.is_none() && ready.is_empty() {
                        let _ = self
                            .cv
                            .wait_timeout(st, rem.min(Duration::from_millis(50)))
                            .unwrap_or_else(|e| e.into_inner());
                    }
                    (timed_out, (ready, Vec::new()))
                }
            };
            for cb in callbacks.0 {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cb(Ok(()))));
            }
            for cb in callbacks.1 {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    cb(Err(NvModStatus::Cancelled));
                }));
            }
            if let Some(res) = outcome {
                return res;
            }
        }
    }
}
