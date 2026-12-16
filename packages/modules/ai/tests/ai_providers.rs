use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use nativeview_ai::{
    format_smart_reply_prompt, parse_smart_reply_lines, AiAvailability, AiCapabilities, AiError,
    AiGenerationRequest, AiGenerationResponse, AiLocality, AiMessage, AiProvider, AiRouter,
    BoxFuture, FallbackPolicy, FnAiProvider, HeuristicSmartReplyProvider, MemoryAiBackend,
    NativeOsAiProvider, OfflineModelProvider, OfflineModelRuntime, OfflineModelSpec,
    SmartReplyEntry, SmartReplyRequest, SmartReplySuggestion,
};
use nativeview_host_services::{ServiceSlot, SLOT_AI};

struct ThreadWaker(Thread);
impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(fut: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => thread::park(),
        }
    }
}

#[test]
fn slot_ai_is_registered_on_expected_id() {
    assert_eq!(SLOT_AI.raw(), 16);
    assert_eq!(nativeview_ai::AiService::SLOT, SLOT_AI);
}

#[test]
fn provider_trait_is_object_safe_and_default_suggest_replies_parses_cleanly() {
    let provider: Arc<dyn AiProvider> = Arc::new(FnAiProvider::new("mock-llm", |req| {
        assert!(req.system_prompt.is_some());
        Ok(AiGenerationResponse {
            text: "1. Sounds good!\n2) \"Count me in\"\n- sounds good!\n• See you then\n".into(),
            model: "mock-llm".into(),
            finish_reason: Some("stop".into()),
        })
    }));

    let req = SmartReplyRequest::new(vec![
        SmartReplyEntry::incoming("alex", "Want to grab lunch at 12?", 1_700_000_000_000)
            .with_sender_name("Alex"),
    ])
    .with_max_suggestions(3)
    .with_tone_hint("casual");

    let suggestions = block_on(provider.suggest_replies(req)).expect("suggest_replies succeeds");
    let texts: Vec<&str> = suggestions.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, vec!["Sounds good!", "Count me in", "See you then"]);
}

#[test]
fn parse_smart_reply_lines_handles_edge_cases() {
    let raw = "\n  1. 'Yes please' \n  - No thanks  \n  *   Yes   please  \n  2: Maybe later\n";
    let parsed = parse_smart_reply_lines(raw, 2);
    let texts: Vec<&str> = parsed.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, vec!["Yes please", "No thanks"]);

    assert!(parse_smart_reply_lines(raw, 0).is_empty());
    assert!(parse_smart_reply_lines("   \n\n  ", 3).is_empty());
}

#[test]
fn format_smart_reply_prompt_returns_none_for_empty_entries() {
    let empty = SmartReplyRequest::new(vec![SmartReplyEntry::incoming("u1", "   ", 1)]);
    assert!(format_smart_reply_prompt(&empty).is_none());

    let req = SmartReplyRequest::new(vec![
        SmartReplyEntry::incoming("u1", "Are you free?", 10).with_sender_name("Sam"),
        SmartReplyEntry::outgoing("me", "Checking now", 20),
    ])
    .with_tone_hint("formal");
    let formatted = format_smart_reply_prompt(&req).expect("non-empty prompt");
    assert!(formatted
        .system_prompt
        .as_deref()
        .is_some_and(|s| s.contains("formal")));
    assert!(formatted.messages[0].content.contains("Sam: Are you free?"));
    assert!(formatted.messages[0].content.contains("Me: Checking now"));
}

#[test]
fn router_skips_unavailable_and_falls_back_in_order() {
    let unavailable = FnAiProvider::new("unavailable", |_| {
        Err(AiError::Backend("should never be called".into()))
    })
    .with_availability(AiAvailability::Unavailable);

    let flaky_unsupported = FnAiProvider::new("unsupported-at-runtime", |_| {
        Err(AiError::Unsupported("not supported here".into()))
    });

    let working = FnAiProvider::new("working-backup", |_| {
        Ok(AiGenerationResponse {
            text: "Fallback worked".into(),
            model: "backup-v1".into(),
            finish_reason: Some("stop".into()),
        })
    });

    let router = AiRouter::new()
        .with_provider(unavailable)
        .with_provider(flaky_unsupported)
        .with_provider(working);

    assert_eq!(block_on(router.availability()), AiAvailability::Available);
    let resp = block_on(router.generate(AiGenerationRequest::prompt("Hello")))
        .expect("router falls back to working provider");
    assert_eq!(resp.text, "Fallback worked");
    assert_eq!(resp.model, "backup-v1");
}

