use std::f64::consts::TAU;
use std::sync::Arc;

use nativeview_audio::{
    AnalyzerConfig, AudioAnalyzer, AudioLevelMeter, LevelBuffer, PcmSampleRing, RealFft,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn sine_f32(sample_rate: u32, frames: usize, freq_hz: f32, amp: f32) -> Vec<f32> {
    (0..frames)
        .map(|i| {
            let phase = TAU * f64::from(freq_hz) * (i as f64) / f64::from(sample_rate);
            (phase.sin() as f32) * amp
        })
        .collect()
}

fn xorshift_noise_f32(frames: usize, amp: f32) -> Vec<f32> {
    let mut state = 0x1234_5678_9ABC_DEF1u64;
    (0..frames)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let unit = ((state >> 40) as f32 / ((1u32 << 24) as f32)) * 2.0 - 1.0;
            unit * amp
        })
        .collect()
}

fn argmax(slice: &[f32]) -> usize {
    slice
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(idx, _)| idx)
}

#[test]
fn real_fft_matches_exact_bin_amplitudes_for_known_sines() {
    let mut fft = RealFft::new(1024);
    let mut mags = vec![0.0; fft.bin_count()];
    // Pure sine at exact bin 32, amplitude 1.0 -> magnitude ~1.0.
    let bin = 32usize;
    let sig: Vec<f32> = (0..1024)
        .map(|n| (TAU * (bin as f64) * (n as f64) / 1024.0).sin() as f32)
        .collect();
    fft.magnitudes_into(&sig, &mut mags);
    assert_eq!(argmax(&mags), bin);
    assert!((mags[bin] - 1.0).abs() < 0.02, "peak={}", mags[bin]);
    // Distant bin must be near zero (Hann sidelobe rejection).
    assert!(mags[bin + 20] < 1e-4, "leakage={}", mags[bin + 20]);

    // Half-amplitude sine -> magnitude ~0.5.
    let half: Vec<f32> = sig.iter().map(|&s| s * 0.5).collect();
    fft.magnitudes_into(&half, &mut mags);
    assert!((mags[bin] - 0.5).abs() < 0.02, "half peak={}", mags[bin]);

    // Quarter-rate bin (N / 4 = 256), DC (bin 0), and Nyquist (bin 512) edge bins.
    let q_bin = 256usize;
    let q_sig: Vec<f32> = (0..1024)
        .map(|n| (TAU * (q_bin as f64) * (n as f64) / 1024.0).cos() as f32)
        .collect();
    fft.magnitudes_into(&q_sig, &mut mags);
    assert_eq!(argmax(&mags), q_bin);
    assert!((mags[q_bin] - 1.0).abs() < 0.02, "quarter peak={}", mags[q_bin]);

    let dc = vec![1.0f32; 1024];
    fft.magnitudes_into(&dc, &mut mags);
    // Hann window on pure DC has exact bin 0 = 1.0, bin 1 sidelobe = 1.0 (one-sided 2x AC scale),
    // and zero leakage on bins >= 2.
    assert!((mags[0] - 1.0).abs() < 0.02, "dc={}", mags[0]);
    assert!(mags[2] < 1e-4, "dc bin-2 leakage={}", mags[2]);

    let nyq: Vec<f32> = (0..1024).map(|n| if n % 2 == 0 { 1.0 } else { -1.0 }).collect();
    fft.magnitudes_into(&nyq, &mut mags);
    assert!((mags[512] - 1.0).abs() < 0.02, "nyquist={}", mags[512]);
    assert!(mags[510] < 1e-4, "nyquist bin-510 leakage={}", mags[510]);
}

