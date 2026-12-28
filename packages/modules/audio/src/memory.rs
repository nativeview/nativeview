//! Deterministic headless `MemoryAudio` provider for unit tests and headless sessions.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;

use crate::spec::{
    AudioAsyncBackend, AudioBackend, AudioCapabilities, AudioFormat, CaptureConfig, CapturedAudio,
    MeterReading, NowPlayingMetadata, PlaybackState, PlaybackStatus, RemoteCommandEvent,
    SpeechConfig, SpeechResult,
};
use crate::waveform::{compute_rms_peak_i16, decode_wav_slice};
use crate::{is_valid_playback_rate, is_valid_volume};

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;
type RemoteListener = Arc<dyn Fn(&RemoteCommandEvent) + Send + Sync>;
type MeterListener = Arc<dyn Fn(&MeterReading) + Send + Sync>;
type SpeechListener = Arc<dyn Fn(&SpeechResult) + Send + Sync>;

struct Clip {
    duration_ms: u32,
    position_ms: u32,
    rate: f32,
    volume: f32,
    state: PlaybackState,
    looping: bool,
}

struct CaptureSession {
    sample_rate: u32,
    channels: u8,
    pcm_bytes: Vec<u8>,
    duration_ms: u32,
}

struct State {
    capabilities: AudioCapabilities,
    next_clip_id: u32,
    clips: BTreeMap<u32, Clip>,
    now_playing: Option<NowPlayingMetadata>,
    capture: Option<CaptureSession>,
    speech_active: Option<SpeechConfig>,
    remote_listeners: Arc<Vec<RemoteListener>>,
    meter_listeners: Arc<Vec<MeterListener>>,
    speech_listeners: Arc<Vec<SpeechListener>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            capabilities: AudioCapabilities {
                playback: true,
                rate_control: true,
                now_playing: true,
                mic_capture: true,
                speech_to_text: false,
            },
            next_clip_id: 1,
            clips: BTreeMap::new(),
            now_playing: None,
            capture: None,
            speech_active: None,
            remote_listeners: Arc::new(Vec::new()),
            meter_listeners: Arc::new(Vec::new()),
            speech_listeners: Arc::new(Vec::new()),
        }
    }
}

/// Deterministic headless audio provider.
///
/// Validates playback rates, volumes, WAV headers, and state transitions identically to native
/// leaves. Speech recognition is off by default (`speech_to_text = false`) until a test opts in
/// and injects transcripts explicitly.
#[derive(Default)]
pub struct MemoryAudio(Mutex<State>);

impl MemoryAudio {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Configures the reported capability matrix (e.g. enabling Speech-to-Text in tests).
    pub fn set_capabilities(&self, capabilities: AudioCapabilities) {
        self.state().capabilities = capabilities;
    }

    /// Returns the currently published OS Now Playing metadata, if any.
    #[must_use]
    pub fn now_playing(&self) -> Option<NowPlayingMetadata> {
        self.state().now_playing.clone()
    }

    /// Subscribes to lockscreen / MediaSession remote commands.
    pub fn on_remote_command(&self, f: impl Fn(&RemoteCommandEvent) + Send + Sync + 'static) {
        let mut s = self.state();
        Arc::make_mut(&mut s.remote_listeners).push(Arc::new(f));
    }

    /// Subscribes to microphone RMS meter readings.
    pub fn on_capture_meter(&self, f: impl Fn(&MeterReading) + Send + Sync + 'static) {
        let mut s = self.state();
        Arc::make_mut(&mut s.meter_listeners).push(Arc::new(f));
    }

    /// Subscribes to speech recognition results.
    pub fn on_speech_result(&self, f: impl Fn(&SpeechResult) + Send + Sync + 'static) {
        let mut s = self.state();
        Arc::make_mut(&mut s.speech_listeners).push(Arc::new(f));
    }

    /// Simulates a lockscreen / MediaSession command arriving from the OS.
    pub fn emit_remote_command(&self, event: RemoteCommandEvent) {
        let listeners = self.state().remote_listeners.clone();
        for l in listeners.iter() {
            l(&event);
        }
    }

    /// Pushes deterministic 16-bit PCM frames into the active capture session, computing real
    /// RMS/peak levels and emitting a [`MeterReading`].
    pub fn push_capture_pcm16(&self, samples: &[i16]) -> Result<MeterReading, NvModStatus> {
        let (reading, listeners) = {
            let mut s = self.state();
            let Some(cap) = s.capture.as_mut() else {
                return Err(NvModStatus::InvalidArg);
            };
            for &sample in samples {
                cap.pcm_bytes.extend_from_slice(&sample.to_le_bytes());
            }
            let bytes_per_frame = usize::from(cap.channels).max(1) * 2;
            let frames = cap.pcm_bytes.len() / bytes_per_frame;
            cap.duration_ms = ((frames as u64).saturating_mul(1000) / u64::from(cap.sample_rate))
                .min(u64::from(u32::MAX)) as u32;
            let (rms, peak, clipped) = compute_rms_peak_i16(samples);
            let reading = MeterReading {
                rms,
                peak,
                duration_ms: cap.duration_ms,
                clipped,
                reserved0: 0,
                reserved1: 0,
            };
            (reading, s.meter_listeners.clone())
        };
        for l in listeners.iter() {
            l(&reading);
        }
        Ok(reading)
    }

