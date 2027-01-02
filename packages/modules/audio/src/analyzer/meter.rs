//! Unified audio level, peak, and logarithmic frequency-band analyzer ([`AudioAnalyzer`],
//! [`AnalyzerConfig`], [`LevelBuffer`]).
//!
//! Writes every analysis step into a caller-reused [`LevelBuffer`] with zero steady-state heap
//! allocations and deterministic rise/fall (attack/release) smoothing.

use nativeview_abi::codec::read_le_u16;

use crate::analyzer::bands::{LogBandBank, MAX_BAND_COUNT};
use crate::analyzer::fft::{sanitize_fft_size, RealFft};

const SETTLE_EPSILON: f32 = 1e-4;
const CLIP_THRESHOLD: f32 = 0.999;

/// Configuration for [`AudioAnalyzer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalyzerConfig {
    /// Audio sample rate in Hz (`8_000..=192_000`, default `48_000`).
    pub sample_rate: u32,
    /// Real FFT window length (power of two `64..=16_384`, default `1024`).
    pub fft_size: usize,
    /// Number of logarithmic frequency bands (`1..=256`, default `32`).
    pub band_count: usize,
    /// Lowest frequency covered by band 0 in Hz (default `20.0`).
    pub min_freq_hz: f32,
    /// Highest frequency covered by the top band in Hz, clamped to Nyquist (default `20_000.0`).
    pub max_freq_hz: f32,
    /// Noise-floor dBFS mapped to `0.0` (default `-60.0`).
    pub min_db: f32,
    /// Ceiling dBFS mapped to `1.0` (default `0.0`).
    pub max_db: f32,
    /// Exponential rise time constant in milliseconds (`0.0` = instant rise, default `15.0`).
    pub attack_ms: f32,
    /// Exponential fall time constant in milliseconds (`0.0` = instant fall, default `180.0`).
    pub release_ms: f32,
    /// Duration in milliseconds that peak markers hold before decaying (default `400.0`).
    pub peak_hold_ms: f32,
    /// Exponential decay time constant for held peaks in milliseconds (default `300.0`).
    pub peak_fall_ms: f32,
}

impl Default for AnalyzerConfig {
    #[inline]
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            fft_size: 1024,
            band_count: 32,
            min_freq_hz: 20.0,
            max_freq_hz: 20_000.0,
            min_db: -60.0,
            max_db: 0.0,
            attack_ms: 15.0,
            release_ms: 180.0,
            peak_hold_ms: 400.0,
            peak_fall_ms: 300.0,
        }
    }
}

impl AnalyzerConfig {
    /// Returns a sanitized copy with all fields clamped to safe finite ranges.
    #[inline]
    #[must_use]
    pub fn sanitized(self) -> Self {
        let sample_rate = self.sample_rate.clamp(8_000, 192_000);
        let fft_size = sanitize_fft_size(self.fft_size);
        let band_count = self.band_count.clamp(1, MAX_BAND_COUNT);
        let nyquist = (sample_rate as f32) * 0.5;
        let min_freq_hz = if self.min_freq_hz.is_finite() {
            self.min_freq_hz.clamp(1.0, nyquist * 0.5)
        } else {
            20.0_f32.min(nyquist * 0.5)
        };
        let max_freq_hz = if self.max_freq_hz.is_finite() {
            self.max_freq_hz.clamp(min_freq_hz * 1.1, nyquist)
        } else {
            20_000.0_f32.min(nyquist).max(min_freq_hz * 1.1)
        };
        let min_db = if self.min_db.is_finite() { self.min_db.clamp(-120.0, -6.0) } else { -60.0 };
        let max_db = if self.max_db.is_finite() {
            self.max_db.clamp(min_db + 6.0, 12.0)
        } else {
            0.0_f32.max(min_db + 6.0)
        };
        let non_neg = |v: f32, def: f32| if v.is_finite() && v >= 0.0 { v } else { def };
        Self {
            sample_rate,
            fft_size,
            band_count,
            min_freq_hz,
            max_freq_hz,
            min_db,
            max_db,
            attack_ms: non_neg(self.attack_ms, 15.0).min(10_000.0),
            release_ms: non_neg(self.release_ms, 180.0).min(10_000.0),
            peak_hold_ms: non_neg(self.peak_hold_ms, 400.0).min(10_000.0),
            peak_fall_ms: non_neg(self.peak_fall_ms, 300.0).min(10_000.0),
        }
    }
}

