//! Deterministic in-memory [`WebAuthBackend`] + [`WebAuthAsyncBackend`] for unit tests, headless
//! runners, and SSR.

use std::sync::Mutex;

use nativeview_abi::NvModStatus;

use crate::contract::{validate_callback_url, validate_web_auth_request_if_unchecked};
use crate::spec::{
    WebAuthAsyncBackend, WebAuthBackend, WebAuthOutcome, WebAuthRequest, WebAuthResult,
};

type AuthDoneCb = Box<dyn FnOnce(Result<WebAuthResult, NvModStatus>) + Send>;

/// Configured behavior of [`MemoryWebAuth::authenticate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryAuthMode {
    /// Complete immediately with `Completed` and the given callback URL (or an auto-synthesized
    /// `<scheme>://callback?code=demo-code&state=demo-state` URL when `None`).
    ImmediateComplete(Option<String>),
    /// Complete immediately with `Cancelled`.
    ImmediateCancel,
    /// Fail immediately with the given [`NvModStatus`].
    ImmediateError(NvModStatus),
    /// Hold the session pending until [`MemoryWebAuth::complete_pending`],
    /// [`MemoryWebAuth::cancel_pending`], [`WebAuthBackend::cancel_session`], or
    /// [`WebAuthAsyncBackend::cancel`] is invoked.
    Deferred,
}

struct PendingSession {
    request_id: u64,
    request: WebAuthRequest,
    on_done: AuthDoneCb,
}

struct MemoryWebAuthState {
    can_authenticate: bool,
    mode: MemoryAuthMode,
    next_request_id: u64,
    pending: Option<PendingSession>,
    requests: Vec<WebAuthRequest>,
    cancel_session_calls: usize,
}

/// Deterministic in-memory web-auth backend enforcing the single-active-session contract and
/// supporting both immediate and deferred completion for testing.
pub struct MemoryWebAuth {
    state: Mutex<MemoryWebAuthState>,
}

impl Default for MemoryWebAuth {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryWebAuth {
    /// Creates an in-memory backend that can authenticate and immediately completes with a
    /// synthetic callback URL matching the request's `callback_scheme`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MemoryWebAuthState {
                can_authenticate: true,
                mode: MemoryAuthMode::ImmediateComplete(None),
                next_request_id: 1,
                pending: None,
                requests: Vec::new(),
                cancel_session_calls: 0,
            }),
        }
    }

    /// Creates an in-memory backend configured with a specific [`MemoryAuthMode`].
    #[must_use]
    pub fn with_mode(mode: MemoryAuthMode) -> Self {
        let mem = Self::new();
        mem.set_mode(mode);
        mem
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MemoryWebAuthState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sets the value returned by [`WebAuthBackend::can_authenticate`].
    pub fn set_can_authenticate(&self, available: bool) {
        self.lock().can_authenticate = available;
    }

    /// Sets how subsequent `authenticate` calls resolve.
    pub fn set_mode(&self, mode: MemoryAuthMode) {
        self.lock().mode = mode;
    }

    /// Returns `true` while a deferred session is in-flight.
    #[must_use]
    pub fn has_active_session(&self) -> bool {
        self.lock().pending.is_some()
    }

    /// Returns a snapshot of the currently active request, if any.
    #[must_use]
    pub fn active_request(&self) -> Option<WebAuthRequest> {
        self.lock().pending.as_ref().map(|p| p.request.clone())
    }

    /// Returns all validated requests seen by this backend in chronological order.
    #[must_use]
    pub fn recorded_requests(&self) -> Vec<WebAuthRequest> {
        self.lock().requests.clone()
    }

    /// Returns how many times `cancel_session` has been called.
    #[must_use]
    pub fn cancel_session_count(&self) -> usize {
        self.lock().cancel_session_calls
    }

    /// Clears recorded request history without disturbing an active session.
    pub fn clear_history(&self) {
        let mut st = self.lock();
        st.requests.clear();
        st.cancel_session_calls = 0;
    }

    /// Resolves the currently pending deferred session with `Completed` and `callback_url`.
    pub fn complete_pending(&self, callback_url: impl Into<String>) -> Result<(), NvModStatus> {
        let url = callback_url.into();
        let pending = {
            let mut st = self.lock();
            let Some(active) = st.pending.as_ref() else {
                return Err(NvModStatus::NotFound);
            };
            validate_callback_url(&url, &active.request.callback_scheme)?;
            st.pending.take()
        };
        if let Some(session) = pending {
            (session.on_done)(Ok(WebAuthResult {
                outcome: WebAuthOutcome::Completed,
                callback_url: Some(url),
            }));
            Ok(())
        } else {
            Err(NvModStatus::NotFound)
        }
    }

    /// Resolves the currently pending deferred session with `Cancelled`.
    pub fn cancel_pending(&self) -> bool {
        let pending = self.lock().pending.take();
        if let Some(session) = pending {
            (session.on_done)(Ok(WebAuthResult {
                outcome: WebAuthOutcome::Cancelled,
                callback_url: None,
            }));
            true
        } else {
            false
        }
    }

    /// Fails the currently pending deferred session with `status`.
    pub fn fail_pending(&self, status: NvModStatus) -> bool {
        let pending = self.lock().pending.take();
        if let Some(session) = pending {
            (session.on_done)(Err(status));
            true
        } else {
            false
        }
    }
}

