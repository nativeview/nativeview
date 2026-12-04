//! Optional `Send + Sync` persistent zero-Tokio [`WidgetLocalWorker`].
//!
//! Runs a single dedicated OS thread owning an LRU cache of thread-confined `!Send`
//! [`WidgetBatchSession`]s + [`WidgetScenePublisher`]s behind a `std::sync::mpsc` channel, with
//! configurable idle TTL eviction, panic isolation, and zero async runtime overhead.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nativeview_widgets::{
    WidgetBatchSession, WidgetEntryInput, WidgetError, WidgetFamily, WidgetProducer,
    WidgetScenePublisher, WidgetTimelineMeta,
};

use crate::frame::OwnedWidgetFrame;

/// Configuration for [`WidgetLocalWorker`]'s LRU session cache and idle eviction policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetWorkerConfig {
    /// Maximum number of warm `(kind, family, config)` sessions retained simultaneously.
    /// Setting `0` (or `idle_ttl == Duration::ZERO`) disables caching and drops every session
    /// immediately after rendering.
    pub max_cached_sessions: usize,
    /// Duration after last use before an idle cached session is dropped on the worker thread.
    pub idle_ttl: Duration,
}

impl Default for WidgetWorkerConfig {
    fn default() -> Self {
        Self {
            max_cached_sessions: 8,
            idle_ttl: Duration::from_secs(60),
        }
    }
}

/// Snapshot of [`WidgetLocalWorker`] cache statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WidgetWorkerStats {
    pub cached_sessions: usize,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub lru_evictions: u64,
    pub idle_evictions: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionKey {
    kind: String,
    family: WidgetFamily,
    config: Vec<u8>,
}

struct CachedSession {
    key: SessionKey,
    session: Box<dyn WidgetBatchSession>,
    publisher: WidgetScenePublisher,
    last_used: Instant,
}

struct OwnedRenderReq {
    kind: String,
    family: WidgetFamily,
    config: Vec<u8>,
    effective_epoch_s: i64,
    state_bytes: Vec<u8>,
}

impl OwnedRenderReq {
    fn as_input(&self) -> WidgetEntryInput<'_> {
        WidgetEntryInput {
            kind: &self.kind,
            family: self.family,
            config: &self.config,
            effective_epoch_s: self.effective_epoch_s,
            state_bytes: &self.state_bytes,
        }
    }
}

enum WorkerCmd {
    Render {
        req: OwnedRenderReq,
        reply: SyncSender<Result<OwnedWidgetFrame, WidgetError>>,
    },
    GetTimeline {
        kind: String,
        family: WidgetFamily,
        config: Vec<u8>,
        reply: SyncSender<Result<WidgetTimelineMeta, WidgetError>>,
    },
    EvictIdle {
        reply: SyncSender<usize>,
    },
    Stats {
        reply: SyncSender<WidgetWorkerStats>,
    },
    Shutdown,
}

/// Persistent `Send + Sync` single-thread widget renderer backed by `std::sync::mpsc` (zero
/// Tokio/async runtime).
///
/// Designed for long-lived Android/Windows processes wanting warm `DioxusSurface`s across
/// separate OS widget updates; iOS `.appex` extensions should use scoped `NvWidgetBatch` directly
/// for 0 idle RSS.
pub struct WidgetLocalWorker {
    tx: Mutex<Option<Sender<WorkerCmd>>>,
    join_handle: Option<JoinHandle<()>>,
}

impl WidgetLocalWorker {
    /// Spawns a new worker thread for `producer` with default [`WidgetWorkerConfig`].
    pub fn spawn(producer: Arc<dyn WidgetProducer>) -> Result<Self, WidgetError> {
        Self::spawn_with_config(producer, WidgetWorkerConfig::default())
    }

