//! Compact, zero-unsafe, zero-allocation-in-steady-state real-to-complex radix-2 Cooley-Tukey
//! FFT using the half-size complex packing transform (`N` real samples -> `N/2`-point complex
//! FFT + `O(N)` real unpack).
//!
//! Precomputes Hann window weights, bit-reversal indices, radix-2 twiddles, and real-unpack
//! twiddles once at construction. Magnitudes are normalized for the Hann window's coherent gain
//! (`4 / N` on interior bins, `2 / N` on DC and Nyquist) so a unit-amplitude pure sine at an
//! interior bin center yields linear magnitude `1.0` (`0 dBFS`).

use core::f64::consts::TAU;

/// Minimum supported power-of-two real FFT size.
pub const MIN_FFT_SIZE: usize = 64;

/// Maximum supported power-of-two real FFT size.
pub const MAX_FFT_SIZE: usize = 16_384;

/// Snaps `n` to the nearest power of two clamped into `[MIN_FFT_SIZE, MAX_FFT_SIZE]`.
#[inline]
#[must_use]
pub const fn sanitize_fft_size(n: usize) -> usize {
    if n <= MIN_FFT_SIZE {
        MIN_FFT_SIZE
    } else if n >= MAX_FFT_SIZE {
        MAX_FFT_SIZE
    } else {
        n.next_power_of_two()
    }
}

/// Reusable real-to-complex radix-2 FFT planner and scratch workspace.
#[derive(Debug, Clone)]
pub struct RealFft {
    size: usize,
    half: usize,
    bit_rev: Vec<usize>,
    twiddles: Vec<(f32, f32)>,
    unpack_twiddles: Vec<(f32, f32)>,
    window: Vec<f32>,
    work: Vec<(f32, f32)>,
}

impl RealFft {
    /// Creates a precomputed real-input FFT for `fft_size` (snapped to a power of two in
    /// `[MIN_FFT_SIZE, MAX_FFT_SIZE]`).
    #[must_use]
    pub fn new(fft_size: usize) -> Self {
        let size = sanitize_fft_size(fft_size);
        let half = size / 2;
        let bits = half.trailing_zeros();

        let mut bit_rev = Vec::with_capacity(half);
        for i in 0..half {
            bit_rev.push(reverse_bits(i, bits));
        }

        // Radix-2 stage twiddles for the M = N/2 complex FFT (length M/2).
        let quarter = half / 2;
        let mut twiddles = Vec::with_capacity(quarter);
        for k in 0..quarter {
            let angle = -TAU * (k as f64) / (half as f64);
            twiddles.push((angle.cos() as f32, angle.sin() as f32));
        }

        // Real-unpack twiddles W_N^k = exp(-i * 2*pi*k / N) for k = 0..M/2.
        let mut unpack_twiddles = Vec::with_capacity(quarter + 1);
        for k in 0..=quarter {
            let angle = -TAU * (k as f64) / (size as f64);
            unpack_twiddles.push((angle.cos() as f32, angle.sin() as f32));
        }

        // Periodic Hann window `0.5 * (1 - cos(2*pi*n / N))`.
        let mut window = Vec::with_capacity(size);
        for n in 0..size {
            let w = 0.5 * (1.0 - (TAU * (n as f64) / (size as f64)).cos());
            window.push(w as f32);
        }

        Self {
            size,
            half,
            bit_rev,
            twiddles,
            unpack_twiddles,
            window,
            work: vec![(0.0, 0.0); half],
        }
    }

    /// Real input length `N`.
    #[inline]
    #[must_use]
    pub const fn size(&self) -> usize {
        self.size
    }

    /// Number of non-negative frequency bins produced (`N / 2 + 1`).
    #[inline]
    #[must_use]
    pub const fn bin_count(&self) -> usize {
        self.half + 1
    }

    /// Computes Hann-windowed linear magnitudes for `time_domain` (length `>= self.size()`) into
    /// `mags_out` (length `>= self.bin_count()`) with zero heap allocations.
    ///
    /// If `time_domain` is shorter than `self.size()`, remaining samples are zero-padded.
    pub fn magnitudes_into(&mut self, time_domain: &[f32], mags_out: &mut [f32]) {
        if mags_out.len() < self.half + 1 {
            return;
        }
        let half = self.half;
        let quarter = half / 2;

        // 1. Apply Hann window, pack pairs `(x[2k], x[2k+1])` into bit-reversed complex slots.
        for k in 0..half {
            let i0 = 2 * k;
            let i1 = i0 + 1;
            let s0 = time_domain.get(i0).copied().unwrap_or(0.0);
            let s1 = time_domain.get(i1).copied().unwrap_or(0.0);
            let re = if s0.is_finite() { s0 } else { 0.0 } * self.window[i0];
            let im = if s1.is_finite() { s1 } else { 0.0 } * self.window[i1];
            self.work[self.bit_rev[k]] = (re, im);
        }

        // 2. Iterative in-place Cooley-Tukey radix-2 FFT of size `M = N / 2`.
        let mut step = 1usize;
        while step < half {
            let jump = step << 1;
            let tw_stride = half / jump;
            let mut group = 0usize;
            while group < half {
                for pair in 0..step {
                    let (wr, wi) = self.twiddles[pair * tw_stride];
                    let a_idx = group + pair;
                    let b_idx = a_idx + step;
                    let (ar, ai) = self.work[a_idx];
                    let (br, bi) = self.work[b_idx];
                    let tr = br * wr - bi * wi;
                    let ti = br * wi + bi * wr;
                    self.work[a_idx] = (ar + tr, ai + ti);
                    self.work[b_idx] = (ar - tr, ai - ti);
                }
                group += jump;
            }
            step = jump;
        }

        // 3. Unpack real spectrum `X[0..=N/2]` and normalize for Hann coherent gain.
        let dc_scale = 2.0 / (self.size as f32);
        let ac_scale = 4.0 / (self.size as f32);

        let (z0r, z0i) = self.work[0];
        mags_out[0] = (z0r + z0i).abs() * dc_scale;
        mags_out[half] = (z0r - z0i).abs() * dc_scale;

        for k in 1..quarter {
            let j = half - k;
            let (zkr, zki) = self.work[k];
            let (zjr, zji) = self.work[j];
            // Even: 0.5 * (Z[k] + conj(Z[j])), Odd: -0.5i * (Z[k] - conj(Z[j]))
            let er = 0.5 * (zkr + zjr);
            let ei = 0.5 * (zki - zji);
            let or = 0.5 * (zki + zji);
            let oi = 0.5 * (zjr - zkr);
            let (wr, wi) = self.unpack_twiddles[k];
            let tr = wr * or - wi * oi;
            let ti = wr * oi + wi * or;

            let xkr = er + tr;
            let xki = ei + ti;
            let xjr = er - tr;
            let xji = -(ei - ti);

            mags_out[k] = xkr.hypot(xki) * ac_scale;
            mags_out[j] = xjr.hypot(xji) * ac_scale;
        }

        // Middle bin `k = N / 4 = M / 2`.
        if quarter > 0 {
            let (zqr, zqi) = self.work[quarter];
            mags_out[quarter] = zqr.hypot(zqi) * ac_scale;
        }
    }
}

#[inline]
const fn reverse_bits(mut x: usize, bits: u32) -> usize {
    let mut out = 0usize;
    let mut i = 0u32;
    while i < bits {
        out = (out << 1) | (x & 1);
        x >>= 1;
        i += 1;
    }
    out
}