#[test]
fn sine_at_center_and_border_of_logarithmic_bands() {
    let cfg = AnalyzerConfig {
        sample_rate: 48_000,
        fft_size: 2048,
        band_count: 16,
        min_freq_hz: 40.0,
        max_freq_hz: 20_000.0,
        attack_ms: 0.0,
        release_ms: 0.0,
        ..AnalyzerConfig::default()
    };
    let mut analyzer = AudioAnalyzer::new(cfg);
    let mut buf = LevelBuffer::new(cfg.band_count);

    // 1. Sine at exact geometric center of low, mid, and high bands peaks in that band.
    for target_band in [3usize, 7, 11, 14] {
        analyzer.reset();
        let center_hz = analyzer.band_center_hz(target_band).expect("center hz");
        let tone = sine_f32(cfg.sample_rate, 4096, center_hz, 0.8);
        analyzer.push_f32(&tone, 1);
        analyzer.step_into(1.0 / 60.0, &mut buf);

        assert_eq!(
            argmax(&buf.bands),
            target_band,
            "band {target_band} ({center_hz:.1} Hz) bands={:?}",
            buf.bands
        );
        assert!(buf.bands[target_band] > 0.85, "center band level={}", buf.bands[target_band]);
        // Bands at least 2 away must be far quieter.
        for (i, &val) in buf.bands.iter().enumerate() {
            if i.abs_diff(target_band) >= 3 {
                assert!(val < 0.25, "distant band {i} leaked {val} for target {target_band}");
            }
        }
    }

    // 2. Sine right on the border between band 8 and band 9 splits energy across both.
    analyzer.reset();
    let (_, border_hz) = analyzer.band_edges_hz(8).expect("border hz");
    let tone = sine_f32(cfg.sample_rate, 4096, border_hz, 0.8);
    analyzer.push_f32(&tone, 1);
    analyzer.step_into(1.0 / 60.0, &mut buf);
    assert!(
        buf.bands[8] > 0.75 && buf.bands[9] > 0.75,
        "border {border_hz:.1} Hz should excite both bands 8 ({}) and 9 ({})",
        buf.bands[8],
        buf.bands[9]
    );
    assert!(
        (buf.bands[8] - buf.bands[9]).abs() < 0.12,
        "border split should be balanced: b8={} b9={}",
        buf.bands[8],
        buf.bands[9]
    );
    assert!(buf.bands[5] < 0.2 && buf.bands[12] < 0.2);
}

#[test]
fn silence_noise_clipping_and_rise_fall_envelopes() {
    let cfg = AnalyzerConfig {
        sample_rate: 48_000,
        fft_size: 1024,
        band_count: 16,
        attack_ms: 20.0,
        release_ms: 200.0,
        peak_hold_ms: 100.0,
        peak_fall_ms: 150.0,
        ..AnalyzerConfig::default()
    };
    let mut analyzer = AudioAnalyzer::new(cfg);
    let mut buf = LevelBuffer::new(cfg.band_count);

    // 1. Silence: exact zeros, not clipped, settled.
    let silence = vec![0.0f32; 1024];
    analyzer.push_f32(&silence, 1);
    analyzer.step_into(1.0 / 60.0, &mut buf);
    assert_eq!(buf.level, 0.0);
    assert_eq!(buf.peak, 0.0);
    assert!(!buf.clipped);
    assert!(buf.bands.iter().all(|&b| b == 0.0));
    assert!(analyzer.is_settled());

    // 2. Broadband white noise: positive RMS/peak and energy spread across mid/high bands.
    let noise = xorshift_noise_f32(2048, 0.6);
    analyzer.push_f32(&noise, 1);
    analyzer.step_into(1.0 / 60.0, &mut buf);
    assert!(buf.raw_level > 0.25 && buf.raw_level < 0.5, "rms={}", buf.raw_level);
    assert!(buf.level > 0.1 && buf.level < buf.raw_level, "attack should smooth first step");
    assert!(!buf.clipped);
    let active_bands = buf.bands.iter().filter(|&&v| v > 0.1).count();
    assert!(active_bands >= 10, "broadband noise should light most bands, got {active_bands}");

    // 3. Rise vs fall time: fast attack rises quickly, slower release decays gradually.
    let tone = sine_f32(48_000, 1024, 1_000.0, 0.8);
    for _ in 0..8 {
        analyzer.push_f32(&tone, 1);
        analyzer.step_into(1.0 / 60.0, &mut buf);
    }
    let high_level = buf.level;
    let held_peak = buf.peak;
    assert!(high_level > 0.5, "high_level={high_level}");
    assert!(held_peak >= high_level);

    // After 1 frame of silence (~16.7 ms < 100 ms peak hold), level drops slightly while peak holds.
    analyzer.step_into(1.0 / 60.0, &mut buf);
    assert!(buf.level < high_level && buf.level > high_level * 0.8);
    assert!((buf.peak - held_peak).abs() < 1e-4, "peak must hold during peak_hold_ms");

    // Step through decay until completely settled.
    for _ in 0..200 {
        analyzer.step_into(1.0 / 60.0, &mut buf);
    }
    assert!(analyzer.is_settled());
    assert_eq!(buf.level, 0.0);
    assert_eq!(buf.peak, 0.0);

    // 4. Clipping (f32 > 1.0, i16::MAX, NaN safety).
    analyzer.push_f32(&[0.0, f32::NAN, 1.25, -0.5], 1);
    analyzer.step_into(1.0 / 60.0, &mut buf);
    assert!(buf.clipped);
    assert!(buf.raw_peak <= 1.0 && buf.raw_peak >= 0.999);
    assert!(buf.level.is_finite() && buf.bands.iter().all(|v| v.is_finite()));

    let pcm_clip = [0i16, i16::MIN, 0, 0];
    analyzer.push_i16(&pcm_clip, 1);
    analyzer.step_into(1.0 / 60.0, &mut buf);
    assert!(buf.clipped);
}

