//! Direct-FFI bridge ([`NativeOsAiProvider`]) and deterministic in-memory [`MemoryAiBackend`].

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use nativeview_abi::NvModStatus;

use crate::provider::{AiProvider, BoxFuture};
use crate::spec::{
    AiAsyncBackend, AiAvailability, AiBackend, AiCapabilities, AiGenerationRequest,
    AiGenerationResponse, DirectAiClient, SmartReplyRequest, SmartReplySuggestion,
};
use crate::AiError;

/// Bridges [`AiProvider`] calls to the platform's Direct-FFI [`AiSpec`](crate::spec::AiSpec) host
/// service (Apple `FoundationModels`, Android `TextClassificationManager`, Browser Prompt API,
/// C++ desktop callback host, or Dart host).
#[derive(Clone)]
pub struct NativeOsAiProvider {
    id: String,
    client: Option<Arc<DirectAiClient>>,
    fallback_capabilities: AiCapabilities,
}

impl Default for NativeOsAiProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeOsAiProvider {
    /// Creates a [`NativeOsAiProvider`] that looks up the host's registered Direct-FFI `Ai`
    /// service on demand. When no host service is registered (e.g. headless tests), it reports
    /// [`AiAvailability::Unsupported`] cleanly.
    #[must_use]
    pub fn new() -> Self {
        Self {
            id: "native-os".into(),
            client: None,
            fallback_capabilities: AiCapabilities {
                on_device: true,
                supports_remote: false,
                supports_text_generation: true,
                supports_smart_reply: true,
                supports_streaming: false,
                backend_name: "native-os".into(),
            },
        }
    }

    /// Creates a [`NativeOsAiProvider`] bound to an explicit [`DirectAiClient`].
    #[must_use]
    pub fn from_client(client: DirectAiClient) -> Self {
        Self::from_arc_client(Arc::new(client))
    }

    /// Creates a [`NativeOsAiProvider`] bound to a shared `Arc<DirectAiClient>`.
    #[must_use]
    pub fn from_arc_client(client: Arc<DirectAiClient>) -> Self {
        Self {
            id: "native-os".into(),
            client: Some(client),
            fallback_capabilities: AiCapabilities {
                on_device: true,
                supports_remote: false,
                supports_text_generation: true,
                supports_smart_reply: true,
                supports_streaming: false,
                backend_name: "native-os".into(),
            },
        }
    }

    /// Returns the bound [`DirectAiClient`], if one was attached.
    #[must_use]
    pub fn client(&self) -> Option<&DirectAiClient> {
        self.client.as_deref()
    }
}

impl AiProvider for NativeOsAiProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> AiCapabilities {
        if let Some(client) = &self.client
            && let Ok(caps) = client.capabilities()
        {
            return caps;
        }
        self.fallback_capabilities.clone()
    }

    fn prefers_native_os_keyboard(&self) -> bool {
        true
    }

    fn availability(&self) -> BoxFuture<'_, AiAvailability> {
        let avail = match &self.client {
            Some(client) => client.availability().unwrap_or(AiAvailability::Unavailable),
            None => AiAvailability::Unsupported,
        };
        Box::pin(async move { avail })
    }

    fn generate(
        &self,
        req: AiGenerationRequest,
    ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
        let Some(client) = self.client.clone() else {
            return Box::pin(async {
                Err(AiError::Unsupported(
                    "no Direct-FFI native AI host client attached".into(),
                ))
            });
        };
        Box::pin(async move {
            let (mut future, on_done) = callback_future();
            if let Some(req_id) = client.generate_text(req, on_done) {
                future.attach_cancel(client, req_id);
            }
            future.await.map_err(AiError::from)
        })
    }

    fn suggest_replies(
        &self,
        req: SmartReplyRequest,
    ) -> BoxFuture<'_, Result<Vec<SmartReplySuggestion>, AiError>> {
        let Some(client) = self.client.clone() else {
            return Box::pin(async {
                Err(AiError::Unsupported(
                    "no Direct-FFI native AI host client attached".into(),
                ))
            });
        };
        Box::pin(async move {
            let (mut future, on_done) = callback_future();
            if let Some(req_id) = client.suggest_replies(req, on_done) {
                future.attach_cancel(client, req_id);
            }
            future.await.map_err(AiError::from)
        })
    }
}

/// Minimal lock-based oneshot future bridging Direct-FFI `FnOnce(Result<T, NvModStatus>)`
/// callbacks to Rust `async`/`await` without requiring a Tokio runtime.
struct CallbackState<T> {
    result: Option<Result<T, NvModStatus>>,
    waker: Option<Waker>,
}

