//! Precomputed logarithmic frequency-band bank mapping FFT linear magnitudes onto `N`
//! logarithmically spaced bands with accurate edge splitting and low-frequency interpolation.

/// Maximum number of frequency bands supported by [`LogBandBank`].
pub const MAX_BAND_COUNT: usize = 256;

/// Hann window equivalent noise bandwidth (`sum(w^2) / (sum(w)^2 / N) = 1.5`), used to keep a
/// full-scale single sine wave calibrated to `0 dBFS` when integrating power across a multi-bin
/// frequency band.
const HANN_ENBW: f32 = 1.5;

#[derive(Debug, Clone, Copy)]
struct BandSpec {
    low_hz: f32,
    high_hz: f32,
    low_bin: f32,
    high_bin: f32,
}

/// Precomputed logarithmic frequency-band mapper (zero allocations per analysis step).
#[derive(Debug, Clone)]
pub struct LogBandBank {
    sample_rate: u32,
    fft_size: usize,
    bands: Vec<BandSpec>,
}

impl LogBandBank {
    /// Builds a logarithmic bank of `band_count` (`1..=MAX_BAND_COUNT`) bands spanning
    /// `[min_freq_hz, min(max_freq_hz, sample_rate / 2)]`.
    #[must_use]
    pub fn new(
        sample_rate: u32,
        fft_size: usize,
        band_count: usize,
        min_freq_hz: f32,
        max_freq_hz: f32,
    ) -> Self {
        let mut bank = Self {
            sample_rate: sample_rate.clamp(8_000, 192_000),
            fft_size: fft_size.max(64),
            bands: Vec::with_capacity(band_count.clamp(1, MAX_BAND_COUNT)),
        };
        bank.rebuild(sample_rate, fft_size, band_count, min_freq_hz, max_freq_hz);
        bank
    }

    /// Recomputes band boundaries in place (reusing vector capacity).
    pub fn rebuild(
        &mut self,
        sample_rate: u32,
        fft_size: usize,
        band_count: usize,
        min_freq_hz: f32,
        max_freq_hz: f32,
    ) {
        self.sample_rate = sample_rate.clamp(8_000, 192_000);
        self.fft_size = fft_size.max(64);
        let count = band_count.clamp(1, MAX_BAND_COUNT);
        let nyquist = (self.sample_rate as f64) * 0.5;
        let f_min = if min_freq_hz.is_finite() {
            f64::from(min_freq_hz).clamp(1.0, nyquist * 0.5)
        } else {
            20.0_f64.min(nyquist * 0.5)
        };
        let f_max = if max_freq_hz.is_finite() {
            f64::from(max_freq_hz).clamp(f_min * 1.1, nyquist)
        } else {
            20_000.0_f64.min(nyquist).max(f_min * 1.1)
        };

        let ratio = f_max / f_min;
        let hz_to_bin = (self.fft_size as f64) / (self.sample_rate as f64);
        self.bands.clear();
        for i in 0..count {
            let t0 = (i as f64) / (count as f64);
            let t1 = ((i + 1) as f64) / (count as f64);
            let low_hz = f_min * ratio.powf(t0);
            let high_hz = f_min * ratio.powf(t1);
            self.bands.push(BandSpec {
                low_hz: low_hz as f32,
                high_hz: high_hz as f32,
                low_bin: (low_hz * hz_to_bin) as f32,
                high_bin: (high_hz * hz_to_bin) as f32,
            });
        }
    }

    /// Number of logarithmic bands.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.bands.len()
    }

    /// Returns `true` if empty (never true after construction).
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    /// Sample rate in Hz used to build this bank.
    #[inline]
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Lower and upper frequency edges `(low_hz, high_hz)` of `band`.
    #[inline]
    #[must_use]
    pub fn band_edges_hz(&self, band: usize) -> Option<(f32, f32)> {
        self.bands.get(band).map(|b| (b.low_hz, b.high_hz))
    }

    /// Geometric center frequency `sqrt(low_hz * high_hz)` of `band`.
    #[inline]
    #[must_use]
    pub fn band_center_hz(&self, band: usize) -> Option<f32> {
        self.bands
            .get(band)
            .map(|b| (f64::from(b.low_hz) * f64::from(b.high_hz)).sqrt() as f32)
    }

    /// Maps linear FFT bin magnitudes (`mags[0..=N/2]`) into normalized `[0.0, 1.0]` dB band
    /// levels in `out` with zero heap allocations.
    pub fn map_magnitudes_into(&self, mags: &[f32], min_db: f32, max_db: f32, out: &mut [f32]) {
        if mags.is_empty() || out.is_empty() {
            return;
        }
        let max_bin = mags.len() - 1;
        let lo_db = if min_db.is_finite() { min_db } else { -60.0 };
        let hi_db = if max_db.is_finite() && max_db > lo_db + 1.0 {
            max_db
        } else {
            lo_db + 60.0
        };
        let inv_db_span = 1.0 / (hi_db - lo_db);

        for (spec, slot) in self.bands.iter().zip(out.iter_mut()) {
            let b0 = spec.low_bin.clamp(0.0, max_bin as f32);
            let b1 = spec.high_bin.clamp(b0, max_bin as f32);
            let width = b1 - b0;

            let amp = if width < 1.0 {
                // Narrow low-frequency band: sample linearly between adjacent FFT bins at center.
                let center = 0.5 * (b0 + b1);
                let i0 = (center.floor() as usize).min(max_bin);
                let i1 = (i0 + 1).min(max_bin);
                let frac = center - (i0 as f32);
                mags[i0] * (1.0 - frac) + mags[i1] * frac
            } else {
                // Fractional-edge power integration across `[b0, b1]`, where bin `i` covers
                // `[i - 0.5, i + 0.5]`. Dividing by `HANN_ENBW` calibrates a full-scale sine to 1.0.
                let first = ((b0 - 0.5).floor().max(0.0) as usize).min(max_bin);
                let last = ((b1 + 0.5).ceil() as usize).min(max_bin);
                let mut power_sum = 0.0_f32;
                for (i, &m) in mags[first..=last].iter().enumerate() {
                    let bin = (first + i) as f32;
                    let overlap = (b1.min(bin + 0.5) - b0.max(bin - 0.5)).max(0.0);
                    if overlap > 0.0 {
                        power_sum += overlap * m * m;
                    }
                }
                (power_sum / HANN_ENBW).sqrt()
            };

            *slot = if amp <= 1e-9 || !amp.is_finite() {
                0.0
            } else {
                let db = 20.0 * amp.log10();
                ((db - lo_db) * inv_db_span).clamp(0.0, 1.0)
            };
        }
    }
}