#[test]
fn sample_rates_from_8khz_to_192khz_and_mono_vs_stereo() {
    for sr in [8_000u32, 16_000, 22_050, 44_100, 48_000, 96_000, 192_000] {
        let cfg = AnalyzerConfig {
            sample_rate: sr,
            fft_size: 2048,
            band_count: 16,
            attack_ms: 0.0,
            release_ms: 0.0,
            ..AnalyzerConfig::default()
        };
        let mut analyzer = AudioAnalyzer::new(cfg);
        let mut buf = LevelBuffer::new(cfg.band_count);

        // Pick a band comfortably inside the Nyquist limit at every sample rate.
        let target_band = 10;
        let center_hz = analyzer.band_center_hz(target_band).expect("center");
        assert!(center_hz < (sr as f32) * 0.5);

        // Mono check.
        let mono = sine_f32(sr, 4096, center_hz, 0.7);
        analyzer.push_f32(&mono, 1);
        analyzer.step_into(1.0 / 60.0, &mut buf);
        assert_eq!(
            argmax(&buf.bands),
            target_band,
            "sr={sr} center={center_hz:.1} Hz bands={:?}",
            buf.bands
        );
        assert_eq!(buf.sample_rate, sr);

        // Stereo identical channels match mono spectrum and RMS.
        let mut stereo = Vec::with_capacity(mono.len() * 2);
        for &s in &mono {
            stereo.push(s);
            stereo.push(s);
        }
        let mut buf_stereo = LevelBuffer::new(cfg.band_count);
        analyzer.reset();
        analyzer.push_f32(&stereo, 2);
        analyzer.step_into(1.0 / 60.0, &mut buf_stereo);
        assert_eq!(argmax(&buf_stereo.bands), target_band);
        assert!((buf_stereo.raw_level - buf.raw_level).abs() < 1e-3);
    }

    // Stereo single-channel clipping must still set `clipped == true` even when R channel is 0.
    let mut analyzer = AudioAnalyzer::new(AnalyzerConfig::default());
    let mut buf = LevelBuffer::new(32);
    let interleaved = [1.0f32, 0.0, -1.0, 0.0, 0.5, 0.0, 0.0, 0.0];
    analyzer.push_f32(&interleaved, 2);
    analyzer.step_into(1.0 / 60.0, &mut buf);
    assert!(buf.clipped, "left-only clipping in stereo must flag clipped");
    assert!(buf.raw_peak >= 0.999);
}

#[test]
fn steady_state_analyzer_ring_and_feed_allocate_zero() {
    let cfg = AnalyzerConfig {
        sample_rate: 48_000,
        fft_size: 1024,
        band_count: 32,
        ..AnalyzerConfig::default()
    };
    let mut meter = AudioLevelMeter::new(cfg);
    let reader = meter.reader();
    let mut ring = Arc::new(PcmSampleRing::new(48_000, 2, 4096));
    let mut view_buf = LevelBuffer::new(cfg.band_count);

    let chunk = sine_f32(48_000, 512, 1_000.0, 0.5);
    let pcm16_bytes: Vec<u8> = chunk
        .iter()
        .flat_map(|&s| ((s * 32_767.0) as i16).to_le_bytes())
        .collect();

    // Warm one cycle before counting allocations.
    ring.push_f32(&chunk, 1);
    meter.tick(&mut ring, 1.0 / 60.0);
    reader.read_into(&mut view_buf);

    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            ring.push_f32(&chunk, 1);
            let active = meter.tick(&mut ring, 1.0 / 60.0);
            assert!(active);
            let seq = reader.read_into(&mut view_buf);
            assert!(seq > 0);
            meter.analyzer_mut().push_pcm16_le(&pcm16_bytes, 1);
            meter.analyzer_mut().step_into(1.0 / 60.0, &mut view_buf);
        }
    });
    assert_eq!(allocs, 0, "steady-state metering + FFT + band read must allocate 0 bytes");
}
