//! Ordered fallback chain ([`AiRouter`]) implementing [`AiProvider`].

use std::sync::Arc;

use crate::heuristic::HeuristicSmartReplyProvider;
use crate::native::NativeOsAiProvider;
use crate::provider::{AiProvider, BoxFuture};
use crate::spec::{
    AiAvailability, AiCapabilities, AiGenerationRequest, AiGenerationResponse, DirectAiClient,
    SmartReplyRequest, SmartReplySuggestion,
};
use crate::AiError;

/// Controls which errors from a provider cause [`AiRouter`] to fall through to the next provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FallbackPolicy {
    /// Fall through only when a provider reports unavailable or unsupported (default).
    #[default]
    OnUnavailableOrUnsupported,
    /// Fall through on any non-cancellation, non-validation error (including transient backend failures).
    OnAnyBackendError,
    /// Do not fall through after an availability-passing provider returns an error.
    NeverAfterAttempt,
}

impl FallbackPolicy {
    #[must_use]
    fn should_fallback(self, err: &AiError) -> bool {
        match self {
            Self::OnUnavailableOrUnsupported => err.is_fallback_eligible(),
            Self::OnAnyBackendError => !matches!(err, AiError::Cancelled | AiError::InvalidRequest(_)),
            Self::NeverAfterAttempt => false,
        }
    }
}

/// Ordered fallback router that tries registered [`AiProvider`]s in sequence.
///
/// Providers whose [`AiProvider::availability`] is not [`AiAvailability::Available`] are skipped
/// automatically, and errors matching [`FallbackPolicy`] fall through to the next provider.
#[derive(Clone)]
pub struct AiRouter {
    id: String,
    providers: Vec<Arc<dyn AiProvider>>,
    policy: FallbackPolicy,
}

impl Default for AiRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl AiRouter {
    /// Creates an empty [`AiRouter`] with [`FallbackPolicy::OnUnavailableOrUnsupported`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            id: "ai-router".into(),
            providers: Vec::new(),
            policy: FallbackPolicy::default(),
        }
    }

    /// Creates the default smart-reply chain: Native OS AI first, then the zero-dependency
    /// [`HeuristicSmartReplyProvider`] fallback.
    #[must_use]
    pub fn default_smart_reply() -> Self {
        Self::new().with_native_os().with_heuristic_fallback()
    }

    /// Sets a custom router identifier.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    /// Sets the [`FallbackPolicy`] used when an available provider returns an error.
    #[must_use]
    pub const fn with_fallback_policy(mut self, policy: FallbackPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Appends any [`AiProvider`] to the end of the routing chain.
    #[must_use]
    pub fn with_provider<P: AiProvider + 'static>(mut self, provider: P) -> Self {
        self.providers.push(Arc::new(provider));
        self
    }

    /// Appends a shared `Arc<dyn AiProvider>` to the end of the routing chain.
    #[must_use]
    pub fn with_arc_provider(mut self, provider: Arc<dyn AiProvider>) -> Self {
        self.providers.push(provider);
        self
    }

    /// Appends the default [`NativeOsAiProvider`] bound to the process's Direct-FFI host service.
    #[must_use]
    pub fn with_native_os(self) -> Self {
        self.with_provider(NativeOsAiProvider::new())
    }

    /// Appends a [`NativeOsAiProvider`] backed by an explicit [`DirectAiClient`].
    #[must_use]
    pub fn with_native_os_client(self, client: DirectAiClient) -> Self {
        self.with_provider(NativeOsAiProvider::from_client(client))
    }

    /// Appends [`HeuristicSmartReplyProvider`] as an always-available offline fallback.
    #[must_use]
    pub fn with_heuristic_fallback(self) -> Self {
        self.with_provider(HeuristicSmartReplyProvider::new())
    }

    /// Returns the registered providers in priority order.
    #[must_use]
    pub fn providers(&self) -> &[Arc<dyn AiProvider>] {
        &self.providers
    }
}

impl AiProvider for AiRouter {
    fn id(&self) -> &str {
        &self.id
    }

    fn prefers_native_os_keyboard(&self) -> bool {
        let mut saw_native = false;
        for provider in &self.providers {
            if provider.prefers_native_os_keyboard() {
                saw_native = true;
            } else if provider.id() != "heuristic" {
                // App explicitly configured a custom cloud or offline provider in the router.
                return false;
            }
        }
        saw_native
    }

    fn capabilities(&self) -> AiCapabilities {
        let mut on_device = false;
        let mut supports_text_generation = false;
        let mut supports_smart_reply = false;
        let mut supports_streaming = false;
        for provider in &self.providers {
            let caps = provider.capabilities();
            on_device |= caps.on_device;
            supports_text_generation |= caps.supports_text_generation;
            supports_smart_reply |= caps.supports_smart_reply;
            supports_streaming |= caps.supports_streaming;
        }
        AiCapabilities {
            on_device,
            supports_text_generation,
            supports_smart_reply,
            supports_streaming,
            backend_name: self.id.clone(),
        }
    }

    fn availability(&self) -> BoxFuture<'_, AiAvailability> {
        Box::pin(async move {
            let mut best = AiAvailability::Unsupported;
            for provider in &self.providers {
                let avail = provider.availability().await;
                if avail == AiAvailability::Available {
                    return AiAvailability::Available;
                }
                if availability_rank(avail) < availability_rank(best) {
                    best = avail;
                }
            }
            best
        })
    }

    fn generate(
        &self,
        req: AiGenerationRequest,
    ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
        Box::pin(async move {
            let mut last_err: Option<AiError> = None;
            for provider in &self.providers {
                if !provider.capabilities().supports_text_generation {
                    continue;
                }
                if provider.availability().await != AiAvailability::Available {
                    continue;
                }
                match provider.generate(req.clone()).await {
                    Ok(resp) => return Ok(resp),
                    Err(err) if self.policy.should_fallback(&err) => {
                        last_err = Some(err);
                    }
                    Err(err) => return Err(err),
                }
            }
            Err(last_err.unwrap_or_else(|| {
                AiError::Unavailable("no available text generation provider in AiRouter".into())
            }))
        })
    }

    fn suggest_replies(
        &self,
        req: SmartReplyRequest,
    ) -> BoxFuture<'_, Result<Vec<SmartReplySuggestion>, AiError>> {
        Box::pin(async move {
            let mut last_err: Option<AiError> = None;
            for provider in &self.providers {
                if !provider.capabilities().supports_smart_reply {
                    continue;
                }
                if provider.availability().await != AiAvailability::Available {
                    continue;
                }
                match provider.suggest_replies(req.clone()).await {
                    Ok(suggestions) if !suggestions.is_empty() => return Ok(suggestions),
                    Ok(_) => continue,
                    Err(err) if self.policy.should_fallback(&err) => {
                        last_err = Some(err);
                    }
                    Err(err) => return Err(err),
                }
            }
            if let Some(err) = last_err {
                return Err(err);
            }
            Ok(Vec::new())
        })
    }
}

const fn availability_rank(avail: AiAvailability) -> u8 {
    match avail {
        AiAvailability::Available => 0,
        AiAvailability::Downloading => 1,
        AiAvailability::Downloadable => 2,
        AiAvailability::Unavailable => 3,
        AiAvailability::Unsupported => 4,
    }
}
