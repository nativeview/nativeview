//! Cross-platform video playback for Native View Engine.
//!
//! `nativeview-video` splits playback into a synchronous control plane ([`DirectVideoClient`],
//! [`VideoBackend`], [`MemoryVideo`]) for session lifecycle, seeking, audio/rate controls, and
//! push events ([`VideoEvent`]), and a slim presentation table ([`VideoPlayer`]) that binds a live
//! `session_id` to a layout node with aspect fit ([`VideoResizeMode`]), texture sampling
//! ([`ImageSampling`]), poster, and SSR bootstrap fields. Single-source media URI and parameter
//! validation live in [`policy`].
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_abi::{NvModStatus, SurfaceId, SurfaceToken};
//! use nativeview_video::{MemoryVideo, VideoBackend, VideoPlaybackState, VideoPlayerConfig};
//!
//! fn main() -> Result<(), NvModStatus> {
//!     let backend = MemoryVideo::new();
//!     let surface = SurfaceToken::new(SurfaceId::new(1, 0), 1);
//!
//!     let sid = backend.create_session(
//!         surface,
//!         VideoPlayerConfig {
//!             source_uri: "https://cdn.example.com/clip.mp4".to_owned(),
//!             autoplay: false,
//!             muted: true,
//!             looping: false,
//!             allow_background_audio: false,
//!             volume: 0.8,
//!             playback_rate: 1.0,
//!             progress_interval_ms: 250,
//!         },
//!     )?;
//!     backend.play(surface, sid)?;
//!     backend.seek_ms(surface, sid, 15_000)?;
//!
//!     let snap = backend.playback_state(surface, sid)?;
//!     assert_eq!(snap.state, VideoPlaybackState::Playing);
//!     assert_eq!(snap.position_ms, 15_000);
//!     backend.close_session(surface, sid)?;
//!     Ok(())
//! }
//! ```
//!
//! ## Platform Support
//!
//! | Platform | Backend |
//! | :--- | :--- |
//! | **iOS & macOS** | AVFoundation (`AVPlayer` + `AVPlayerLayer`; watchOS reports `supported = false`) |
//! | **Android** | `android.media.MediaPlayer` + `SurfaceView` (rate control on API 23+) |
//! | **Windows** | Media Foundation (`mfplay.dll` / `IMFPMediaPlayer`) |
//! | **Linux (GTK4 / Qt 6)** | GStreamer 1.0 (`playbin3`/`playbin`) or Qt Multimedia (`QMediaPlayer`) |
//! | **Web (WASM)** | `nativeview-video-web` (`HTMLVideoElement`, allows `blob:` URIs) |
//! | **Skia / Flutter** | `nativeview-video-skia` (`VideoFrameHub`) and `nativeview_video_flutter` |
//! | **Tests** | [`MemoryVideo`] |
//!
//! Full task-oriented guides live in `packages/modules/video/docs/`.

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    pub mod getting_started {}
    #[doc = include_str!("../docs/playback-and-controls.mdx")]
    pub mod playback_and_controls {}
    #[doc = include_str!("../docs/presentation-and-uri-policy.mdx")]
    pub mod presentation_and_uri_policy {}
    #[doc = include_str!("../docs/events-and-capabilities.mdx")]
    pub mod events_and_capabilities {}
    #[doc = include_str!("../docs/testing.mdx")]
    pub mod testing {}
}

pub mod spec;

pub mod controls;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod hub;
pub mod memory;
pub mod policy;
pub mod table;
#[cfg(feature = "view")]
pub mod view;

use std::mem::size_of;

use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_VIDEO};

