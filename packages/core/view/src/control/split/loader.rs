//! Deduplicated thread-local split-chunk loader, preloader, and prefetch registry.

use core::cell::RefCell;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::Wake;

use rustc_hash::{FxHashMap, FxHashSet};

use super::validate_chunk_id;

/// Boxed `!Send` future resolving when a WASM/JS split chunk finishes loading.
pub type ChunkLoadFuture = Pin<Box<dyn Future<Output = Result<(), String>> + 'static>>;

/// Custom chunk loader function signature used by hosts and tests.
pub type ChunkLoaderFn = Rc<dyn Fn(&str) -> ChunkLoadFuture>;

/// Custom chunk prefetcher function signature used by hosts and tests.
pub type ChunkPrefetcherFn = Rc<dyn Fn(&str)>;

struct FanoutWaker {
    waiters: Mutex<Vec<Waker>>,
}

impl FanoutWaker {
    fn new() -> Self {
        Self {
            waiters: Mutex::new(Vec::new()),
        }
    }

    fn register(&self, waker: &Waker) {
        let mut guard = self.waiters.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.iter().any(|w| w.will_wake(waker)) {
            guard.push(waker.clone());
        }
    }

    fn wake_all(&self) {
        let waiters: Vec<Waker> = {
            let mut guard = self.waiters.lock().unwrap_or_else(|e| e.into_inner());
            core::mem::take(&mut *guard)
        };
        for w in waiters {
            w.wake();
        }
    }
}

impl Wake for FanoutWaker {
    fn wake(self: Arc<Self>) {
        self.wake_all();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.wake_all();
    }
}

struct InFlightChunk {
    chunk_id: Box<str>,
    fut: Option<ChunkLoadFuture>,
    outcome: Option<Result<(), String>>,
    fanout: Arc<FanoutWaker>,
    fanout_waker: Waker,
    polling: bool,
}

impl InFlightChunk {
    fn new(chunk_id: Box<str>, fut: ChunkLoadFuture) -> Self {
        let fanout = Arc::new(FanoutWaker::new());
        let fanout_waker = Waker::from(Arc::clone(&fanout));
        Self {
            chunk_id,
            fut: Some(fut),
            outcome: None,
            fanout,
            fanout_waker,
            polling: false,
        }
    }
}

#[derive(Default)]
struct ChunkRegistry {
    loaded: FxHashSet<Box<str>>,
    in_flight: FxHashMap<Box<str>, Rc<RefCell<InFlightChunk>>>,
    custom_loader: Option<ChunkLoaderFn>,
    default_loader: Option<fn(&str) -> ChunkLoadFuture>,
    default_is_loaded: Option<fn(&str) -> bool>,
    custom_prefetcher: Option<ChunkPrefetcherFn>,
    default_prefetcher: Option<fn(&str)>,
}

thread_local! {
    static CHUNK_REGISTRY: RefCell<ChunkRegistry> = RefCell::new(ChunkRegistry::default());
}

/// Returns `true` if `chunk_id` has already been loaded in the current runtime (including chunks
/// preloaded on cold-load by the host bootstrap).
#[inline]
#[must_use]
pub fn is_wasm_chunk_loaded(chunk_id: &str) -> bool {
    let (cached, host_probe) = CHUNK_REGISTRY.with(|reg| {
        let r = reg.borrow();
        if r.loaded.contains(chunk_id) {
            (true, None)
        } else {
            (false, r.default_is_loaded)
        }
    });
    if cached {
        return true;
    }
    if let Some(probe) = host_probe
        && probe(chunk_id)
    {
        CHUNK_REGISTRY.with(|reg| {
            reg.borrow_mut().loaded.insert(chunk_id.into());
        });
        return true;
    }
    false
}