/// Reusable output snapshot populated by [`AudioAnalyzer::step_into`] and
/// [`crate::AudioLevelReader::read_into`] with zero steady-state allocations.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelBuffer {
    /// Smoothed overall RMS level in `[0.0, 1.0]`.
    pub level: f32,
    /// Instantaneous unsmoothed RMS level of the current window in `[0.0, 1.0]`.
    pub raw_level: f32,
    /// Smoothed/held overall peak level in `[0.0, 1.0]`.
    pub peak: f32,
    /// Instantaneous peak sample magnitude of the current window in `[0.0, 1.0]`.
    pub raw_peak: f32,
    /// `true` when any channel sample in the latest pushed chunk clipped (`|s| >= 0.999`).
    pub clipped: bool,
    /// `N` smoothed logarithmic frequency-band magnitudes in `[0.0, 1.0]`.
    pub bands: Vec<f32>,
    /// `N` held/falling per-band peak markers in `[0.0, 1.0]`.
    pub band_peaks: Vec<f32>,
    /// Sample rate in Hz of the analyzed signal.
    pub sample_rate: u32,
    /// `true` while audio energy is active or envelopes are still decaying.
    pub active: bool,
    /// Monotonic frame/update sequence number.
    pub sequence: u64,
}

impl LevelBuffer {
    /// Allocates a zeroed [`LevelBuffer`] sized for `band_count` frequency bands.
    #[must_use]
    pub fn new(band_count: usize) -> Self {
        let n = band_count.clamp(1, MAX_BAND_COUNT);
        Self {
            level: 0.0,
            raw_level: 0.0,
            peak: 0.0,
            raw_peak: 0.0,
            clipped: false,
            bands: vec![0.0; n],
            band_peaks: vec![0.0; n],
            sample_rate: 48_000,
            active: false,
            sequence: 0,
        }
    }

    /// Resizes band buffers to `band_count` only when the length differs.
    #[inline]
    pub fn resize_bands(&mut self, band_count: usize) {
        let n = band_count.clamp(1, MAX_BAND_COUNT);
        if self.bands.len() != n {
            self.bands.resize(n, 0.0);
        }
        if self.band_peaks.len() != n {
            self.band_peaks.resize(n, 0.0);
        }
    }

    /// Zeroes all levels, peaks, and bands without releasing heap capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.level = 0.0;
        self.raw_level = 0.0;
        self.peak = 0.0;
        self.raw_peak = 0.0;
        self.clipped = false;
        self.bands.fill(0.0);
        self.band_peaks.fill(0.0);
        self.active = false;
    }

    /// Copies all fields from `src` into `self` with zero heap allocations when band counts match.
    #[inline]
    pub fn copy_from(&mut self, src: &Self) {
        self.level = src.level;
        self.raw_level = src.raw_level;
        self.peak = src.peak;
        self.raw_peak = src.raw_peak;
        self.clipped = src.clipped;
        if self.bands.len() != src.bands.len() {
            self.bands.resize(src.bands.len(), 0.0);
        }
        self.bands.copy_from_slice(&src.bands);
        if self.band_peaks.len() != src.band_peaks.len() {
            self.band_peaks.resize(src.band_peaks.len(), 0.0);
        }
        self.band_peaks.copy_from_slice(&src.band_peaks);
        self.sample_rate = src.sample_rate;
        self.active = src.active;
        self.sequence = src.sequence;
    }
}

/// Real-time audio level, peak, and logarithmic spectrum analyzer.
///
/// Pre-allocates its sliding sample window, FFT workspace, band bank, and envelope state once at
/// construction; [`Self::push_f32`], [`Self::push_i16`], [`Self::push_pcm16_le`], and
/// [`Self::step_into`] perform zero heap allocations in steady state.
#[derive(Debug, Clone)]
pub struct AudioAnalyzer {
    config: AnalyzerConfig,
    fft: RealFft,
    bank: LogBandBank,
    ring: Vec<f32>,
    ring_head: usize,
    ordered_window: Vec<f32>,
    magnitudes: Vec<f32>,
    raw_bands: Vec<f32>,
    smoothed_bands: Vec<f32>,
    band_peaks: Vec<f32>,
    band_peak_hold_s: Vec<f32>,
    smoothed_level: f32,
    overall_peak: f32,
    overall_peak_hold_s: f32,
    window_raw_level: f32,
    window_raw_peak: f32,
    pending_clipped: bool,
    pending_peak: f32,
    pending_sum_sq: f64,
    pending_frames: usize,
    dirty_samples: bool,
    sequence: u64,
}

