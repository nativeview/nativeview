//! Concurrency, LRU eviction, and idle TTL eviction tests for `WidgetLocalWorker` and
//! cross-thread heap-pinned `OwnedWidgetFrame`.

mod common;

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nve_codec::NveEncode;
use nve_widgets::{WidgetEntryInput, WidgetFamily, WidgetProducer};
use nve_widgets_dioxus::{WidgetLocalWorker, WidgetWorkerConfig};

use common::{make_todo_producer, RustSceneReader, TodoState};

#[test]
fn widget_local_worker_concurrent_multi_thread_and_lru_idle_eviction() {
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

    // Spawn 4 caller threads concurrently rendering across 2 families (reusing cache slots).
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

    // Wait past `idle_ttl` (80ms) and verify automatic background idle eviction drops cached sessions.
    thread::sleep(Duration::from_millis(160));
    let _ = worker.evict_idle().expect("evict_idle");
    let stats_idle = worker.stats().expect("stats after idle");
    assert_eq!(
        stats_idle.cached_sessions, 0,
        "idle sessions must evict: {stats_idle:?}"
    );
    assert!(
        stats_idle.idle_evictions >= 2,
        "expected >= 2 idle evictions, got {stats_idle:?}"
    );
}
