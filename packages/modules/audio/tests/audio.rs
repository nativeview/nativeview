use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_audio::*;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn sine_pcm16(sample_rate: u32, duration_ms: u32, freq_hz: f32, amp: f32) -> Vec<i16> {
    let frames = ((u64::from(sample_rate) * u64::from(duration_ms)) / 1000) as usize;
    (0..frames)
        .map(|i| {
            let t = (i as f32) / (sample_rate as f32);
            let v = (2.0 * std::f32::consts::PI * freq_hz * t).sin() * amp;
            (v.clamp(-1.0, 1.0) * 32_767.0) as i16
        })
        .collect()
}

#[test]
fn playback_scrub_rate_presets_and_now_playing_lifecycle() {
    let host = Arc::new(MemoryAudio::default());
    let ops = box_audio_host_ops(host.clone());
    let client =
        DirectAudioClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("direct audio client");

    let caps = client.capabilities().expect("capabilities");
    assert!(caps.playback && caps.rate_control && caps.now_playing && caps.mic_capture);
    assert!(!caps.speech_to_text);

    let samples = sine_pcm16(16_000, 2_000, 440.0, 0.5);
    let wav = encode_wav_pcm16(&samples, 16_000, 1);
    let clip = client.load_clip(wav, AudioFormat::Wav).expect("load wav");
    assert!(clip > 0);

    // Invalid volume or rate rejected cleanly.
    assert_eq!(client.play(clip, 1.5, 1.0, false), Err(NvModStatus::InvalidArg));
    assert_eq!(client.play(clip, 0.8, 0.1, false), Err(NvModStatus::InvalidArg));
    assert_eq!(client.set_rate(clip, f32::NAN), Err(NvModStatus::InvalidArg));

    client.play(clip, 0.8, 1.0, false).expect("play 1x");
    host.advance_playback_ms(500);
    assert_eq!(client.playback_status(clip).expect("status").position_ms, 500);

    // Scrubbable 1.5x and 2.0x playback rates.
    client.set_rate(clip, 1.5).expect("1.5x");
    host.advance_playback_ms(400);
    assert_eq!(client.playback_status(clip).expect("status").position_ms, 1_100);

    client.set_rate(clip, 2.0).expect("2.0x");
    client.seek(clip, 1_500).expect("seek");
    host.advance_playback_ms(300);
    let ended = client.playback_status(clip).expect("ended");
    assert_eq!(ended.position_ms, 2_000);
    assert_eq!(ended.state, PlaybackState::Ended);

    // Now Playing metadata & remote command dispatch.
    let commands = Arc::new(Mutex::new(Vec::new()));
    let cmd_sink = commands.clone();
    host.on_remote_command(move |ev| cmd_sink.lock().expect("lock").push(*ev));
    client
        .set_now_playing(NowPlayingMetadata {
            title: "Voice Note".into(),
            artist: "Ada".into(),
            album: "Inbox".into(),
            artwork_url: String::new(),
            duration_ms: 2_000,
            elapsed_ms: 1_500,
            rate: 1.5,
            playing: true,
        })
        .expect("now playing");
    assert_eq!(host.now_playing().expect("stored").title, "Voice Note");
    host.emit_remote_command(RemoteCommandEvent {
        position_ms: 750,
        command: RemoteCommand::SeekTo,
        has_position: true,
        reserved: 0,
    });
    assert_eq!(commands.lock().expect("lock").len(), 1);
    client.clear_now_playing().expect("clear");
    assert!(host.now_playing().is_none());

    client.unload_clip(clip).expect("unload");
    assert_eq!(client.playback_status(clip), Err(NvModStatus::NotFound));
}

