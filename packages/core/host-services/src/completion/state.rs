//! Internal synchronized state backing [`super::CompletionSink`].

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use nativeview_abi::{
    host_batch_padded_record_len, NvHostBatchError, NvHostEventBatchBuilder, NvHostEventKind,
    NvHostStatus, NvOwnedBuf,
};

/// Number of inline in-flight slots kept off-heap so synchronous invocations stay 0-alloc even
/// while several long-lived `Pending` requests are outstanding.
pub(super) const INLINE_IN_FLIGHT_SLOTS: usize = 8;

#[derive(Debug, Clone, Copy)]
pub(super) struct PendingMeta {
    pub(super) owner_tag: u64,
    pub(super) caller_request_id: u64,
    pub(super) service_id: u32,
    pub(super) method_id: u32,
}

#[derive(Debug, Clone)]
pub(super) struct QueuedRecord {
    pub(super) owner_tag: u64,
    pub(super) host_request_id: u64,
    pub(super) kind: NvHostEventKind,
    pub(super) flags: u8,
    pub(super) status: NvHostStatus,
    pub(super) service_id: u32,
    pub(super) method_or_event_or_channel: u32,
    pub(super) request_id: u64,
    pub(super) payload: Vec<u8>,
}

impl QueuedRecord {
    #[inline]
    pub(super) fn response(
        host_request_id: u64,
        meta: PendingMeta,
        status: NvHostStatus,
        payload: Vec<u8>,
    ) -> Self {
        Self {
            owner_tag: meta.owner_tag,
            host_request_id,
            kind: NvHostEventKind::Response,
            flags: 0,
            status,
            service_id: meta.service_id,
            method_or_event_or_channel: meta.method_id,
            request_id: meta.caller_request_id,
            payload,
        }
    }
}

pub(super) type ReadyWakeFn = Arc<dyn Fn() + Send + Sync>;

/// Direct completion interceptor invoked before queueing a `Response` record; returns `None`
/// when it claimed and took ownership of `payload`, or `Some(payload)` to pass it through.
pub type DirectCompleteFn =
    Arc<dyn Fn(u64, NvHostStatus, NvOwnedBuf) -> Option<NvOwnedBuf> + Send + Sync>;

/// Zero-copy borrowed direct completion interceptor invoked synchronously by
/// [`super::CompletionSink::complete_borrowed`]; returns `true` when it consumed the reply.
pub type DirectBorrowedCompleteFn = Arc<dyn Fn(u64, NvHostStatus, &[u8]) -> bool + Send + Sync>;

/// Number of extra direct completers kept inline off-heap during fan-out.
pub(super) const INLINE_DIRECT_COMPLETERS: usize = 4;

pub(super) struct ExtractedCompleters<T> {
    pub(super) inline: [Option<T>; INLINE_DIRECT_COMPLETERS],
    pub(super) inline_len: usize,
    pub(super) overflow: Vec<T>,
}

impl<T> ExtractedCompleters<T> {
    #[inline]
    pub(super) const fn empty() -> Self {
        Self {
            inline: [const { None }; INLINE_DIRECT_COMPLETERS],
            inline_len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline]
    pub(super) fn push(&mut self, item: T) {
        if self.inline_len < INLINE_DIRECT_COMPLETERS {
            self.inline[self.inline_len] = Some(item);
            self.inline_len += 1;
        } else {
            self.overflow.push(item);
        }
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.inline_len == 0 && self.overflow.is_empty()
    }
}

pub(super) struct CompletionSinkState {
    pub(super) inline_in_flight: [Option<(u64, PendingMeta)>; INLINE_IN_FLIGHT_SLOTS],
    pub(super) overflow_in_flight: BTreeMap<u64, PendingMeta>,
    pub(super) records: VecDeque<QueuedRecord>,
    pub(super) max_queued_records: usize,
    pub(super) on_ready: Option<ReadyWakeFn>,
    pub(super) first_completer: Option<(u64, DirectCompleteFn)>,
    pub(super) extra_completers: Vec<(u64, DirectCompleteFn)>,
    pub(super) borrowed_completers: Vec<(u64, DirectBorrowedCompleteFn)>,
    pub(super) next_completer_id: u64,
    pub(super) dropped_oversized_records: u64,
    pub(super) dropped_overflow_records: u64,
}

impl CompletionSinkState {
    pub(super) fn extract_direct_completers(&self) -> ExtractedCompleters<DirectCompleteFn> {
        let mut out = ExtractedCompleters::empty();
        if let Some((_, cb)) = &self.first_completer {
            out.push(Arc::clone(cb));
        }
        for (_, cb) in &self.extra_completers {
            out.push(Arc::clone(cb));
        }
        out
    }