/// Marks `chunk_id` as already loaded in the current runtime (used by cold-load preloading and
/// tests so Frame 0 resolves synchronously with zero hydration mismatch).
///
/// Returns `true` if `chunk_id` is valid and marked loaded, or `false` if `chunk_id` is invalid.
pub fn mark_split_chunk_loaded(chunk_id: &str) -> bool {
    if validate_chunk_id(chunk_id).is_err() {
        return false;
    }
    CHUNK_REGISTRY.with(|reg| {
        let mut r = reg.borrow_mut();
        if !r.loaded.contains(chunk_id) {
            r.loaded.insert(chunk_id.into());
        }
    });
    true
}

/// Triggers a non-blocking prefetch of split chunk `chunk_id` when not already loaded or in flight.
pub fn prefetch_split_chunk(chunk_id: &str) {
    if validate_chunk_id(chunk_id).is_err() {
        return;
    }
    if is_wasm_chunk_loaded(chunk_id) {
        return;
    }
    let (in_flight, custom, default) = CHUNK_REGISTRY.with(|reg| {
        let r = reg.borrow();
        (
            r.in_flight.contains_key(chunk_id),
            r.custom_prefetcher.clone(),
            r.default_prefetcher,
        )
    });
    if in_flight {
        return;
    }
    if let Some(prefetch) = custom {
        prefetch(chunk_id);
    } else if let Some(prefetch) = default {
        prefetch(chunk_id);
    }
}

/// Registers the current thread's platform chunk loader, used when no custom loader is set.
pub fn set_default_wasm_chunk_loader(loader: fn(&str) -> ChunkLoadFuture) {
    CHUNK_REGISTRY.with(|reg| reg.borrow_mut().default_loader = Some(loader));
}

/// Registers the current thread's platform probe checking whether the host already preloaded a chunk.
pub fn set_default_split_chunk_is_loaded(probe: fn(&str) -> bool) {
    CHUNK_REGISTRY.with(|reg| reg.borrow_mut().default_is_loaded = Some(probe));
}

/// Registers the current thread's platform chunk prefetcher, used when no custom prefetcher is set.
pub fn set_default_split_chunk_prefetcher(prefetcher: fn(&str)) {
    CHUNK_REGISTRY.with(|reg| reg.borrow_mut().default_prefetcher = Some(prefetcher));
}

/// Registers a custom chunk loader on the current thread (used by custom hosts and tests).
pub fn set_wasm_chunk_loader(loader: impl Fn(&str) -> ChunkLoadFuture + 'static) {
    CHUNK_REGISTRY.with(|reg| {
        reg.borrow_mut().custom_loader = Some(Rc::new(loader));
    });
}

/// Registers a custom chunk prefetcher on the current thread (used by custom hosts and tests).
pub fn set_split_chunk_prefetcher(prefetcher: impl Fn(&str) + 'static) {
    CHUNK_REGISTRY.with(|reg| {
        reg.borrow_mut().custom_prefetcher = Some(Rc::new(prefetcher));
    });
}

/// Clears any custom chunk loader previously installed with [`set_wasm_chunk_loader`].
pub fn clear_wasm_chunk_loader() {
    CHUNK_REGISTRY.with(|reg| {
        reg.borrow_mut().custom_loader = None;
    });
}

/// Clears any custom chunk prefetcher previously installed with [`set_split_chunk_prefetcher`].
pub fn clear_split_chunk_prefetcher() {
    CHUNK_REGISTRY.with(|reg| {
        reg.borrow_mut().custom_prefetcher = None;
    });
}

/// Clears cached loaded/in-flight chunk states on the current thread (intended for tests).
pub fn reset_wasm_chunk_cache() {
    CHUNK_REGISTRY.with(|reg| {
        let mut r = reg.borrow_mut();
        r.loaded.clear();
        r.in_flight.clear();
    });
}

fn start_raw_chunk_load(chunk_id: &str) -> ChunkLoadFuture {
    let (custom, default) = CHUNK_REGISTRY.with(|reg| {
        let reg = reg.borrow();
        (reg.custom_loader.clone(), reg.default_loader)
    });
    if let Some(loader) = custom {
        return loader(chunk_id);
    }
    default.map_or_else(
        || Box::pin(core::future::ready(Ok(()))) as ChunkLoadFuture,
        |load| load(chunk_id),
    )
}