    /// Injects a speech recognition result while a speech session is active.
    pub fn emit_speech_result(&self, result: SpeechResult) -> Result<(), NvModStatus> {
        let listeners = {
            let mut s = self.state();
            if s.speech_active.is_none() {
                return Err(NvModStatus::InvalidArg);
            }
            if result.is_final {
                s.speech_active = None;
            }
            s.speech_listeners.clone()
        };
        for l in listeners.iter() {
            l(&result);
        }
        Ok(())
    }

    /// Advances playback time for all currently playing clips by `elapsed_ms` (scaled by `rate`).
    pub fn advance_playback_ms(&self, elapsed_ms: u32) {
        let mut s = self.state();
        for clip in s.clips.values_mut() {
            if clip.state != PlaybackState::Playing {
                continue;
            }
            let delta = ((f64::from(elapsed_ms) * f64::from(clip.rate)).round() as u64)
                .min(u64::from(u32::MAX)) as u32;
            let next = clip.position_ms.saturating_add(delta);
            if clip.duration_ms == 0 {
                clip.position_ms = next;
            } else if next >= clip.duration_ms {
                if clip.looping {
                    clip.position_ms = next % clip.duration_ms;
                } else {
                    clip.position_ms = clip.duration_ms;
                    clip.state = PlaybackState::Ended;
                }
            } else {
                clip.position_ms = next;
            }
        }
    }
}

impl AudioBackend for MemoryAudio {
    fn capabilities(&self) -> Result<AudioCapabilities, NvModStatus> {
        Ok(self.state().capabilities)
    }

    fn load_clip(&self, data: &[u8], format: AudioFormat) -> Result<u32, NvModStatus> {
        if data.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let duration_ms = match format {
            AudioFormat::Wav | AudioFormat::Auto if data.len() >= 12 && &data[0..4] == b"RIFF" => {
                decode_wav_slice(data)
                    .map(|view| view.duration_ms.0)
                    .map_err(|_| NvModStatus::Codec)?
            }
            AudioFormat::Wav => return Err(NvModStatus::Codec),
            AudioFormat::PcmI16 => {
                if data.len() % 2 != 0 {
                    return Err(NvModStatus::Codec);
                }
                let frames = (data.len() / 2) as u64;
                ((frames.saturating_mul(1000)) / 48_000).min(u64::from(u32::MAX)) as u32
            }
            AudioFormat::PcmF32 => {
                if data.len() % 4 != 0 {
                    return Err(NvModStatus::Codec);
                }
                let frames = (data.len() / 4) as u64;
                ((frames.saturating_mul(1000)) / 48_000).min(u64::from(u32::MAX)) as u32
            }
            _ => 1_000,
        };
        let mut s = self.state();
        if !s.capabilities.playback {
            return Err(NvModStatus::Unsupported);
        }
        let id = s.next_clip_id;
        s.next_clip_id = s.next_clip_id.wrapping_add(1).max(1);
        s.clips.insert(
            id,
            Clip {
                duration_ms,
                position_ms: 0,
                rate: 1.0,
                volume: 1.0,
                state: PlaybackState::Idle,
                looping: false,
            },
        );
        Ok(id)
    }

    fn unload_clip(&self, clip_id: u32) -> Result<(), NvModStatus> {
        self.state()
            .clips
            .remove(&clip_id)
            .map(|_| ())
            .ok_or(NvModStatus::NotFound)
    }

    fn play(&self, clip_id: u32, volume: f32, rate: f32, looping: bool) -> Result<(), NvModStatus> {
        if !is_valid_volume(volume) || !is_valid_playback_rate(rate) {
            return Err(NvModStatus::InvalidArg);
        }
        let mut s = self.state();
        if !s.capabilities.playback {
            return Err(NvModStatus::Unsupported);
        }
        if (rate - 1.0).abs() > f32::EPSILON && !s.capabilities.rate_control {
            return Err(NvModStatus::Unsupported);
        }
        let clip = s.clips.get_mut(&clip_id).ok_or(NvModStatus::NotFound)?;
        if clip.state == PlaybackState::Ended {
            clip.position_ms = 0;
        }
        clip.volume = volume;
        clip.rate = rate;
        clip.looping = looping;
        clip.state = PlaybackState::Playing;
        Ok(())
    }

    fn pause(&self, clip_id: u32) -> Result<(), NvModStatus> {
        let mut s = self.state();
        let clip = s.clips.get_mut(&clip_id).ok_or(NvModStatus::NotFound)?;
        if clip.state == PlaybackState::Playing {
            clip.state = PlaybackState::Paused;
        }
        Ok(())
    }

