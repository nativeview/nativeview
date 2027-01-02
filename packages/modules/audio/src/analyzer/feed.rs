//! Zero-recording sample ring buffer ([`PcmSampleRing`]), shared double-buffered level snapshot
//! feed ([`AudioLevelFeed`] / [`AudioLevelReader`]), and unified [`LevelSampleSource`].
//!
//! No audio samples leave the device and nothing is recorded: [`PcmSampleRing`] overwrites old
//! samples in a small fixed-size sliding window strictly for real-time metering.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::analyzer::meter::{AnalyzerConfig, AudioAnalyzer, LevelBuffer};

struct RingState {
    buf: Vec<f32>,
    write: usize,
    read: usize,
    len: usize,
    channels: usize,
}

/// Fixed-capacity thread-safe PCM ring buffer for feeding app samples or live audio callbacks
/// into an [`AudioAnalyzer`] without recording or steady-state allocations.
///
/// When producers write faster than consumers drain, the oldest unread samples are overwritten in
/// place — memory usage is strictly bounded and no audio history is retained.
pub struct PcmSampleRing {
    state: Mutex<RingState>,
    sample_rate: AtomicU32,
    active: AtomicBool,
    on_push: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl PcmSampleRing {
    /// Creates a ring buffer holding up to `capacity_samples` interleaved `f32` samples.
    #[must_use]
    pub fn new(sample_rate: u32, channels: usize, capacity_samples: usize) -> Self {
        let cap = capacity_samples.max(256);
        let state = Mutex::new(RingState {
            buf: vec![0.0; cap],
            write: 0,
            read: 0,
            len: 0,
            channels: channels.max(1),
        });
        // Prime OS mutex once outside hot paths so steady-state push/drain allocate 0 bytes.
        drop(state.lock());
        let on_push = Mutex::new(None);
        drop(on_push.lock());
        Self {
            state,
            sample_rate: AtomicU32::new(sample_rate.clamp(8_000, 192_000)),
            active: AtomicBool::new(false),
            on_push,
        }
    }

    /// Updates the advertised sample rate in Hz.
    #[inline]
    pub fn set_sample_rate(&self, sample_rate: u32) {
        self.sample_rate
            .store(sample_rate.clamp(8_000, 192_000), Ordering::Relaxed);
    }

    /// Advertised sample rate in Hz.
    #[inline]
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Relaxed)
    }

    /// Marks whether the backing audio stream is currently producing audio.
    #[inline]
    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Release);
        if active {
            self.notify_wake();
        }
    }

    /// Returns `true` when marked active or when unread samples remain in the ring.
    #[inline]
    #[must_use]
    pub fn is_active(&self) -> bool {
        if self.active.load(Ordering::Acquire) {
            return true;
        }
        self.state.lock().unwrap_or_else(|e| e.into_inner()).len > 0
    }

    /// Registers a wake callback invoked when new samples arrive (e.g. a runtime `SlotWaker`).
    pub fn set_waker(&self, wake: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.on_push.lock().unwrap_or_else(|e| e.into_inner()) = wake;
    }

    #[inline]
    fn notify_wake(&self) {
        let cb = self
            .on_push
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(f) = cb {
            f();
        }
    }

    #[inline(always)]
    fn push_slice_with<T: Copy>(
        &self,
        samples: &[T],
        channels: usize,
        mut to_f32: impl FnMut(T) -> f32,
    ) {
        if samples.is_empty() {
            return;
        }
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.channels = channels.max(1);
            let cap = st.buf.len();
            let slice = if samples.len() > cap {
                &samples[samples.len() - cap..]
            } else {
                samples
            };
            for &raw in slice {
                let idx = st.write;
                st.buf[idx] = to_f32(raw);
                st.write = (idx + 1) % cap;
                if st.len == cap {
                    st.read = (st.read + 1) % cap;
                } else {
                    st.len += 1;
                }
            }
        }
        self.notify_wake();
    }

    /// Pushes interleaved `f32` samples into the ring with zero heap allocations.
    pub fn push_f32(&self, samples: &[f32], channels: usize) {
        self.push_slice_with(samples, channels, |s| if s.is_finite() { s } else { 0.0 });
    }

    /// Pushes interleaved `i16` samples into the ring with zero heap allocations.
    pub fn push_i16(&self, samples: &[i16], channels: usize) {
        self.push_slice_with(samples, channels, |raw| {
            (f32::from(raw) / 32_768.0).clamp(-1.0, 1.0)
        });
    }

    /// Drains all queued samples directly into `analyzer` with zero heap allocations.
    /// Returns the number of drained scalar samples.
    pub fn drain_into(&self, analyzer: &mut AudioAnalyzer) -> usize {
        analyzer.set_sample_rate(self.sample_rate());
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.len == 0 {
            return 0;
        }
        let total = st.len;
        let cap = st.buf.len();
        let ch = st.channels;
        let first_len = total.min(cap - st.read);
        let second_len = total - first_len;
        // Align first chunk on a whole-frame boundary when wrapping multi-channel audio.
        if second_len == 0 || ch == 1 {
            analyzer.push_f32(&st.buf[st.read..st.read + first_len], ch);
            if second_len > 0 {
                analyzer.push_f32(&st.buf[..second_len], ch);
            }
        } else {
            let aligned_first = first_len - (first_len % ch);
            if aligned_first > 0 {
                analyzer.push_f32(&st.buf[st.read..st.read + aligned_first], ch);
            }
            let rem = first_len - aligned_first;
            if rem > 0 {
                // Stitch the single split multi-channel frame on the stack (no heap alloc).
                let mut frame = [0.0f32; 8];
                let ch_clamped = ch.min(frame.len());
                let from_tail = rem.min(ch_clamped);
                frame[..from_tail].copy_from_slice(&st.buf[st.read + aligned_first..st.read + aligned_first + from_tail]);
                let need_head = ch_clamped - from_tail;
                if need_head <= second_len {
                    frame[from_tail..ch_clamped].copy_from_slice(&st.buf[..need_head]);
                    analyzer.push_f32(&frame[..ch_clamped], ch_clamped);
                    if second_len > need_head {
                        analyzer.push_f32(&st.buf[need_head..second_len], ch);
                    }
                }
            } else {
                analyzer.push_f32(&st.buf[..second_len], ch);
            }
        }
        st.read = st.write;
        st.len = 0;
        total
    }
}

