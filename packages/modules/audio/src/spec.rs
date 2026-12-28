#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "audio")]
pub mod ffi {
    /// Lifecycle playback state of a loaded audio clip.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PlaybackState {
        Idle = 0,
        Playing = 1,
        Paused = 2,
        Stopped = 3,
        Ended = 4,
    }

    /// Lockscreen or system transport control event from OS Now Playing / MediaSession.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum RemoteCommand {
        Play = 0,
        Pause = 1,
        TogglePlayPause = 2,
        Stop = 3,
        NextTrack = 4,
        PreviousTrack = 5,
        SeekForward = 6,
        SeekBackward = 7,
        SeekTo = 8,
    }

    /// Wire audio payload format for clips and captured recordings.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AudioFormat {
        PcmF32 = 0,
        PcmI16 = 1,
        Wav = 2,
        Opus = 3,
        Aac = 4,
        WebmOpus = 5,
        Mp3 = 6,
        Auto = 7,
    }

    /// Lifecycle state of an OS or browser Speech-to-Text session.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SpeechStatus {
        Idle = 0,
        Listening = 1,
        Final = 2,
        Unavailable = 3,
        Denied = 4,
    }

    /// Honest per-host capability matrix reported by the active OS provider.
    #[repr(C)]
    #[nv_hybrid_struct(size = 5)]
    pub struct AudioCapabilities {
        #[offset(0)]
        pub playback: bool,
        #[offset(1)]
        pub rate_control: bool,
        #[offset(2)]
        pub now_playing: bool,
        #[offset(3)]
        pub mic_capture: bool,
        #[offset(4)]
        pub speech_to_text: bool,
    }

    /// Point-in-time playback snapshot for one loaded clip handle.
    #[repr(C)]
    #[nv_hybrid_struct(size = 24)]
    pub struct PlaybackStatus {
        #[offset(0)]
        pub clip_id: u32,
        #[offset(4)]
        pub position_ms: u32,
        #[offset(8)]
        pub duration_ms: u32,
        #[offset(12)]
        pub rate: f32,
        #[offset(16)]
        pub volume: f32,
        #[offset(20)]
        pub state: PlaybackState,
        #[offset(21)]
        pub looping: bool,
        #[offset(22)]
        pub reserved: u16,
    }

    /// Real-time microphone level meter sample emitted during capture.
    #[repr(C)]
    #[nv_hybrid_struct(size = 16)]
    pub struct MeterReading {
        #[offset(0)]
        pub rms: f32,
        #[offset(4)]
        pub peak: f32,
        #[offset(8)]
        pub duration_ms: u32,
        #[offset(12)]
        pub clipped: bool,
        #[offset(13)]
        pub reserved0: u8,
        #[offset(14)]
        pub reserved1: u16,
    }

    /// Lockscreen or media-key transport command delivered by the OS.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct RemoteCommandEvent {
        #[offset(0)]
        pub position_ms: u32,
        #[offset(4)]
        pub command: RemoteCommand,
        #[offset(5)]
        pub has_position: bool,
        #[offset(6)]
        pub reserved: u16,
    }

    /// Metadata published to OS Now Playing / MediaSession lockscreen surfaces.
    #[nv_hybrid_struct]
    pub struct NowPlayingMetadata {
        pub title: String,
        pub artist: String,
        pub album: String,
        pub artwork_url: String,
        pub duration_ms: u32,
        pub elapsed_ms: u32,
        pub rate: f32,
        pub playing: bool,
    }

    /// Microphone capture parameters.
    #[nv_hybrid_struct]
    pub struct CaptureConfig {
        /// Desired sample rate in Hz (e.g. 16000 or 48000; 0 uses the OS default).
        pub sample_rate: u32,
        /// Channel count (1 = mono, 2 = stereo).
        pub channels: u8,
        /// Metering callback cadence in milliseconds (clamped to >= 16 ms by hosts).
        pub meter_interval_ms: u32,
    }

    /// Recorded audio payload returned when microphone capture stops.
    #[nv_hybrid_struct]
    pub struct CapturedAudio {
        pub format: AudioFormat,
        pub sample_rate: u32,
        pub channels: u8,
        pub duration_ms: u32,
        pub data: Vec<u8>,
    }

    /// Configuration for OS or Web Speech-to-Text recognition.
    #[nv_hybrid_struct]
    pub struct SpeechConfig {
        /// BCP-47 locale tag (e.g. `"en-US"`); empty string uses the OS default locale.
        pub locale: String,
        pub interim_results: bool,
        pub on_device_only: bool,
    }

    /// Interim or final transcript emitted by the OS speech recognizer.
    #[nv_hybrid_struct]
    pub struct SpeechResult {
        pub transcript: String,
        pub confidence: f32,
        pub is_final: bool,
        pub status: SpeechStatus,
    }

    #[nv_hybrid_module(name = "Audio", binding = "direct", impl = "host")]
    pub trait AudioSpec {
        /// Query which audio capabilities are backed by real OS APIs on this host.
        fn capabilities(&self) -> Result<AudioCapabilities, NvModStatus>;
        /// Decode and register an audio clip in memory, returning a non-zero clip handle.
        fn load_clip(&self, data: Vec<u8>, format: AudioFormat) -> Result<u32, NvModStatus>;
        /// Release a previously loaded clip handle.
        fn unload_clip(&self, clip_id: u32) -> Result<(), NvModStatus>;
        /// Start or resume playback of a loaded clip with volume (`0.0..=1.0`) and rate (`0.25..=4.0`).
        fn play(&self, clip_id: u32, volume: f32, rate: f32, looping: bool)
        -> Result<(), NvModStatus>;
        /// Pause playback while retaining the current playhead position.
        fn pause(&self, clip_id: u32) -> Result<(), NvModStatus>;
        /// Stop playback and reset the playhead position to 0 ms.
        fn stop(&self, clip_id: u32) -> Result<(), NvModStatus>;
        /// Scrub playback position to `position_ms` (clamped to clip duration).
        fn seek(&self, clip_id: u32, position_ms: u32) -> Result<(), NvModStatus>;
        /// Update playback rate in real time (e.g. `1.0`, `1.5`, `2.0`).
        fn set_rate(&self, clip_id: u32, rate: f32) -> Result<(), NvModStatus>;
        /// Update playback gain (`0.0..=1.0`).
        fn set_volume(&self, clip_id: u32, volume: f32) -> Result<(), NvModStatus>;
        /// Read the current playback status snapshot for a clip handle.
        fn playback_status(&self, clip_id: u32) -> Result<PlaybackStatus, NvModStatus>;
        /// Publish metadata and playback state to OS Now Playing / MediaSession.
        fn set_now_playing(&self, metadata: NowPlayingMetadata) -> Result<(), NvModStatus>;
        /// Clear OS Now Playing / MediaSession metadata.
        fn clear_now_playing(&self) -> Result<(), NvModStatus>;
        /// Start microphone capture with real-time RMS metering.
        async fn start_capture(&self, config: CaptureConfig) -> Result<(), NvModStatus>;
        /// Stop microphone capture and return the recorded audio buffer.
        async fn stop_capture(&self) -> Result<CapturedAudio, NvModStatus>;
        /// Start OS or browser Speech-to-Text recognition.
        async fn start_speech(&self, config: SpeechConfig) -> Result<(), NvModStatus>;
        /// Stop an active Speech-to-Text session.
        fn stop_speech(&self) -> Result<(), NvModStatus>;
        /// Delivered when the user triggers a lockscreen or media-key control.
        #[event]
        fn remote_command(&self, event: RemoteCommandEvent);
        /// Delivered periodically during active microphone capture with RMS and peak levels.
        #[event]
        fn capture_meter(&self, reading: MeterReading);
        /// Delivered when the OS speech recognizer produces an interim or final transcript.
        #[event]
        fn speech_result(&self, result: SpeechResult);
    }
}
pub use ffi::*;
