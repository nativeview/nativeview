#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use nativeview_audio::{WaveformPeak, extract_peaks_f32_into, extract_peaks_pcm16_le_into};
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
    group.final_summary();
}
