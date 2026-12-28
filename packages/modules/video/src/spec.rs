#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "video")]
pub mod ffi {
    /// Lifecycle playback state of a video player session.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum VideoPlaybackState {
        /// No source is loaded yet.
        Idle = 0,
        /// The source is being opened; metadata is not available yet.
        Loading = 1,
        /// Metadata is loaded and playback can start.
        Ready = 2,
        /// Video is playing.
        Playing = 3,
        /// Playback is paused; the position is kept.
        Paused = 4,
        /// Playback is waiting for more data.
        Buffering = 5,
        /// Playback reached the end of the media.
        Ended = 6,
        /// Loading or playback failed; see the `error` event.
        Failed = 7,
    }

    /// What video playback features the current host supports.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct VideoCapabilities {
        #[offset(0)]
        /// `true` if the host can play video at all; if `false`, ignore the other flags.
        pub supported: bool,
        #[offset(1)]
        /// `true` if the host can decode video in hardware.
        pub supports_hardware_decode: bool,
        #[offset(2)]
        /// `true` if frames can be shown as an external texture.
        pub supports_external_texture: bool,
        #[offset(3)]
        /// `true` if `set_playback_rate` has an effect, e.g. `1.5` for 1.5x speed.
        pub supports_rate_control: bool,
        #[offset(4)]
        /// `true` if picture-in-picture is available.
        pub supports_pip: bool,
        #[offset(5)]
        /// Reserved; always `0`.
        pub reserved0: u8,
        #[offset(6)]
        /// Reserved; always `0`.
        pub reserved1: u8,
        #[offset(7)]
        /// Reserved; always `0`.
        pub reserved2: u8,
    }

    /// Point-in-time playback state of a video session, as returned by `playback_state`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 48)]
    pub struct VideoPlaybackSnapshot {
        #[offset(0)]
        /// Playback position in milliseconds, e.g. `90_000` (1:30).
        pub position_ms: u64,
        #[offset(8)]
        /// Total media length in milliseconds, e.g. `210_000`; `0` if not known yet.
        pub duration_ms: u64,
        #[offset(16)]
        /// Position in milliseconds up to which media is buffered, e.g. `120_000`.
        pub buffered_ms: u64,
        #[offset(24)]
        /// Audio volume from `0.0` (silent) to `1.0` (full), e.g. `0.8`.
        pub volume: f32,
        #[offset(28)]
        /// Speed multiplier, `1.0` is normal speed, e.g. `1.5`.
        pub playback_rate: f32,
        #[offset(32)]
        /// Video width in pixels, e.g. `1920`; `0` if not known yet.
        pub video_width: u32,
        #[offset(36)]
        /// Video height in pixels, e.g. `1080`; `0` if not known yet.
        pub video_height: u32,
        #[offset(40)]
        /// Current playback state, e.g. `VideoPlaybackState::Paused`.
        pub state: VideoPlaybackState,
        #[offset(41)]
        /// `true` if audio is muted.
        pub muted: bool,
        #[offset(42)]
        /// `true` if playback restarts at the end.
        pub looping: bool,
        #[offset(43)]
        /// `true` if playback continues when the video view is detached.
        pub allow_background_audio: bool,
        #[offset(44)]
        /// Reserved; always `0`.
        pub reserved: u32,
    }

    /// Initial session configuration for [`VideoSpec::create_session`].
    #[nv_hybrid_struct]
    pub struct VideoPlayerConfig {
        /// Media location, e.g. `"https://example.com/clip.mp4"`. `""` creates an `Idle`
        /// session with no media; load one later with `set_source`.
        pub source_uri: String,
        /// `true` to start playing as soon as the media is ready.
        pub autoplay: bool,
        /// `true` to start with audio muted.
        pub muted: bool,
        /// `true` to restart playback when it reaches the end.
        pub looping: bool,
        /// `true` to keep playing when the video view is detached.
        pub allow_background_audio: bool,
        /// Initial volume from `0.0` (silent) to `1.0` (full), e.g. `1.0`; clamped to that range.
        pub volume: f32,
        /// Initial speed multiplier, `1.0` is normal speed, e.g. `1.0`; clamped to
        /// `0.0625..=16.0`. `0.0` means `1.0` here (unlike `set_playback_rate`).
        pub playback_rate: f32,
        /// Milliseconds between `progress` events, e.g. `250`; `0` disables them.
        pub progress_interval_ms: u32,
    }

    /// Video playback service: create sessions, control playback and read state.
    #[nv_hybrid_module(
        name = "Video",
        binding = "direct",
        impl = "host",
        surface_scoped = true
    )]
    pub trait VideoSpec {
        /// Returns which video features this host supports.
        fn capabilities(&self) -> Result<VideoCapabilities, NvModStatus>;
        /// Creates a playback session from `config`; returns its non-zero `session_id`.
        fn create_session(&self, config: VideoPlayerConfig) -> Result<u32, NvModStatus>;
        /// Tears down and releases a playback session.
        fn close_session(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Replaces the active media source URI for `session_id`. `""` fails with `InvalidArg`.
        fn set_source(&self, session_id: u32, uri: String) -> Result<(), NvModStatus>;
        /// Starts or resumes playback for `session_id`.
        fn play(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Pauses playback for `session_id`.
        fn pause(&self, session_id: u32) -> Result<(), NvModStatus>;
        /// Jumps `session_id` to `position_ms`, e.g. `90_000` for 1:30.
        fn seek_ms(&self, session_id: u32, position_ms: u64) -> Result<(), NvModStatus>;
        /// Sets linear audio output volume for `session_id`, clamped to `0.0..=1.0`.
        fn set_volume(&self, session_id: u32, volume: f32) -> Result<(), NvModStatus>;
        /// Sets mute state for `session_id`.
        fn set_muted(&self, session_id: u32, muted: bool) -> Result<(), NvModStatus>;
        /// `true` restarts `session_id` from the start when it reaches the end.
        fn set_looping(&self, session_id: u32, looping: bool) -> Result<(), NvModStatus>;
        /// Sets the speed multiplier for `session_id`, clamped to `0.0625..=16.0`. `0.0`,
        /// negative, `NaN`, and infinite rates fail with `InvalidArg`.
        fn set_playback_rate(&self, session_id: u32, rate: f32) -> Result<(), NvModStatus>;
        /// Controls whether `session_id` continues playing when its presentation view detaches.
        fn set_allow_background_audio(&self, session_id: u32, allow: bool) -> Result<(), NvModStatus>;
        /// Sets periodic `progress` event interval in milliseconds (`0` disables them).
        fn set_progress_interval_ms(&self, session_id: u32, interval_ms: u32) -> Result<(), NvModStatus>;
        /// Returns the current playback state of `session_id` as a snapshot.
        fn playback_state(&self, session_id: u32) -> Result<VideoPlaybackSnapshot, NvModStatus>;

        /// Fired when media metadata (duration and natural dimensions) becomes available.
        #[event]
        fn ready(&self, session_id: u32, duration_ms: u64, width: u32, height: u32);
        /// Fired when `session_id` transitions playback lifecycle states.
        #[event]
        fn state_changed(&self, session_id: u32, state: VideoPlaybackState);
        /// Periodic playback progress update (emitted only while `progress_interval_ms > 0`).
        #[event]
        fn progress(&self, session_id: u32, position_ms: u64, duration_ms: u64, buffered_ms: u64);
        /// Fired when playback reaches the end of the current media item.
        #[event]
        fn ended(&self, session_id: u32);
        /// Fired when decoding, loading, or playback fails for `session_id`.
        #[event]
        fn error(&self, session_id: u32, code: i32, message: String);
        /// Fired when Picture-in-Picture enters, exits, or rejects a request for `session_id`.
        /// `request_gen == 0` denotes an unsolicited OS-initiated transition.
        #[event]
        fn pip_changed(&self, session_id: u32, active: bool, rejected: bool, request_gen: u32);
    }
}
pub use ffi::*;
