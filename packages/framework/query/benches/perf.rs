#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native_bench {
    use std::hint::black_box;
    use std::sync::Arc;

    use bytes::Bytes;
    use criterion::{criterion_group, Criterion};
    use nativeview_query::{ManualClock, QueryClient, QueryClientConfig, QueryOptions};
    use nativeview_rpc::{
        procedures, BoxFuture, CborCodec, RawCall, RawReply, ReplyKind, Tag64, Transport,
        TransportError,
    };

    procedures! {
        query BenchItem = "bench.v1.Items/Get" (u64) -> u64, (),
            tags |id, sink| {
                sink.push(Tag64::of("bench.list"));
                sink.push(Tag64::keyed("bench.item", *id));
            };
    }

    struct NoopTransport;

    impl Transport for NoopTransport {
        fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
            Box::pin(async {
                Ok(RawReply {
                    http_status: 200,
                    kind: ReplyKind::Ok,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    body: Bytes::new(),
                })
            })
        }
    }

    fn bench_query_cache(c: &mut Criterion) {
        let clock = Arc::new(ManualClock::new(1_000));
        let client = QueryClient::with_clock(
            NoopTransport,
            CborCodec::default(),
            clock.clone(),
            QueryClientConfig {
                max_entries: 4096,
                ..QueryClientConfig::default()
            },
        );

        let mut handles = Vec::with_capacity(1000);
        for i in 0..1000u64 {
            let h = client
                .subscribe::<BenchItem>(&i, QueryOptions::default().stale_time_ms(60_000))
                .expect("subscribe");
            client.set_query_data::<BenchItem>(&i, i * 2).expect("seed cache");
            handles.push(h);
        }

        c.bench_function("nv_query_read_hit", |b| {
            let h = handles[500];
            b.iter(|| black_box(client.read::<BenchItem>(black_box(h))));
        });

        c.bench_function("nv_query_invalidate_1_tag_1_slot", |b| {
            let tags = [Tag64::keyed("bench.item", 500)];
            let mut scratch = Vec::with_capacity(16);
            b.iter(|| {
                client.invalidate_tags_into(black_box(&tags), &mut scratch);
                black_box(scratch.len())
            });
        });

        c.bench_function("nv_query_invalidate_all_1000_active", |b| {
            b.iter(|| black_box(client.invalidate_all().len()));
        });

        c.bench_function("nv_query_gc_sweep_1000_inactive", |b| {
            b.iter_batched(
                || {
                    let clk = Arc::new(ManualClock::new(1_000));
                    let c = QueryClient::with_clock(
                        NoopTransport,
                        CborCodec::default(),
                        clk.clone(),
                        QueryClientConfig {
                            max_entries: 2048,
                            ..QueryClientConfig::default()
                        },
                    );
                    for i in 0..1000u64 {
                        let h = c
                            .subscribe::<BenchItem>(&i, QueryOptions::default().gc_time_ms(100))
                            .expect("subscribe gc");
                        c.unsubscribe(h);
                    }
                    clk.advance(500);
                    c
                },
                |c| black_box(c.gc_sweep(1000)),
                criterion::BatchSize::SmallInput,
            );
        });

        for count in [10usize, 100, 1000] {
            let clk = Arc::new(ManualClock::new(1_000));
            let src = QueryClient::with_clock(
                NoopTransport,
                CborCodec::default(),
                clk.clone(),
                QueryClientConfig {
                    max_entries: 4096,
                    ..QueryClientConfig::default()
                },
            );
            for i in 0..count as u64 {
                let h = src
                    .subscribe::<BenchItem>(&i, QueryOptions::default().stale_time_ms(60_000))
                    .expect("subscribe stream");
                if i % 10 == 9 {
                    let (ticket, _) = src.begin_fetch(h).expect("begin fetch");
                    src.complete_fetch::<BenchItem>(
                        ticket,
                        Err(nativeview_rpc::RpcError::Protocol {
                            status: nativeview_rpc::RpcStatus::NotFound,
                            message: "missing".to_owned(),
                        }),
                    );
                } else {
                    src.set_query_data::<BenchItem>(&i, i * 2).expect("seed cache");
                }
            }
            let blob = src.dehydrate_bytes().expect("dehydrate");

            c.bench_function(&format!("nv0q_v2_encode_{count}_entries"), |b| {
                b.iter(|| black_box(src.dehydrate_bytes().expect("dehydrate").len()));
            });

            c.bench_function(&format!("nv0q_v2_decode_{count}_entries"), |b| {
                b.iter_batched(
                    || {
                        QueryClient::with_clock(
                            NoopTransport,
                            CborCodec::default(),
                            clk.clone(),
                            QueryClientConfig {
                                max_entries: 4096,
                                ..QueryClientConfig::default()
                            },
                        )
                    },
                    |dst| black_box(dst.hydrate_bytes(black_box(&blob)).expect("hydrate")),
                    criterion::BatchSize::SmallInput,
                );
            });
        }

        // Offline persistence (`NVQP` v1) and multi-tab sync (`NVQB` v1) microbenchmarks.
        {
            use nativeview_query::sync::{
                decode_sync_packet, encode_sync_packet, with_encoded_sync_packet, SyncMessageRef,
            };

            let clk = Arc::new(ManualClock::new(10_000));
            let src = QueryClient::with_clock(
                NoopTransport,
                CborCodec::default(),
                clk.clone(),
                QueryClientConfig {
                    max_entries: 1024,
                    ..QueryClientConfig::default()
                },
            );
            for i in 0..100u64 {
                let _ = src
                    .subscribe::<BenchItem>(&i, QueryOptions::default().stale_time_ms(60_000))
                    .expect("subscribe persist");
                src.set_query_data::<BenchItem>(&i, i * 3)
                    .expect("seed persist");
            }
            let persisted = src.persist_bytes("bench-v1", 60_000).expect("persist");

            c.bench_function("nvqp_v1_persist_100_entries", |b| {
                b.iter(|| black_box(src.persist_bytes("bench-v1", 60_000).expect("persist").len()));
            });

            c.bench_function("nvqp_v1_restore_100_entries", |b| {
                b.iter_batched(
                    || {
                        QueryClient::with_clock(
                            NoopTransport,
                            CborCodec::default(),
                            clk.clone(),
                            QueryClientConfig {
                                max_entries: 1024,
                                ..QueryClientConfig::default()
                            },
                        )
                    },
                    |dst| {
                        black_box(
                            dst.restore_persisted_bytes(black_box(&persisted), "bench-v1")
                                .expect("restore"),
                        )
                    },
                    criterion::BatchSize::SmallInput,
                );
            });

            let four_tags = [
                Tag64::keyed("bench.item", 1),
                Tag64::keyed("bench.item", 2),
                Tag64::keyed("bench.item", 3),
                Tag64::keyed("bench.item", 4),
            ];
            let tags_pkt = encode_sync_packet(1, 10_000, SyncMessageRef::InvalidateTags(&four_tags))
                .expect("encode tags");

            c.bench_function("nvqb_v1_encode_invalidate_tags_4", |b| {
                b.iter(|| {
                    black_box(
                        with_encoded_sync_packet(
                            1,
                            10_000,
                            SyncMessageRef::InvalidateTags(black_box(&four_tags)),
                            |pkt| pkt.len(),
                        )
                        .expect("encode"),
                    )
                });
            });

            c.bench_function("nvqb_v1_decode_invalidate_tags_4", |b| {
                b.iter(|| black_box(decode_sync_packet(black_box(&tags_pkt)).expect("decode")));
            });

            let one_client = QueryClient::with_clock(
                NoopTransport,
                CborCodec::default(),
                clk.clone(),
                QueryClientConfig::default(),
            );
            one_client
                .set_query_data::<BenchItem>(&42, 84)
                .expect("seed single");
            let single_nv0q = one_client.dehydrate_bytes().expect("dehydrate single");
            let settled_pkt =
                encode_sync_packet(1, 10_000, SyncMessageRef::QuerySettled(&single_nv0q))
                    .expect("encode settled");

            c.bench_function("nvqb_v1_encode_query_settled_1", |b| {
                b.iter(|| {
                    black_box(
                        with_encoded_sync_packet(
                            1,
                            10_000,
                            SyncMessageRef::QuerySettled(black_box(&single_nv0q)),
                            |pkt| pkt.len(),
                        )
                        .expect("encode"),
                    )
                });
            });

            c.bench_function("nvqb_v1_decode_query_settled_1", |b| {
                b.iter(|| black_box(decode_sync_packet(black_box(&settled_pkt)).expect("decode")));
            });
        }
    }

    criterion_group!(benches, bench_query_cache);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native_bench::benches);
