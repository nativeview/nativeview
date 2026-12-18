//! Ordered fallback chain ([`AiRouter`]) implementing [`AiProvider`].

use std::sync::Arc;

use crate::heuristic::HeuristicSmartReplyProvider;
use crate::native::NativeOsAiProvider;
use crate::provider::{AiProvider, BoxFuture};
use crate::spec::{
    AiAvailability, AiCapabilities, AiGenerationRequest, AiGenerationResponse, AiLocality,
    DirectAiClient, SmartReplyRequest, SmartReplySuggestion,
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
    default_locality: Option<AiLocality>,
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
            default_locality: None,
        }
    }

    /// Creates an empty [`AiRouter`] locked to [`AiLocality::LocalOnly`].
    #[must_use]
    pub fn local_only() -> Self {
        Self::new().with_locality(AiLocality::LocalOnly)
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

    /// Sets the default [`AiLocality`] policy applied when a request does not specify one.
    #[must_use]
    pub const fn with_locality(mut self, locality: AiLocality) -> Self {
        self.default_locality = Some(locality);
        self
    }

    /// Returns the router's configured default [`AiLocality`], if any.
    #[must_use]
    pub const fn default_locality(&self) -> Option<AiLocality> {
        self.default_locality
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
        let mut supports_remote = false;
        let mut supports_text_generation = false;
        let mut supports_smart_reply = false;
        let mut supports_streaming = false;
        for provider in &self.providers {
            let caps = provider.capabilities();
            if !provider_matches_locality(&caps, self.default_locality) {
                continue;
            }
            on_device |= caps.on_device;
            supports_remote |= caps.supports_remote;
            supports_text_generation |= caps.supports_text_generation;
            supports_smart_reply |= caps.supports_smart_reply;
            supports_streaming |= caps.supports_streaming;
        }
        if self.default_locality == Some(AiLocality::LocalOnly) {
            supports_remote = false;
        } else if self.default_locality == Some(AiLocality::RemoteOnly) {
            on_device = false;
        }
        AiCapabilities {
            on_device,
            supports_remote,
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
                if !provider_matches_locality(&provider.capabilities(), self.default_locality) {
                    continue;
                }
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
        mut req: AiGenerationRequest,
    ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
        Box::pin(async move {
            let resolved = req.locality.or(self.default_locality).unwrap_or(AiLocality::PreferLocal);
            req.locality = Some(resolved);

            let ordered = ordered_providers(&self.providers, resolved);
            let mut last_err: Option<AiError> = None;
            for provider in ordered {
                let caps = provider.capabilities();
                if !caps.supports_text_generation || !provider_matches_locality(&caps, Some(resolved)) {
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
        mut req: SmartReplyRequest,
    ) -> BoxFuture<'_, Result<Vec<SmartReplySuggestion>, AiError>> {
        Box::pin(async move {
            let resolved = req.locality.or(self.default_locality).unwrap_or(AiLocality::PreferLocal);
            req.locality = Some(resolved);

            let ordered = ordered_providers(&self.providers, resolved);
            let mut last_err: Option<AiError> = None;
            for provider in ordered {
                let caps = provider.capabilities();
                if !caps.supports_smart_reply || !provider_matches_locality(&caps, Some(resolved)) {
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

const fn provider_matches_locality(caps: &AiCapabilities, locality: Option<AiLocality>) -> bool {
    match locality {
        Some(AiLocality::LocalOnly) => caps.on_device,
        Some(AiLocality::RemoteOnly) => caps.supports_remote,
        Some(AiLocality::PreferLocal | AiLocality::AllowRemote) | None => true,
    }
}

fn ordered_providers(
    providers: &[Arc<dyn AiProvider>],
    locality: AiLocality,
) -> Vec<&Arc<dyn AiProvider>> {
    if locality == AiLocality::PreferLocal {
        let mut local = Vec::with_capacity(providers.len());
        let mut remote = Vec::new();
        for p in providers {
            if p.capabilities().on_device {
                local.push(p);
            } else {
                remote.push(p);
            }
        }
        local.extend(remote);
        local
    } else {
        providers.iter().collect()
    }
}

const AVAILABILITY_RANK: [u8; 5] = [0, 2, 1, 3, 4];

const _: () = {
    assert!(AVAILABILITY_RANK[AiAvailability::Available as usize] == 0);
    assert!(AVAILABILITY_RANK[AiAvailability::Downloading as usize] == 1);
    assert!(AVAILABILITY_RANK[AiAvailability::Downloadable as usize] == 2);
    assert!(AVAILABILITY_RANK[AiAvailability::Unavailable as usize] == 3);
    assert!(AVAILABILITY_RANK[AiAvailability::Unsupported as usize] == 4);
};

const fn availability_rank(avail: AiAvailability) -> u8 {
    AVAILABILITY_RANK[avail as usize]
}
