//! `ResourceDecoder` chains (fallback order, per-type global registry, zero-allocation dispatch),
//! `AsyncResourceState` (admission, backoff, generation fence, trim), and `ResourceWorkerPool`
//! (LIFO, dedup, overflow, scheduled wake, panicking handlers, self-drop, shutdown).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::DurationMs;
use nativeview_resources::{
    AsyncResourceState, DecodedResource, DecoderChain, EnqueueOutcome, ResourceClock, ResourceDecodeError, ResourceDecoder, ResourceGeneration,
    ResourceWorkerConfig, ResourceWorkerJob, ResourceWorkerPool,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

const NAMES: [&str; 12] = ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "d8", "d9", "d10", "d11"];

struct PrefixDecoder {
    name: &'static str,
    prefix: u8,
    fail: bool,
}

impl ResourceDecoder<u32, u32> for PrefixDecoder {
    fn name(&self) -> &'static str {
        self.name
    }
    fn can_decode(&self, bytes: &[u8]) -> bool {
        bytes.first() == Some(&self.prefix)
    }
    fn decode(&self, bytes: &[u8], params: &u32) -> Option<Result<DecodedResource<u32>, ResourceDecodeError>> {
        if !self.can_decode(bytes) {
            return None;
        }
        if self.fail {
            return Some(Err(ResourceDecodeError::UnsupportedFormat));
        }
        Some(Ok(DecodedResource::new(u32::from(bytes[1]) + *params, 4)))
    }
}

fn decoder(name: &'static str, prefix: u8, fail: bool) -> Arc<dyn ResourceDecoder<u32, u32>> {
    Arc::new(PrefixDecoder { name, prefix, fail })
}

#[test]
fn decoder_chain_fallback_replacement_and_zero_alloc_dispatch() {
    assert_counts_only_this_thread();
    let chain: DecoderChain<u32, u32> = DecoderChain::new();
    assert!(chain.decode(&[0xAA, 1], &0).is_none(), "empty chain declines");
    for (i, name) in NAMES.iter().take(10).enumerate() {
        chain.push(decoder(name, 100 + i as u8, false));
    }
    chain.push(decoder("fail-aa", 0xAA, true));
    chain.push(decoder("ok-aa", 0xAA, false));
    chain.push(decoder("fail-bb", 0xBB, true));
    assert_eq!(chain.len(), 13);
    assert!(chain.can_decode(&[0xAA]) && !chain.can_decode(&[0xFF]));

    assert_eq!(chain.decode(&[0xAA, 7], &10), Some(Ok(DecodedResource::new(17, 4))), "later success wins over earlier error");
    assert_eq!(chain.decode(&[0xBB, 1], &0), Some(Err(ResourceDecodeError::UnsupportedFormat)));
    assert!(chain.decode(&[0xFF, 1], &0).is_none());

    let (hit, hit_allocs) = count_allocs(|| chain.decode(&[0xAA, 7], &10));
    assert_eq!((hit, hit_allocs), (Some(Ok(DecodedResource::new(17, 4))), 0));
    let (miss, miss_allocs) = count_allocs(|| chain.decode(&[0xFF, 7], &10));
    assert_eq!((miss, miss_allocs), (None, 0));

    // Registering an existing name replaces it at the highest priority.
    chain.register(decoder("fail-aa", 0xAA, false));
    assert_eq!(chain.len(), 13);
    assert!(chain.unregister("ok-aa"));
    assert_eq!(chain.decode(&[0xAA, 1], &1), Some(Ok(DecodedResource::new(2, 4))));
}

#[test]
fn global_decoder_chains_are_per_type_singletons() {
    let a = DecoderChain::<u32, u32>::global();
    assert!(std::ptr::eq(a, DecoderChain::<u32, u32>::global()));
    let other = DecoderChain::<u64, ()>::global();
    assert!(!std::ptr::eq(a as *const _ as *const u8, other as *const _ as *const u8));
    a.register(decoder("global-only", 0x10, false));
    assert_eq!(a.decode(&[0x10, 2], &0), Some(Ok(DecodedResource::new(2, 4))));
    assert!(other.is_empty());
    assert!(a.unregister("global-only"));
}

