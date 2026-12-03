#[nve_hybrid_macros::nve_hybrid_spec(namespace = "video")]
pub mod ffi {
    /// Lifecycle playback state of a video player session.
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum VideoPlaybackState {
        Idle = 0,
        Loading = 1,
        Ready = 2,
        Playing = 3,
        Paused = 4,
        Buffering = 5,
        Ended = 6,
        Failed = 7,
    }

    /// 8-byte C-ABI POD capability advertisement (zero heap allocation).
    #[repr(C)]
    #[nve_hybrid_struct(size = 8)]
    pub struct VideoCapabilities {
        #[offset(0)]
        pub supported: bool,
        #[offset(1)]
        pub supports_hardware_decode: bool,
        #[offset(2)]
        pub supports_external_texture: bool,
        #[offset(3)]
        pub supports_rate_control: bool,
        #[offset(4)]
        pub supports_pip: bool,
        #[offset(5)]
        pub reserved0: u8,
        #[offset(6)]
        pub reserved1: u8,
        #[offset(7)]
        pub reserved2: u8,
    }

    /// 48-byte C-ABI POD snapshot of a video session's live playback state (zero heap allocation).
    #[repr(C)]
    #[nve_hybrid_struct(size = 48)]
    pub struct VideoPlaybackSnapshot {
        #[offset(0)]
        pub position_ms: u64,
        #[offset(8)]
        pub duration_ms: u64,
        #[offset(16)]
        pub buffered_ms: u64,
        #[offset(24)]
        pub volume: f32,
        #[offset(28)]
        pub playback_rate: f32,
        #[offset(32)]
        pub video_width: u32,
        #[offset(36)]
        pub video_height: u32,
        #[offset(40)]
        pub state: VideoPlaybackState,
        #[offset(41)]
        pub muted: bool,
        #[offset(42)]
        pub looping: bool,
        #[offset(43)]
        pub allow_background_audio: bool,
        #[offset(44)]
        pub reserved: u32,
    }

    /// Initial session configuration for [`VideoSpec::create_session`].
    #[nve_hybrid_struct]
    pub struct VideoPlayerConfig {
        pub source_uri: String,
        pub autoplay: bool,
        pub muted: bool,
        pub looping: bool,
        pub allow_background_audio: bool,
        pub volume: f32,
        pub playback_rate: f32,
        pub progress_interval_ms: u32,
    }

    /// Cross-platform hardware-accelerated video playback control-plane service (`interface_id = 0x001C`).
    #[nve_hybrid_module(
        name = "Video",
        binding = "direct",
        impl = "host",
        interface_id = 0x001C,
        surface_scoped = true
    )]
    pub trait VideoSpec {
        /// Returns the host's native video capability flags (8-byte POD, 0-alloc).
        fn capabilities(&self) -> Result<VideoCapabilities, NveModStatus>;
        /// Synchronously allocates a playback session and returns its non-zero `session_id`.
        fn create_session(&self, config: VideoPlayerConfig) -> Result<u32, NveModStatus>;
        /// Tears down and releases a playback session.
        fn close_session(&self, session_id: u32) -> Result<(), NveModStatus>;
        /// Replaces the active media source URI for `session_id`.
        fn set_source(&self, session_id: u32, uri: String) -> Result<(), NveModStatus>;
        /// Starts or resumes playback for `session_id`.
        fn play(&self, session_id: u32) -> Result<(), NveModStatus>;
        /// Pauses playback for `session_id`.
        fn pause(&self, session_id: u32) -> Result<(), NveModStatus>;
        /// Seeks `session_id` to `position_ms` (0-alloc POD for continuous scrubber drags).
        fn seek_ms(&self, session_id: u32, position_ms: u64) -> Result<(), NveModStatus>;
        /// Sets linear audio output volume (`0.0..=1.0`) for `session_id`.
        fn set_volume(&self, session_id: u32, volume: f32) -> Result<(), NveModStatus>;
        /// Sets mute state for `session_id`.
        fn set_muted(&self, session_id: u32, muted: bool) -> Result<(), NveModStatus>;
        /// Enables or disables seamless looping at end-of-item for `session_id`.
        fn set_looping(&self, session_id: u32, looping: bool) -> Result<(), NveModStatus>;
        /// Sets playback speed multiplier (`> 0.0`, finite) for `session_id`.
        fn set_playback_rate(&self, session_id: u32, rate: f32) -> Result<(), NveModStatus>;
        /// Controls whether `session_id` continues playing when its presentation view detaches.
        fn set_allow_background_audio(&self, session_id: u32, allow: bool) -> Result<(), NveModStatus>;
        /// Sets periodic `progress` event interval in milliseconds (`0` disables timers completely).
        fn set_progress_interval_ms(&self, session_id: u32, interval_ms: u32) -> Result<(), NveModStatus>;
        /// Returns a 48-byte POD snapshot of `session_id`'s current playback state (0-alloc).
        fn playback_state(&self, session_id: u32) -> Result<VideoPlaybackSnapshot, NveModStatus>;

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
    }
}
pub use ffi::*;