struct SharedFeedInner {
    snapshot: Mutex<LevelBuffer>,
    sequence: AtomicU64,
    reduced_motion: AtomicBool,
}

/// Producer side of a shared level feed published once per frame tick and read by views
/// ([`AudioLevelReader`]) with zero heap allocations and without running app code per frame.
#[derive(Clone)]
pub struct AudioLevelFeed {
    inner: Arc<SharedFeedInner>,
}

/// Cheaply cloneable read-only handle passed into views, `DirectCanvasRegistry` paint closures,
/// or custom renderers to read the newest [`LevelBuffer`] on the frame clock.
#[derive(Clone)]
pub struct AudioLevelReader {
    inner: Arc<SharedFeedInner>,
}

impl AudioLevelFeed {
    /// Creates a new shared feed pre-sized for `band_count` frequency bands.
    #[must_use]
    pub fn new(band_count: usize) -> Self {
        let snapshot = Mutex::new(LevelBuffer::new(band_count));
        drop(snapshot.lock());
        Self {
            inner: Arc::new(SharedFeedInner {
                snapshot,
                sequence: AtomicU64::new(0),
                reduced_motion: AtomicBool::new(false),
            }),
        }
    }

    /// Creates a read-only [`AudioLevelReader`] sharing this feed.
    #[inline]
    #[must_use]
    pub fn reader(&self) -> AudioLevelReader {
        AudioLevelReader { inner: Arc::clone(&self.inner) }
    }

    /// Publishes `buf` into the shared snapshot with zero heap allocations.
    #[inline]
    pub fn publish(&self, buf: &LevelBuffer) {
        {
            let mut dst = self.inner.snapshot.lock().unwrap_or_else(|e| e.into_inner());
            dst.copy_from(buf);
        }
        self.inner.sequence.store(buf.sequence, Ordering::Release);
    }