#[test]
fn mic_capture_rms_metering_and_offline_waveform_extraction() {
    let host = Arc::new(MemoryAudio::default());
    let meters = Arc::new(Mutex::new(Vec::new()));
    let sink = meters.clone();
    host.on_capture_meter(move |m| sink.lock().expect("lock").push(*m));

    let started = Arc::new(Mutex::new(None));
    let s_out = started.clone();
    host.start_capture(
        CaptureConfig {
            sample_rate: 16_000,
            channels: 1,
            meter_interval_ms: 50,
        },
        Box::new(move |r| *s_out.lock().expect("lock") = Some(r)),
    );
    assert_eq!(*started.lock().expect("lock"), Some(Ok(())));

    let tone = sine_pcm16(16_000, 500, 440.0, 0.5);
    let reading = host.push_capture_pcm16(&tone).expect("push");
    assert!((reading.rms - 0.3535).abs() < 0.02, "rms={}", reading.rms);
    assert!((reading.peak - 0.5).abs() < 0.02, "peak={}", reading.peak);
    assert!(!reading.clipped);
    assert_eq!(reading.duration_ms, 500);
    assert_eq!(meters.lock().expect("lock").len(), 1);

    let captured = Arc::new(Mutex::new(None));
    let c_out = captured.clone();
    host.stop_capture(Box::new(move |r| *c_out.lock().expect("lock") = Some(r)));
    let audio = captured
        .lock()
        .expect("lock")
        .take()
        .expect("completed")
        .expect("captured");
    assert_eq!(audio.format, AudioFormat::PcmI16);
    assert_eq!(audio.duration_ms, 500);

    // Zero-alloc waveform peak extraction directly over captured PCM bytes.
    let mut peaks = [WaveformPeak::default(); 32];
    let (res, allocs) = count_allocs(|| extract_peaks_pcm16_le_into(&audio.data, 1, &mut peaks));
    assert_eq!(res, Ok(32));
    assert_eq!(allocs, 0);
    for p in peaks {
        assert!(p.min <= 0.0 && p.max >= 0.0 && p.rms > 0.2);
    }
}

#[test]
fn speech_to_text_honest_unsupported_by_default_and_explicit_transcripts() {
    let host = Arc::new(MemoryAudio::default());
    let outcome = Arc::new(Mutex::new(None));
    let out = outcome.clone();
    host.start_speech(
        SpeechConfig {
            locale: "en-US".into(),
            interim_results: true,
            on_device_only: true,
        },
        Box::new(move |r| *out.lock().expect("lock") = Some(r)),
    );
    assert_eq!(*outcome.lock().expect("lock"), Some(Err(NvModStatus::Unsupported)));

    // When enabled explicitly, delivers transcripts in order.
    let mut caps = host.capabilities().expect("caps");
    caps.speech_to_text = true;
    host.set_capabilities(caps);
    let transcripts = Arc::new(Mutex::new(Vec::new()));
    let t_sink = transcripts.clone();
    host.on_speech_result(move |r| t_sink.lock().expect("lock").push(r.transcript.clone()));

    let ok = Arc::new(Mutex::new(None));
    let ok_out = ok.clone();
    host.start_speech(
        SpeechConfig {
            locale: "en-US".into(),
            interim_results: true,
            on_device_only: false,
        },
        Box::new(move |r| *ok_out.lock().expect("lock") = Some(r)),
    );
    assert_eq!(*ok.lock().expect("lock"), Some(Ok(())));
    host.emit_speech_result(SpeechResult {
        transcript: "hello".into(),
        confidence: 0.7,
        is_final: false,
        status: SpeechStatus::Listening,
    })
    .expect("interim");
    host.emit_speech_result(SpeechResult {
        transcript: "hello world".into(),
        confidence: 0.96,
        is_final: true,
        status: SpeechStatus::Final,
    })
    .expect("final");
    assert_eq!(*transcripts.lock().expect("lock"), vec!["hello", "hello world"]);
}