impl AudioAnalyzer {
    /// Creates an [`AudioAnalyzer`] with pre-allocated scratch buffers for `config`.
    #[must_use]
    pub fn new(config: AnalyzerConfig) -> Self {
        let config = config.sanitized();
        let fft = RealFft::new(config.fft_size);
        let bank = LogBandBank::new(
            config.sample_rate,
            fft.size(),
            config.band_count,
            config.min_freq_hz,
            config.max_freq_hz,
        );
        let n = fft.size();
        let bins = fft.bin_count();
        let b = bank.len();
        Self {
            config,
            fft,
            bank,
            ring: vec![0.0; n],
            ring_head: 0,
            ordered_window: vec![0.0; n],
            magnitudes: vec![0.0; bins],
            raw_bands: vec![0.0; b],
            smoothed_bands: vec![0.0; b],
            band_peaks: vec![0.0; b],
            band_peak_hold_s: vec![0.0; b],
            smoothed_level: 0.0,
            overall_peak: 0.0,
            overall_peak_hold_s: 0.0,
            window_raw_level: 0.0,
            window_raw_peak: 0.0,
            pending_clipped: false,
            pending_peak: 0.0,
            pending_sum_sq: 0.0,
            pending_frames: 0,
            dirty_samples: false,
            sequence: 0,
        }
    }

    /// Active sanitized [`AnalyzerConfig`].
    #[inline]
    #[must_use]
    pub const fn config(&self) -> AnalyzerConfig {
        self.config
    }

