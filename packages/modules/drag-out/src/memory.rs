//! Headless, deterministic [`MemoryDragOut`] backend for testing and non-OS runtimes.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;

use crate::contract::{normalize_drag_out_request, ALLOW_COPY, ALLOW_LINK, ALLOW_MOVE};
use crate::spec::{
    DragOperation, DragOutAsyncBackend, DragOutBackend, DragOutCapabilities, DragOutPhase,
    DragOutRequest, DragOutResult, DragOutSessionEvent,
};

type SessionListener = Arc<dyn Fn(&DragOutSessionEvent) + Send + Sync>;

struct Inner {
    capabilities: DragOutCapabilities,
    next_session_id: u32,
    active_session: Option<u32>,
    scripted_outcomes: VecDeque<(DragOperation, bool)>,
    recorded_requests: Vec<DragOutRequest>,
    listeners: Arc<Vec<SessionListener>>,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            capabilities: DragOutCapabilities {
                supports_drag_out: true,
                supports_files: true,
                supports_images: true,
                supports_custom_preview: true,
                supports_multi_item: true,
                requires_pointer_gesture: false,
                reserved0: 0,
                reserved1: 0,
            },
            next_session_id: 1,
            active_session: None,
            scripted_outcomes: VecDeque::new(),
            recorded_requests: Vec::new(),
            listeners: Arc::new(Vec::new()),
        }
    }
}

/// Deterministic in-memory cross-app drag-out host for unit and integration testing.
#[derive(Default)]
pub struct MemoryDragOut {
    inner: Mutex<Inner>,
}

impl MemoryDragOut {
    /// Creates a headless drag-out host with all capabilities enabled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a headless drag-out host with custom [`DragOutCapabilities`].
    #[must_use]
    pub fn with_capabilities(capabilities: DragOutCapabilities) -> Self {
        Self {
            inner: Mutex::new(Inner {
                capabilities,
                ..Default::default()
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Enqueues the next `(operation, cancelled)` outcome for [`Self::start_drag`].
    pub fn queue_outcome(&self, operation: DragOperation, cancelled: bool) {
        self.lock()
            .scripted_outcomes
            .push_back((operation, cancelled));
    }

    /// Returns all validated [`DragOutRequest`] values received so far.
    #[must_use]
    pub fn recorded_requests(&self) -> Vec<DragOutRequest> {
        self.lock().recorded_requests.clone()
    }

    /// Subscribes to drag-out session events until the returned guard drops.
    pub fn subscribe_session(
        &self,
        listener: impl Fn(&DragOutSessionEvent) + Send + Sync + 'static,
    ) -> SessionObservation<'_> {
        let listener: SessionListener = Arc::new(listener);
        let mut inner = self.lock();
        Arc::make_mut(&mut inner.listeners).push(listener.clone());
        drop(inner);
        SessionObservation {
            owner: self,
            listener,
        }
    }

    fn emit(&self, event: DragOutSessionEvent) {
        let listeners = self.lock().listeners.clone();
        for listener in listeners.iter() {
            listener(&event);
        }
    }

    fn default_operation(allowed: u8) -> DragOperation {
        if (allowed & ALLOW_COPY) != 0 {
            DragOperation::Copy
        } else if (allowed & ALLOW_MOVE) != 0 {
            DragOperation::Move
        } else if (allowed & ALLOW_LINK) != 0 {
            DragOperation::Link
        } else {
            DragOperation::None
        }
    }
}

impl DragOutBackend for MemoryDragOut {
    fn capabilities(&self) -> Result<DragOutCapabilities, NvModStatus> {
        Ok(self.lock().capabilities)
    }

    fn cancel_drag(&self) -> Result<bool, NvModStatus> {
        let cancelled_id = {
            let mut inner = self.lock();
            inner.active_session.take()
        };
        if let Some(session_id) = cancelled_id {
            self.emit(DragOutSessionEvent {
                session_id,
                phase: DragOutPhase::Cancelled,
                operation: DragOperation::None,
                reserved0: 0,
                reserved1: 0,
                screen_x: 0.0,
                screen_y: 0.0,
            });
            return Ok(true);
        }
        Ok(false)
    }
}

impl DragOutAsyncBackend for MemoryDragOut {
    fn start_drag(
        &self,
        mut request: DragOutRequest,
        on_done: Box<dyn FnOnce(Result<DragOutResult, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if let Err(status) = normalize_drag_out_request(&mut request) {
            on_done(Err(status));
            return None;
        }

        let outcome = {
            let mut inner = self.lock();
            if !inner.capabilities.supports_drag_out {
                drop(inner);
                on_done(Err(NvModStatus::Unsupported));
                return None;
            }
            let session_id = inner.next_session_id;
            inner.next_session_id = inner.next_session_id.saturating_add(1).max(1);
            inner.active_session = Some(session_id);
            let allowed = request.allowed_operations;
            let origin_x = request.origin_x;
            let origin_y = request.origin_y;
            inner.recorded_requests.push(request);
            let (op, cancelled) = inner
                .scripted_outcomes
                .pop_front()
                .unwrap_or_else(|| (Self::default_operation(allowed), false));
            let effective_op = if cancelled { DragOperation::None } else { op };
            (session_id, origin_x, origin_y, effective_op, cancelled)
        };

        let (session_id, origin_x, origin_y, op, cancelled) = outcome;
        self.emit(DragOutSessionEvent {
            session_id,
            phase: DragOutPhase::Started,
            operation: DragOperation::None,
            reserved0: 0,
            reserved1: 0,
            screen_x: origin_x,
            screen_y: origin_y,
        });
        self.lock().active_session = None;
        self.emit(DragOutSessionEvent {
            session_id,
            phase: if cancelled {
                DragOutPhase::Cancelled
            } else {
                DragOutPhase::Ended
            },
            operation: op,
            reserved0: 0,
            reserved1: 0,
            screen_x: origin_x,
            screen_y: origin_y,
        });

        on_done(Ok(DragOutResult {
            session_id,
            operation: op,
            accepted: !cancelled && !matches!(op, DragOperation::None),
            cancelled,
            reserved0: 0,
        }));
        None
    }

    fn cancel(&self, _request_id: u64) {
        let _ = self.cancel_drag();
    }
}

/// Session event subscription that unregisters automatically on drop.
#[must_use]
pub struct SessionObservation<'a> {
    owner: &'a MemoryDragOut,
    listener: SessionListener,
}

impl Drop for SessionObservation<'_> {
    fn drop(&mut self) {
        let mut inner = self.owner.lock();
        Arc::make_mut(&mut inner.listeners).retain(|entry| !Arc::ptr_eq(entry, &self.listener));
    }
}