#[test]
fn wav_zero_copy_slice_and_external_pcm_handoff_and_fuzz_safety() {
    let samples = sine_pcm16(48_000, 100, 1_000.0, 0.9);
    let wav = encode_wav_pcm16(&samples, 48_000, 1);

    // Zero-alloc WAV slice decode + pointer identity proves zero copy.
    let (view, allocs) = count_allocs(|| decode_wav_slice(&wav));
    let view = view.expect("valid wav");
    assert_eq!(allocs, 0);
    assert_eq!(view.sample_rate, 48_000);
    assert_eq!(view.duration_ms.0, 100);
    assert_eq!(view.pcm_bytes.as_ptr(), wav[44..].as_ptr());

    // Zero-copy external PCM buffer handoff invokes release callback exactly once.
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn release_buf(_ptr: *mut u8, len: usize, ctx: *mut c_void) {
        if !ctx.is_null() {
            // SAFETY: `ctx` points to the static `AtomicUsize` below.
            let counter = unsafe { &*(ctx as *const AtomicUsize) };
            counter.fetch_add(len, Ordering::Relaxed);
        }
    }
    let mut backing = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
    let expected_ptr = backing.as_ptr();
    let (_, handoff_allocs) = count_allocs(|| {
        // SAFETY: `backing` outlives `buf`, and `release_buf` only increments `DROPS`.
        let buf = unsafe {
            OwnedPcmBuffer::from_external(
                backing.as_mut_ptr(),
                backing.len(),
                release_buf,
                (&raw const DROPS as *const AtomicUsize) as *mut c_void,
            )
        };
        assert_eq!(buf.as_bytes().as_ptr(), expected_ptr);
        assert_eq!(buf.len(), 8);
    });
    assert_eq!(handoff_allocs, 0);
    assert_eq!(DROPS.load(Ordering::Relaxed), 8);

    // Fuzz-safety: truncated / malformed WAV inputs never panic.
    for cut in 0..wav.len().min(60) {
        let _ = decode_wav_slice(&wav[..cut]);
    }
    let bad_chunks: &[&[u8]] = &[
        b"",
        b"RIFF\xff\xff\xff\xffWAVEfmt \xff\xff\xff\xff",
        b"RIFF\x24\x00\x00\x00WAVEdata\xff\xff\xff\xff",
    ];
    for &bad in bad_chunks {
        assert!(decode_wav_slice(bad).is_err());
    }
}

#[test]
fn wav_decoder_handles_data_chunk_before_fmt_chunk() {
    let samples = sine_pcm16(16_000, 100, 440.0, 0.5);
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32 + data_bytes;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    // Emit `data` BEFORE `fmt ` (legal RIFF/WAVE ordering).
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    let data_off = wav.len();
    for &s in &samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&32_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());

    let (view, allocs) = count_allocs(|| decode_wav_slice(&wav));
    let view = view.expect("data-before-fmt wav");
    assert_eq!(allocs, 0);
    assert_eq!(view.sample_rate, 16_000);
    assert_eq!(view.channels, 1);
    assert_eq!(view.duration_ms.0, 100);
    assert_eq!(view.pcm_bytes.as_ptr(), wav[data_off..].as_ptr());
}

#[test]
fn direct_status_read_allocates_nothing_in_steady_state() {
    let host = Arc::new(MemoryAudio::default());
    let ops = box_audio_host_ops(host);
    let client =
        DirectAudioClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("direct client");
    let wav = encode_wav_pcm16(&sine_pcm16(16_000, 250, 440.0, 0.5), 16_000, 1);
    let clip = client.load_clip(wav, AudioFormat::Wav).expect("load");
    let (_, allocs) = count_allocs(|| {
        for _ in 0..128 {
            let caps = std::hint::black_box(client.capabilities()).expect("caps");
            assert!(caps.playback);
            let status = std::hint::black_box(client.playback_status(clip)).expect("status");
            assert_eq!(status.clip_id, clip);
        }
    });
    assert_eq!(allocs, 0);
}