/// Future returned by [`load_wasm_chunk`].
pub struct LoadWasmChunkFuture {
    state: LoadChunkFutureState,
}

enum LoadChunkFutureState {
    Immediate(Option<Result<(), String>>),
    InFlight(Rc<RefCell<InFlightChunk>>),
}

impl Future for LoadWasmChunkFuture {
    type Output = Result<(), String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match &mut self.state {
            LoadChunkFutureState::Immediate(res) => {
                Poll::Ready(res.take().unwrap_or(Ok(())))
            }
            LoadChunkFutureState::InFlight(shared) => {
                let fanout_waker = {
                    let mut st = shared.borrow_mut();
                    if let Some(ref outcome) = st.outcome {
                        return Poll::Ready(outcome.clone());
                    }
                    st.fanout.register(cx.waker());
                    if st.polling {
                        return Poll::Pending;
                    }
                    st.polling = true;
                    st.fanout_waker.clone()
                };

                // Take the underlying future out of the `RefCell` before polling so re-entrant
                // calls to `CHUNK_REGISTRY` or `load_wasm_chunk` never trigger a borrow panic.
                let mut fut = shared.borrow_mut().fut.take();
                let poll_res = if let Some(ref mut f) = fut {
                    let mut sub_cx = Context::from_waker(&fanout_waker);
                    f.as_mut().poll(&mut sub_cx)
                } else {
                    let st = shared.borrow();
                    return match &st.outcome {
                        Some(res) => Poll::Ready(res.clone()),
                        None => Poll::Pending,
                    };
                };

                match poll_res {
                    Poll::Pending => {
                        let mut st = shared.borrow_mut();
                        st.fut = fut;
                        st.polling = false;
                        Poll::Pending
                    }
                    Poll::Ready(outcome) => {
                        let (chunk_id, fanout) = {
                            let mut st = shared.borrow_mut();
                            st.outcome = Some(outcome.clone());
                            st.polling = false;
                            (st.chunk_id.clone(), Arc::clone(&st.fanout))
                        };
                        CHUNK_REGISTRY.with(|reg| {
                            let mut r = reg.borrow_mut();
                            r.in_flight.remove(&chunk_id);
                            if outcome.is_ok() {
                                r.loaded.insert(chunk_id);
                            }
                        });
                        fanout.wake_all();
                        Poll::Ready(outcome)
                    }
                }
            }
        }
    }
}

/// Ensures split chunk `chunk_id` is loaded, deduplicating concurrent in-flight requests
/// and caching successful loads.
///
/// - Rejects invalid `chunk_id`s immediately with an error message.
/// - Returns immediately if `chunk_id` is already loaded.
/// - Concurrent callers awaiting the same `chunk_id` share one underlying load call.
/// - On failure, removes the in-flight entry so subsequent callers can retry.
pub fn load_wasm_chunk(chunk_id: &str) -> LoadWasmChunkFuture {
    if let Err(err) = validate_chunk_id(chunk_id) {
        return LoadWasmChunkFuture {
            state: LoadChunkFutureState::Immediate(Some(Err(err.to_string()))),
        };
    }

    if is_wasm_chunk_loaded(chunk_id) {
        return LoadWasmChunkFuture {
            state: LoadChunkFutureState::Immediate(Some(Ok(()))),
        };
    }

    let existing = CHUNK_REGISTRY.with(|reg| {
        let r = reg.borrow();
        r.in_flight
            .get(chunk_id)
            .map(|entry| LoadChunkFutureState::InFlight(Rc::clone(entry)))
    });
    if let Some(state) = existing {
        return LoadWasmChunkFuture { state };
    }

    let key: Box<str> = chunk_id.into();
    let fut = start_raw_chunk_load(chunk_id);
    let entry = Rc::new(RefCell::new(InFlightChunk::new(key.clone(), fut)));
    CHUNK_REGISTRY.with(|reg| {
        reg.borrow_mut().in_flight.insert(key, Rc::clone(&entry));
    });
    LoadWasmChunkFuture {
        state: LoadChunkFutureState::InFlight(entry),
    }
}