struct CallbackFuture<T> {
    state: Arc<Mutex<CallbackState<T>>>,
    cancel_handle: Option<(Arc<DirectAiClient>, u64)>,
}

impl<T> CallbackFuture<T> {
    fn attach_cancel(&mut self, client: Arc<DirectAiClient>, request_id: u64) {
        self.cancel_handle = Some((client, request_id));
    }
}

impl<T> Drop for CallbackFuture<T> {
    fn drop(&mut self) {
        if let Some((client, req_id)) = self.cancel_handle.take() {
            let done = self
                .state
                .lock()
                .map(|g| g.result.is_some())
                .unwrap_or(true);
            if !done {
                client.cancel(req_id);
            }
        }
    }
}

impl<T> Future for CallbackFuture<T> {
    type Output = Result<T, NvModStatus>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Ok(mut guard) = self.state.lock() else {
            return Poll::Ready(Err(NvModStatus::InternalError));
        };
        if let Some(res) = guard.result.take() {
            return Poll::Ready(res);
        }
        guard.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

type DoneCallback<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;

fn callback_future<T: Send + 'static>() -> (CallbackFuture<T>, DoneCallback<T>) {
    let state = Arc::new(Mutex::new(CallbackState {
        result: None,
        waker: None,
    }));
    let sender = Arc::clone(&state);
    let cb = Box::new(move |res: Result<T, NvModStatus>| {
        let waker = if let Ok(mut guard) = sender.lock() {
            guard.result = Some(res);
            guard.waker.take()
        } else {
            None
        };
        if let Some(w) = waker {
            w.wake();
        }
    });
    (
        CallbackFuture {
            state,
            cancel_handle: None,
        },
        cb,
    )
}

/// Deterministic in-memory [`AiBackend`] + [`AiAsyncBackend`] for headless tests and non-wasm
/// fallbacks.
#[derive(Debug, Clone)]
pub struct MemoryAiBackend {
    availability: AiAvailability,
    capabilities: AiCapabilities,
    canned_response: String,
    canned_replies: Vec<SmartReplySuggestion>,
}

impl Default for MemoryAiBackend {
    fn default() -> Self {
        Self {
            availability: AiAvailability::Unavailable,
            capabilities: AiCapabilities {
                on_device: true,
                supports_remote: false,
                supports_text_generation: false,
                supports_smart_reply: false,
                supports_streaming: false,
                backend_name: "memory-ai".into(),
            },
            canned_response: String::new(),
            canned_replies: Vec::new(),
        }
    }
}

impl MemoryAiBackend {
    /// Creates an available in-memory backend returning canned generation text and replies.
    #[must_use]
    pub fn available(
        backend_name: impl Into<String>,
        canned_response: impl Into<String>,
        canned_replies: Vec<SmartReplySuggestion>,
    ) -> Self {
        Self {
            availability: AiAvailability::Available,
            capabilities: AiCapabilities {
                on_device: true,
                supports_remote: false,
                supports_text_generation: true,
                supports_smart_reply: true,
                supports_streaming: false,
                backend_name: backend_name.into(),
            },
            canned_response: canned_response.into(),
            canned_replies,
        }
    }
}

impl AiBackend for MemoryAiBackend {
    fn availability(&self) -> Result<AiAvailability, NvModStatus> {
        Ok(self.availability)
    }

    fn capabilities(&self) -> Result<AiCapabilities, NvModStatus> {
        Ok(self.capabilities.clone())
    }
}

impl AiAsyncBackend for MemoryAiBackend {
    fn generate_text(
        &self,
        _request: AiGenerationRequest,
        on_done: Box<dyn FnOnce(Result<AiGenerationResponse, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if self.availability != AiAvailability::Available {
            on_done(Err(NvModStatus::Unsupported));
            return None;
        }
        on_done(Ok(AiGenerationResponse {
            text: self.canned_response.clone(),
            model: self.capabilities.backend_name.clone(),
            finish_reason: Some("stop".into()),
        }));
        None
    }

    fn suggest_replies(
        &self,
        request: SmartReplyRequest,
        on_done: Box<dyn FnOnce(Result<Vec<SmartReplySuggestion>, NvModStatus>) + Send>,
    ) -> Option<u64> {
        if self.availability != AiAvailability::Available {
            on_done(Err(NvModStatus::Unsupported));
            return None;
        }
        let limit = crate::provider::effective_suggestion_limit(request.max_suggestions);
        on_done(Ok(self.canned_replies.iter().take(limit).cloned().collect()));
        None
    }

    fn cancel(&self, _request_id: u64) {}
}
