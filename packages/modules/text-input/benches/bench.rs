//! Criterion micro-benchmarks for `nativeview-text-input`: sparse `TextInput` row reads/writes in
//! `NodeStore` and `TextInputEvent` encode/decode round-trip in `EventBatchBuf`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs, ValidatedEvents};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_text_input::{
    text_input_event, AutofillHint, InputKind, InputMode, TextInput, TextInputEvent,
    TextInputEventBufExt,
};

fn bench_text_input_table_and_events(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut nodes = Vec::with_capacity(32);
    {
        let mut tx = store.tx();
        for i in 0..32u32 {
            let n = tx.create();
            let val = format!("user{i}@example.com");
            tx.edit::<TextInput>(n)
                .value(&val)
                .placeholder("Email address")
                .input_kind(InputKind::Email)
                .input_mode(InputMode::Email)
                .autofill(Some(AutofillHint::Email))
                .multiline(i % 4 == 0);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
    }

    c.bench_function("text_input_read_32_rows", |b| {
        b.iter(|| {
            let mut bytes = 0usize;
            for &n in &nodes {
                if let Some(row) = black_box(&store).try_row::<TextInput>(n) {
                    bytes += row.value().len() + row.placeholder().len();
                }
            }
            black_box(bytes)
        });
    });

    let mut buf = EventBatchBuf::new();
    c.bench_function("text_input_event_batch_roundtrip_16", |b| {
        b.iter(|| {
            buf.clear();
            for (i, &n) in nodes.iter().take(16).enumerate() {
                let ts = TimestampUs(1_000 + i as u64);
                buf.push_text_change(SurfaceId::ROOT, n, ts, "hello world");
                buf.push_composition(
                    SurfaceId::ROOT,
                    n,
                    ts,
                    TextInputEvent::CompositionUpdate,
                    "にほんご",
                );
            }
            let raw = buf.as_raw_batch();
            // SAFETY: `buf` remains live and immutable for the duration of `view`.
            let view = unsafe { ValidatedEvents::try_from_raw(raw) }.expect("valid batch");
            let mut decoded = 0usize;
            for idx in 0..view.len() {
                if let Some(ev) = view.get(idx)
                    && text_input_event(&ev).is_some()
                {
                    decoded += ev.text().len();
                }
            }
            black_box(decoded)
        });
    });
}

criterion_group!(benches, bench_text_input_table_and_events);
criterion_main!(benches);
