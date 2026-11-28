//! Mock WASI HTTP fields, streams, bodies, outgoing response, and response outparam enforcing
//! Component Model parent/child resource drop-order and `check_write()` budget invariants.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::exchange::{
    WasiCallFailed, WasiFields, WasiIncomingBody, WasiInputStream, WasiOutgoingBody,
    WasiOutgoingResponse, WasiOutputStream, WasiResponseOutparam, WasiStreamError,
};
use crate::executor::Pollable;

use super::{MockReadStep, SharedHeaders, SharedState};

pub struct MockFields {
    pub(super) entries: SharedHeaders,
}

impl MockFields {
    pub(super) fn new() -> Self {
        Self {
            entries: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl WasiFields for MockFields {
    fn append(&self, name: &str, value: &[u8]) -> Result<(), String> {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.push((name.to_owned(), value.to_vec()));
        Ok(())
    }
}

pub struct MockInputStream {
    shared: Arc<SharedState>,
    steps: Mutex<VecDeque<MockReadStep>>,
    next_pending_polls: AtomicUsize,
    live_pollables: Arc<AtomicUsize>,
}

impl WasiInputStream for MockInputStream {
    fn read(&self, max_bytes: u64) -> Result<Vec<u8>, WasiStreamError> {
        let cap = usize::try_from(max_bytes).unwrap_or(usize::MAX).max(1);
        let mut steps = self.steps.lock().unwrap_or_else(|e| e.into_inner());
        let Some(front) = steps.pop_front() else {
            return Err(WasiStreamError::Closed);
        };
        match front {
            MockReadStep::Chunk(mut data) => {
                if data.len() > cap {
                    let rest = data.split_off(cap);
                    steps.push_front(MockReadStep::Chunk(rest));
                }
                Ok(data)
            }
            MockReadStep::Pending { polls } => {
                self.next_pending_polls.store(polls, Ordering::Release);
                Ok(Vec::new())
            }
            MockReadStep::Error(msg) => Err(WasiStreamError::LastOperationFailed(msg)),
        }
    }

    fn subscribe(&self) -> Pollable {
        let polls = self.next_pending_polls.swap(0, Ordering::AcqRel);
        Pollable::tracked(polls, Some(Arc::clone(&self.live_pollables)), None)
    }
}

impl Drop for MockInputStream {
    fn drop(&mut self) {
        if self.live_pollables.load(Ordering::Acquire) > 0 {
            self.shared
                .lock_report()
                .dropped_input_stream_with_live_pollable = true;
        }
        self.shared.live_in_streams.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct MockIncomingBody {
    shared: Arc<SharedState>,
    steps: Mutex<Option<VecDeque<MockReadStep>>>,
    finished: bool,
}

impl MockIncomingBody {
    pub(super) fn new(shared: Arc<SharedState>, steps: VecDeque<MockReadStep>) -> Self {
        Self {
            shared,
            steps: Mutex::new(Some(steps)),
            finished: false,
        }
    }
}

impl WasiIncomingBody for MockIncomingBody {
    type Stream = MockInputStream;

    fn stream(&self) -> Result<Self::Stream, WasiCallFailed> {
        let mut guard = self.steps.lock().unwrap_or_else(|e| e.into_inner());
        let steps = guard.take().ok_or(WasiCallFailed)?;
        self.shared.live_in_streams.fetch_add(1, Ordering::AcqRel);
        Ok(MockInputStream {
            shared: Arc::clone(&self.shared),
            steps: Mutex::new(steps),
            next_pending_polls: AtomicUsize::new(0),
            live_pollables: Arc::new(AtomicUsize::new(0)),
        })
    }

    fn finish(mut self) {
        if self.shared.live_in_streams.load(Ordering::Acquire) > 0 {
            self.shared
                .lock_report()
                .finished_or_dropped_incoming_body_with_live_stream = true;
        }
        self.shared.lock_report().incoming_body_finished = true;
        self.finished = true;
    }
}

impl Drop for MockIncomingBody {
    fn drop(&mut self) {
        if !self.finished && self.shared.live_in_streams.load(Ordering::Acquire) > 0 {
            self.shared
                .lock_report()
                .finished_or_dropped_incoming_body_with_live_stream = true;
        }
    }
}

pub struct MockOutputStream {
    shared: Arc<SharedState>,
    available_budget: AtomicUsize,
    flush_pending: AtomicBool,
    pending_subscribe_polls: AtomicUsize,
    live_pollables: Arc<AtomicUsize>,
}

impl WasiOutputStream for MockOutputStream {
    fn check_write(&self) -> Result<u64, WasiStreamError> {
        if self.flush_pending.load(Ordering::Acquire) {
            return Ok(0);
        }
        Ok(self.available_budget.load(Ordering::Acquire) as u64)
    }

    fn write(&self, bytes: &[u8]) -> Result<(), WasiStreamError> {
        if !self.shared.response_is_set.load(Ordering::Acquire) {
            self.shared.lock_report().response_set_before_write = false;
        }
        if self.flush_pending.load(Ordering::Acquire) {
            self.shared.lock_report().wrote_while_flush_pending = true;
            return Err(WasiStreamError::LastOperationFailed(
                "write called while flush pending".to_owned(),
            ));
        }
        let budget = self.available_budget.load(Ordering::Acquire);
        if bytes.len() > budget {
            self.shared.lock_report().wrote_over_check_write_budget = true;
            return Err(WasiStreamError::LastOperationFailed(
                "write exceeded check_write budget".to_owned(),
            ));
        }
        let mut rep = self.shared.lock_report();
        let fail_after = self.shared.fail_on_write_after.load(Ordering::Acquire);
        if fail_after != usize::MAX && rep.body.len() + bytes.len() > fail_after {
            return Err(WasiStreamError::LastOperationFailed(
                "injected outgoing write error".to_owned(),
            ));
        }
        rep.body.extend_from_slice(bytes);
        rep.write_calls += 1;
        drop(rep);

        let left = budget - bytes.len();
        self.available_budget.store(left, Ordering::Release);
        if left == 0 {
            self.pending_subscribe_polls.store(
                self.shared.write_wait_polls.load(Ordering::Acquire),
                Ordering::Release,
            );
        }
        Ok(())
    }

    fn flush(&self) -> Result<(), WasiStreamError> {
        self.shared.lock_report().flush_calls += 1;
        let flush_polls = self.shared.flush_wait_polls.load(Ordering::Acquire);
        if flush_polls > 0 {
            self.flush_pending.store(true, Ordering::Release);
            self.pending_subscribe_polls
                .store(flush_polls, Ordering::Release);
        } else if self.available_budget.load(Ordering::Acquire) == 0 {
            self.available_budget.store(
                self.shared
                    .write_budget_per_chunk
                    .load(Ordering::Acquire)
                    .max(1),
                Ordering::Release,
            );
        }
        Ok(())
    }

    fn subscribe(&self) -> Pollable {
        let polls = self.pending_subscribe_polls.swap(0, Ordering::AcqRel);
        self.flush_pending.store(false, Ordering::Release);
        self.available_budget.store(
            self.shared
                .write_budget_per_chunk
                .load(Ordering::Acquire)
                .max(1),
            Ordering::Release,
        );
        Pollable::tracked(polls, Some(Arc::clone(&self.live_pollables)), None)
    }
}

impl Drop for MockOutputStream {
    fn drop(&mut self) {
        if self.live_pollables.load(Ordering::Acquire) > 0 {
            self.shared
                .lock_report()
                .dropped_output_stream_with_live_pollable = true;
        }
        self.shared.live_out_streams.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct MockOutgoingBody {
    shared: Arc<SharedState>,
    stream_taken: AtomicBool,
    finished: bool,
}

impl WasiOutgoingBody for MockOutgoingBody {
    type Stream = MockOutputStream;

    fn write(&self) -> Result<Self::Stream, WasiCallFailed> {
        if self.stream_taken.swap(true, Ordering::AcqRel) {
            return Err(WasiCallFailed);
        }
        self.shared.live_out_streams.fetch_add(1, Ordering::AcqRel);
        Ok(MockOutputStream {
            shared: Arc::clone(&self.shared),
            available_budget: AtomicUsize::new(
                self.shared
                    .write_budget_per_chunk
                    .load(Ordering::Acquire)
                    .max(1),
            ),
            flush_pending: AtomicBool::new(false),
            pending_subscribe_polls: AtomicUsize::new(0),
            live_pollables: Arc::new(AtomicUsize::new(0)),
        })
    }

    fn finish(mut self) -> Result<(), String> {
        if self.shared.live_out_streams.load(Ordering::Acquire) > 0 {
            self.shared
                .lock_report()
                .finished_or_dropped_outgoing_body_with_live_stream = true;
        }
        self.shared.lock_report().outgoing_finished = true;
        self.finished = true;
        Ok(())
    }
}

impl Drop for MockOutgoingBody {
    fn drop(&mut self) {
        if !self.finished && self.shared.live_out_streams.load(Ordering::Acquire) > 0 {
            self.shared
                .lock_report()
                .finished_or_dropped_outgoing_body_with_live_stream = true;
        }
    }
}

pub struct MockOutgoingResponse {
    shared: Arc<SharedState>,
    headers: SharedHeaders,
    status: AtomicUsize,
    body_taken: AtomicBool,
}

impl MockOutgoingResponse {
    pub(super) fn new(shared: Arc<SharedState>, fields: MockFields) -> Self {
        Self {
            shared,
            headers: fields.entries,
            status: AtomicUsize::new(200),
            body_taken: AtomicBool::new(false),
        }
    }
}

impl WasiOutgoingResponse for MockOutgoingResponse {
    type Body = MockOutgoingBody;

    fn set_status_code(&self, status: u16) -> Result<(), WasiCallFailed> {
        if !(100..600).contains(&status) {
            return Err(WasiCallFailed);
        }
        self.status.store(status as usize, Ordering::Release);
        Ok(())
    }

    fn body(&self) -> Result<Self::Body, WasiCallFailed> {
        if self.body_taken.swap(true, Ordering::AcqRel) {
            return Err(WasiCallFailed);
        }
        Ok(MockOutgoingBody {
            shared: Arc::clone(&self.shared),
            stream_taken: AtomicBool::new(false),
            finished: false,
        })
    }
}

pub struct MockResponseOutparam {
    shared: Arc<SharedState>,
}

impl MockResponseOutparam {
    pub(super) fn new(shared: Arc<SharedState>) -> Self {
        Self { shared }
    }
}

impl WasiResponseOutparam for MockResponseOutparam {
    type Response = MockOutgoingResponse;

    fn set_ok(self, response: Self::Response) {
        self.shared.response_is_set.store(true, Ordering::Release);
        let headers = response
            .headers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let status = u16::try_from(response.status.load(Ordering::Acquire)).unwrap_or(200);
        let mut rep = self.shared.lock_report();
        rep.response_set_count += 1;
        rep.status = Some(status);
        rep.headers = headers;
    }

    fn set_internal_error(self, message: &str) {
        self.shared.response_is_set.store(true, Ordering::Release);
        let mut rep = self.shared.lock_report();
        rep.response_set_count += 1;
        rep.response_internal_error = Some(message.to_owned());
    }
}
