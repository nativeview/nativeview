//! Standalone cross-platform opt-in hardware-accelerated video player capability
//! (`packages/modules/video`, `NVE_MOD_VIDEO_SERVICE_ID = 0x001C`, `SLOT_VIDEO = 11`).
//!
//! Splits video playback into:
//! - **Control plane** (`spec/video.nve.rs`, `0x001C`, `surface_scoped = true`): synchronous
//!   Direct-FFI OS service (`DirectVideoClient`, `NveModVideoHostOps`, [`VideoBackend`],
//!   [`MemoryVideo`]).
//! - **Presentation & SSR-bootstrap plane** ([`VideoPlayer`], `"nve.video_player"`, 0 commands,
//!   0 table events): binds a `session_id` + `fit` + `controls` + `poster_uri` + `initial_src`.
//! - **Single-source pure-Rust policy** ([`policy`]): media URI validation and parameter clamping.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/video_hybrid.generated.rs"));
}

pub mod memory;
pub mod policy;
pub mod table;

use std::mem::size_of;
use std::sync::Arc;

use nve_abi::{NveModStatus, OwnedHostOps, SurfaceToken};
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_VIDEO};

pub use generated::{
    box_video_host_ops, decode_video_ended, decode_video_error, decode_video_progress,
    decode_video_ready, decode_video_state_changed, emit_video_ended, emit_video_error,
    emit_video_progress, emit_video_ready, emit_video_state_changed, register_video_wire_bridge,
    DirectVideoClient, NveModVideoHostOps, VideoCapabilities, VideoEndedEvent, VideoErrorEvent,
    VideoPlaybackSnapshot, VideoPlaybackState, VideoPlayerConfig, VideoProgressEvent,
    VideoReadyEvent, VideoStateChangedEvent, NVE_MOD_VIDEO_SCHEMA_HASH, NVE_MOD_VIDEO_SERVICE_ID,
};
pub use memory::{MemoryVideo, MemoryVideoSession};
pub use policy::{
    is_safe_media_uri, validate_media_uri, validate_playback_rate, validate_volume,
    MediaUriSchemePolicy, MAX_PLAYBACK_RATE, MIN_PLAYBACK_RATE,
};
pub use table::{VideoPlayer, VideoResizeMode};

pub const EVENT_READY: u32 = generated::NVE_MOD_VIDEO_EVENT_READY;
pub const EVENT_STATE_CHANGED: u32 = generated::NVE_MOD_VIDEO_EVENT_STATE_CHANGED;
pub const EVENT_PROGRESS: u32 = generated::NVE_MOD_VIDEO_EVENT_PROGRESS;
pub const EVENT_ENDED: u32 = generated::NVE_MOD_VIDEO_EVENT_ENDED;
pub const EVENT_ERROR: u32 = generated::NVE_MOD_VIDEO_EVENT_ERROR;

/// Exact C-ABI POD size in bytes of [`VideoCapabilities`].
pub const VIDEO_CAPABILITIES_REPR_C_LEN: usize = 8;
/// Exact C-ABI POD size in bytes of [`VideoPlaybackSnapshot`].
pub const VIDEO_PLAYBACK_SNAPSHOT_REPR_C_LEN: usize = 48;

const _: () = {
    assert!(size_of::<VideoCapabilities>() == VIDEO_CAPABILITIES_REPR_C_LEN);
    assert!(size_of::<VideoPlaybackSnapshot>() == VIDEO_PLAYBACK_SNAPSHOT_REPR_C_LEN);
};

/// Typed discriminant for `NVE_MOD_VIDEO_SERVICE_ID` push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nve_abi::ReprEnum)]
pub enum VideoEventKind {
    Ready = 1,
    StateChanged = 2,
    Progress = 3,
    Ended = 4,
    Error = 5,
}

