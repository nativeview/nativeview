//! `GenAiProvider` per-request CPU work: request mapping and endpoint locality classification.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_ai::{AiGenerationRequest, AiMessage};
use nativeview_ai_genai::{is_loopback_url, to_chat_request};

fn bench_to_chat_request(c: &mut Criterion) {
    let messages: Vec<AiMessage> = (0..16)
        .map(|i| {
            if i % 2 == 0 {
                AiMessage::user(format!("message {i}: when can we meet next week?"))
            } else {
                AiMessage::assistant(format!("reply {i}: Tuesday works for me."))
            }
        })
        .collect();
    c.bench_function("to_chat_request/16_messages", |b| {
        b.iter_batched(
            || {
                AiGenerationRequest::from_messages(messages.clone())
                    .with_system_prompt("Be concise.")
                    .with_max_tokens(120)
                    .with_temperature(0.3)
            },
            |req| black_box(to_chat_request(req)),
            criterion::BatchSize::SmallInput,
        );
    });
}

fn bench_is_loopback_url(c: &mut Criterion) {
    c.bench_function("is_loopback_url/userinfo_port_path", |b| {
        b.iter(|| is_loopback_url(black_box("https://user:pw@LOCALHOST:8080/v1/chat?x=1")));
    });
}

criterion_group!(benches, bench_to_chat_request, bench_is_loopback_url);
criterion_main!(benches);
