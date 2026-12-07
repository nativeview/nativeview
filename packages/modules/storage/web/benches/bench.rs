//! Criterion micro-benchmarks for `nativeview-storage-web` key/value encoding and driver ops.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_storage::{StorageBackend, StorageWriteOp};
use nativeview_storage_web::{
    decode_storage_value, encode_storage_key, encode_storage_value, BrowserStorage,
    DEFAULT_STORAGE_KEY_PREFIX,
};

fn bench_storage_web(c: &mut Criterion) {
    let payload = vec![0xA5u8; 256];
    let encoded_val = encode_storage_value(&payload).expect("encode value");

    c.bench_function("storage_web/encode_key_24b", |b| {
        b.iter(|| {
            black_box(
                encode_storage_key(
                    DEFAULT_STORAGE_KEY_PREFIX,
                    "studio_workspace",
                    black_box(b"workspace/state/v4/main!"),
                )
                .expect("encode key"),
            )
        });
    });

    c.bench_function("storage_web/encode_decode_value_256b", |b| {
        b.iter(|| {
            let enc = encode_storage_value(black_box(&payload)).expect("encode");
            black_box(decode_storage_value(black_box(&enc)).expect("decode"))
        });
    });

    c.bench_function("storage_web/decode_value_256b", |b| {
        b.iter(|| black_box(decode_storage_value(black_box(&encoded_val)).expect("decode")));
    });

    let storage = BrowserStorage::new();
    storage.open("bench").expect("open");
    storage.put("bench", b"hot", &payload).expect("seed");

    c.bench_function("storage_web/get_256b", |b| {
        b.iter(|| black_box(storage.get("bench", black_box(b"hot")).expect("get")));
    });

    let batch = [
        StorageWriteOp::Put {
            key: b"k1".to_vec(),
            value: payload.clone(),
        },
        StorageWriteOp::Put {
            key: b"k2".to_vec(),
            value: payload.clone(),
        },
    ];
    c.bench_function("storage_web/commit_batch_2x256b", |b| {
        b.iter(|| storage.commit_batch("bench", black_box(&batch)).expect("batch"));
    });
}

criterion_group!(benches, bench_storage_web);
criterion_main!(benches);
