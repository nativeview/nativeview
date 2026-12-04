#![cfg(not(target_arch = "wasm32"))]
//! Concurrency, LRU eviction, automatic background idle-TTL eviction, and panic isolation tests
//! for `WidgetLocalWorker` and cross-thread heap-pinned `OwnedWidgetFrame`.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nativeview_codec::NvEncode;
use nativeview_widgets::{WidgetEntryInput, WidgetFamily, WidgetProducer, WidgetTimelineMeta};
use nativeview_widgets_dioxus::{DioxusWidgetProducer, WidgetLocalWorker, WidgetWorkerConfig};

use common::{make_todo_producer, RustSceneReader, TodoState};

#[test]
fn widget_local_worker_concurrent_multi_thread_and_real_background_idle_eviction() {
    let producer: Arc<dyn WidgetProducer> = Arc::new(make_todo_producer());
    let worker = Arc::new(
        WidgetLocalWorker::spawn_with_config(
            Arc::clone(&producer),
            WidgetWorkerConfig {
                max_cached_sessions: 2,
                idle_ttl: Duration::from_millis(80),
            },
        )
        .expect("spawn worker"),
    );

    let mut handles = Vec::new();
    for tid in 0..4u8 {
        let w = Arc::clone(&worker);
        handles.push(thread::spawn(move || {
            let family = if tid % 2 == 0 {
                WidgetFamily::SystemSmall
            } else {
                WidgetFamily::SystemMedium
            };
            for step in 0..6u8 {
                let hour = tid * 6 + step;
                let state_bytes = TodoState {
                    hour,
                    done: step % 2 == 0,
                    completed_clicks: 0,
                }
                .encode_to_vec()
                .expect("encode");
                let frame = w
                    .render(WidgetEntryInput {
                        kind: "todos",
                        family,
                        config: &[],
                        effective_epoch_s: i64::from(hour) * 3600,
                        state_bytes: &state_bytes,
                    })
                    .expect("worker render");

                let reader = RustSceneReader::open(frame.scene_view()).expect("owned frame valid");
                let expected = format!("Hour {:02}:00", hour);
                let texts = reader.all_texts();
                assert!(
                    texts.contains(&expected.as_str()),
                    "missing {expected} in {texts:?}"
                );
                assert!(
                    frame.resource_count() >= 2,
                    "must snapshot action payload resources"
                );
            }
        }));
    }
    for h in handles {
        h.join().expect("worker caller thread panicked");
    }

    let stats_warm = worker.stats().expect("stats");
    assert_eq!(stats_warm.cached_sessions, 2);
    assert!(
        stats_warm.cache_hits >= 20,
        "expected warm cache hits across 24 renders, got {stats_warm:?}"
    );

    // Adding a 3rd distinct key (`SystemLarge`) must LRU-evict 1 cached session (`max = 2`).
    let default_state = TodoState::default().encode_to_vec().expect("encode");
    let large_frame = worker
        .render(WidgetEntryInput {
            kind: "todos",
            family: WidgetFamily::SystemLarge,
            config: b"cfg-large",
            effective_epoch_s: 0,
            state_bytes: &default_state,
        })
        .expect("render 3rd key");
    let _ = RustSceneReader::open(large_frame.scene_view()).expect("valid 3rd key frame");
    let stats_lru = worker.stats().expect("stats after lru");
    assert_eq!(stats_lru.cached_sessions, 2);
    assert!(
        stats_lru.lru_evictions >= 1,
        "expected LRU eviction: {stats_lru:?}"
    );

    // Wait past `idle_ttl` (80ms) and verify AUTOMATIC background idle eviction BEFORE calling `evict_idle()`.
    thread::sleep(Duration::from_millis(180));
    let stats_bg = worker.stats().expect("stats before manual evict");
    assert_eq!(
        stats_bg.cached_sessions, 0,
        "background recv_timeout must evict idle sessions automatically: {stats_bg:?}"
    );
    assert!(
        stats_bg.idle_evictions >= 2,
        "expected >= 2 automatic background idle evictions, got {stats_bg:?}"
    );
    assert_eq!(
        worker.evict_idle().expect("evict_idle"),
        0,
        "nothing left to evict after automatic background eviction"
    );
}

static SHOULD_PANIC: AtomicBool = AtomicBool::new(false);

struct FlakyProducer {
    inner: DioxusWidgetProducer,
}

impl WidgetProducer for FlakyProducer {
    fn get_timeline(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<WidgetTimelineMeta, nativeview_widgets::WidgetError> {
        if SHOULD_PANIC.load(Ordering::SeqCst) {
            #[expect(
                clippy::panic,
                reason = "intentional panic to verify WidgetLocalWorker catch_unwind isolation"
            )]
            {
                panic!("simulated timeline panic");
            }
        }
        self.inner.get_timeline(kind, family, config)
    }

    fn begin_batch(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<Box<dyn nativeview_widgets::WidgetBatchSession>, nativeview_widgets::WidgetError> {
        if SHOULD_PANIC.load(Ordering::SeqCst) {
            #[expect(
                clippy::panic,
                reason = "intentional panic to verify WidgetLocalWorker catch_unwind isolation"
            )]
            {
                panic!("simulated batch render panic");
            }
        }
        self.inner.begin_batch(kind, family, config)
    }
}

fn empty_widget() -> dioxus_core::Element {
    dioxus_core::VNode::empty()
}

#[test]
fn widget_local_worker_isolates_panics_and_honors_zero_idle_ttl() {
    let producer: Arc<dyn WidgetProducer> = Arc::new(FlakyProducer {
        inner: DioxusWidgetProducer::builder()
            .widget("flaky", empty_widget, |_, _| Ok(WidgetTimelineMeta::default()))
            .build(),
    });

    let worker = WidgetLocalWorker::spawn_with_config(
        producer,
        WidgetWorkerConfig {
            max_cached_sessions: 4,
            idle_ttl: Duration::ZERO,
        },
    )
    .expect("spawn worker");

    // 1. `idle_ttl == Duration::ZERO` disables caching deterministically.
    SHOULD_PANIC.store(false, Ordering::SeqCst);
    let _ = worker
        .render(WidgetEntryInput {
            kind: "flaky",
            family: WidgetFamily::SystemSmall,
            config: &[],
            effective_epoch_s: 0,
            state_bytes: &[],
        })
        .expect("healthy render");
    assert_eq!(worker.stats().expect("stats").cached_sessions, 0);

    // 2. Panics inside render and get_timeline are caught and worker remains alive afterwards.
    SHOULD_PANIC.store(true, Ordering::SeqCst);
    assert!(worker
        .render(WidgetEntryInput {
            kind: "flaky",
            family: WidgetFamily::SystemSmall,
            config: &[],
            effective_epoch_s: 0,
            state_bytes: &[],
        })
        .is_err());
    assert!(worker
        .get_timeline("flaky", WidgetFamily::SystemSmall, &[])
        .is_err());

    SHOULD_PANIC.store(false, Ordering::SeqCst);
    let _ = worker
        .render(WidgetEntryInput {
            kind: "flaky",
            family: WidgetFamily::SystemSmall,
            config: &[],
            effective_epoch_s: 0,
            state_bytes: &[],
        })
        .expect("worker must survive panics and serve subsequent renders");
}