#[test]
fn router_respects_fallback_policy_on_backend_error() {
    let failing = FnAiProvider::new("primary", |_| Err(AiError::Backend("503".into())));
    let backup = FnAiProvider::new("backup", |_| {
        Ok(AiGenerationResponse {
            text: "Backup ok".into(),
            model: "backup".into(),
            finish_reason: None,
        })
    });

    let strict = AiRouter::new()
        .with_fallback_policy(FallbackPolicy::OnUnavailableOrUnsupported)
        .with_provider(failing);
    let err = block_on(strict.generate(AiGenerationRequest::prompt("hi")))
        .expect_err("strict policy stops on Backend error");
    assert!(matches!(err, AiError::Backend(_)));

    let resilient = AiRouter::new()
        .with_fallback_policy(FallbackPolicy::OnAnyBackendError)
        .with_provider(FnAiProvider::new("primary", |_| {
            Err(AiError::Backend("timeout".into()))
        }))
        .with_provider(backup);
    let ok = block_on(resilient.generate(AiGenerationRequest::prompt("hi")))
        .expect("resilient policy falls through to backup");
    assert_eq!(ok.text, "Backup ok");
}

#[test]
fn default_smart_reply_router_falls_back_to_heuristics_without_native_host() {
    let router = AiRouter::default_smart_reply();
    assert_eq!(block_on(router.availability()), AiAvailability::Available);

    let req = SmartReplyRequest::new(vec![SmartReplyEntry::incoming(
        "sam",
        "Coffee or tea?",
        1_700_000_000_000,
    )]);
    let replies = block_on(router.suggest_replies(req)).expect("heuristic fallback succeeds");
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0].text, "Coffee");
    assert_eq!(replies[1].text, "Tea");
}

#[test]
fn heuristic_provider_covers_conversation_patterns_and_edge_cases() {
    let heuristic = HeuristicSmartReplyProvider::new();

    // Self-last-message returns empty suggestions.
    let self_last = SmartReplyRequest::new(vec![
        SmartReplyEntry::incoming("u1", "Lunch?", 1),
        SmartReplyEntry::outgoing("me", "Yes!", 2),
    ]);
    assert!(heuristic.suggest_sync(&self_last).is_empty());

    // Empty conversation returns empty suggestions.
    assert!(heuristic
        .suggest_sync(&SmartReplyRequest::new(Vec::new()))
        .is_empty());

    // "or" choice extraction.
    let choice = heuristic.suggest_sync(&SmartReplyRequest::new(vec![SmartReplyEntry::incoming(
        "u1",
        "Do you want pizza or tacos?",
        1,
    )]));
    assert_eq!(choice[0].text, "Pizza");
    assert_eq!(choice[1].text, "Tacos");

    // Thanks.
    let thanks = heuristic.suggest_sync(&SmartReplyRequest::new(vec![SmartReplyEntry::incoming(
        "u1",
        "Thanks so much for sending that!",
        1,
    )]));
    assert!(thanks[0].text.contains("welcome"));

    // Scheduling / lunch.
    let sched = heuristic.suggest_sync(&SmartReplyRequest::new(vec![SmartReplyEntry::incoming(
        "u1",
        "Free for lunch tomorrow?",
        1,
    )]));
    assert!(sched.iter().any(|s| s.text.contains("what time")));

    // Yes/no question.
    let yn = heuristic.suggest_sync(&SmartReplyRequest::new(vec![SmartReplyEntry::incoming(
        "u1",
        "Can you review the PR?",
        1,
    )]));
    assert!(yn[0].text.starts_with("Yes"));

    // Greeting.
    let hi = heuristic.suggest_sync(&SmartReplyRequest::new(vec![SmartReplyEntry::incoming(
        "u1",
        "Hey!",
        1,
    )]));
    assert!(hi[0].text.starts_with("Hey"));

    // Text generation is unsupported on heuristic provider.
    let gen_err = block_on(heuristic.generate(AiGenerationRequest::prompt("write a poem")))
        .expect_err("heuristic does not generate freeform text");
    assert!(matches!(gen_err, AiError::Unsupported(_)));
}

struct MockOfflineRuntime {
    ready: bool,
}

impl OfflineModelRuntime for MockOfflineRuntime {
    fn runtime_name(&self) -> &str {
        "mock-executorch"
    }

