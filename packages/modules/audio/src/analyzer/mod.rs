//! Real-time audio levels, peak hold, and logarithmic frequency-band spectrum analysis.
//!
//! ## FFT Implementation Choice
//!
//! `nativeview-audio` uses a compact, `#![forbid(unsafe_code)]`, half-size real-to-complex
//! radix-2 Cooley-Tukey FFT ([`RealFft`]) instead of pulling in an external FFT crate:
//!
//! - **Size & dependencies**: ~140 lines of pure Rust, ~3 KB compiled code, zero extra crates
//!   and zero `Cargo.lock` additions (compared with `rustfft` + `realfft` pulling `num-complex`,
//!   `num-traits`, `strength_reduce`, `transpose`, and `primal-check` at ~200+ KB, or `microfft`
//!   monomorphizing a separate fixed-size routine per power of two).
//! - **Speed**: A 1024-point Hann-windowed real FFT plus 32-band logarithmic binning runs in a
//!   few microseconds with zero heap allocations in steady state (verified by `CountingAlloc` and
//!   Criterion benchmarks in `benches/audio.rs`).
//! - **License**: Workspace MIT license (100% compliant with `deny.toml`).
//!
//! ## Privacy
//!
//! Reading levels through [`PcmSampleRing`], [`AudioAnalyzer`], or [`AudioLevelMeter`] keeps
//! only a sliding window in RAM for metering: nothing is recorded to disk or memory history and
//! no audio data leaves the device.

pub mod bands;
pub mod feed;
pub mod fft;
pub mod meter;

pub use bands::{LogBandBank, MAX_BAND_COUNT};
pub use feed::{
    AudioLevelFeed, AudioLevelMeter, AudioLevelReader, LevelSampleSource, PcmSampleRing,
};
pub use fft::{sanitize_fft_size, RealFft, MAX_FFT_SIZE, MIN_FFT_SIZE};
pub use meter::{AnalyzerConfig, AudioAnalyzer, LevelBuffer};
