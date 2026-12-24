//! Per-keystroke smart-reply costs: the zero-dependency heuristic provider, the LLM prompt
//! formatter and reply parser, and a full Direct-FFI round trip through `NativeOsAiProvider`.

use std::future::Future;
use std::hint::black_box;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use nativeview_abi::SurfaceToken;
use nativeview_ai::{
    box_ai_host_ops, format_smart_reply_prompt, parse_smart_reply_lines, AiProvider,
    DirectAiClient, HeuristicSmartReplyProvider, MemoryAiBackend, NativeOsAiProvider,
    SmartReplyEntry, SmartReplyRequest, SmartReplySuggestion,
};

/// Every provider measured here resolves without I/O; one poll completes it.
#[expect(clippy::panic, reason = "a test helper that names what is missing")]
fn ready<F: Future>(fut: F) -> F::Output {
    match pin!(fut).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(out) => out,
        Poll::Pending => panic!("benchmarked provider must resolve synchronously"),
    }
}

fn conversation() -> SmartReplyRequest {
    let mut entries = Vec::new();
    for i in 0..4u8 {
        let at = 1_700_000_000_000 + i64::from(i) * 60_000;
        entries.push(SmartReplyEntry::incoming("alex", "Are we still on for lunch?", at).with_sender_name("Alex"));
        entries.push(SmartReplyEntry::outgoing("me", "I think so, let me check my calendar.", at + 30_000));
    }
    entries.push(SmartReplyEntry::incoming(
        "alex",
        "Want to grab lunch at 12 or 1? Thanks for checking!",
        1_700_000_300_000,
    ));
    SmartReplyRequest::new(entries).with_max_suggestions(3).with_tone_hint("casual")
}

fn bench_heuristic(c: &mut Criterion) {
    let provider = HeuristicSmartReplyProvider::new();
    let request = conversation();
    c.bench_function("heuristic_suggest_sync/9_entries", |b| {
        b.iter(|| black_box(provider.suggest_sync(black_box(&request))));
    });
}

fn bench_prompt_and_parse(c: &mut Criterion) {
    let request = conversation();
    c.bench_function("format_smart_reply_prompt/9_entries", |b| {
        b.iter(|| black_box(format_smart_reply_prompt(black_box(&request))));
    });
    let raw = "1. Sounds good!\n2) \"Count me in\"\n- sounds good!\n• See you then\n* 12 works\n";
    c.bench_function("parse_smart_reply_lines/5_lines", |b| {
        b.iter(|| black_box(parse_smart_reply_lines(black_box(raw), 3)));
    });
}

fn bench_direct_ffi_round_trip(c: &mut Criterion) {
    let replies = ["Sounds good!", "Count me in", "See you then"]
        .into_iter()
        .map(|text| SmartReplySuggestion { text: text.into(), confidence: Some(0.9) })
        .collect();
    let ops = box_ai_host_ops(Arc::new(MemoryAiBackend::available("memory-ai", "ok", replies)));
    let client = DirectAiClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("valid ai host ops");
    let provider = NativeOsAiProvider::from_client(client);
    let request = conversation();
    c.bench_function("native_os_suggest_replies/direct_ffi_round_trip", |b| {
        b.iter_batched(
            || request.clone(),
            |req| black_box(ready(provider.suggest_replies(req))),
            BatchSize::SmallInput,
        );
    });
}

criterion_group!(benches, bench_heuristic, bench_prompt_and_parse, bench_direct_ffi_round_trip);
criterion_main!(benches);