    fn is_ready(&self, _spec: &OfflineModelSpec) -> bool {
        self.ready
    }

    fn generate(
        &self,
        spec: &OfflineModelSpec,
        req: AiGenerationRequest,
    ) -> BoxFuture<'_, Result<AiGenerationResponse, AiError>> {
        let model = spec.model_id.clone();
        let prompt = req
            .messages
            .last()
            .map(|m| m.content.clone())
            .unwrap_or_default();
        Box::pin(async move {
            Ok(AiGenerationResponse {
                text: format!("offline-echo:{prompt}"),
                model,
                finish_reason: Some("stop".into()),
            })
        })
    }
}

#[test]
fn offline_model_provider_contract_reports_downloadable_and_runs_when_ready() {
    let spec = OfflineModelSpec::new(
        "llama-3.2-1b-q4",
        PathBuf::from("/nonexistent/llama.pte"),
        PathBuf::from("/nonexistent/tokenizer.json"),
        4096,
    );
    assert!(!spec.assets_present());

    let missing = OfflineModelProvider::new(spec.clone(), MockOfflineRuntime { ready: false });
    assert_eq!(block_on(missing.availability()), AiAvailability::Downloadable);
    assert!(block_on(missing.generate(AiGenerationRequest::prompt("hi"))).is_err());

    let ready = OfflineModelProvider::new(spec, MockOfflineRuntime { ready: true });
    assert_eq!(block_on(ready.availability()), AiAvailability::Available);
    assert!(ready.capabilities().on_device);
    let resp = block_on(ready.generate(AiGenerationRequest::from_messages(vec![
        AiMessage::user("ping"),
    ])))
    .expect("ready offline provider succeeds");
    assert_eq!(resp.text, "offline-echo:ping");
    assert_eq!(resp.model, "llama-3.2-1b-q4");
}

#[test]
fn native_os_provider_without_client_reports_unsupported() {
    let native = NativeOsAiProvider::new();
    assert_eq!(block_on(native.availability()), AiAvailability::Unsupported);
    let err = block_on(native.generate(AiGenerationRequest::prompt("hello")))
        .expect_err("unattached native provider returns Unsupported");
    assert!(matches!(err, AiError::Unsupported(_)));

    let mem = MemoryAiBackend::available(
        "test-memory",
        "ok",
        vec![SmartReplySuggestion {
            text: "Got it".into(),
            confidence: Some(0.9),
        }],
    );
    assert_eq!(
        nativeview_ai::AiBackend::availability(&mem).expect("mem availability"),
        AiAvailability::Available
    );
    assert_eq!(
        nativeview_ai::AiBackend::capabilities(&mem).expect("mem capabilities"),
        AiCapabilities {
            on_device: true,
            supports_remote: false,
            supports_text_generation: true,
            supports_smart_reply: true,
            supports_streaming: false,
            backend_name: "test-memory".into(),
        }
    );
}