    /// Spawns a new worker thread for `producer` with explicit LRU and idle-eviction settings.
    pub fn spawn_with_config(
        producer: Arc<dyn WidgetProducer>,
        config: WidgetWorkerConfig,
    ) -> Result<Self, WidgetError> {
        let (tx, rx) = mpsc::channel::<WorkerCmd>();
        let handle = thread::Builder::new()
            .name("nv-widget-worker".to_owned())
            .spawn(move || worker_loop(producer, config, rx))
            .map_err(|e| WidgetError::Io(format!("failed to spawn widget worker thread: {e}")))?;
        Ok(Self {
            tx: Mutex::new(Some(tx)),
            join_handle: Some(handle),
        })
    }

    /// Renders `input` on the worker thread (reusing a warm cached session when available) and
    /// returns a heap-pinned, `Send + Sync` [`OwnedWidgetFrame`].
    pub fn render(&self, input: WidgetEntryInput<'_>) -> Result<OwnedWidgetFrame, WidgetError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_cmd(WorkerCmd::Render {
            req: OwnedRenderReq {
                kind: input.kind.to_owned(),
                family: input.family,
                config: input.config.to_vec(),
                effective_epoch_s: input.effective_epoch_s,
                state_bytes: input.state_bytes.to_vec(),
            },
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| WidgetError::State("widget worker thread terminated".to_owned()))?
    }

    /// Queries timeline metadata on the worker thread.
    pub fn get_timeline(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<WidgetTimelineMeta, WidgetError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_cmd(WorkerCmd::GetTimeline {
            kind: kind.to_owned(),
            family,
            config: config.to_vec(),
            reply: reply_tx,
        })?;
        reply_rx
            .recv()
            .map_err(|_| WidgetError::State("widget worker thread terminated".to_owned()))?
    }

    /// Forces an immediate idle-eviction pass on the worker thread and returns how many sessions
    /// were dropped.
    pub fn evict_idle(&self) -> Result<usize, WidgetError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_cmd(WorkerCmd::EvictIdle { reply: reply_tx })?;
        reply_rx
            .recv()
            .map_err(|_| WidgetError::State("widget worker thread terminated".to_owned()))
    }

    /// Returns a snapshot of worker cache hit/miss/eviction counters.
    pub fn stats(&self) -> Result<WidgetWorkerStats, WidgetError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_cmd(WorkerCmd::Stats { reply: reply_tx })?;
        reply_rx
            .recv()
            .map_err(|_| WidgetError::State("widget worker thread terminated".to_owned()))
    }

    fn send_cmd(&self, cmd: WorkerCmd) -> Result<(), WidgetError> {
        let guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref tx) = *guard else {
            return Err(WidgetError::State("widget worker is shut down".to_owned()));
        };
        tx.send(cmd)
            .map_err(|_| WidgetError::State("widget worker channel closed".to_owned()))
    }
}

