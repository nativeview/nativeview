//! Direct-FFI host interface spec for `nativeview-splash` (`interface_id = 0x0021`).

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "splash")]
pub mod ffi {
    /// Lifecycle state of the native OS launch screen / splash overlay.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SplashState {
        /// The native launch screen is currently visible on top of the app surface.
        Visible = 1,
        /// An animated hide transition (`Fade` or `ScaleFade`) is currently running.
        Hiding = 2,
        /// The native launch screen has been dismissed and removed.
        Hidden = 3,
    }

    /// Exit transition curve applied when dismissing the native OS splash screen.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SplashExitKind {
        /// Remove the native splash immediately on the next frame (used for in-app handoff).
        Instant = 1,
        /// Cross-fade the native splash opacity from 1.0 to 0.0 over `duration_ms`.
        Fade = 2,
        /// Simultaneously scale to `scale_x1000 / 1000.0` and fade opacity to 0.0 over `duration_ms`.
        ScaleFade = 3,
    }

    /// Exit transition parameters passed to [`SplashSpec::hide`].
    #[nv_hybrid_struct]
    pub struct SplashExit {
        /// Exit transition kind (`Instant`, `Fade`, or `ScaleFade`).
        pub kind: SplashExitKind,
        /// Transition duration in milliseconds (`0` for `Instant`, `0..=MAX_EXIT_DURATION_MS` otherwise).
        pub duration_ms: u32,
        /// Target scale factor multiplied by 1000 for `ScaleFade` (e.g. `1080` = `1.08x`).
        pub scale_x1000: u32,
    }

    /// Geometry and visibility metrics reported by the native OS launch screen.
    #[nv_hybrid_struct]
    pub struct SplashMetrics {
        /// Whether the native launch screen is currently visible (`Visible` or `Hiding`).
        pub visible: bool,
        /// Whether the host reported a valid splash icon/logo bounding rectangle.
        pub has_icon_rect: bool,
        /// Icon left X coordinate in logical viewport pixels (`dp`/`pt`).
        pub icon_x: f32,
        /// Icon top Y coordinate in logical viewport pixels (`dp`/`pt`).
        pub icon_y: f32,
        /// Icon width in logical viewport pixels (`dp`/`pt`).
        pub icon_width: f32,
        /// Icon height in logical viewport pixels (`dp`/`pt`).
        pub icon_height: f32,
        /// Viewport width in logical pixels (`dp`/`pt`).
        pub viewport_width: f32,
        /// Viewport height in logical pixels (`dp`/`pt`).
        pub viewport_height: f32,
    }

    /// Native OS launch screen hold, geometry metrics, and handoff transitions (`interface_id = 0x0021`).
    #[nv_hybrid_module(
        name = "Splash",
        binding = "direct",
        impl = "host",
        interface_id = 0x0021,
        contract = "crate::SplashRules"
    )]
    pub trait SplashSpec {
        /// Instructs the host to hold the native OS launch screen open until [`Self::hide`] is called.
        fn prevent_auto_hide(&self) -> Result<(), NvModStatus>;
        /// Dismisses the native OS launch screen using the validated `exit` transition.
        fn hide(&self, exit: SplashExit) -> Result<(), NvModStatus>;
        /// Queries the current [`SplashState`] (`Visible`, `Hiding`, or `Hidden`).
        fn state(&self) -> Result<SplashState, NvModStatus>;
        /// Queries the current splash visibility, viewport size, and icon bounding rectangle.
        fn metrics(&self) -> Result<SplashMetrics, NvModStatus>;
    }
}

pub use ffi::*;