pub use spec::{
    box_video_host_ops, decode_video_ended, decode_video_error, decode_video_pip_changed,
    decode_video_progress, decode_video_ready, decode_video_state_changed, emit_video_ended,
    emit_video_error, emit_video_pip_changed, emit_video_progress, emit_video_ready,
    emit_video_state_changed, register_video_wire_bridge, DirectVideoClient, NvModVideoHostOps,
    VideoBackend, VideoCapabilities, VideoContract, VideoEndedEvent, VideoErrorEvent,
    VideoPipChangedEvent, VideoPlaybackSnapshot, VideoPlaybackState, VideoPlayerConfig,
    VideoProgressEvent, VideoProvider, VideoReadyEvent, VideoService, VideoStateChangedEvent,
    NV_MOD_VIDEO_SCHEMA_HASH, NV_MOD_VIDEO_SERVICE_ID,
};
pub use hub::{video_session_texture_id, VideoFrameHub, VIDEO_TEXTURE_ID_TAG};
pub use memory::{MemoryVideo, MemoryVideoSession};
pub use policy::{
    is_safe_media_uri, validate_media_uri, validate_playback_rate, validate_volume,
    MediaUriSchemePolicy, MAX_MEDIA_URI_BYTES, MAX_PLAYBACK_RATE, MIN_PLAYBACK_RATE, VIDEO_POLICY,
};
pub use controls::{
    format_media_time, format_media_time_into, format_rate_label, format_rate_label_into,
    FnResumeStore, MemoryResumeStore, ResumePositionStore, ScrubCommit, ScrubPreviewFrame,
    ScrubPreviewState, SkipDirection, SkipFeedback, VideoCommandSink, VideoControlCommand, VideoControlsConfig,
    VideoControlsController, VideoControlsState, VideoDurationMs, VideoKey, VideoKeyInput, VideoKeyOutcome,
    DEFAULT_CONTROLS_AUTO_HIDE_MS, DEFAULT_DOUBLE_TAP_SKIP_MS, DEFAULT_DOUBLE_TAP_WINDOW_MS,
    DEFAULT_HOLD_SPEED_DELAY_MS, DEFAULT_HOLD_SPEED_RATE, DEFAULT_PLAYBACK_RATES,
    DEFAULT_RESUME_END_MARGIN_MS, DEFAULT_RESUME_MIN_POSITION_MS, DEFAULT_RESUME_SAVE_INTERVAL_MS,
    DEFAULT_SEEK_STEP_MS, DEFAULT_SPINNER_DELAY_MS, DEFAULT_VOLUME_STEP,
};
pub use table::{
    Framing, ImageFit, ImageSampling, ObjectPosition, VideoPlayer, VideoPlayerValue,
    VideoResizeMode, VideoSessionId, ViewBox,
};
#[cfg(feature = "view")]
pub use view::{
    ScrubCommitCallback, ScrubPreviewRenderer, VideoEventSubscriber, VideoEventSubscription,
    VideoPlayerView, VideoPlayerViewProps,
};
#[cfg(feature = "devtools")]
pub use devtools::{
    register_video_devtools_plugin, video_devtools_plugin, VideoDevToolsPlugin,
    VideoDevToolsRecorder, VideoLogEntry, VideoPlayerInspectEntry,
    VideoSessionTelemetry, DEFAULT_VIDEO_LOG_CAPACITY, VIDEO_DEVTOOLS_PLUGIN_ID,
};

pub const EVENT_READY: u32 = spec::NV_MOD_VIDEO_EVENT_READY;
pub const EVENT_STATE_CHANGED: u32 = spec::NV_MOD_VIDEO_EVENT_STATE_CHANGED;
pub const EVENT_PROGRESS: u32 = spec::NV_MOD_VIDEO_EVENT_PROGRESS;
pub const EVENT_ENDED: u32 = spec::NV_MOD_VIDEO_EVENT_ENDED;
pub const EVENT_ERROR: u32 = spec::NV_MOD_VIDEO_EVENT_ERROR;
pub const EVENT_PIP_CHANGED: u32 = spec::NV_MOD_VIDEO_EVENT_PIP_CHANGED;

/// Exact C-ABI POD size in bytes of [`VideoCapabilities`].
pub const VIDEO_CAPABILITIES_REPR_C_LEN: usize = 8;
/// Exact C-ABI POD size in bytes of [`VideoPlaybackSnapshot`].
pub const VIDEO_PLAYBACK_SNAPSHOT_REPR_C_LEN: usize = 48;