    pub(super) fn extract_borrowed_completers(
        &self,
    ) -> ExtractedCompleters<DirectBorrowedCompleteFn> {
        let mut out = ExtractedCompleters::empty();
        for (_, cb) in &self.borrowed_completers {
            out.push(Arc::clone(cb));
        }
        out
    }

    pub(super) fn deliver_direct_or_queue(
        inner: &std::sync::Mutex<Self>,
        request_id: u64,
        meta: PendingMeta,
        final_status: NvHostStatus,
        mut owned: NvOwnedBuf,
        mut completers: ExtractedCompleters<DirectCompleteFn>,
    ) -> bool {
        for slot in completers.inline.iter_mut().take(completers.inline_len) {
            if let Some(cb) = slot.take() {
                match cb(request_id, final_status, owned) {
                    None => return true,
                    Some(returned) => owned = returned,
                }
            }
        }
        for cb in completers.overflow {
            match cb(request_id, final_status, owned) {
                None => return true,
                Some(returned) => owned = returned,
            }
        }
        let recovered = owned.try_into_vec().unwrap_or_else(|b| {
            // SAFETY: Unclaimed buffer is owned by us.
            let v = unsafe { b.try_as_slice() }.unwrap_or(&[]).to_vec();
            // SAFETY: Unclaimed buffer is owned by us and no longer referenced after copying.
            unsafe { b.release_now() };
            v
        });
        let wake = {
            let mut st = inner.lock().unwrap_or_else(|e| e.into_inner());
            st.push_record_bounded(QueuedRecord::response(request_id, meta, final_status, recovered));
            st.on_ready.clone()
        };
        if let Some(cb) = wake {
            cb();
        }
        true
    }

    pub(super) fn deliver_borrowed_or_queue(
        inner: &std::sync::Mutex<Self>,
        request_id: u64,
        meta: PendingMeta,
        final_status: NvHostStatus,
        effective_payload: &[u8],
        borrowed: ExtractedCompleters<DirectBorrowedCompleteFn>,
        owned_completers: ExtractedCompleters<DirectCompleteFn>,
    ) -> bool {
        for slot in borrowed.inline.iter().take(borrowed.inline_len) {
            if let Some(cb) = slot
                && cb(request_id, final_status, effective_payload)
            {
                return true;
            }
        }
        for cb in &borrowed.overflow {
            if cb(request_id, final_status, effective_payload) {
                return true;
            }
        }
        if owned_completers.is_empty() {
            let wake = {
                let mut st = inner.lock().unwrap_or_else(|e| e.into_inner());
                st.push_record_bounded(QueuedRecord::response(
                    request_id,
                    meta,
                    final_status,
                    effective_payload.to_vec(),
                ));
                st.on_ready.clone()
            };
            if let Some(cb) = wake {
                cb();
            }
            return true;
        }
        let owned = if effective_payload.is_empty() {
            NvOwnedBuf::EMPTY
        } else {
            NvOwnedBuf::from_vec(effective_payload.to_vec())
        };
        Self::deliver_direct_or_queue(inner, request_id, meta, final_status, owned, owned_completers)
    }

    pub(super) fn new(max_queued_records: usize) -> Self {
        Self {
            inline_in_flight: [None; INLINE_IN_FLIGHT_SLOTS],
            overflow_in_flight: BTreeMap::new(),
            records: VecDeque::new(),
            max_queued_records: max_queued_records.max(1),
            on_ready: None,
            first_completer: None,
            extra_completers: Vec::new(),
            borrowed_completers: Vec::new(),
            next_completer_id: 1,
            dropped_oversized_records: 0,
            dropped_overflow_records: 0,
        }
    }

    #[inline]
    pub(super) fn has_owner_caller_id(&self, owner_tag: u64, caller_request_id: u64) -> bool {
        self.inline_in_flight.iter().any(|slot| {
            matches!(
                slot,
                Some((_, m)) if m.owner_tag == owner_tag && m.caller_request_id == caller_request_id
            )
        }) || (!self.overflow_in_flight.is_empty()
            && self.overflow_in_flight.values().any(|m| {
                m.owner_tag == owner_tag && m.caller_request_id == caller_request_id
            }))
    }

    #[inline]
    pub(super) fn has_host_id(&self, host_id: u64) -> bool {
        self.inline_in_flight
            .iter()
            .any(|slot| matches!(slot, Some((id, _)) if *id == host_id))
            || (!self.overflow_in_flight.is_empty()
                && self.overflow_in_flight.contains_key(&host_id))
            || self
                .records
                .iter()
                .any(|r| r.kind == NvHostEventKind::Response && r.host_request_id == host_id)
    }