    /// Records the host OS's live `prefers-reduced-motion` flag for downstream renderers.
    #[inline]
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.inner.reduced_motion.store(reduced, Ordering::Release);
    }
}

impl AudioLevelReader {
    /// Latest monotonic sequence number published to this feed (`0` before first update).
    #[inline]
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.inner.sequence.load(Ordering::Acquire)
    }

    /// Returns `true` when the hosting OS requests reduced motion.
    #[inline]
    #[must_use]
    pub fn reduced_motion(&self) -> bool {
        self.inner.reduced_motion.load(Ordering::Acquire)
    }

    /// Copies the newest [`LevelBuffer`] into `out` with zero heap allocations (when `out` is
    /// already sized to the feed's band count). Returns `out.sequence`.
    #[inline]
    pub fn read_into(&self, out: &mut LevelBuffer) -> u64 {
        let src = self.inner.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        out.copy_from(&src);
        out.sequence
    }
}

/// Unified pull-based sample source feeding an [`AudioAnalyzer`] from any audio origin
/// (microphone monitor, playback tap, or app-provided [`PcmSampleRing`]).
pub trait LevelSampleSource: Send {
    /// Pulls any newly available samples into `analyzer` without recording. Returns `true` while
    /// the source is still actively producing audio.
    fn drain_into(&mut self, analyzer: &mut AudioAnalyzer) -> bool;
}

impl LevelSampleSource for Arc<PcmSampleRing> {
    #[inline]
    fn drain_into(&mut self, analyzer: &mut AudioAnalyzer) -> bool {
        let drained = PcmSampleRing::drain_into(self, analyzer);
        drained > 0 || self.is_active()
    }
}

/// One self-contained live level meter pairing an [`AudioAnalyzer`], a reusable [`LevelBuffer`],
/// and a shared [`AudioLevelFeed`] for views to read on the frame clock.
pub struct AudioLevelMeter {
    analyzer: AudioAnalyzer,
    buffer: LevelBuffer,
    feed: AudioLevelFeed,
}

impl AudioLevelMeter {
    /// Creates a new meter pre-allocated for `config`.
    #[must_use]
    pub fn new(config: AnalyzerConfig) -> Self {
        let analyzer = AudioAnalyzer::new(config);
        let bands = analyzer.config().band_count;
        Self {
            analyzer,
            buffer: LevelBuffer::new(bands),
            feed: AudioLevelFeed::new(bands),
        }
    }

    /// Borrows the underlying [`AudioAnalyzer`].
    #[inline]
    #[must_use]
    pub fn analyzer(&self) -> &AudioAnalyzer {
        &self.analyzer
    }

    /// Mutably borrows the underlying [`AudioAnalyzer`] (e.g. to push samples directly).
    #[inline]
    pub fn analyzer_mut(&mut self) -> &mut AudioAnalyzer {
        &mut self.analyzer
    }

    /// Borrows the latest reused [`LevelBuffer`].
    #[inline]
    #[must_use]
    pub fn buffer(&self) -> &LevelBuffer {
        &self.buffer
    }

    /// Returns a cloneable [`AudioLevelReader`] for views and canvas painters.
    #[inline]
    #[must_use]
    pub fn reader(&self) -> AudioLevelReader {
        self.feed.reader()
    }

    /// Borrows the underlying [`AudioLevelFeed`].
    #[inline]
    #[must_use]
    pub fn feed(&self) -> &AudioLevelFeed {
        &self.feed
    }

    /// Pulls samples from `source`, steps the analyzer by `dt_s`, updates the reused buffer, and
    /// publishes the newest snapshot to all [`AudioLevelReader`]s with zero heap allocations.
    /// Returns `true` while audio is active or envelopes are still decaying.
    pub fn tick(&mut self, source: &mut (impl LevelSampleSource + ?Sized), dt_s: f32) -> bool {
        let source_active = source.drain_into(&mut self.analyzer);
        self.analyzer.step_into(dt_s, &mut self.buffer);
        self.buffer.active |= source_active;
        self.feed.publish(&self.buffer);
        self.buffer.active
    }
}