impl Drop for WidgetLocalWorker {
    fn drop(&mut self) {
        {
            let mut guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(tx) = guard.take() {
                let _ = tx.send(WorkerCmd::Shutdown);
            }
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

struct WorkerState {
    producer: Arc<dyn WidgetProducer>,
    config: WidgetWorkerConfig,
    cache: Vec<CachedSession>,
    stats: WidgetWorkerStats,
}

impl WorkerState {
    fn caching_enabled(&self) -> bool {
        self.config.max_cached_sessions > 0 && !self.config.idle_ttl.is_zero()
    }

    fn evict_expired(&mut self, now: Instant) -> usize {
        let before = self.cache.len();
        let ttl = self.config.idle_ttl;
        self.cache
            .retain(|entry| now.saturating_duration_since(entry.last_used) < ttl);
        let evicted = before - self.cache.len();
        self.stats.idle_evictions += evicted as u64;
        self.stats.cached_sessions = self.cache.len();
        evicted
    }

    fn next_idle_timeout(&self, now: Instant) -> Option<Duration> {
        let oldest = self.cache.iter().map(|e| e.last_used).min()?;
        let elapsed = now.saturating_duration_since(oldest);
        Some(self.config.idle_ttl.saturating_sub(elapsed))
    }

    fn render(
        &mut self,
        req: OwnedRenderReq,
        now: Instant,
    ) -> Result<OwnedWidgetFrame, WidgetError> {
        self.evict_expired(now);

        // Zero-allocation warm-cache probe (borrows `req.kind` / `req.config`).
        if let Some(pos) = self.cache.iter().position(|e| {
            e.key.kind == req.kind
                && e.key.family == req.family
                && e.key.config.as_slice() == req.config.as_slice()
        }) {
            self.stats.cache_hits += 1;
            let mut entry = self.cache.remove(pos);
            self.stats.cached_sessions = self.cache.len();
            let input = req.as_input();
            let res = render_and_snapshot(&mut *entry.session, &mut entry.publisher, &input);
            // Re-cache only on success; drop poisoned/oversized sessions on error or panic.
            if res.is_ok() && self.caching_enabled() {
                entry.last_used = now;
                self.cache.push(entry);
                self.stats.cached_sessions = self.cache.len();
            }
            return res;
        }

        self.stats.cache_misses += 1;
        let mut session = self
            .producer
            .begin_batch(&req.kind, req.family, &req.config)?;
        let mut publisher = WidgetScenePublisher::new();
        let frame = {
            let input = req.as_input();
            render_and_snapshot(&mut *session, &mut publisher, &input)?
        };

        if self.caching_enabled() {
            while self.cache.len() >= self.config.max_cached_sessions {
                self.cache.remove(0);
                self.stats.lru_evictions += 1;
            }
            let key = SessionKey {
                kind: req.kind,
                family: req.family,
                config: req.config,
            };
            self.cache.push(CachedSession {
                key,
                session,
                publisher,
                last_used: now,
            });
            self.stats.cached_sessions = self.cache.len();
        }

        Ok(frame)
    }
}

fn render_and_snapshot(
    session: &mut dyn WidgetBatchSession,
    publisher: &mut WidgetScenePublisher,
    input: &WidgetEntryInput<'_>,
) -> Result<OwnedWidgetFrame, WidgetError> {
    let store = session.render_entry(input)?;
    OwnedWidgetFrame::publish_snapshot(publisher, store)
}

fn worker_loop(
    producer: Arc<dyn WidgetProducer>,
    config: WidgetWorkerConfig,
    rx: mpsc::Receiver<WorkerCmd>,
) {
    let mut state = WorkerState {
        producer,
        config,
        cache: Vec::with_capacity(config.max_cached_sessions.min(16)),
        stats: WidgetWorkerStats::default(),
    };

    loop {
        let now = Instant::now();
        let cmd = match state.next_idle_timeout(now) {
            Some(timeout) => match rx.recv_timeout(timeout) {
                Ok(cmd) => cmd,
                Err(RecvTimeoutError::Timeout) => {
                    state.evict_expired(Instant::now());
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(cmd) => cmd,
                Err(_) => break,
            },
        };

        match cmd {
            WorkerCmd::Render { req, reply } => {
                let res = catch_unwind(AssertUnwindSafe(|| state.render(req, Instant::now())))
                    .unwrap_or_else(|_| Err(WidgetError::State("widget render panicked".to_owned())));
                let _ = reply.send(res);
            }
            WorkerCmd::GetTimeline {
                kind,
                family,
                config,
                reply,
            } => {
                let res = catch_unwind(AssertUnwindSafe(|| {
                    state.producer.get_timeline(&kind, family, &config)
                }))
                .unwrap_or_else(|_| Err(WidgetError::State("widget get_timeline panicked".to_owned())));
                let _ = reply.send(res);
            }
            WorkerCmd::EvictIdle { reply } => {
                let evicted = state.evict_expired(Instant::now());
                let _ = reply.send(evicted);
            }
            WorkerCmd::Stats { reply } => {
                let _ = reply.send(state.stats);
            }
            WorkerCmd::Shutdown => break,
        }
    }
}