const _: () = {
    assert!(size_of::<VideoCapabilities>() == VIDEO_CAPABILITIES_REPR_C_LEN);
    assert!(size_of::<VideoPlaybackSnapshot>() == VIDEO_PLAYBACK_SNAPSHOT_REPR_C_LEN);
};

/// Typed discriminant for `NV_MOD_VIDEO_SERVICE_ID` push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
pub enum VideoEventKind {
    Ready = 1,
    StateChanged = 2,
    Progress = 3,
    Ended = 4,
    Error = 5,
    PipChanged = 6,
}

const _: () = {
    assert!(VideoEventKind::Ready as u32 == EVENT_READY);
    assert!(VideoEventKind::StateChanged as u32 == EVENT_STATE_CHANGED);
    assert!(VideoEventKind::Progress as u32 == EVENT_PROGRESS);
    assert!(VideoEventKind::Ended as u32 == EVENT_ENDED);
    assert!(VideoEventKind::Error as u32 == EVENT_ERROR);
    assert!(VideoEventKind::PipChanged as u32 == EVENT_PIP_CHANGED);
};

/// Direct typed video push event decoded from `DirectEventHub`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoEvent {
    Ready {
        session_id: u32,
        duration_ms: u64,
        width: u32,
        height: u32,
    },
    StateChanged {
        session_id: u32,
        state: VideoPlaybackState,
    },
    Progress {
        session_id: u32,
        position_ms: u64,
        duration_ms: u64,
        buffered_ms: u64,
    },
    Ended {
        session_id: u32,
    },
    Error {
        session_id: u32,
        code: i32,
        message: String,
    },
    PipChanged {
        session_id: u32,
        active: bool,
        rejected: bool,
        request_gen: u32,
    },
}

impl VideoEvent {
    /// Parses a `NV_MOD_VIDEO_SERVICE_ID` Direct-FFI push event into [`VideoEvent`].
    #[inline]
    pub fn read_direct(event_id: u32, payload: &[u8]) -> Option<Self> {
        match VideoEventKind::try_from_u32(event_id)? {
            VideoEventKind::Ready => decode_video_ready(payload).ok().map(|ev| Self::Ready {
                session_id: ev.session_id,
                duration_ms: ev.duration_ms,
                width: ev.width,
                height: ev.height,
            }),
            VideoEventKind::StateChanged => {
                decode_video_state_changed(payload)
                    .ok()
                    .map(|ev| Self::StateChanged {
                        session_id: ev.session_id,
                        state: ev.state,
                    })
            }
            VideoEventKind::Progress => {
                decode_video_progress(payload)
                    .ok()
                    .map(|ev| Self::Progress {
                        session_id: ev.session_id,
                        position_ms: ev.position_ms,
                        duration_ms: ev.duration_ms,
                        buffered_ms: ev.buffered_ms,
                    })
            }
            VideoEventKind::Ended => decode_video_ended(payload).ok().map(|ev| Self::Ended {
                session_id: ev.session_id,
            }),
            VideoEventKind::Error => decode_video_error(payload).ok().map(|ev| Self::Error {
                session_id: ev.session_id,
                code: ev.code,
                message: ev.message,
            }),
            VideoEventKind::PipChanged => {
                decode_video_pip_changed(payload)
                    .ok()
                    .map(|ev| Self::PipChanged {
                        session_id: ev.session_id,
                        active: ev.active,
                        rejected: ev.rejected,
                        request_gen: ev.request_gen,
                    })
            }
        }
    }
}

impl ServiceSlot for VideoService {
    const SLOT: ServiceSlotId = SLOT_VIDEO;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use std::mem::offset_of;
    use std::sync::{Arc, Mutex};