const _: () = {
    assert!(VideoEventKind::Ready as u32 == EVENT_READY);
    assert!(VideoEventKind::StateChanged as u32 == EVENT_STATE_CHANGED);
    assert!(VideoEventKind::Progress as u32 == EVENT_PROGRESS);
    assert!(VideoEventKind::Ended as u32 == EVENT_ENDED);
    assert!(VideoEventKind::Error as u32 == EVENT_ERROR);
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
}

impl VideoEvent {
    /// Parses a `NVE_MOD_VIDEO_SERVICE_ID` Direct-FFI push event into [`VideoEvent`].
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
        }
    }
}

/// Direct typed in-process backend trait for the video control plane (`SLOT_VIDEO`).
pub trait VideoBackend: Send + Sync {
    fn capabilities(&self) -> Result<VideoCapabilities, ServiceError>;
    fn create_session(&self, config: VideoPlayerConfig) -> Result<u32, ServiceError> {
        self.create_session_for_surface(SurfaceToken::NULL, config)
    }
    fn create_session_for_surface(
        &self,
        surface: SurfaceToken,
        config: VideoPlayerConfig,
    ) -> Result<u32, ServiceError>;
    fn close_session(&self, session_id: u32) -> Result<(), ServiceError>;
    fn set_source(&self, session_id: u32, uri: &str) -> Result<(), ServiceError>;
    fn play(&self, session_id: u32) -> Result<(), ServiceError>;
    fn pause(&self, session_id: u32) -> Result<(), ServiceError>;
    fn seek_ms(&self, session_id: u32, position_ms: u64) -> Result<(), ServiceError>;
    fn set_volume(&self, session_id: u32, volume: f32) -> Result<(), ServiceError>;
    fn set_muted(&self, session_id: u32, muted: bool) -> Result<(), ServiceError>;
    fn set_looping(&self, session_id: u32, looping: bool) -> Result<(), ServiceError>;
    fn set_playback_rate(&self, session_id: u32, rate: f32) -> Result<(), ServiceError>;
    fn set_allow_background_audio(&self, session_id: u32, allow: bool) -> Result<(), ServiceError>;
    fn set_progress_interval_ms(&self, session_id: u32, interval_ms: u32) -> Result<(), ServiceError>;
    fn playback_state(&self, session_id: u32) -> Result<VideoPlaybackSnapshot, ServiceError>;
    fn on_surface_teardown(&self, _surface: SurfaceToken) {}
}

impl ServiceSlot for dyn VideoBackend {
    const SLOT: ServiceSlotId = SLOT_VIDEO;
}

struct OwnedBackendAdapter<B: VideoBackend + ?Sized>(Arc<B>);

impl<B: VideoBackend + ?Sized> generated::VideoBackend for OwnedBackendAdapter<B> {
    #[inline]
    fn capabilities(&self, _surface: SurfaceToken) -> Result<VideoCapabilities, NveModStatus> {
        self.0.capabilities().map_err(NveModStatus::from)
    }

