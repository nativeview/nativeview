//! Optional `Send + Sync` persistent zero-Tokio [`WidgetLocalWorker`].
//!
//! Runs a single dedicated OS thread owning an LRU cache of thread-confined `!Send`
//! [`WidgetBatchSession`]s + [`WidgetScenePublisher`]s behind a `std::sync::mpsc` channel, with
//! configurable idle TTL eviction and zero async runtime overhead.

use std::sync::mpsc::{self, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nve_widgets::{
    WidgetBatchSession, WidgetEntryInput, WidgetError, WidgetFamily, WidgetProducer,
    WidgetScenePublisher, WidgetTimelineMeta,
};

use crate::frame::OwnedWidgetFrame;

/// Configuration for [`WidgetLocalWorker`]'s LRU session cache and idle eviction policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetWorkerConfig {
    /// Maximum number of warm `(kind, family, config)` sessions retained simultaneously.
    /// Setting `0` disables caching and drops every session immediately after rendering.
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
/// separate OS widget updates; iOS `.appex` extensions should use scoped `NveWidgetBatch` directly
/// for 0 idle RSS.
pub struct WidgetLocalWorker {
    tx: Mutex<Option<Sender<WorkerCmd>>>,
    join_handle: Mutex<Option<JoinHandle<()>>>,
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
            .name("nve-widget-worker".to_owned())
            .spawn(move || worker_loop(producer, config, rx))
            .map_err(|e| WidgetError::Io(format!("failed to spawn widget worker thread: {e}")))?;
        Ok(Self {
            tx: Mutex::new(Some(tx)),
            join_handle: Mutex::new(Some(handle)),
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
        let mut handle_guard = self.join_handle.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = handle_guard.take() {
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
        input: &WidgetEntryInput<'_>,
        now: Instant,
    ) -> Result<OwnedWidgetFrame, WidgetError> {
        self.evict_expired(now);

        let key = SessionKey {
            kind: input.kind.to_owned(),
            family: input.family,
            config: input.config.to_vec(),
        };

        if let Some(pos) = self.cache.iter().position(|e| e.key == key) {
            self.stats.cache_hits += 1;
            let mut entry = self.cache.remove(pos);
            entry.last_used = now;
            let res = render_and_snapshot(&mut *entry.session, &mut entry.publisher, input);
            self.cache.push(entry);
            self.stats.cached_sessions = self.cache.len();
            return res;
        }

        self.stats.cache_misses += 1;
        let mut session = self
            .producer
            .begin_batch(input.kind, input.family, input.config)?;
        let mut publisher = WidgetScenePublisher::new();
        let frame = render_and_snapshot(&mut *session, &mut publisher, input)?;

        if self.config.max_cached_sessions > 0 {
            while self.cache.len() >= self.config.max_cached_sessions {
                self.cache.remove(0);
                self.stats.lru_evictions += 1;
            }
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
    let view = publisher.publish(store)?;
    Ok(OwnedWidgetFrame::snapshot_from(store, view))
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
                let input = req.as_input();
                let res = state.render(&input, Instant::now());
                let _ = reply.send(res);
            }
            WorkerCmd::GetTimeline {
                kind,
                family,
                config,
                reply,
            } => {
                let res = state.producer.get_timeline(&kind, family, &config);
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
