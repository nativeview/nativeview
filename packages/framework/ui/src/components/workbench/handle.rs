//! Reactive [`TimeTravelHandle`] (`use_time_travel`, `use_default_time_travel`) backed by a
//! non-owning weak [`RuntimeHandle`] so child-scope unmounts never dispose `ScopeId::ROOT` or
//! leak reference cycles, and callbacks invoked after disposal degrade cleanly without panicking.

use core::fmt;

use nativeview_codec::CodecError;
use nativeview_reactive::{
    HydrationReport, LocalSignal, ReactiveRuntime, RuntimeHandle, SnapshotDiff, SnapshotError,
    StoredValue,
};

use super::timeline::{TimeTravelTimeline, DEFAULT_MAX_TIMELINE_FRAMES};

/// Error returned by [`TimeTravelHandle::load_binary`] when either binary `NVTT` decoding or
/// live `StateSlab` hydration fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimeTravelLoadError {
    /// Binary `NVTT` envelope or embedded snapshot validation failed.
    Codec(CodecError),
    /// Live runtime hydration of the decoded active snapshot failed.
    Snapshot(SnapshotError),
}

impl fmt::Display for TimeTravelLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(e) => write!(f, "time-travel codec error: {e}"),
            Self::Snapshot(e) => write!(f, "time-travel snapshot hydration error: {e:?}"),
        }
    }
}

impl std::error::Error for TimeTravelLoadError {}

impl From<CodecError> for TimeTravelLoadError {
    #[inline]
    fn from(err: CodecError) -> Self {
        Self::Codec(err)
    }
}

impl From<SnapshotError> for TimeTravelLoadError {
    #[inline]
    fn from(err: SnapshotError) -> Self {
        Self::Snapshot(err)
    }
}

struct HydrateGuard {
    flag: StoredValue<bool>,
}

impl Drop for HydrateGuard {
    fn drop(&mut self) {
        let _ = self.flag.try_write(|h| *h = false);
    }
}

/// `Copy` reactive handle wrapping a [`TimeTravelTimeline`] bound via weak [`RuntimeHandle`] to
/// the active [`ReactiveRuntime`].
#[derive(Clone, Copy)]
pub struct TimeTravelHandle {
    timeline: StoredValue<TimeTravelTimeline>,
    runtime: StoredValue<Option<RuntimeHandle>>,
    hydrating: StoredValue<bool>,
    rev: LocalSignal<u64>,
    auto_clock: StoredValue<u64>,
}

impl PartialEq for TimeTravelHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.rev == other.rev
    }
}

impl Eq for TimeTravelHandle {}

/// Creates a [`TimeTravelHandle`] bound to the currently entered [`ReactiveRuntime`] (if any),
/// retaining up to `max_frames` snapshots.
#[inline]
pub fn use_time_travel(max_frames: usize) -> TimeTravelHandle {
    TimeTravelHandle {
        timeline: StoredValue::new(TimeTravelTimeline::new(max_frames)),
        runtime: StoredValue::new(ReactiveRuntime::current_handle()),
        hydrating: StoredValue::new(false),
        rev: LocalSignal::new(0),
        auto_clock: StoredValue::new(0),
    }
}

/// Creates a [`TimeTravelHandle`] with the default [`DEFAULT_MAX_TIMELINE_FRAMES`] capacity.
#[inline]
pub fn use_default_time_travel() -> TimeTravelHandle {
    use_time_travel(DEFAULT_MAX_TIMELINE_FRAMES)
}

impl TimeTravelHandle {
    #[inline]
    fn bump(&self) {
        if let Ok(next) = self.rev.try_with_untracked(|v| v.wrapping_add(1)) {
            let _ = self.rev.try_set(next);
        }
    }

    #[inline]
    fn runtime_handle(&self) -> Option<RuntimeHandle> {
        let stored = self
            .runtime
            .try_with(|opt| opt.as_ref().filter(|h| h.is_alive()).cloned())
            .ok()
            .flatten();
        stored.or_else(ReactiveRuntime::current_handle)
    }

    fn begin_hydration(&self) -> Option<HydrateGuard> {
        let acquired = self
            .hydrating
            .try_write(|h| {
                if *h {
                    false
                } else {
                    *h = true;
                    true
                }
            })
            .unwrap_or(false);
        acquired.then(|| HydrateGuard {
            flag: self.hydrating,
        })
    }