    use nativeview_abi::{
        DirectHostRegistry, HostServiceId, InterfaceId, LocalAsyncTable, NvDirectEventSink,
        NvDirectHostEnv, NvModStatus, SurfaceId, SurfaceToken, NV_DIRECT_ABI_VERSION,
    };

    const _: () = {
        assert!(offset_of!(VideoCapabilities, supported) == 0);
        assert!(offset_of!(VideoCapabilities, supports_hardware_decode) == 1);
        assert!(offset_of!(VideoCapabilities, supports_external_texture) == 2);
        assert!(offset_of!(VideoCapabilities, supports_rate_control) == 3);
        assert!(offset_of!(VideoCapabilities, supports_pip) == 4);
        assert!(offset_of!(VideoCapabilities, reserved0) == 5);
        assert!(offset_of!(VideoCapabilities, reserved1) == 6);
        assert!(offset_of!(VideoCapabilities, reserved2) == 7);

        assert!(offset_of!(VideoPlaybackSnapshot, position_ms) == 0);
        assert!(offset_of!(VideoPlaybackSnapshot, duration_ms) == 8);
        assert!(offset_of!(VideoPlaybackSnapshot, buffered_ms) == 16);
        assert!(offset_of!(VideoPlaybackSnapshot, volume) == 24);
        assert!(offset_of!(VideoPlaybackSnapshot, playback_rate) == 28);
        assert!(offset_of!(VideoPlaybackSnapshot, video_width) == 32);
        assert!(offset_of!(VideoPlaybackSnapshot, video_height) == 36);
        assert!(offset_of!(VideoPlaybackSnapshot, state) == 40);
        assert!(offset_of!(VideoPlaybackSnapshot, muted) == 41);
        assert!(offset_of!(VideoPlaybackSnapshot, looping) == 42);
        assert!(offset_of!(VideoPlaybackSnapshot, allow_background_audio) == 43);
        assert!(offset_of!(VideoPlaybackSnapshot, reserved) == 44);
    };

    fn surface(id: u32, reload_gen: u32) -> SurfaceToken {
        SurfaceToken::new(SurfaceId::new(id, 0), reload_gen)
    }

    unsafe extern "C" fn test_get_ops(
        env_ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        expected_size: usize,
    ) -> *const c_void {
        // SAFETY: `env_ctx` points to the live `DirectHostRegistry` owned by the test.
        let reg = unsafe { &*(env_ctx as *const DirectHostRegistry) };
        reg.get_raw(interface_id, schema_hash, expected_size)
    }

