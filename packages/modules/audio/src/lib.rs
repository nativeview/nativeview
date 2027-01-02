//! Low-latency audio playback, Now Playing controls, microphone capture with RMS metering,
//! real-time level and logarithmic frequency-band spectrum analysis, offline PCM waveform peak
//! extraction, and Speech-to-Text.

pub mod analyzer;
pub mod memory;
pub mod spec;
pub mod waveform;

pub use analyzer::{
    sanitize_fft_size, AnalyzerConfig, AudioAnalyzer, AudioLevelFeed, AudioLevelMeter,
    AudioLevelReader, LevelBuffer, LevelSampleSource, LogBandBank, PcmSampleRing, RealFft,
    MAX_BAND_COUNT, MAX_FFT_SIZE, MIN_FFT_SIZE,
};
pub use memory::MemoryAudio;
pub use spec::*;
pub use waveform::{
    OwnedPcmBuffer, PcmEncoding, PcmReleaseFn, WaveformError, WaveformPeak, WavView,
    compute_rms_peak_f32, compute_rms_peak_i16, compute_rms_peak_pcm16_le, decode_wav_slice,
    encode_wav_pcm16, extract_peaks_f32, extract_peaks_f32_into, extract_peaks_i16,
    extract_peaks_i16_into, extract_peaks_pcm16_le_into,
};

/// Minimum valid playback rate multiplier.
pub const MIN_PLAYBACK_RATE: f32 = 0.25;
/// Maximum valid playback rate multiplier.
pub const MAX_PLAYBACK_RATE: f32 = 4.0;
/// Common scrubbed voice-note playback speed presets (`1.0×`, `1.5×`, `2.0×`).
pub const PLAYBACK_RATE_PRESETS: [f32; 3] = [1.0, 1.5, 2.0];

/// Validates that `rate` is finite and within `[MIN_PLAYBACK_RATE, MAX_PLAYBACK_RATE]`.
#[must_use]
pub fn is_valid_playback_rate(rate: f32) -> bool {
    rate.is_finite() && (MIN_PLAYBACK_RATE..=MAX_PLAYBACK_RATE).contains(&rate)
}

/// Validates that `volume` is finite and within `[0.0, 1.0]`.
#[must_use]
pub fn is_valid_volume(volume: f32) -> bool {
    volume.is_finite() && (0.0..=1.0).contains(&volume)
}