    /// Updates the sample rate without reallocating buffers.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.clamp(8_000, 192_000);
        if sr == self.config.sample_rate {
            return;
        }
        self.config.sample_rate = sr;
        self.config = self.config.sanitized();
        self.bank.rebuild(
            self.config.sample_rate,
            self.fft.size(),
            self.config.band_count,
            self.config.min_freq_hz,
            self.config.max_freq_hz,
        );
    }

    /// Lower and upper frequency edges `(low_hz, high_hz)` of `band`.
    #[inline]
    #[must_use]
    pub fn band_edges_hz(&self, band: usize) -> Option<(f32, f32)> {
        self.bank.band_edges_hz(band)
    }

    /// Geometric center frequency in Hz of `band`.
    #[inline]
    #[must_use]
    pub fn band_center_hz(&self, band: usize) -> Option<f32> {
        self.bank.band_center_hz(band)
    }

    /// Clears the sample window and all smoothed levels/peaks without freeing memory.
    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.ring_head = 0;
        self.ordered_window.fill(0.0);
        self.magnitudes.fill(0.0);
        self.raw_bands.fill(0.0);
        self.smoothed_bands.fill(0.0);
        self.band_peaks.fill(0.0);
        self.band_peak_hold_s.fill(0.0);
        self.smoothed_level = 0.0;
        self.overall_peak = 0.0;
        self.overall_peak_hold_s = 0.0;
        self.window_raw_level = 0.0;
        self.window_raw_peak = 0.0;
        self.pending_clipped = false;
        self.pending_peak = 0.0;
        self.pending_sum_sq = 0.0;
        self.pending_frames = 0;
        self.dirty_samples = false;
    }

    /// Returns `true` when no fresh samples are pending and all smoothed envelopes have decayed
    /// to silence (so a frame-clock driver can sleep at `TickDemand::Idle`).
    #[must_use]
    pub fn is_settled(&self) -> bool {
        !self.dirty_samples
            && self.smoothed_level <= SETTLE_EPSILON
            && self.overall_peak <= SETTLE_EPSILON
            && self.smoothed_bands.iter().all(|&v| v <= SETTLE_EPSILON)
            && self.band_peaks.iter().all(|&v| v <= SETTLE_EPSILON)
    }

    #[inline]
    fn push_mono_and_energy(&mut self, mono: f32, frame_sq: f64, frame_peak: f32, clipped: bool) {
        let len = self.ring.len();
        self.ring[self.ring_head] = mono;
        self.ring_head += 1;
        if self.ring_head == len {
            self.ring_head = 0;
        }
        self.pending_sum_sq += frame_sq;
        self.pending_frames += 1;
        if frame_peak > self.pending_peak {
            self.pending_peak = frame_peak;
        }
        self.pending_clipped |= clipped;
        self.dirty_samples = true;
    }

    #[inline(always)]
    fn push_frames_with(
        &mut self,
        frames: usize,
        ch: usize,
        mut sample_at: impl FnMut(usize, usize) -> (f32, bool),
    ) {
        if frames == 0 {
            return;
        }
        let inv_ch = 1.0 / (ch as f32);
        let inv_ch_f64 = 1.0 / (ch as f64);
        for frame in 0..frames {
            let mut mono = 0.0_f32;
            let mut sq = 0.0_f64;
            let mut peak = 0.0_f32;
            let mut clipped = false;
            for c in 0..ch {
                let (clamped, raw_clip) = sample_at(frame, c);
                let a = clamped.abs();
                if raw_clip || a >= CLIP_THRESHOLD {
                    clipped = true;
                }
                if a > peak {
                    peak = a;
                }
                mono += clamped;
                sq += f64::from(clamped) * f64::from(clamped);
            }
            self.push_mono_and_energy(mono * inv_ch, sq * inv_ch_f64, peak, clipped);
        }
    }

    /// Feeds interleaved `f32` PCM samples (`channels >= 1`) with zero heap allocations.
    ///
    /// Clipping and peak energy are measured across all channels before mono downmix for the FFT
    /// so single-channel or out-of-phase stereo signals never lose peak/clip detection.
    pub fn push_f32(&mut self, interleaved: &[f32], channels: usize) {
        let ch = channels.max(1);
        let frames = interleaved.len() / ch;
        self.push_frames_with(frames, ch, |frame, c| {
            let raw = interleaved[frame * ch + c];
            let s = if raw.is_finite() { raw } else { 0.0 };
            (s.clamp(-1.0, 1.0), s.abs() >= CLIP_THRESHOLD)
        });
    }

    /// Feeds interleaved `i16` PCM samples (`channels >= 1`) with zero heap allocations.
    pub fn push_i16(&mut self, interleaved: &[i16], channels: usize) {
        let ch = channels.max(1);
        let frames = interleaved.len() / ch;
        self.push_frames_with(frames, ch, |frame, c| {
            let raw = interleaved[frame * ch + c];
            let s = (f32::from(raw) / 32_768.0).clamp(-1.0, 1.0);
            (s, raw == i16::MAX || raw == i16::MIN)
        });
    }

    /// Feeds interleaved little-endian 16-bit PCM bytes (`channels >= 1`) with zero allocations.
    pub fn push_pcm16_le(&mut self, bytes: &[u8], channels: usize) {
        let ch = channels.max(1);
        let Some(bpf) = ch.checked_mul(2) else {
            return;
        };
        let frames = bytes.len() / bpf;
        self.push_frames_with(frames, ch, |frame, c| {
            let raw = read_le_u16(bytes, frame * bpf + c * 2).unwrap_or(0).cast_signed();
            let s = (f32::from(raw) / 32_768.0).clamp(-1.0, 1.0);
            (s, raw == i16::MAX || raw == i16::MIN)
        });
    }

    /// Advances smoothing envelopes by `dt_s` seconds, evaluates the FFT if new samples arrived,
    /// and writes the latest levels, peaks, and logarithmic bands into `out` with zero heap
    /// allocations (once `out.bands.len() == self.config().band_count`).
    pub fn step_into(&mut self, dt_s: f32, out: &mut LevelBuffer) {
        let dt = if dt_s.is_finite() && dt_s > 0.0 { dt_s.min(1.0) } else { 0.0 };
        let clipped_now;
        if self.dirty_samples {
            // Linearize ring buffer in chronological order without allocating.
            let n = self.ring.len();
            let tail = n - self.ring_head;
            self.ordered_window[..tail].copy_from_slice(&self.ring[self.ring_head..]);
            self.ordered_window[tail..].copy_from_slice(&self.ring[..self.ring_head]);

            self.fft.magnitudes_into(&self.ordered_window, &mut self.magnitudes);
            self.bank.map_magnitudes_into(
                &self.magnitudes,
                self.config.min_db,
                self.config.max_db,
                &mut self.raw_bands,
            );

            self.window_raw_level = if self.pending_frames > 0 {
                ((self.pending_sum_sq / (self.pending_frames as f64)).sqrt() as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            self.window_raw_peak = self.pending_peak.clamp(0.0, 1.0);
            clipped_now = self.pending_clipped;

            self.pending_sum_sq = 0.0;
            self.pending_frames = 0;
            self.pending_peak = 0.0;
            self.pending_clipped = false;
            self.dirty_samples = false;
        } else {
            // No new samples arrived since the last tick: decay cleanly toward silence.
            self.window_raw_level = 0.0;
            self.window_raw_peak = 0.0;
            self.raw_bands.fill(0.0);
            clipped_now = false;
        }

        let atk_alpha = exp_alpha(dt, self.config.attack_ms);
        let rel_alpha = exp_alpha(dt, self.config.release_ms);
        let peak_hold_s = self.config.peak_hold_ms * 1e-3;
        let peak_fall_alpha = exp_alpha(dt, self.config.peak_fall_ms);

        // Overall smoothed level and held peak.
        self.smoothed_level = smooth_envelope(
            self.smoothed_level,
            self.window_raw_level,
            atk_alpha,
            rel_alpha,
        );
        update_held_peak(
            &mut self.overall_peak,
            &mut self.overall_peak_hold_s,
            self.window_raw_peak,
            dt,
            peak_hold_s,
            peak_fall_alpha,
        );

        // Per-band smoothed levels and held peaks.
        for i in 0..self.raw_bands.len() {
            let target = self.raw_bands[i];
            let next = smooth_envelope(self.smoothed_bands[i], target, atk_alpha, rel_alpha);
            self.smoothed_bands[i] = next;
            update_held_peak(
                &mut self.band_peaks[i],
                &mut self.band_peak_hold_s[i],
                next,
                dt,
                peak_hold_s,
                peak_fall_alpha,
            );
        }

        self.sequence = self.sequence.wrapping_add(1);
        out.resize_bands(self.smoothed_bands.len());
        out.level = self.smoothed_level;
        out.raw_level = self.window_raw_level;
        out.peak = self.overall_peak;
        out.raw_peak = self.window_raw_peak;
        out.clipped = clipped_now;
        out.bands.copy_from_slice(&self.smoothed_bands);
        out.band_peaks.copy_from_slice(&self.band_peaks);
        out.sample_rate = self.config.sample_rate;
        out.active = !self.is_settled() || clipped_now;
        out.sequence = self.sequence;
    }
}

#[inline]
fn exp_alpha(dt_s: f32, tau_ms: f32) -> f32 {
    if tau_ms <= 0.0 || dt_s <= 0.0 {
        if tau_ms <= 0.0 { 1.0 } else { 0.0 }
    } else {
        let tau_s = tau_ms * 1e-3;
        (1.0 - (-dt_s / tau_s).exp()).clamp(0.0, 1.0)
    }
}

#[inline]
fn smooth_envelope(cur: f32, target: f32, atk: f32, rel: f32) -> f32 {
    let a = if target >= cur { atk } else { rel };
    let next = cur + (target - cur) * a;
    if next < SETTLE_EPSILON && target <= SETTLE_EPSILON {
        0.0
    } else {
        next.clamp(0.0, 1.0)
    }
}

#[inline]
fn update_held_peak(
    peak: &mut f32,
    hold_rem_s: &mut f32,
    sample: f32,
    dt_s: f32,
    hold_s: f32,
    fall_alpha: f32,
) {
    if sample >= *peak {
        *peak = sample.clamp(0.0, 1.0);
        *hold_rem_s = hold_s;
    } else if *hold_rem_s > 0.0 {
        *hold_rem_s = (*hold_rem_s - dt_s).max(0.0);
    } else {
        *peak = smooth_envelope(*peak, sample, 1.0, fall_alpha);
    }
}
