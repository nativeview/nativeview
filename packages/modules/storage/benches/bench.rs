//! Criterion micro-benchmarks for `nativeview-storage` (storage WAL put, batch, zero-copy `get_ref`,
//! prefix scan, full `XXH64` + commit-marker WAL replay, and compaction).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::fs;
    use std::hint::black_box;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use criterion::{criterion_group, BatchSize, BenchmarkId, Criterion};
    use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
    use nativeview_storage::spec::wire::{dispatch_storage_wire, WireStorageClient};
    use nativeview_storage::{
        AsyncObjectStore, BroadcastChannel, CookieBackend, CookieJar, CookieOptions,
        DirectStorageEngine, DurableObjectStore, KvStore, LocalBroadcastHub, SessionStorage,
        StorageBatch, StorageHybrid, StorageWriteOp,
    };

    struct InlineBenchTransport(Mutex<DirectStorageEngine>);

    impl ByteTransport for InlineBenchTransport {
        #[inline(never)]
        fn call_sync(
            &self,
            _service_id: u32,
            method_id: u32,
            req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            let mut eng = self.0.lock().expect("lock storage engine");
            dispatch_storage_wire(&mut *eng, black_box(method_id), black_box(req), |r| {
                on_reply(black_box(r));
            })
        }

        fn call_async(
            &self,
            _service_id: u32,
            _method_id: u32,
            _req: &[u8],
            on_done: TransportDoneFn,
        ) {
            on_done(Err(TransportError::Unsupported));
        }
    }

    fn seeded_store(count: u32) -> KvStore {
        let mut store = KvStore::in_memory();
        for i in 0..count {
            let group = if i < 32 { "hot" } else { "cold" };
            let key = format!("{group}:item:{i:04}");
            let value = format!("value-payload-{i:04}-0123456789abcdef");
            store.put(key.as_bytes(), value.as_bytes()).expect("seed put");
        }
        store
    }

    fn bench_storage_hot_paths(c: &mut Criterion) {
        let store_1k = seeded_store(1000);
        let lookup_key = b"hot:item:0017";
        let prefix = b"hot:item:";

        c.bench_function("storage_get_ref_1k_keys", |b| {
            b.iter(|| {
                let val = store_1k
                    .get_ref(black_box(lookup_key))
                    .expect("valid get_ref")
                    .expect("existing key");
                black_box(val.len())
            });
        });

        c.bench_function("storage_scan_prefix_32_of_1k", |b| {
            b.iter(|| {
                let hits = store_1k.scan_prefix(black_box(prefix), 64);
                black_box(hits.len())
            });
        });

        let wal_512 = seeded_store(512)
            .memory_log_bytes()
            .expect("memory WAL")
            .to_vec();

        c.bench_function("storage_replay_512_wal_frames", |b| {
            b.iter_batched(
                || wal_512.clone(),
                |buf| {
                    let reopened = KvStore::open_from_memory_log(black_box(buf))
                        .expect("replay 512 frames");
                    black_box(reopened.open_info().key_count)
                },
                BatchSize::SmallInput,
            );
        });

        let batch_ops: Vec<StorageWriteOp> = (0..32u32)
            .map(|i| StorageWriteOp::Put {
                key: format!("batch:k:{i:02}").into_bytes(),
                value: vec![0xCDu8; 64],
            })
            .collect();

        c.bench_function("storage_commit_batch_32_ops", |b| {
            b.iter_batched(
                KvStore::in_memory,
                |mut store| {
                    store
                        .commit_batch(black_box(&batch_ops))
                        .expect("commit batch");
                    black_box(store.log_bytes())
                },
                BatchSize::SmallInput,
            );
        });

        c.bench_function("storage_compact_overwritten_log", |b| {
            b.iter_batched(
                || {
                    let mut store = KvStore::in_memory();
                    for round in 0..8u32 {
                        for k in 0..64u32 {
                            let key = format!("k:{k:03}");
                            let val = format!("round-{round}-payload-{k:03}");
                            store.put(key.as_bytes(), val.as_bytes()).expect("put");
                        }
                    }
                    store
                },
                |mut store| {
                    let stats = store.compact().expect("compact");
                    black_box(stats.bytes_after)
                },
                BatchSize::SmallInput,
            );
        });

        // Batch WAL coalescing & Some(64 B) mixed reply throughput
        let keys: Vec<Vec<u8>> = (0..64u32)
            .map(|i| format!("k:{i:03}").into_bytes())
            .collect();
        let payload_64 = [0x5Au8; 64];

        let mut g_wal = c.benchmark_group("storage_batch_wal_coalesce");
        for n in [16usize, 64] {
            let kslice = &keys[..n];
            g_wal.bench_with_input(BenchmarkId::new("mem_single_put_loop", n), &kslice, |b, ks| {
                b.iter_batched(
                    DirectStorageEngine::in_memory,
                    |mut eng| {
                        for k in black_box(*ks) {
                            eng.put("bench", k, black_box(&payload_64)).expect("mem put");
                        }
                        black_box(
                            eng.manager_mut()
                                .get_or_open("bench")
                                .expect("open bench")
                                .wal_frame_count(),
                        )
                    },
                    BatchSize::SmallInput,
                );
            });
            g_wal.bench_with_input(BenchmarkId::new("mem_batch_coalesced", n), &kslice, |b, ks| {
                let mut batch = StorageBatch::with_capacity(8192);
                b.iter_batched(
                    DirectStorageEngine::in_memory,
                    |mut eng| {
                        batch.reset_batch();
                        for k in black_box(*ks) {
                            batch.put("bench", k, black_box(&payload_64));
                        }
                        eng.execute_batch(batch.batch_bytes().expect("batch bytes"), &mut |_| {})
                            .expect("execute mem batch");
                        black_box(
                            eng.manager_mut()
                                .get_or_open("bench")
                                .expect("open bench")
                                .wal_frame_count(),
                        )
                    },
                    BatchSize::SmallInput,
                );
            });
        }
        // Disk fsync coalescing at N = 16 (16 sync_data() calls vs 1 atomic WAL sync_data())
        let disk_dir = std::env::temp_dir().join(format!("nv_storage_bench_{}", std::process::id()));
        let _ = fs::remove_dir_all(&disk_dir);
        fs::create_dir_all(&disk_dir).expect("create disk bench dir");
        let k16 = &keys[..16];
        g_wal.bench_function("disk_single_put_16_fsyncs", |b| {
            let mut eng = DirectStorageEngine::with_root_dir(&disk_dir);
            b.iter(|| {
                for k in black_box(k16) {
                    eng.put("disk_loop", k, black_box(&payload_64))
                        .expect("disk put");
                }
            });
        });
        g_wal.bench_function("disk_batch_coalesced_1_fsync", |b| {
            let mut eng = DirectStorageEngine::with_root_dir(&disk_dir);
            let mut batch = StorageBatch::with_capacity(4096);
            b.iter(|| {
                batch.reset_batch();
                for k in black_box(k16) {
                    batch.put("disk_batch", k, black_box(&payload_64));
                }
                eng.execute_batch(batch.batch_bytes().expect("disk batch bytes"), &mut |_| {})
                    .expect("execute disk batch");
            });
        });
        let _ = fs::remove_dir_all(&disk_dir);
        g_wal.finish();

        // Mixed Some(64 B) get burst: wire single loop vs wire submit_batch_with
        let mut seeded = DirectStorageEngine::in_memory();
        for k in &keys {
            seeded.put("hot", k, &payload_64).expect("seed hot");
        }
        let wire_client = WireStorageClient::new(InlineBenchTransport(Mutex::new(seeded)));
        let mut g_read = c.benchmark_group("storage_get_some64_burst");
        let mut reusable = StorageBatch::with_capacity(4096);
        let mut tokens = Vec::with_capacity(64);
        for n in [1usize, 16, 64] {
            let kslice = &keys[..n];
            g_read.bench_with_input(BenchmarkId::new("wire_single_loop", n), &kslice, |b, ks| {
                b.iter(|| {
                    let mut sum = 0usize;
                    for k in black_box(*ks) {
                        if let Some(v) = wire_client.get("hot", k).expect("wire get") {
                            sum += v.len();
                        }
                    }
                    black_box(sum)
                });
            });
            g_read.bench_with_input(BenchmarkId::new("wire_batch_with", n), &kslice, |b, ks| {
                b.iter(|| {
                    reusable.reset_batch();
                    tokens.clear();
                    for k in black_box(*ks) {
                        tokens.push(reusable.get("hot", k));
                    }
                    let sum = wire_client
                        .submit_batch_with(&reusable, |tbl| {
                            let mut total = 0usize;
                            for &tok in &tokens {
                                if let Some(v) = tbl.read(tok)? {
                                    total += v.len();
                                }
                            }
                            Ok(total)
                        })
                        .expect("wire submit_batch_with");
                    black_box(sum)
                });
            });
        }
        g_read.finish();

        // Extended APIs: SessionStorage, CookieJar, DurableObjectStore, BroadcastChannel delivery.
        let session = SessionStorage::isolated();
        session.put_str("ui", "route", "/workspace/inspector").expect("seed session");
        c.bench_function("storage_session_get_str", |b| {
            b.iter(|| black_box(session.get_str("ui", black_box("route")).expect("session get")));
        });

        let jar = CookieJar::default();
        let c_opts = CookieOptions::new();
        jar.set("locale", "en-US", &c_opts).expect("seed cookie");
        c.bench_function("storage_cookie_jar_get", |b| {
            b.iter(|| black_box(jar.get(black_box("locale")).expect("cookie get")));
        });

        let obj_db = DurableObjectStore::in_memory("bench_db").expect("open obj_db");
        obj_db.put("docs", b"doc:1", &payload_64).poll_now().expect("ready").expect("seed doc");
        c.bench_function("storage_object_store_get_64b", |b| {
            b.iter(|| {
                let v = obj_db.get("docs", black_box(b"doc:1")).poll_now().expect("ready").expect("get");
                black_box(v.map(|b| b.len()))
            });
        });

        let hub = LocalBroadcastHub::new();
        let tx = BroadcastChannel::open_in(Arc::clone(&hub), "bench:ch").expect("open tx");
        let rx = BroadcastChannel::open_in(Arc::clone(&hub), "bench:ch").expect("open rx");
        let rx_hits = Arc::new(AtomicUsize::new(0));
        let rx_hits_c = Arc::clone(&rx_hits);
        let _sub = rx.subscribe(move |_| { rx_hits_c.fetch_add(1, Ordering::Relaxed); }).expect("sub");
        c.bench_function("storage_broadcast_post_text_1_sub", |b| {
            b.iter(|| {
                tx.post_text(black_box("sync:invalidate")).expect("post");
                black_box(rx_hits.load(Ordering::Relaxed))
            });
        });
    }

    criterion_group!(benches, bench_storage_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