#[test]
fn async_state_backoff_generation_fence_and_purge() {
    let mut state: AsyncResourceState<u64, u32> = AsyncResourceState::new(4, 64, DurationMs(500));
    let started = state.generation();
    assert!(state.is_current(started));
    for key in 1..=3 {
        state.lru_mut().insert(key, key as u32, 16);
    }

    state.record_failure(7, 1_000);
    assert_eq!(state.retry_at_ms(&7, 1_000), Some(1_500));
    assert_eq!(state.retry_at_ms(&8, 1_000), None);
    assert_eq!(state.retry_at_ms(&7, 1_499), Some(1_500));
    assert_eq!(state.retry_at_ms(&7, 1_500), None, "backoff ends at the deadline");
    state.record_failure(6, 1_000);
    state.clear_failure(&6);
    assert_eq!(state.retry_at_ms(&6, 1_000), None);

    state.record_failure(9, 1_000);
    assert!(state.begin_load(10, 1_000, DurationMs(100)));
    let mut evicted = Vec::new();
    let outcome = state.purge(|_, k, _| evicted.push(k));
    evicted.sort_unstable();
    assert_eq!((outcome.entries_evicted, outcome.bytes_freed, evicted), (3, 48, vec![1, 2, 3]));
    assert!(state.lru().is_empty());
    assert!(!state.is_current(started), "purge fences loads started before it");
    assert_eq!(state.retry_at_ms(&9, 1_000), None, "purge forgets failures");
    assert!(state.begin_load(10, 1_000, DurationMs(100)), "purge forgets in-flight loads");
}

#[test]
fn async_state_in_flight_ledger_coalesces_until_end_failure_or_ttl() {
    let mut state: AsyncResourceState<u64, u32> = AsyncResourceState::new(4, 64, DurationMs(500));
    let ttl = DurationMs(100);
    assert!(state.begin_load(1, 0, ttl));
    assert!(!state.begin_load(1, 50, ttl), "coalesced while fresh");
    assert!(!state.begin_load(1, 99, ttl));
    assert!(state.begin_load(1, 100, ttl), "TTL un-wedges an abandoned load");
    state.end_load(&1);
    assert!(state.begin_load(1, 101, ttl), "ended loads may start again");
    state.record_failure(1, 102);
    assert!(state.begin_load(1, 103, ttl), "a failure ends the load");
    assert!(state.begin_load(2, 103, ttl), "keys are independent");
}

fn job(key: u64, generation: ResourceGeneration, frame_epoch: u64) -> ResourceWorkerJob<u64, u64> {
    ResourceWorkerJob { key, generation, frame_epoch, payload: key }
}

fn pool_with(
    clock: ResourceClock,
    handler: impl Fn(ResourceWorkerJob<u64, u64>) -> bool + Send + Sync + 'static,
) -> ResourceWorkerPool<u64, u64> {
    let config = ResourceWorkerConfig { name_prefix: "test-pool", max_queue_cap: 3, worker_count: Some(1) };
    ResourceWorkerPool::with_hasher(config, nativeview_store::lru::FastBuildHasher, clock, handler)
}