    fn test_env(reg: &DirectHostRegistry, surface: SurfaceToken) -> NvDirectHostEnv {
        NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<NvDirectHostEnv>() as u32,
            surface,
            env_ctx: (reg as *const DirectHostRegistry).cast_mut().cast::<c_void>(),
            get_host_ops: Some(test_get_ops),
            alloc_async_slot: None,
            cancel_async_slot: None,
            async_done: None,
            wake: None,
        }
    }

    #[test]
    fn direct_ffi_roundtrip_cross_surface_auth_null_suppression_and_events() {
        let backend = Arc::new(MemoryVideo::new());
        let received: Arc<Mutex<Vec<(SurfaceToken, VideoEvent)>>> = Arc::new(Mutex::new(Vec::new()));
        let recv_ctx = Arc::into_raw(Arc::clone(&received)) as *mut c_void;

        unsafe extern "C" fn capture_event(
            sink_ctx: *mut c_void,
            target: SurfaceToken,
            service_id: HostServiceId,
            event_id: u32,
            _flags: u32,
            ptr: *const u8,
            len: usize,
        ) -> i32 {
            assert_eq!(service_id, NV_MOD_VIDEO_SERVICE_ID);
            let slice = if len == 0 {
                &[]
            } else {
                // SAFETY: `ptr` is valid for `len` bytes for the duration of the emit callback.
                unsafe { std::slice::from_raw_parts(ptr, len) }
            };
            let ev = VideoEvent::read_direct(event_id, slice).expect("valid video event");
            // SAFETY: `sink_ctx` was created with `Arc::into_raw` and remains live until sink teardown.
            let list = unsafe { &*(sink_ctx as *const Mutex<Vec<(SurfaceToken, VideoEvent)>>) };
            list.lock().unwrap().push((target, ev));
            NvModStatus::Ok.as_i32()
        }

        backend.set_event_sink(Some(NvDirectEventSink {
            sink_ctx: recv_ctx,
            emit_fn: Some(capture_event),
        }));

        let owned = box_video_host_ops(Arc::clone(&backend));
        let registry = DirectHostRegistry::new();
        assert_eq!(registry.register_owned(&owned), NvModStatus::Ok);

        let local_async = Arc::new(LocalAsyncTable::new());
        let s1 = surface(1, 1);
        let s2 = surface(2, 1);
        // SAFETY: `registry` and `owned` outlive all `DirectVideoClient` instances in this test.
        let c1 = unsafe { DirectVideoClient::from_env(test_env(&registry, s1), Arc::clone(&local_async)) }
            .expect("client 1");
        // SAFETY: `registry` and `owned` outlive all `DirectVideoClient` instances in this test.
        let c2 = unsafe { DirectVideoClient::from_env(test_env(&registry, s2), Arc::clone(&local_async)) }
            .expect("client 2");
        // SAFETY: `registry` and `owned` outlive all `DirectVideoClient` instances in this test.
        let c_null = unsafe {
            DirectVideoClient::from_env(test_env(&registry, SurfaceToken::NULL), Arc::clone(&local_async))
        }
        .expect("null client");

        let caps = c1.capabilities().expect("caps");
        assert!(caps.supported);
        assert!(caps.supports_external_texture);

        let sid1 = c1
            .create_session(VideoPlayerConfig {
                source_uri: "https://cdn.nv.dev/a.mp4".to_owned(),
                autoplay: false,
                muted: true,
                looping: false,
                allow_background_audio: false,
                volume: 0.75,
                playback_rate: 1.0,
                progress_interval_ms: 0,
            })
            .expect("sid1");
        let sid2 = c2
            .create_session(VideoPlayerConfig {
                source_uri: "https://cdn.nv.dev/b.mp4".to_owned(),
                autoplay: true,
                muted: false,
                looping: true,
                allow_background_audio: true,
                volume: 1.0,
                playback_rate: 1.5,
                progress_interval_ms: 250,
            })
            .expect("sid2");

        // Null-owner session must never broadcast SurfaceToken::NULL to the event sink.
        let null_sid = c_null
            .create_session(VideoPlayerConfig {
                source_uri: "https://cdn.nv.dev/null.mp4".to_owned(),
                autoplay: true,
                muted: false,
                looping: false,
                allow_background_audio: false,
                volume: 1.0,
                playback_rate: 1.0,
                progress_interval_ms: 250,
            })
            .expect("null_sid");
        backend.simulate_ready(null_sid, 10_000, 640, 360).unwrap();
        assert!(backend.simulate_progress(null_sid, 1_000, 2_000).unwrap());
        backend.simulate_ended(null_sid).unwrap();
        backend.simulate_error(null_sid, -1, "err").unwrap();
        c_null.close_session(null_sid).unwrap();
        {
            let events = received.lock().unwrap();
            assert!(
                events.iter().all(|(t, _)| !t.is_null()),
                "SurfaceToken::NULL events must be suppressed from sink: {events:?}"
            );
        }

        // Cross-surface authorization oracle on all 12 session-scoped methods:
        // c2 probing sid1 MUST return NotFound even with invalid arguments (zero validation oracle).
        assert_eq!(c2.set_source(sid1, "javascript:alert(1)"), Err(NvModStatus::NotFound));
        assert_eq!(c2.set_source(sid1, "https://cdn.nv.dev/hijack.mp4"), Err(NvModStatus::NotFound));
        assert_eq!(c2.play(sid1), Err(NvModStatus::NotFound));
        assert_eq!(c2.pause(sid1), Err(NvModStatus::NotFound));
        assert_eq!(c2.seek_ms(sid1, 100), Err(NvModStatus::NotFound));
        assert_eq!(c2.set_volume(sid1, f32::NAN), Err(NvModStatus::NotFound));
        assert_eq!(c2.set_volume(sid1, 0.2), Err(NvModStatus::NotFound));
        assert_eq!(c2.set_muted(sid1, false), Err(NvModStatus::NotFound));
        assert_eq!(c2.set_looping(sid1, true), Err(NvModStatus::NotFound));
        assert_eq!(c2.set_playback_rate(sid1, 0.0), Err(NvModStatus::NotFound));
        assert_eq!(c2.set_playback_rate(sid1, 2.0), Err(NvModStatus::NotFound));
        assert_eq!(c2.set_allow_background_audio(sid1, true), Err(NvModStatus::NotFound));
        assert_eq!(c2.set_progress_interval_ms(sid1, 100), Err(NvModStatus::NotFound));
        assert_eq!(c2.playback_state(sid1), Err(NvModStatus::NotFound));
        assert_eq!(c2.close_session(sid1), Err(NvModStatus::NotFound));

        // Progress simulation returns false when progress_interval_ms == 0.
        assert!(!backend.simulate_progress(sid1, 1_000, 2_000).unwrap());

        // Owner receives InvalidArg for bad inputs.
        assert_eq!(c1.set_source(sid1, "javascript:alert(1)"), Err(NvModStatus::InvalidArg));
        assert_eq!(c1.set_volume(sid1, f32::NAN), Err(NvModStatus::InvalidArg));
        assert_eq!(c1.set_playback_rate(sid1, 0.0), Err(NvModStatus::InvalidArg));

        c1.play(sid1).expect("play");
        c1.seek_ms(sid1, 12_500).expect("seek");
        c1.set_volume(sid1, 0.4).expect("vol");
        c1.set_muted(sid1, false).expect("muted");
        c1.set_looping(sid1, true).expect("loop");
        c1.set_playback_rate(sid1, 1.25).expect("rate");
        c1.set_allow_background_audio(sid1, true).expect("bg");
        c1.set_progress_interval_ms(sid1, 500).expect("interval");

        let snap = c1.playback_state(sid1).expect("snap");
        assert_eq!(snap.position_ms, 12_500);
        assert!((snap.volume - 0.4).abs() < 1e-6);
        assert!((snap.playback_rate - 1.25).abs() < 1e-6);
        assert_eq!(snap.state, VideoPlaybackState::Playing);
        assert!(!snap.muted);
        assert!(snap.looping);
        assert!(snap.allow_background_audio);

        backend.simulate_ready(sid1, 60_000, 1920, 1080).unwrap();
        assert!(backend.simulate_progress(sid1, 15_000, 30_000).unwrap());
        backend.simulate_ended(sid1).unwrap();
        backend.simulate_error(sid2, -42, "decode failed").unwrap();

        // Teardown s1 closes only sid1, preserving sid2.
        registry.notify_surface_teardown(s1);
        assert_eq!(c1.playback_state(sid1), Err(NvModStatus::NotFound));
        assert!(c2.playback_state(sid2).is_ok());

        let events = received.lock().unwrap();
        assert!(events.iter().any(|(t, ev)| *t == s1
            && *ev == VideoEvent::Ready {
                session_id: sid1,
                duration_ms: 60_000,
                width: 1920,
                height: 1080,
            }));
        assert!(events.iter().any(|(t, ev)| *t == s2
            && *ev == VideoEvent::Error {
                session_id: sid2,
                code: -42,
                message: "decode failed".to_owned(),
            }));
        drop(events);
        backend.set_event_sink(None);
        // SAFETY: `recv_ctx` was produced by `Arc::into_raw` above and the sink has been cleared.
        unsafe { drop(Arc::from_raw(recv_ctx as *const Mutex<Vec<(SurfaceToken, VideoEvent)>>)) };
    }
}
