//! Criterion micro-benchmarks for `nativeview-storage-web` key/value encoding, session storage,
//! cookie store, and driver ops.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_storage::{CookieBackend, CookieOptions, StorageBackend, StorageWriteOp};
    use nativeview_storage_web::{
        decode_storage_value, encode_storage_key, encode_storage_value, BrowserCookieStore,
        BrowserSessionStorage, BrowserStorage, DEFAULT_STORAGE_KEY_PREFIX,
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
            StorageWriteOp::Put { key: b"k1".to_vec(), value: payload.clone() },
            StorageWriteOp::Put { key: b"k2".to_vec(), value: payload.clone() },
        ];
        c.bench_function("storage_web/commit_batch_2x256b", |b| {
            b.iter(|| storage.commit_batch("bench", black_box(&batch)).expect("batch"));
        });

        let session = BrowserSessionStorage::new();
        session.put_str("ui", "tab", "inspector").expect("seed session");
        c.bench_function("storage_web/session_get_str", |b| {
            b.iter(|| black_box(session.get_str("ui", black_box("tab")).expect("session get")));
        });

        let cookies = BrowserCookieStore::new();
        cookies.set("pref", "theme=dark", &CookieOptions::new()).expect("seed cookie");
        c.bench_function("storage_web/cookie_get", |b| {
            b.iter(|| black_box(cookies.get(black_box("pref")).expect("cookie get")));
        });
    }

    criterion_group!(benches, bench_storage_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
