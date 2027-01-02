#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use nativeview_audio::{
        AnalyzerConfig, AudioAnalyzer, LevelBuffer, RealFft, WaveformPeak, extract_peaks_f32_into,
        extract_peaks_pcm16_le_into,
    };
    use std::hint::black_box;

    // 2 seconds of 48 kHz mono PCM.
    let pcm_f32: Vec<f32> = (0..96_000)
        .map(|i| ((i as f32) * 0.057_595_86).sin() * 0.8)
        .collect();
    let pcm_i16_bytes: Vec<u8> = pcm_f32
        .iter()
        .flat_map(|&s| ((s * 32_767.0) as i16).to_le_bytes())
        .collect();
    let mut peaks = [WaveformPeak::default(); 128];

    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("audio/waveform_peaks_f32_96k_to_128", |b| {
        b.iter(|| {
            let n = extract_peaks_f32_into(black_box(&pcm_f32), 1, black_box(&mut peaks))
                .expect("valid channel count");
            black_box(n);
        })
    });
    group.bench_function("audio/waveform_peaks_pcm16le_96k_to_128", |b| {
        b.iter(|| {
            let n =
                extract_peaks_pcm16_le_into(black_box(&pcm_i16_bytes), 1, black_box(&mut peaks))
                    .expect("valid channel count");
            black_box(n);
        })
    });

    // Real-to-complex radix-2 FFT and full 32-band logarithmic analyzer step.
    let mut fft1024 = RealFft::new(1024);
    let mut mags1024 = vec![0.0f32; fft1024.bin_count()];
    group.bench_function("audio/real_fft_1024_hann", |b| {
        b.iter(|| {
            fft1024.magnitudes_into(black_box(&pcm_f32[..1024]), black_box(&mut mags1024));
            black_box(mags1024[16]);
        })
    });

    let mut fft2048 = RealFft::new(2048);
    let mut mags2048 = vec![0.0f32; fft2048.bin_count()];
    group.bench_function("audio/real_fft_2048_hann", |b| {
        b.iter(|| {
            fft2048.magnitudes_into(black_box(&pcm_f32[..2048]), black_box(&mut mags2048));
            black_box(mags2048[16]);
        })
    });

    let mut analyzer = AudioAnalyzer::new(AnalyzerConfig {
        sample_rate: 48_000,
        fft_size: 1024,
        band_count: 32,
        ..AnalyzerConfig::default()
    });
    let mut level_buf = LevelBuffer::new(32);
    group.bench_function("audio/analyzer_push_512_step_32bands", |b| {
        b.iter(|| {
            analyzer.push_f32(black_box(&pcm_f32[..512]), 1);
            analyzer.step_into(1.0 / 60.0, black_box(&mut level_buf));
            black_box(level_buf.level);
        })
    });

    group.final_summary();
}