    #[inline]
    fn create_session(
        &self,
        surface: SurfaceToken,
        config: VideoPlayerConfig,
    ) -> Result<u32, NveModStatus> {
        self.0
            .create_session_for_surface(surface, config)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn close_session(&self, _surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
        self.0.close_session(session_id).map_err(NveModStatus::from)
    }

    #[inline]
    fn set_source(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        uri: &str,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_source(session_id, uri)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn play(&self, _surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
        self.0.play(session_id).map_err(NveModStatus::from)
    }

    #[inline]
    fn pause(&self, _surface: SurfaceToken, session_id: u32) -> Result<(), NveModStatus> {
        self.0.pause(session_id).map_err(NveModStatus::from)
    }

    #[inline]
    fn seek_ms(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        position_ms: u64,
    ) -> Result<(), NveModStatus> {
        self.0
            .seek_ms(session_id, position_ms)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_volume(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        volume: f32,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_volume(session_id, volume)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_muted(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        muted: bool,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_muted(session_id, muted)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_looping(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        looping: bool,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_looping(session_id, looping)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_playback_rate(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        rate: f32,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_playback_rate(session_id, rate)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_allow_background_audio(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        allow: bool,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_allow_background_audio(session_id, allow)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn set_progress_interval_ms(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
        interval_ms: u32,
    ) -> Result<(), NveModStatus> {
        self.0
            .set_progress_interval_ms(session_id, interval_ms)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn playback_state(
        &self,
        _surface: SurfaceToken,
        session_id: u32,
    ) -> Result<VideoPlaybackSnapshot, NveModStatus> {
        self.0
            .playback_state(session_id)
            .map_err(NveModStatus::from)
    }

    #[inline]
    fn on_surface_teardown(&self, surface: SurfaceToken) {
        self.0.on_surface_teardown(surface);
    }
}

/// Boxes any [`VideoBackend`] into a Direct-First C-ABI [`NveModVideoHostOps`] table.
pub fn box_video_backend_host_ops<B: VideoBackend + ?Sized + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModVideoHostOps> {
    box_video_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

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
    use nve_abi::{
        DirectHostRegistry, HostServiceId, InterfaceId, LocalAsyncTable, NveDirectEventSink,
        NveDirectHostEnv, SurfaceId, SurfaceToken, NVE_DIRECT_ABI_VERSION,
    };
    use std::ffi::c_void;
    use std::sync::Mutex;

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

    fn test_env(reg: &DirectHostRegistry, surface: SurfaceToken) -> NveDirectHostEnv {
        NveDirectHostEnv {
            abi_version: NVE_DIRECT_ABI_VERSION,
            struct_size: size_of::<NveDirectHostEnv>() as u32,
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
    fn direct_ffi_roundtrip_surface_teardown_and_events() {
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
            assert_eq!(service_id, NVE_MOD_VIDEO_SERVICE_ID);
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
            NveModStatus::Ok.as_i32()
        }

        backend.set_event_sink(Some(NveDirectEventSink {
            sink_ctx: recv_ctx,
            emit_fn: Some(capture_event),
        }));

        let owned = box_video_backend_host_ops(Arc::clone(&backend));
        let registry = DirectHostRegistry::new();
        assert_eq!(registry.register_owned(&owned), NveModStatus::Ok);

        let local_async = Arc::new(LocalAsyncTable::new());
        let s1 = surface(1, 1);
        let s2 = surface(2, 1);
        // SAFETY: `registry` and `owned` outlive both `DirectVideoClient` instances in this test.
        let c1 = unsafe { DirectVideoClient::from_env(test_env(&registry, s1), Arc::clone(&local_async)) }
            .expect("client 1");
        // SAFETY: `registry` and `owned` outlive both `DirectVideoClient` instances in this test.
        let c2 = unsafe { DirectVideoClient::from_env(test_env(&registry, s2), Arc::clone(&local_async)) }
            .expect("client 2");

        let caps = c1.capabilities().expect("caps");
        assert!(caps.supported);
        assert!(caps.supports_external_texture);

        let sid1 = c1
            .create_session(VideoPlayerConfig {
                source_uri: "https://cdn.nve.dev/a.mp4".to_owned(),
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
                source_uri: "https://cdn.nve.dev/b.mp4".to_owned(),
                autoplay: true,
                muted: false,
                looping: true,
                allow_background_audio: true,
                volume: 1.0,
                playback_rate: 1.5,
                progress_interval_ms: 250,
            })
            .expect("sid2");

        assert_eq!(c1.set_source(sid1, "javascript:alert(1)"), Err(NveModStatus::InvalidArg));
        assert_eq!(c1.set_volume(sid1, f32::NAN), Err(NveModStatus::InvalidArg));
        assert_eq!(c1.set_playback_rate(sid1, 0.0), Err(NveModStatus::InvalidArg));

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
        assert_eq!(c1.playback_state(sid1), Err(NveModStatus::NotFound));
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