    fn stop(&self, clip_id: u32) -> Result<(), NvModStatus> {
        let mut s = self.state();
        let clip = s.clips.get_mut(&clip_id).ok_or(NvModStatus::NotFound)?;
        clip.position_ms = 0;
        clip.state = PlaybackState::Stopped;
        Ok(())
    }

    fn seek(&self, clip_id: u32, position_ms: u32) -> Result<(), NvModStatus> {
        let mut s = self.state();
        let clip = s.clips.get_mut(&clip_id).ok_or(NvModStatus::NotFound)?;
        clip.position_ms = if clip.duration_ms > 0 {
            position_ms.min(clip.duration_ms)
        } else {
            position_ms
        };
        if clip.state == PlaybackState::Ended && clip.position_ms < clip.duration_ms {
            clip.state = PlaybackState::Paused;
        }
        Ok(())
    }

    fn set_rate(&self, clip_id: u32, rate: f32) -> Result<(), NvModStatus> {
        if !is_valid_playback_rate(rate) {
            return Err(NvModStatus::InvalidArg);
        }
        let mut s = self.state();
        if !s.capabilities.rate_control {
            return Err(NvModStatus::Unsupported);
        }
        let clip = s.clips.get_mut(&clip_id).ok_or(NvModStatus::NotFound)?;
        clip.rate = rate;
        Ok(())
    }

    fn set_volume(&self, clip_id: u32, volume: f32) -> Result<(), NvModStatus> {
        if !is_valid_volume(volume) {
            return Err(NvModStatus::InvalidArg);
        }
        let mut s = self.state();
        let clip = s.clips.get_mut(&clip_id).ok_or(NvModStatus::NotFound)?;
        clip.volume = volume;
        Ok(())
    }

    fn playback_status(&self, clip_id: u32) -> Result<PlaybackStatus, NvModStatus> {
        let s = self.state();
        let clip = s.clips.get(&clip_id).ok_or(NvModStatus::NotFound)?;
        Ok(PlaybackStatus {
            clip_id,
            position_ms: clip.position_ms,
            duration_ms: clip.duration_ms,
            rate: clip.rate,
            volume: clip.volume,
            state: clip.state,
            looping: clip.looping,
            reserved: 0,
        })
    }

    fn set_now_playing(&self, metadata: NowPlayingMetadata) -> Result<(), NvModStatus> {
        if metadata.title.trim().is_empty()
            || !metadata.rate.is_finite()
            || metadata.rate < 0.0
        {
            return Err(NvModStatus::InvalidArg);
        }
        let mut s = self.state();
        if !s.capabilities.now_playing {
            return Err(NvModStatus::Unsupported);
        }
        s.now_playing = Some(metadata);
        Ok(())
    }

    fn clear_now_playing(&self) -> Result<(), NvModStatus> {
        let mut s = self.state();
        if !s.capabilities.now_playing {
            return Err(NvModStatus::Unsupported);
        }
        s.now_playing = None;
        Ok(())
    }

    fn stop_speech(&self) -> Result<(), NvModStatus> {
        self.state().speech_active = None;
        Ok(())
    }
}

impl AudioAsyncBackend for MemoryAudio {
    fn start_capture(&self, config: CaptureConfig, done: Done<()>) -> Option<u64> {
        let channels = config.channels;
        if !(1..=2).contains(&channels) {
            done(Err(NvModStatus::InvalidArg));
            return None;
        }
        let sample_rate = if config.sample_rate == 0 {
            16_000
        } else {
            config.sample_rate
        };
        if !(8_000..=192_000).contains(&sample_rate) {
            done(Err(NvModStatus::InvalidArg));
            return None;
        }
        let mut s = self.state();
        if !s.capabilities.mic_capture {
            drop(s);
            done(Err(NvModStatus::Unsupported));
            return None;
        }
        if s.capture.is_some() {
            drop(s);
            done(Err(NvModStatus::InvalidArg));
            return None;
        }
        s.capture = Some(CaptureSession {
            sample_rate,
            channels,
            pcm_bytes: Vec::new(),
            duration_ms: 0,
        });
        drop(s);
        done(Ok(()));
        None
    }

    fn stop_capture(&self, done: Done<CapturedAudio>) -> Option<u64> {
        let session = self.state().capture.take();
        match session {
            Some(cap) => done(Ok(CapturedAudio {
                format: AudioFormat::PcmI16,
                sample_rate: cap.sample_rate,
                channels: cap.channels,
                duration_ms: cap.duration_ms,
                data: cap.pcm_bytes,
            })),
            None => done(Err(NvModStatus::InvalidArg)),
        }
        None
    }

    fn start_speech(&self, config: SpeechConfig, done: Done<()>) -> Option<u64> {
        let mut s = self.state();
        if !s.capabilities.speech_to_text {
            drop(s);
            done(Err(NvModStatus::Unsupported));
            return None;
        }
        if s.speech_active.is_some() {
            drop(s);
            done(Err(NvModStatus::InvalidArg));
            return None;
        }
        s.speech_active = Some(config);
        drop(s);
        done(Ok(()));
        None
    }

    fn cancel(&self, _id: u64) {}
}
