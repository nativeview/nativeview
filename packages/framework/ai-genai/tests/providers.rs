//! `GenAiProvider` constructors, locality classification, availability, and request mapping.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nativeview_ai::{
    AiAvailability, AiGenerationRequest, AiLocality, AiMessage, AiProvider, AiRouter,
};
use nativeview_ai_genai::{is_loopback_url, to_chat_request, GenAiProvider, DEFAULT_OLLAMA_ENDPOINT};

nativeview_test_support::install_counting_allocator!();

/// Polls a future that `GenAiProvider` resolves without I/O (availability) exactly once.
#[expect(clippy::panic, reason = "a test helper that names what is missing")]
fn ready<F: Future>(fut: F) -> F::Output {
    match pin!(fut).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(out) => out,
        Poll::Pending => panic!("availability must resolve without I/O"),
    }
}

#[test]
fn cloud_provider_is_remote() {
    let cloud = GenAiProvider::new("gpt-4o-mini");
    assert_eq!(cloud.id(), "genai:gpt-4o-mini");
    assert_eq!(cloud.config().model, "gpt-4o-mini");
    assert_eq!(cloud.config().base_url, None);
    assert!(!cloud.config().is_local);
    assert!(!cloud.config().has_explicit_api_key);
    let caps = cloud.capabilities();
    assert!(!caps.on_device);
    assert!(caps.supports_remote);
    assert!(caps.supports_text_generation);
    assert!(caps.supports_smart_reply);
    assert_eq!(caps.backend_name, "genai:gpt-4o-mini");
}

#[test]
fn ollama_is_local_and_available_without_a_key() {
    let ollama = GenAiProvider::ollama("llama3.2");
    assert_eq!(ollama.id(), "genai:ollama:llama3.2");
    assert_eq!(ollama.config().base_url.as_deref(), Some(DEFAULT_OLLAMA_ENDPOINT));
    assert!(ollama.config().is_local);
    assert!(ollama.capabilities().on_device);
    assert!(!ollama.capabilities().supports_remote);
    assert_eq!(ready(ollama.availability()), AiAvailability::Available);

    // A remote Ollama host is not on-device, and the missing trailing slash is added.
    let remote = GenAiProvider::ollama_at("http://gpu-box.lan:11434/v1", "llama3.2");
    assert_eq!(remote.config().base_url.as_deref(), Some("http://gpu-box.lan:11434/v1/"));
    assert!(!remote.config().is_local);
    assert!(remote.capabilities().supports_remote);
}

#[test]
fn openai_compatible_classifies_locality_and_key() {
    let lm_studio = GenAiProvider::openai_compatible("http://127.0.0.1:1234/v1", "lm-studio", "qwen2.5");
    assert_eq!(lm_studio.id(), "genai:openai-compat:qwen2.5");
    assert!(lm_studio.config().is_local);
    assert!(lm_studio.config().has_explicit_api_key);
    assert!(lm_studio.capabilities().on_device);
    assert!(!lm_studio.capabilities().supports_remote);
    assert_eq!(lm_studio.config().base_url.as_deref(), Some("http://127.0.0.1:1234/v1/"));
    assert_eq!(ready(lm_studio.availability()), AiAvailability::Available);

    let remote =
        GenAiProvider::openai_compatible("https://openrouter.ai/api/v1", "sk-test", "openai/gpt-4o-mini");
    assert!(!remote.config().is_local);
    assert!(remote.config().has_explicit_api_key);
    assert!(!remote.capabilities().on_device);
    assert!(remote.capabilities().supports_remote);
    assert_eq!(ready(remote.availability()), AiAvailability::Available);

    // No key and a remote URL: nothing authorizes the request.
    let keyless = GenAiProvider::openai_compatible("https://example.com/v1/", "", "m");
    assert!(!keyless.config().has_explicit_api_key);
    assert_eq!(ready(keyless.availability()), AiAvailability::Unavailable);
}

#[test]
fn loopback_detection_covers_hosts_ports_userinfo_and_case() {
    for url in [
        "http://localhost",
        "http://LOCALHOST:11434/v1/",
        "http://127.0.0.1:1234/v1",
        "https://user:pw@localhost:8080/x",
        "http://[::1]",
        "http://[::1]:11434/v1/",
        "http://localhost?x=1",
        "http://localhost#frag",
    ] {
        assert!(is_loopback_url(url), "{url} is loopback");
    }
    for url in [
        "localhost:11434",
        "",
        "http://",
        "http://localhost.example.com/",
        "http://127.0.0.10/",
        "http://[::1]x/",
        "https://openrouter.ai/api/v1",
        "http://evil.com/@localhost",
        "http://localhost@evil.com/",
    ] {
        assert!(!is_loopback_url(url), "{url} is not loopback");
    }
}

#[test]
fn loopback_detection_does_not_allocate() {
    let (hit, allocs) = nativeview_test_support::count_allocs(|| {
        is_loopback_url(std::hint::black_box("https://user:pw@LOCALHOST:8080/v1/chat?x=1"))
    });
    assert!(hit);
    assert_eq!(allocs, 0);
}

#[test]
fn chat_request_maps_messages_system_prompt_and_sampling() {
    let req = AiGenerationRequest::from_messages(vec![
        AiMessage::system("You are terse."),
        AiMessage::user("Hi"),
        AiMessage::assistant("Hello."),
        AiMessage::user("Summarize."),
    ])
    .with_system_prompt("Be concise.")
    .with_max_tokens(64)
    .with_temperature(0.25);
    let (chat, options) = to_chat_request(req);
    assert_eq!(chat.messages.len(), 4);
    assert_eq!(chat.system.as_deref(), Some("Be concise."));
    assert_eq!(options.max_tokens, Some(64));
    assert_eq!(options.temperature, Some(0.25));

    let (bare, bare_options) = to_chat_request(AiGenerationRequest::prompt("x"));
    assert_eq!(bare.messages.len(), 1);
    assert_eq!(bare.system, None);
    assert_eq!(bare_options.max_tokens, None);
    assert_eq!(bare_options.temperature, None);
}

#[test]
fn router_locality_policies_follow_provider_locality() {
    let router = || {
        AiRouter::new()
            .with_provider(GenAiProvider::ollama("llama3.2"))
            .with_provider(GenAiProvider::openai_compatible("https://openrouter.ai/api/v1", "sk", "m"))
    };
    let both = router().capabilities();
    assert!(both.on_device && both.supports_remote);
    let local = router().with_locality(AiLocality::LocalOnly).capabilities();
    assert!(local.on_device && !local.supports_remote);
    let remote = router().with_locality(AiLocality::RemoteOnly).capabilities();
    assert!(!remote.on_device && remote.supports_remote);
}
