//! `module-audio`: synthesize a 3-note chime WAV in pure Rust, extract real waveform peaks with
//! `extract_peaks_i16`, and play/pause/stop at `1.0×`, `1.5×`, or `2.0×` via `DirectAudioClient`.

use nativeview_audio::PLAYBACK_RATE_PRESETS;
use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify, NvModStatus};
use nativeview_app::try_use_direct_host;
use nativeview_audio::{
    AudioFormat, DirectAudioClient, PlaybackState, encode_wav_pcm16, extract_peaks_i16,
};
use nativeview_reactive::{LocalSignal, create_effect, on_cleanup};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, FlexWrap};
use nativeview_ui::{Button, ButtonSize, use_theme};
use nativeview_view::{AnyView, AriaProps, View, component, view};

const SAMPLE_RATE: u32 = 16_000;
const BAR_COUNT: usize = 24;

fn describe_audio_error(status: NvModStatus) -> &'static str {
    match status {
        NvModStatus::Unsupported => "audio playback is unsupported here",
        NvModStatus::InvalidArg => "invalid playback setting",
        NvModStatus::Codec => "audio clip could not be decoded",
        _ => "audio host error",
    }
}

fn synth_chime_samples() -> Vec<i16> {
    // Three rising sine notes (C5, E5, G5) with smooth attack/decay envelopes (~1.25 s).
    let notes = [
        (523.25_f32, 0.02_f32, 0.72_f32),
        (659.25, 0.34, 0.88),
        (783.99, 0.66, 1.0),
    ];
    let total = (SAMPLE_RATE as f32 * 1.25) as usize;
    let mut pcm = vec![0_i16; total];
    for (idx, slot) in pcm.iter_mut().enumerate() {
        let t = idx as f32 / SAMPLE_RATE as f32;
        let mut mix = 0.0_f32;
        for &(freq, start, gain) in &notes {
            if t >= start {
                let dt = t - start;
                let env = (dt * 45.0).min(1.0) * (-dt * 3.8).exp();
                mix += (2.0 * std::f32::consts::PI * freq * dt).sin() * env * gain * 0.62;
            }
        }
        *slot = (mix.clamp(-1.0, 1.0) * 30_000.0) as i16;
    }
    pcm
}

#[component]
pub fn VoiceChimePlayer(rate: LocalSignal<f32>) -> impl View {
    let pcm = synth_chime_samples();
    let duration_ms = (pcm.len() as u32 * 1000) / SAMPLE_RATE;
    let peaks = extract_peaks_i16(&pcm, 1, BAR_COUNT).unwrap_or_default();
    let wav = encode_wav_pcm16(&pcm, SAMPLE_RATE, 1);
    let clip_id = LocalSignal::new(None::<u32>);
    let playing = LocalSignal::new(false);
    let status = LocalSignal::new("Press Play to hear the chime".to_owned());

    create_effect(move || {
        let speed = rate.get();
        if let Some(id) = clip_id.peek()
            && playing.peek()
            && let Some(host) = try_use_direct_host()
            && let Some(client) = host.client::<DirectAudioClient>()
        {
            if client.playback_status(id).is_ok_and(|s| s.state == PlaybackState::Playing) {
                match client.set_rate(id, speed) {
                    Ok(()) => status.set(format!("Playing at {speed:.1}× ({duration_ms} ms WAV)")),
                    Err(err) => status.set(format!("Could not change speed: {}.", describe_audio_error(err))),
                }
            } else {
                playing.set(false);
                status.set("Stopped".to_owned());
            }
        }
    });

    on_cleanup(move || {
        if let Some(id) = clip_id.peek()
            && let Some(host) = try_use_direct_host()
            && let Some(client) = host.client::<DirectAudioClient>()
        {
            let _ = client.stop(id);
            let _ = client.unload_clip(id);
        }
    });

    let toggle_play = move |()| {
        let Some(host) = try_use_direct_host() else {
            status.set("Audio host is unavailable here.".to_owned());
            return;
        };
        let Some(client) = host.client::<DirectAudioClient>() else {
            status.set("Audio host is unavailable here.".to_owned());
            return;
        };
        let id = match clip_id.peek() {
            Some(existing) => existing,
            None => match client.load_clip(wav.clone(), AudioFormat::Wav) {
                Ok(id) => {
                    clip_id.set(Some(id));
                    id
                }
                Err(err) => {
                    status.set(format!("Could not load clip: {}.", describe_audio_error(err)));
                    return;
                }
            },
        };
        let still_playing = playing.peek()
            && client
                .playback_status(id)
                .is_ok_and(|s| s.state == PlaybackState::Playing);
        let speed = rate.peek();
        if still_playing {
            let _ = client.stop(id);
            playing.set(false);
            status.set("Stopped".to_owned());
        } else if let Err(err) = client.play(id, 0.85, speed, true) {
            playing.set(false);
            status.set(format!("Playback failed: {}.", describe_audio_error(err)));
        } else {
            playing.set(true);
            status.set(format!("Playing at {speed:.1}× ({duration_ms} ms WAV)"));
        }
    };

    let max_rms = peaks.iter().map(|p| p.rms).fold(0.01_f32, f32::max);
    let bars: Vec<AnyView> = peaks
        .iter()
        .enumerate()
        .map(|(i, peak)| {
            let h = 6.0 + (peak.rms / max_rms) * 36.0;
            AnyView::new(view! {
                Node(
                    test_id: format!("audio-bar-{i}"),
                    aria: AriaProps::new().hidden(true),
                    style: move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .height_px(h)
                            .radius(3.0)
                            .background(if playing.get() {
                                t.status.accent.solid
                            } else {
                                t.border.strong
                            })
                    },
                )
            })
        })
        .collect();

    view! {
        Node(style: TypedStyle::col().width_px(320.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "audio-waveform",
                aria: AriaProps::new().role(AriaRole::Image).label("Synthesized 3-note chime waveform"),
                style: move || {
                    let t = use_theme();
                    TypedStyle::row()
                        .height_px(64.0)
                        .padding_xy(12.0, 10.0)
                        .align_items(FlexAlign::Center)
                        .gap(3.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                },
            ) {
                {bars}
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: move || if playing.get() { "Stop" } else { "Play chime" },
                    test_id: "audio-play",
                    size: ButtonSize::Sm,
                    on_press: toggle_play,
                )
                Text(
                    move || status.get(),
                    test_id: "audio-status",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || TypedStyle::new().font_size(12.5).tabular_nums().color(use_theme().text.secondary),
                )
            }
        }
    }
}
// endregion: demo

const RATES: [(f32, &str, &str); 3] = [
    (PLAYBACK_RATE_PRESETS[0], "1x", "1.0×"),
    (PLAYBACK_RATE_PRESETS[1], "1.5x", "1.5×"),
    (PLAYBACK_RATE_PRESETS[2], "2x", "2.0×"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("audio.rs"), "demo")
}

#[component]
pub fn ModuleAudioDemo() -> impl View {
    let rate = LocalSignal::new(1.0_f32);
    DemoPanel::new("pg-mod-audio-root")
        .control(demo_choice(
            "pg-mod-audio-rate",
            "Speed",
            &RATES,
            move || rate.get(),
            move |r| rate.set(r),
        ))
        .demo(VoiceChimePlayer::new(rate))
        .build()
}