impl WebAuthBackend for MemoryWebAuth {
    fn can_authenticate(&self) -> Result<bool, NvModStatus> {
        Ok(self.lock().can_authenticate)
    }

    fn cancel_session(&self) -> Result<(), NvModStatus> {
        let pending = {
            let mut st = self.lock();
            st.cancel_session_calls += 1;
            st.pending.take()
        };
        if let Some(session) = pending {
            (session.on_done)(Ok(WebAuthResult {
                outcome: WebAuthOutcome::Cancelled,
                callback_url: None,
            }));
        }
        Ok(())
    }
}

impl WebAuthAsyncBackend for MemoryWebAuth {
    fn authenticate(&self, request: WebAuthRequest, on_done: AuthDoneCb) -> Option<u64> {
        if let Err(status) = validate_web_auth_request_if_unchecked(&request) {
            on_done(Err(status));
            return None;
        }
        let immediate: Option<Result<WebAuthResult, NvModStatus>>;
        let pending_id: Option<u64>;
        {
            let mut st = self.lock();
            if !st.can_authenticate {
                immediate = Some(Err(NvModStatus::Unsupported));
                pending_id = None;
            } else if st.pending.is_some() {
                // Single active session rule: reject concurrent authenticate with InvalidArg.
                immediate = Some(Err(NvModStatus::InvalidArg));
                pending_id = None;
            } else {
                st.requests.push(request.clone());
                match st.mode.clone() {
                    MemoryAuthMode::ImmediateComplete(custom_url) => {
                        let cb = custom_url.unwrap_or_else(|| {
                            if request.callback_scheme.eq_ignore_ascii_case("http") {
                                "http://127.0.0.1:0/callback?code=nv-demo-code&state=nv-demo-state"
                                    .to_owned()
                            } else {
                                format!(
                                    "{}://callback?code=nv-demo-code&state=nv-demo-state",
                                    request.callback_scheme
                                )
                            }
                        });
                        immediate = Some(Ok(WebAuthResult {
                            outcome: WebAuthOutcome::Completed,
                            callback_url: Some(cb),
                        }));
                        pending_id = None;
                    }
                    MemoryAuthMode::ImmediateCancel => {
                        immediate = Some(Ok(WebAuthResult {
                            outcome: WebAuthOutcome::Cancelled,
                            callback_url: None,
                        }));
                        pending_id = None;
                    }
                    MemoryAuthMode::ImmediateError(status) => {
                        immediate = Some(Err(status));
                        pending_id = None;
                    }
                    MemoryAuthMode::Deferred => {
                        let req_id = st.next_request_id;
                        st.next_request_id = st.next_request_id.wrapping_add(1).max(1);
                        st.pending = Some(PendingSession {
                            request_id: req_id,
                            request,
                            on_done,
                        });
                        return Some(req_id);
                    }
                }
            }
        }
        if let Some(res) = immediate {
            on_done(res);
        }
        pending_id
    }

    fn cancel(&self, request_id: u64) {
        let pending = {
            let mut st = self.lock();
            if st.pending.as_ref().is_some_and(|p| p.request_id == request_id) {
                st.pending.take()
            } else {
                None
            }
        };
        if let Some(session) = pending {
            (session.on_done)(Ok(WebAuthResult {
                outcome: WebAuthOutcome::Cancelled,
                callback_url: None,
            }));
        }
    }
}