#[test]
fn worker_pool_lifo_dedup_overflow_wakes_and_generation_fence() {
    let executed = Arc::new(Mutex::new(Vec::new()));
    let exec = Arc::clone(&executed);
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&wakes);
    let clock = ResourceClock::manual(100);
    let pool = pool_with(clock.clone(), move |job| {
        exec.lock().unwrap().push(job.payload);
        true
    });
    pool.set_wake_sink(Some(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    })));

    let g1 = ResourceGeneration::INITIAL;
    pool.hold(true);
    for (key, epoch) in [(1, 10), (2, 20), (3, 30)] {
        assert_eq!(pool.enqueue(job(key, g1, epoch)), EnqueueOutcome::Enqueued);
    }
    let dedup = pool.enqueue(job(1, g1, 50));
    assert_eq!(dedup, EnqueueOutcome::Deduplicated);
    assert!(dedup.is_accepted());
    let dropped = pool.enqueue(job(99, g1, 5));
    assert_eq!(dropped, EnqueueOutcome::DroppedAsOldest);
    assert!(!dropped.is_accepted(), "a dropped job will not run");
    assert_eq!(pool.enqueue(job(4, g1, 40)), EnqueueOutcome::Enqueued, "evicts key 2 (epoch 20)");
    assert_eq!(pool.queued_count(), 3);
    pool.hold(false);
    pool.drain();
    assert_eq!(*executed.lock().unwrap(), vec![1, 4, 3]);
    assert_eq!(wakes.load(Ordering::Relaxed), 1, "coalesced wake");

    pool.clear_wake_pending();
    pool.schedule_wake_at(2_100);
    clock.advance_ms(1_999);
    pool.notify_time_advanced();
    // `drain` returns at once while the wake is not due; the worker only fires a due wake.
    pool.drain();
    assert_eq!(pool.scheduled_wake_at_ms(), Some(2_100), "still pending before the deadline");
    assert_eq!(wakes.load(Ordering::Relaxed), 1, "no wake before the deadline");
    clock.advance_ms(1);
    pool.notify_time_advanced();
    pool.drain();
    assert_eq!(wakes.load(Ordering::Relaxed), 2, "wake fires at the deadline");
    assert_eq!(pool.scheduled_wake_at_ms(), None);

    pool.hold(true);
    assert_eq!(pool.enqueue(job(10, g1, 1)), EnqueueOutcome::Enqueued);
    assert_eq!(pool.enqueue(job(11, g1.next(), 1)), EnqueueOutcome::Enqueued);
    pool.clear_older_than(g1.next());
    assert_eq!((pool.queued_count(), pool.in_flight_count()), (1, 1));
    pool.hold(false);
    pool.drain();
    assert_eq!(*executed.lock().unwrap(), vec![1, 4, 3, 11]);
    pool.shutdown();
    assert_eq!(pool.enqueue(job(12, g1, 1)), EnqueueOutcome::Closed);
}

#[test]
fn panicking_handler_releases_the_key_and_keeps_the_worker() {
    let runs = Arc::new(AtomicUsize::new(0));
    let r = Arc::clone(&runs);
    let pool = pool_with(ResourceClock::manual(0), move |job| {
        r.fetch_add(1, Ordering::Relaxed);
        assert!(job.key != 7, "decoder bug");
        true
    });
    let g = ResourceGeneration::INITIAL;
    for _ in 0..6 {
        // More panics than workers: the single worker must survive each one.
        assert_eq!(pool.enqueue(job(7, g, 1)), EnqueueOutcome::Enqueued, "key released after panic");
        pool.drain();
    }
    assert_eq!(pool.enqueue(job(8, g, 1)), EnqueueOutcome::Enqueued);
    pool.drain();
    assert_eq!((runs.load(Ordering::Relaxed), pool.in_flight_count(), pool.active_count()), (7, 0, 0));
}

#[test]
fn dropping_the_pool_from_its_own_worker_does_not_self_join() {
    let slot: Arc<Mutex<Option<ResourceWorkerPool<u64, u64>>>> = Arc::default();
    let owner = Arc::clone(&slot);
    let done = Arc::new(AtomicUsize::new(0));
    let d = Arc::clone(&done);
    let pool = pool_with(ResourceClock::manual(0), move |_| {
        // The handler drops the last owner of the pool on the worker thread.
        drop(owner.lock().unwrap().take());
        d.fetch_add(1, Ordering::Relaxed);
        false
    });
    {
        // Enqueue while holding the slot so the handler cannot run before the pool is stored.
        let mut guard = slot.lock().unwrap();
        let pool = guard.insert(pool);
        assert_eq!(pool.enqueue(job(1, ResourceGeneration::INITIAL, 1)), EnqueueOutcome::Enqueued);
    }
    for _ in 0..200 {
        if done.load(Ordering::Relaxed) == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(done.load(Ordering::Relaxed), 1);
    assert!(slot.lock().unwrap().is_none());
}
