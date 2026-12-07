//! Bounded, binary-persistable time-travel state timeline ([`TimeTravelTimeline`],
//! [`TimeTravelFrame`]) built directly on `nativeview-reactive`'s `NVSS` `StateSlab` snapshots
//! (`dump_all_state`, `hydrate_live_state_snapshot`, `inspect_state_snapshot`,
//! `diff_state_snapshots`) and `nativeview-codec` (`ByteWriter`/`ByteReader`).

use std::collections::VecDeque;

use nativeview_codec::{ByteReader, ByteWriter, CodecError};
use nativeview_reactive::{
    diff_state_snapshots, HydrationReport, ParsedStateSnapshot, ReactiveRuntime, SlotChange,
    SnapshotDiff, SnapshotError, SnapshotSummary, SNAPSHOT_HEADER_BYTES,
};

/// Raw 4-byte binary magic header for serialized [`TimeTravelTimeline`] archives (`"NVTT"`).
pub const TIMELINE_MAGIC: [u8; 4] = *b"NVTT";
/// Binary schema version for [`TimeTravelTimeline`].
pub const TIMELINE_VERSION: u8 = 1;
/// Default maximum retained frames in a [`TimeTravelTimeline`].
pub const DEFAULT_MAX_TIMELINE_FRAMES: usize = 256;
/// Hard decode ceiling on frame count to bound malicious input allocations.
pub const MAX_DECODE_TIMELINE_FRAMES: usize = 4096;
/// Minimum encoded byte size of one frame: `id(8) + ts(8) + label_len(4) + snap_len(4) + header(28)`.
const MIN_ENCODED_FRAME_BYTES: usize = 8 + 8 + 4 + 4 + SNAPSHOT_HEADER_BYTES;
/// Maximum encoded/decoded label byte length per frame.
pub const MAX_FRAME_LABEL_BYTES: usize = 1024;
/// Maximum encoded/decoded snapshot byte length per frame (16 MiB).
pub const MAX_FRAME_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;

/// One captured `StateSlab` snapshot frame on a [`TimeTravelTimeline`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeTravelFrame {
    /// Monotonic frame identifier assigned when recorded.
    pub id: u64,
    /// Developer-supplied action or checkpoint label (e.g. `"Increment counter"`).
    pub label: String,
    /// Monotonic capture timestamp in milliseconds.
    pub timestamp_ms: u64,
    /// Validated `NVSS` summary (`slot_count`, `words_len`, `bytes_len`, `checksum`).
    pub summary: SnapshotSummary,
    /// Deterministic key-sorted slot diff relative to the immediately preceding frame.
    pub diff_from_prev: Vec<SlotChange>,
    /// Verbatim validated `NVSS` binary `StateSlab` snapshot bytes.
    pub snapshot: Vec<u8>,
}

/// Bounded ring timeline of verbatim `StateSlab` snapshots supporting instant live replay,
/// arbitrary frame diffing, and crash-safe binary export/import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeTravelTimeline {
    frames: VecDeque<TimeTravelFrame>,
    cursor: Option<usize>,
    max_frames: usize,
    next_id: u64,
}

impl Default for TimeTravelTimeline {
    #[inline]
    fn default() -> Self {
        Self::new(DEFAULT_MAX_TIMELINE_FRAMES)
    }
}

impl TimeTravelTimeline {
    /// Creates an empty timeline retaining at most `max_frames.clamp(1, MAX_DECODE_TIMELINE_FRAMES)` frames.
    #[inline]
    pub fn new(max_frames: usize) -> Self {
        Self {
            frames: VecDeque::new(),
            cursor: None,
            max_frames: max_frames.clamp(1, MAX_DECODE_TIMELINE_FRAMES),
            next_id: 1,
        }
    }

    /// Next monotonic frame identifier that will be assigned by [`Self::record_snapshot`].
    #[inline]
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Configured maximum retained frame capacity.
    #[inline]
    pub fn max_frames(&self) -> usize {
        self.max_frames
    }

    /// Number of currently stored frames.
    #[inline]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Returns `true` when no frames have been recorded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Active replay cursor index (`0..self.len()`), or `None` when empty.
    #[inline]
    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    /// Borrows the currently active [`TimeTravelFrame`], if any.
    #[inline]
    pub fn current(&self) -> Option<&TimeTravelFrame> {
        self.cursor.and_then(|idx| self.frames.get(idx))
    }

    /// Borrows frame `index`, if in bounds.
    #[inline]
    pub fn get(&self, index: usize) -> Option<&TimeTravelFrame> {
        self.frames.get(index)
    }