    /// Subscribes to timeline mutations and runs `f` with an immutable borrow of the timeline,
    /// returning `None` if this handle's owning scope has already been disposed.
    #[inline]
    pub fn try_with_timeline<R>(&self, f: impl FnOnce(&TimeTravelTimeline) -> R) -> Option<R> {
        let _ = self.rev.try_with(|_| ());
        self.timeline.try_with(f).ok()
    }

    /// Subscribes to timeline mutations and runs `f` with an immutable borrow of the timeline.
    #[inline]
    pub fn with_timeline<R>(&self, f: impl FnOnce(&TimeTravelTimeline) -> R) -> R {
        let _ = self.rev.try_with(|_| ());
        self.timeline.with(f)
    }

    /// Number of recorded frames (reactive; `0` if disposed).
    #[inline]
    pub fn len(&self) -> usize {
        self.try_with_timeline(TimeTravelTimeline::len).unwrap_or(0)
    }

    /// Returns `true` when no frames are recorded or the handle is disposed (reactive).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.try_with_timeline(TimeTravelTimeline::is_empty)
            .unwrap_or(true)
    }

    /// Active replay cursor index (reactive).
    #[inline]
    pub fn cursor(&self) -> Option<usize> {
        self.try_with_timeline(TimeTravelTimeline::cursor).flatten()
    }

    /// Next monotonic frame identifier (reactive; `1` if disposed).
    #[inline]
    pub fn next_frame_id(&self) -> u64 {
        self.try_with_timeline(TimeTravelTimeline::next_id)
            .unwrap_or(1)
    }

    /// Whether stepping backward is currently enabled (reactive).
    #[inline]
    pub fn can_step_back(&self) -> bool {
        self.try_with_timeline(TimeTravelTimeline::can_step_back)
            .unwrap_or(false)
    }

    /// Whether stepping forward is currently enabled (reactive).
    #[inline]
    pub fn can_step_forward(&self) -> bool {
        self.try_with_timeline(TimeTravelTimeline::can_step_forward)
            .unwrap_or(false)
    }

    /// Captures the live `StateSlab` state of the bound runtime and appends a frame.
    pub fn record(
        &self,
        label: impl Into<String>,
        timestamp_ms: u64,
    ) -> Result<Option<usize>, SnapshotError> {
        let Some(rt) = self.runtime_handle() else {
            return Ok(None);
        };
        let Some(raw) = rt.dump_all_state() else {
            return Ok(None);
        };
        let Ok(res) = self
            .timeline
            .try_write(|tl| tl.record_snapshot(label, timestamp_ms, raw))
        else {
            return Ok(None);
        };
        let idx = res?;
        self.bump();
        Ok(Some(idx))
    }

    /// Records a checkpoint using an internal monotonic step counter when no wall clock is needed.
    pub fn record_checkpoint(
        &self,
        label: impl Into<String>,
    ) -> Result<Option<usize>, SnapshotError> {
        let Ok(ts) = self.auto_clock.try_write(|c| {
            *c = c.saturating_add(1);
            *c
        }) else {
            return Ok(None);
        };
        self.record(label, ts)
    }

    /// Hydrates the live runtime to frame `index` in place (guards against re-entrant hydration).
    pub fn jump_to(&self, index: usize) -> Result<Option<HydrationReport>, SnapshotError> {
        let Some(_hydrate_guard) = self.begin_hydration() else {
            return Ok(None);
        };
        let Ok(prep) = self.timeline.try_write(|tl| {
            let snap = tl.get(index).map(|f| f.snapshot.clone())?;
            let prev_cursor = tl.cursor();
            let _ = tl.set_cursor(index);
            Some((snap, prev_cursor))
        }) else {
            return Ok(None);
        };
        let Some((bytes, prev_cursor)) = prep else {
            return Ok(None);
        };
        let Some(rt) = self.runtime_handle() else {
            let _ = self.timeline.try_write(|tl| {
                if let Some(prev) = prev_cursor {
                    let _ = tl.set_cursor(prev);
                }
            });
            return Ok(None);
        };
        match rt.hydrate_live_state_snapshot(&bytes) {
            Ok(Some(report)) => {
                self.bump();
                Ok(Some(report))
            }
            Ok(None) => {
                let _ = self.timeline.try_write(|tl| {
                    if tl.cursor() == Some(index)
                        && let Some(prev) = prev_cursor
                    {
                        let _ = tl.set_cursor(prev);
                    }
                });
                Ok(None)
            }
            Err(err) => {
                let _ = self.timeline.try_write(|tl| {
                    if tl.cursor() == Some(index)
                        && let Some(prev) = prev_cursor
                    {
                        let _ = tl.set_cursor(prev);
                    }
                });
                Err(err)
            }
        }
    }

    /// Steps one frame backward and hydrates live signals in place.
    pub fn step_back(&self) -> Result<Option<HydrationReport>, SnapshotError> {
        let prev = self
            .timeline
            .try_with(|tl| tl.cursor().and_then(|c| c.checked_sub(1)))
            .ok()
            .flatten();
        match prev {
            Some(idx) => self.jump_to(idx),
            None => Ok(None),
        }
    }

    /// Steps one frame forward and hydrates live signals in place.
    pub fn step_forward(&self) -> Result<Option<HydrationReport>, SnapshotError> {
        let next = self
            .timeline
            .try_with(|tl| {
                tl.cursor().and_then(|c| {
                    let n = c.saturating_add(1);
                    (n < tl.len()).then_some(n)
                })
            })
            .ok()
            .flatten();
        match next {
            Some(idx) => self.jump_to(idx),
            None => Ok(None),
        }
    }

    /// Jumps to the newest frame and hydrates live signals in place.
    pub fn jump_to_latest(&self) -> Result<Option<HydrationReport>, SnapshotError> {
        let last = self
            .timeline
            .try_with(|tl| tl.len().checked_sub(1))
            .ok()
            .flatten();
        match last {
            Some(idx) => self.jump_to(idx),
            None => Ok(None),
        }
    }

    /// Clears all recorded frames.
    pub fn clear(&self) {
        if self.timeline.try_write(TimeTravelTimeline::clear).is_ok() {
            self.bump();
        }
    }

    /// Computes a reactive deterministic binary slot diff between frames `from_index` and `to_index`.
    pub fn diff_between(
        &self,
        from_index: usize,
        to_index: usize,
    ) -> Result<Option<SnapshotDiff>, SnapshotError> {
        match self.try_with_timeline(|tl| tl.diff_between(from_index, to_index)) {
            Some(res) => res,
            None => Ok(None),
        }
    }

    /// Encodes the recorded timeline into binary `NVTT` bytes.
    pub fn encode_binary(&self) -> Result<Vec<u8>, CodecError> {
        match self.timeline.try_with(TimeTravelTimeline::encode_binary) {
            Ok(res) => res,
            Err(_) => Ok(Vec::new()),
        }
    }

    /// Replaces the timeline from decoded binary `NVTT` bytes, synchronizes the monotonic
    /// checkpoint clock, and optionally hydrates the active cursor frame onto the bound runtime.
    pub fn load_binary(
        &self,
        bytes: &[u8],
        hydrate_current: bool,
    ) -> Result<Option<HydrationReport>, TimeTravelLoadError> {
        let decoded = TimeTravelTimeline::decode_binary(bytes)?;
        let max_ts = decoded
            .iter()
            .map(|f| f.timestamp_ms)
            .max()
            .unwrap_or(0);
        let active_snap = hydrate_current
            .then(|| decoded.current().map(|f| f.snapshot.clone()))
            .flatten();
        if self.timeline.try_write(|tl| *tl = decoded).is_err() {
            return Ok(None);
        }
        let _ = self.auto_clock.try_write(|c| {
            if max_ts > *c {
                *c = max_ts;
            }
        });
        let report = if let Some(snap) = active_snap {
            if let Some(_hydrate_guard) = self.begin_hydration() {
                match self.runtime_handle() {
                    Some(rt) => rt.hydrate_live_state_snapshot(&snap)?,
                    None => None,
                }
            } else {
                None
            }
        } else {
            None
        };
        self.bump();
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reentrant_begin_hydration_keeps_guard_active_until_outer_drops() {
        let rt = ReactiveRuntime::new();
        let _entered = rt.enter();
        let handle = use_default_time_travel();
        let outer = handle.begin_hydration().expect("first hydration acquires guard");
        assert!(handle.begin_hydration().is_none(), "reentrant call must fail");
        assert!(
            handle.begin_hydration().is_none(),
            "failed reentrant call must not drop a guard and clear hydrating flag"
        );
        drop(outer);
        assert!(
            handle.begin_hydration().is_some(),
            "hydration must be acquirable again after outer guard drops"
        );
    }
}