#[test]
fn router_locality_enforces_local_only_remote_only_and_prefer_local() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let remote_calls = Arc::new(AtomicUsize::new(0));
    let local_calls = Arc::new(AtomicUsize::new(0));
    let seen_locality = Arc::new(std::sync::Mutex::new(None));

    let remote_calls_c = Arc::clone(&remote_calls);
    let remote = FnAiProvider::new("remote-cloud", move |req| {
        remote_calls_c.fetch_add(1, Ordering::SeqCst);
        Ok(AiGenerationResponse {
            text: format!("remote:{:?}", req.locality),
            model: "cloud-v1".into(),
            finish_reason: Some("stop".into()),
        })
    })
    .with_capabilities(AiCapabilities {
        on_device: false,
        supports_remote: true,
        supports_text_generation: true,
        supports_smart_reply: true,
        supports_streaming: false,
        backend_name: "remote-cloud".into(),
    });

    let local_calls_c = Arc::clone(&local_calls);
    let seen_locality_c = Arc::clone(&seen_locality);
    let local = FnAiProvider::new("local-device", move |req| {
        local_calls_c.fetch_add(1, Ordering::SeqCst);
        *seen_locality_c.lock().unwrap() = req.locality;
        Ok(AiGenerationResponse {
            text: "local-ok".into(),
            model: "local-v1".into(),
            finish_reason: Some("stop".into()),
        })
    })
    .with_capabilities(AiCapabilities {
        on_device: true,
        supports_remote: false,
        supports_text_generation: true,
        supports_smart_reply: true,
        supports_streaming: false,
        backend_name: "local-device".into(),
    });

    // 1. LocalOnly router skips remote providers completely.
    let local_only_router = AiRouter::local_only().with_provider(FnAiProvider::new(
        "blocked-remote",
        |_| panic!("remote provider must never be called under LocalOnly"),
    ));
    assert!(!local_only_router.capabilities().supports_remote);
    let err = block_on(local_only_router.generate(AiGenerationRequest::prompt("secret")))
        .expect_err("LocalOnly blocks remote-only router");
    assert!(matches!(err, AiError::Unavailable(_)));

    // 2. Register remote BEFORE local; PreferLocal still tries local first and forwards locality.
    let router = AiRouter::new().with_provider(remote).with_provider(local);
    let resp = block_on(
        router.generate(AiGenerationRequest::prompt("hi").with_locality(AiLocality::PreferLocal)),
    )
    .expect("PreferLocal picks local first");
    assert_eq!(resp.model, "local-v1");
    assert_eq!(local_calls.load(Ordering::SeqCst), 1);
    assert_eq!(remote_calls.load(Ordering::SeqCst), 0);
    assert_eq!(*seen_locality.lock().unwrap(), Some(AiLocality::PreferLocal));

    // 3. RemoteOnly skips local-only providers and forwards RemoteOnly to remote provider.
    let resp = block_on(
        router.generate(AiGenerationRequest::prompt("hi").with_locality(AiLocality::RemoteOnly)),
    )
    .expect("RemoteOnly routes to remote provider");
    assert_eq!(resp.model, "cloud-v1");
    assert_eq!(resp.text, "remote:Some(RemoteOnly)");
    assert_eq!(local_calls.load(Ordering::SeqCst), 1);
    assert_eq!(remote_calls.load(Ordering::SeqCst), 1);

    // 4. RemoteOnly on a local-only router returns Unavailable without calling local provider.
    let only_local_router = AiRouter::new().with_provider(
        FnAiProvider::new("only-local", |_| {
            panic!("local-only provider must not be called under RemoteOnly")
        })
        .with_capabilities(AiCapabilities {
            on_device: true,
            supports_remote: false,
            supports_text_generation: true,
            supports_smart_reply: true,
            supports_streaming: false,
            backend_name: "only-local".into(),
        }),
    );
    let err = block_on(
        only_local_router
            .generate(AiGenerationRequest::prompt("hi").with_locality(AiLocality::RemoteOnly)),
    )
    .expect_err("RemoteOnly blocks local-only providers");
    assert!(matches!(err, AiError::Unavailable(_)));
}

#[cfg(all(feature = "genai", not(target_arch = "wasm32")))]
#[test]
fn genai_provider_config_builders() {
    use nativeview_ai::GenAiProvider;

    let cloud = GenAiProvider::new("gpt-4o-mini");
    assert_eq!(cloud.id(), "genai:gpt-4o-mini");
    assert_eq!(cloud.config().model, "gpt-4o-mini");
    assert!(!cloud.config().is_local);
    assert!(!cloud.capabilities().on_device);
    assert!(cloud.capabilities().supports_remote);

    let ollama = GenAiProvider::ollama("llama3.2");
    assert_eq!(ollama.id(), "genai:ollama:llama3.2");
    assert!(ollama.config().is_local);
    assert!(ollama.capabilities().on_device);
    assert!(!ollama.capabilities().supports_remote);
    assert_eq!(block_on(ollama.availability()), AiAvailability::Available);

    let lm_studio = GenAiProvider::openai_compatible("http://127.0.0.1:1234/v1", "lm-studio", "qwen2.5");
    assert!(lm_studio.config().is_local);
    assert!(lm_studio.config().has_explicit_api_key);
    assert!(lm_studio.capabilities().on_device);
    assert!(!lm_studio.capabilities().supports_remote);
    assert_eq!(lm_studio.config().base_url.as_deref(), Some("http://127.0.0.1:1234/v1/"));
    assert_eq!(block_on(lm_studio.availability()), AiAvailability::Available);

    let remote = GenAiProvider::openai_compatible("https://openrouter.ai/api/v1", "sk-test", "openai/gpt-4o-mini");
    assert!(!remote.config().is_local);
    assert!(remote.config().has_explicit_api_key);
    assert!(!remote.capabilities().on_device);
    assert!(remote.capabilities().supports_remote);
    assert_eq!(block_on(remote.availability()), AiAvailability::Available);
}