    /// Iterates over all retained frames from oldest (`0`) to newest.
    #[inline]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &TimeTravelFrame> {
        self.frames.iter()
    }

    /// Returns `true` if stepping backward to an earlier frame is possible.
    #[inline]
    pub fn can_step_back(&self) -> bool {
        self.cursor.is_some_and(|c| c > 0)
    }

    /// Returns `true` if stepping forward to a later frame is possible.
    #[inline]
    pub fn can_step_forward(&self) -> bool {
        self.cursor.is_some_and(|c| c + 1 < self.frames.len())
    }

    /// Clears all recorded frames while keeping `max_frames` and monotonic `next_id`.
    #[inline]
    pub fn clear(&mut self) {
        self.frames.clear();
        self.cursor = None;
    }

    /// Validates `snapshot` (`NVSS` header + `XXH64` checksum), computes its slot diff against the
    /// active cursor frame before mutating history, truncates any future redo branch past `cursor`,
    /// and appends the new frame.
    pub fn record_snapshot(
        &mut self,
        label: impl Into<String>,
        timestamp_ms: u64,
        snapshot: Vec<u8>,
    ) -> Result<usize, SnapshotError> {
        if self.next_id == u64::MAX {
            return Err(SnapshotError::BoundsOutOfRange);
        }
        let parsed = ParsedStateSnapshot::parse(&snapshot)?;
        let summary = parsed.summary();
        let prev_frame = match self.cursor {
            Some(cur) => self.frames.get(cur),
            None => self.frames.back(),
        };
        let diff_from_prev = match prev_frame {
            Some(prev) => ParsedStateSnapshot::parse(&prev.snapshot)?.diff_to(&parsed).changes,
            None => Vec::new(),
        };
        // Truncate redo branch strictly after parsing and diffing succeed.
        if let Some(cur) = self.cursor {
            self.frames.truncate(cur.saturating_add(1));
        }
        let id = self.next_id;
        self.next_id += 1;
        self.frames.push_back(TimeTravelFrame {
            id,
            label: label.into(),
            timestamp_ms,
            summary,
            diff_from_prev,
            snapshot,
        });
        let mut evicted = false;
        while self.frames.len() > self.max_frames {
            self.frames.pop_front();
            evicted = true;
        }
        // If front eviction made frame 0 the new root, clear its stale diff relative to evicted frame.
        if evicted && let Some(first) = self.frames.front_mut() {
            first.diff_from_prev.clear();
        }
        let new_cursor = self.frames.len().saturating_sub(1);
        self.cursor = Some(new_cursor);
        Ok(new_cursor)
    }

    /// Captures a verbatim `StateSlab` snapshot from `runtime` (`dump_all_state`) and records it.
    pub fn record_runtime(
        &mut self,
        runtime: &ReactiveRuntime,
        label: impl Into<String>,
        timestamp_ms: u64,
    ) -> Result<usize, SnapshotError> {
        let raw = runtime.dump_all_state();
        self.record_snapshot(label, timestamp_ms, raw)
    }

    /// Updates the active replay cursor index without re-hydrating a runtime (returns `false`
    /// if `index >= self.len()`).
    #[inline]
    pub fn set_cursor(&mut self, index: usize) -> bool {
        if index < self.frames.len() {
            self.cursor = Some(index);
            true
        } else {
            false
        }
    }

    /// Rewinds or fast-forwards live `runtime` state to frame `index` in place via
    /// [`ReactiveRuntime::hydrate_live_state_snapshot`].
    ///
    /// Returns `Ok(None)` when `index >= self.len()`.
    pub fn jump_to(
        &mut self,
        runtime: &ReactiveRuntime,
        index: usize,
    ) -> Result<Option<HydrationReport>, SnapshotError> {
        let Some(frame) = self.frames.get(index) else {
            return Ok(None);
        };
        let report = runtime.hydrate_live_state_snapshot(&frame.snapshot)?;
        self.cursor = Some(index);
        Ok(Some(report))
    }

    /// Steps one frame backward and hydrates `runtime` in place.
    pub fn step_back(
        &mut self,
        runtime: &ReactiveRuntime,
    ) -> Result<Option<HydrationReport>, SnapshotError> {
        let Some(cur) = self.cursor else {
            return Ok(None);
        };
        if cur == 0 {
            return Ok(None);
        }
        self.jump_to(runtime, cur - 1)
    }

    /// Steps one frame forward and hydrates `runtime` in place.
    pub fn step_forward(
        &mut self,
        runtime: &ReactiveRuntime,
    ) -> Result<Option<HydrationReport>, SnapshotError> {
        let Some(cur) = self.cursor else {
            return Ok(None);
        };
        let next = cur.saturating_add(1);
        if next >= self.frames.len() {
            return Ok(None);
        }
        self.jump_to(runtime, next)
    }

    /// Jumps straight to the newest recorded frame and hydrates `runtime` in place.
    pub fn jump_to_latest(
        &mut self,
        runtime: &ReactiveRuntime,
    ) -> Result<Option<HydrationReport>, SnapshotError> {
        if self.frames.is_empty() {
            return Ok(None);
        }
        self.jump_to(runtime, self.frames.len() - 1)
    }

    /// Computes a deterministic binary `StateSlab` diff between any two retained frames.
    pub fn diff_between(
        &self,
        from_index: usize,
        to_index: usize,
    ) -> Result<Option<SnapshotDiff>, SnapshotError> {
        let (Some(a), Some(b)) = (self.frames.get(from_index), self.frames.get(to_index)) else {
            return Ok(None);
        };
        diff_state_snapshots(&a.snapshot, &b.snapshot).map(Some)
    }

    /// Encodes the entire timeline into a compact binary `NVTT` archive using `nativeview-codec`
    /// (zero `serde_json`), enforcing the same bounds verified by [`Self::decode_binary`].
    pub fn encode_binary(&self) -> Result<Vec<u8>, CodecError> {
        if self.frames.len() > MAX_DECODE_TIMELINE_FRAMES {
            return Err(CodecError::LenOverflow {
                len: self.frames.len(),
                max: MAX_DECODE_TIMELINE_FRAMES,
            });
        }
        let mut w = ByteWriter::new();
        w.write_raw(&TIMELINE_MAGIC);
        w.write_u8(TIMELINE_VERSION);
        w.write_u32(
            u32::try_from(self.max_frames.clamp(1, MAX_DECODE_TIMELINE_FRAMES))
                .unwrap_or(MAX_DECODE_TIMELINE_FRAMES as u32),
        );
        w.write_u64(self.next_id);
        w.write_bool(self.cursor.is_some());
        if let Some(cur) = self.cursor {
            w.write_u32(
                u32::try_from(cur)
                    .map_err(|_| CodecError::LenOverflow { len: cur, max: u32::MAX as usize })?,
            );
        }
        w.write_u32(
            u32::try_from(self.frames.len()).map_err(|_| CodecError::LenOverflow {
                len: self.frames.len(),
                max: MAX_DECODE_TIMELINE_FRAMES,
            })?,
        );
        for frame in &self.frames {
            if frame.label.len() > MAX_FRAME_LABEL_BYTES {
                return Err(CodecError::LenOverflow {
                    len: frame.label.len(),
                    max: MAX_FRAME_LABEL_BYTES,
                });
            }
            if frame.snapshot.len() > MAX_FRAME_SNAPSHOT_BYTES {
                return Err(CodecError::LenOverflow {
                    len: frame.snapshot.len(),
                    max: MAX_FRAME_SNAPSHOT_BYTES,
                });
            }
            w.write_u64(frame.id);
            w.write_u64(frame.timestamp_ms);
            w.write_str(&frame.label)?;
            w.write_bytes(&frame.snapshot)?;
        }
        Ok(w.into_bytes())
    }

    /// Decodes and validates a binary `NVTT` timeline archive, verifying strictly increasing frame
    /// IDs (`0 < id < u64::MAX`), validating each embedded `NVSS` snapshot once, and recomputing
    /// per-frame slot diffs deterministically.
    pub fn decode_binary(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        r.expect_magic(&TIMELINE_MAGIC)?;
        let version = r.read_u8()?;
        if version != TIMELINE_VERSION {
            return Err(CodecError::BadVersion(version as u32));
        }
        let max_frames = (r.read_u32()? as usize).clamp(1, MAX_DECODE_TIMELINE_FRAMES);
        let next_id = r.read_u64()?;
        let has_cursor = r.read_bool()?;
        let cursor = if has_cursor {
            Some(r.read_u32()? as usize)
        } else {
            None
        };
        let count = r.read_len(MAX_DECODE_TIMELINE_FRAMES, MIN_ENCODED_FRAME_BYTES)?;
        if count == 0 && cursor.is_some() {
            return Err(CodecError::BadEnum { ty: "TimeTravelCursor", raw: -1 });
        }
        if count > 0 && cursor.is_none_or(|c| c >= count) {
            return Err(CodecError::BadEnum {
                ty: "TimeTravelCursor",
                raw: cursor.map_or(-1, |c| c as i64),
            });
        }
        let mut frames: VecDeque<TimeTravelFrame> = VecDeque::with_capacity(count);
        let mut prev_id = 0u64;
        let mut prev_parsed: Option<ParsedStateSnapshot> = None;
        for _ in 0..count {
            let id = r.read_u64()?;
            if id <= prev_id || id == u64::MAX {
                return Err(CodecError::BadEnum {
                    ty: "TimeTravelFrameId",
                    raw: i64::try_from(id).unwrap_or(i64::MAX),
                });
            }
            prev_id = id;
            let timestamp_ms = r.read_u64()?;
            let label = r.read_str(MAX_FRAME_LABEL_BYTES)?.to_owned();
            let snapshot = r.read_bytes(MAX_FRAME_SNAPSHOT_BYTES)?.to_vec();
            let parsed = ParsedStateSnapshot::parse(&snapshot)
                .map_err(|_| CodecError::BadEnum { ty: "StateSlabSnapshot", raw: -1 })?;
            let summary = parsed.summary();
            let diff_from_prev = match prev_parsed.as_ref() {
                Some(prev) => prev.diff_to(&parsed).changes,
                None => Vec::new(),
            };
            prev_parsed = Some(parsed);
            frames.push_back(TimeTravelFrame {
                id,
                label,
                timestamp_ms,
                summary,
                diff_from_prev,
                snapshot,
            });
        }
        r.finish()?;
        let safe_max = max_frames.max(frames.len().max(1));
        let safe_next = next_id.max(prev_id + 1).max(1);
        Ok(Self {
            frames,
            cursor,
            max_frames: safe_max,
            next_id: safe_next,
        })
    }
}
