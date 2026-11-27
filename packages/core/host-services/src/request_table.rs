//! Inline fast-slot + overflow [`RequestTable`] enforcing exactly-once resolution for
//! asynchronous `NVE_HOST_PENDING` requests on [`crate::FfiHostServices`].

use std::collections::BTreeMap;

use crate::error::ServiceError;

pub(crate) type AsyncCallback = Box<dyn FnOnce(Result<Vec<u8>, ServiceError>) + Send + 'static>;

enum RequestSlot {
    Pending { callback: Option<AsyncCallback> },
    Completed(Result<Vec<u8>, ServiceError>),
}

/// Tracks in-flight and resolved async `NVE_HOST_PENDING` requests.
///
/// Uses an inline single-entry fast slot so synchronous invocations incur zero heap allocation
/// and enforces **exactly-once** resolution for every pending `request_id`.
#[derive(Default)]
pub struct RequestTable {
    fast: Option<(u64, RequestSlot)>,
    overflow: BTreeMap<u64, RequestSlot>,
}

impl RequestTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_pending(&mut self, request_id: u64, callback: Option<AsyncCallback>) {
        if let Some((id, slot)) = &self.fast
            && *id == request_id
            && matches!(slot, RequestSlot::Completed(_))
        {
            return;
        }
        if matches!(self.overflow.get(&request_id), Some(RequestSlot::Completed(_))) {
            return;
        }
        let next = RequestSlot::Pending { callback };
        if self.fast.is_none() && !self.overflow.contains_key(&request_id) {
            self.fast = Some((request_id, next));
        } else if let Some((id, slot)) = &mut self.fast
            && *id == request_id
        {
            *slot = next;
        } else {
            self.overflow.insert(request_id, next);
        }
    }

    /// Removes a pre-registered pending slot after synchronous completion or error, returning any
    /// uninvoked callback so the caller can fire it outside the lock.
    pub fn cancel_pending(&mut self, request_id: u64) -> Option<AsyncCallback> {
        if let Some((id, _)) = &self.fast
            && *id == request_id
        {
            return match self.fast.take() {
                Some((_, RequestSlot::Pending { callback })) => callback,
                Some((id, done @ RequestSlot::Completed(_))) => {
                    self.fast = Some((id, done));
                    None
                }
                None => None,
            };
        }
        match self.overflow.remove(&request_id) {
            Some(RequestSlot::Pending { callback }) => callback,
            Some(done @ RequestSlot::Completed(_)) => {
                self.overflow.insert(request_id, done);
                None
            }
            None => None,
        }
    }

    /// Resolves `request_id` from a completed async host response **exactly once**.
    /// Returns any registered callback so the caller can invoke it outside the mutex lock.
    /// Duplicate or unknown `request_id` completions are ignored cleanly.
    pub fn resolve(
        &mut self,
        request_id: u64,
        result: Result<Vec<u8>, ServiceError>,
    ) -> Option<(AsyncCallback, Result<Vec<u8>, ServiceError>)> {
        if let Some((id, _)) = &self.fast
            && *id == request_id
        {
            return match self.fast.take() {
                Some((_, RequestSlot::Pending { callback: Some(cb) })) => Some((cb, result)),
                Some((id, RequestSlot::Pending { callback: None })) => {
                    self.fast = Some((id, RequestSlot::Completed(result)));
                    None
                }
                Some((id, done @ RequestSlot::Completed(_))) => {
                    self.fast = Some((id, done));
                    None
                }
                None => None,
            };
        }
        match self.overflow.remove(&request_id) {
            Some(RequestSlot::Pending { callback: Some(cb) }) => Some((cb, result)),
            Some(RequestSlot::Pending { callback: None }) => {
                self.overflow
                    .insert(request_id, RequestSlot::Completed(result));
                None
            }
            Some(done @ RequestSlot::Completed(_)) => {
                self.overflow.insert(request_id, done);
                None
            }
            None => None,
        }
    }

    /// Resolves every currently `Pending` slot as [`ServiceError::Cancelled`].
    /// Callback-bearing slots are removed and returned for lock-free invocation; polled slots
    /// transition to `Completed(Err(ServiceError::Cancelled))`.
    pub fn cancel_all_pending(&mut self) -> Vec<AsyncCallback> {
        let mut callbacks = Vec::new();
        if let Some((id, slot)) = self.fast.take() {
            match slot {
                RequestSlot::Pending { callback: Some(cb) } => callbacks.push(cb),
                RequestSlot::Pending { callback: None } => {
                    self.fast = Some((id, RequestSlot::Completed(Err(ServiceError::Cancelled))));
                }
                done @ RequestSlot::Completed(_) => {
                    self.fast = Some((id, done));
                }
            }
        }
        let ids: Vec<u64> = self
            .overflow
            .iter()
            .filter_map(|(&id, slot)| matches!(slot, RequestSlot::Pending { .. }).then_some(id))
            .collect();
        for id in ids {
            if let Some(RequestSlot::Pending { callback }) = self.overflow.remove(&id) {
                match callback {
                    Some(cb) => callbacks.push(cb),
                    None => {
                        self.overflow
                            .insert(id, RequestSlot::Completed(Err(ServiceError::Cancelled)));
                    }
                }
            }
        }
        callbacks
    }

    pub fn take_completed(&mut self, request_id: u64) -> Option<Result<Vec<u8>, ServiceError>> {
        if let Some((id, RequestSlot::Completed(_))) = &self.fast
            && *id == request_id
            && let Some((_, RequestSlot::Completed(res))) = self.fast.take()
        {
            return Some(res);
        }
        if matches!(self.overflow.get(&request_id), Some(RequestSlot::Completed(_)))
            && let Some(RequestSlot::Completed(res)) = self.overflow.remove(&request_id)
        {
            return Some(res);
        }
        None
    }

    pub fn pending_count(&self) -> usize {
        let fast = usize::from(matches!(
            self.fast,
            Some((_, RequestSlot::Pending { .. }))
        ));
        fast + self
            .overflow
            .values()
            .filter(|s| matches!(s, RequestSlot::Pending { .. }))
            .count()
    }
}