    #[inline]
    pub(super) fn owner_tag_for(&self, host_id: u64) -> Option<u64> {
        for slot in &self.inline_in_flight {
            if let Some((id, meta)) = slot
                && *id == host_id
            {
                return Some(meta.owner_tag);
            }
        }
        if self.overflow_in_flight.is_empty() {
            return None;
        }
        self.overflow_in_flight.get(&host_id).map(|m| m.owner_tag)
    }

    #[inline]
    pub(super) fn insert_in_flight(&mut self, host_id: u64, meta: PendingMeta) -> bool {
        let mut free_slot: Option<usize> = None;
        for (idx, slot) in self.inline_in_flight.iter().enumerate() {
            match slot {
                Some((id, existing))
                    if *id == host_id
                        || (existing.owner_tag == meta.owner_tag
                            && existing.caller_request_id == meta.caller_request_id) =>
                {
                    return false;
                }
                None if free_slot.is_none() => free_slot = Some(idx),
                _ => {}
            }
        }
        if !self.overflow_in_flight.is_empty()
            && (self.overflow_in_flight.contains_key(&host_id)
                || self.overflow_in_flight.values().any(|existing| {
                    existing.owner_tag == meta.owner_tag
                        && existing.caller_request_id == meta.caller_request_id
                }))
        {
            return false;
        }
        if let Some(idx) = free_slot {
            self.inline_in_flight[idx] = Some((host_id, meta));
        } else {
            self.overflow_in_flight.insert(host_id, meta);
        }
        true
    }

    #[inline]
    pub(super) fn remove_in_flight(&mut self, request_id: u64) -> Option<PendingMeta> {
        for slot in &mut self.inline_in_flight {
            if let Some((id, _)) = slot
                && *id == request_id
            {
                return slot.take().map(|(_, m)| m);
            }
        }
        if self.overflow_in_flight.is_empty() {
            return None;
        }
        self.overflow_in_flight.remove(&request_id)
    }

    #[inline]
    pub(super) fn in_flight_len(&self) -> usize {
        self.inline_in_flight
            .iter()
            .filter(|s| s.is_some())
            .count()
            + self.overflow_in_flight.len()
    }

    pub(super) fn push_record_bounded(&mut self, record: QueuedRecord) {
        if self.records.len() >= self.max_queued_records {
            // Prefer dropping the oldest unsolicited Push/Channel record over an async Response
            // so pending callers still resolve whenever possible.
            if let Some(pos) = self
                .records
                .iter()
                .position(|r| r.kind != NvHostEventKind::Response)
            {
                let _ = self.records.remove(pos);
            } else {
                let _ = self.records.pop_front();
            }
            self.dropped_overflow_records = self.dropped_overflow_records.saturating_add(1);
        }
        self.records.push_back(record);
    }

    pub(super) fn drain_filtered_into_with_budget(
        inner: &std::sync::Mutex<Self>,
        builder: &mut NvHostEventBatchBuilder,
        max_bytes: usize,
        mut matches: impl FnMut(&QueuedRecord) -> bool,
    ) -> Result<usize, NvHostBatchError> {
        let (written, remaining_wake) = {
            let mut st = inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut written = 0usize;
            let mut stopped_on_cap = false;
            let initial_len = st.records.len();
            for _ in 0..initial_len {
                let Some(rec) = st.records.pop_front() else {
                    break;
                };
                if !matches(&rec) || stopped_on_cap {
                    st.records.push_back(rec);
                    continue;
                }
                let rec_bytes =
                    host_batch_padded_record_len(rec.payload.len()).unwrap_or(usize::MAX);
                if written > 0 && builder.as_bytes().len().saturating_add(rec_bytes) > max_bytes {
                    st.records.push_back(rec);
                    stopped_on_cap = true;
                    continue;
                }
                match builder.push_record(
                    rec.kind,
                    rec.flags,
                    rec.status,
                    rec.service_id,
                    rec.method_or_event_or_channel,
                    rec.request_id,
                    &rec.payload,
                ) {
                    Ok(()) => written += 1,
                    Err(NvHostBatchError::PayloadTooLarge(_)) => {
                        st.dropped_oversized_records =
                            st.dropped_oversized_records.saturating_add(1);
                    }
                    Err(_) => {
                        st.records.push_back(rec);
                        stopped_on_cap = true;
                    }
                }
            }
            let wake = (stopped_on_cap && !st.records.is_empty())
                .then(|| st.on_ready.clone())
                .flatten();
            (written, wake)
        };
        if let Some(cb) = remaining_wake {
            cb();
        }
        Ok(written)
    }
}
