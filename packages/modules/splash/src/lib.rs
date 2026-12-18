//! Native OS launch screen configuration, hold/dismissal control, live icon geometry metrics,
//! and reactive handoff transitions for Native View Engine.
//!
//! Declare a static launch screen once under `[app.splash]` in `nativeview.toml` so `cargo nv build`
//! generates the matching OS assets across iOS, Android, Web, and macOS. At runtime, hold the
//! launch screen until your app is ready, read the live OS icon bounds via [`SplashMetrics`], and
//! either dismiss with a native [`SplashExit`] (`Instant`, `Fade`, or `ScaleFade`) or hand off to
//! an in-app reactive view via `SplashHandoff` (`feature = "view"`).
//!
//! ## Quickstart
//!
//! ```rust
//! use std::sync::Arc;
//! use nativeview_splash::{MemorySplash, SplashExit, SplashHandle, SplashState};
//!
//! let mem = Arc::new(MemorySplash::new());
//! let splash = SplashHandle::new(mem.clone());
//!
//! splash.prevent_auto_hide()?;
//! assert_eq!(splash.state()?, SplashState::Visible);
//!
//! splash.hide(SplashExit::fade(240))?;
//! assert_eq!(splash.state()?, SplashState::Hidden);
//! assert_eq!(mem.last_exit(), Some(SplashExit::fade(240)));
//! # Ok::<(), nativeview_splash::SplashError>(())
//! ```
//!
//! Inside `nativeview-view` components (`features = ["view"]`), use `SplashHandoff::fade`,
//! `SplashHandoff::scale_fade`, or `SplashHandoff::new` to coordinate readiness and post-paint
//! dismissal, or call `use_splash` for imperative control.
//!
//! ## Supported Platforms
//!
//! | Platform | Launch Screen & Runtime Host |
//! | :--- | :--- |
//! | **iOS** | `UILaunchScreen` + `Assets.car` + UIKit `UIWindow` overlay |
//! | **Android** | `Theme.NvSplash` + API 31+ `android.window.SplashScreen` / API 24–30 `SplashLegacyOverlay` |
//! | **Web / PWA** | `#nv-splash` + `manifest.webmanifest` + `nativeview-splash-web` (`WebSplash`) |
//! | **macOS** | `Info.plist` + `@1x`/`@2x` PNGs + AppKit `NSView` overlay |
//! | **Skia Desktop** | `nativeview-splash-skia` (`SkiaSplashHost` + `SkiaSplashPaintLayer`) |
//! | **Linux (GTK4 / Qt 6)** | `GtkOverlay` / `QWidget` + `QPropertyAnimation` |
//! | **Windows** | Win32 `WS_EX_LAYERED` + `AlphaBlend` overlay with per-monitor DPI |
//! | **Dart & Flutter** | `DartSplashHost` + `NvSplashOverlay` |
//! | **Headless / Tests** | [`MemorySplash`] |
//!
//! ## Feature Flags
//!
//! - `spec` *(default)*: [`SplashState`], [`SplashExit`], [`SplashExitKind`], [`SplashMetrics`],
//!   [`SplashError`], [`SplashHandle`], [`SplashBackend`], [`SplashRules`], [`SPLASH_POLICY`], and
//!   [`MemorySplash`].
//! - `view`: `SplashHandoff`, `use_splash`, `try_use_splash`, `provide_splash`, and
//!   `provide_splash_backend`.
//! - `native`: Native OS host core integration.
//!
//! ## Documentation
//!
//! Full guides covering `[app.splash]` configuration, `SplashHandoff`, `nativeview-motion`
//! shared-element handoff, headless testing, and platform details live in
//! [`packages/modules/splash/docs/`](https://nativeview.org/docs/modules/splash).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]

/// Shared splash configuration policy (`SPLASH_POLICY`) and contract validation rules.
pub mod contract;
mod memory;
/// Generated Direct-FFI hybrid specification for native OS splash screens.
pub mod spec;
/// Reactive `nativeview-view` handoff helper (`SplashHandoff`) and context hooks.
#[cfg(feature = "view")]
pub mod view;

use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_host_services::{ServiceSlot, ServiceSlotId, ServiceSlots, SLOT_SPLASH};

pub use contract::{
    is_in_splash_contract_scope, validate_image_width_dp, validate_splash_exit,
    validate_splash_exit_if_unchecked, validate_splash_metrics, SplashRules,
    DEFAULT_EXIT_DURATION_MS, DEFAULT_EXIT_SCALE_X1000, DEFAULT_IMAGE_WIDTH_DP,
    EXIT_SCALE_IDENTITY_X1000, MAX_EXIT_DURATION_MS, MAX_EXIT_SCALE_X1000, MAX_IMAGE_WIDTH_DP,
    MIN_EXIT_SCALE_X1000, MIN_IMAGE_WIDTH_DP, SPLASH_EXIT_KIND_POLICY, SPLASH_POLICY,
    WEB_OVERLAY_ELEMENT_ID,
};
pub use memory::{load_splash_state, MemorySplash};
pub use spec::{
    box_splash_host_ops, DirectSplashClient, NvModSplashHostOps, SplashBackend, SplashContract,
    SplashExit, SplashExitKind, SplashMetrics, SplashProvider, SplashService, SplashState,
    NV_MOD_SPLASH_SCHEMA_HASH, NV_MOD_SPLASH_SERVICE_ID,
};
#[cfg(feature = "view")]
pub use view::{provide_splash, provide_splash_backend, try_use_splash, use_splash, SplashHandoff};

/// Wire method ID for [`SplashBackend::prevent_auto_hide`].
pub const METHOD_PREVENT_AUTO_HIDE: u32 = spec::NV_MOD_SPLASH_METHOD_PREVENT_AUTO_HIDE;
/// Wire method ID for [`SplashBackend::hide`].
pub const METHOD_HIDE: u32 = spec::NV_MOD_SPLASH_METHOD_HIDE;
/// Wire method ID for [`SplashBackend::state`].
pub const METHOD_STATE: u32 = spec::NV_MOD_SPLASH_METHOD_STATE;
/// Wire method ID for [`SplashBackend::metrics`].
pub const METHOD_METRICS: u32 = spec::NV_MOD_SPLASH_METHOD_METRICS;

/// Ergonomic Rust error mapped losslessly from [`NvModStatus`] for splash operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SplashError {
    /// Exit parameters or returned geometry metrics failed [`SplashRules`] validation.
    Validation,
    /// The current OS/runtime does not expose a native launch screen controller.
    Unsupported,
    /// The host denied access to the splash controller.
    PermissionDenied,
    /// An in-flight splash operation was cancelled.
    Cancelled,
    /// An underlying OS or I/O failure occurred.
    Io,
    /// An unexpected internal host error occurred.
    Internal,
    /// Any other [`NvModStatus`] code returned by the host.
    Status(NvModStatus),
}

const SPLASH_ERROR_STATUS_MAP: &[(u8, SplashError, NvModStatus)] = &[
    (1, SplashError::Validation, NvModStatus::InvalidArg),
    (2, SplashError::Unsupported, NvModStatus::Unsupported),
    (3, SplashError::PermissionDenied, NvModStatus::PermissionDenied),
    (4, SplashError::Cancelled, NvModStatus::Cancelled),
    (5, SplashError::Io, NvModStatus::IoError),
    (6, SplashError::Internal, NvModStatus::InternalError),
];

impl SplashError {
    #[inline]
    const fn kind_id(self) -> u8 {
        match self {
            Self::Validation => 1,
            Self::Unsupported => 2,
            Self::PermissionDenied => 3,
            Self::Cancelled => 4,
            Self::Io => 5,
            Self::Internal => 6,
            Self::Status(_) => 0,
        }
    }

    /// Converts this error back into its canonical [`NvModStatus`].
    #[must_use]
    #[inline]
    pub const fn status(self) -> NvModStatus {
        if let Self::Status(st) = self {
            return st;
        }
        let target = self.kind_id();
        let mut i = 0;
        while i < SPLASH_ERROR_STATUS_MAP.len() {
            let (id, _, st) = SPLASH_ERROR_STATUS_MAP[i];
            if id == target {
                return st;
            }
            i += 1;
        }
        NvModStatus::InternalError
    }
}

impl From<NvModStatus> for SplashError {
    #[inline]
    fn from(status: NvModStatus) -> Self {
        let mut i = 0;
        while i < SPLASH_ERROR_STATUS_MAP.len() {
            let (_, err, st) = SPLASH_ERROR_STATUS_MAP[i];
            if st as i32 == status as i32 {
                return err;
            }
            i += 1;
        }
        Self::Status(status)
    }
}

impl From<SplashError> for NvModStatus {
    #[inline]
    fn from(err: SplashError) -> Self {
        err.status()
    }
}

impl fmt::Display for SplashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation => f.write_str("invalid splash exit or metrics parameters"),
            Self::Unsupported => f.write_str("native splash controller is unsupported on this runtime"),
            Self::PermissionDenied => f.write_str("splash controller permission denied"),
            Self::Cancelled => f.write_str("splash operation cancelled"),
            Self::Io => f.write_str("splash I/O failure"),
            Self::Internal => f.write_str("internal splash host error"),
            Self::Status(st) => write!(f, "splash host error ({st:?})"),
        }
    }
}

impl std::error::Error for SplashError {}

impl SplashExit {
    /// Creates an immediate zero-duration exit transition (`SplashExitKind::Instant`).
    #[must_use]
    #[inline]
    pub const fn instant() -> Self {
        Self {
            kind: SplashExitKind::Instant,
            duration_ms: 0,
            scale_x1000: EXIT_SCALE_IDENTITY_X1000,
        }
    }

    /// Creates an opacity cross-fade exit transition over `duration_ms` milliseconds.
    #[must_use]
    #[inline]
    pub const fn fade(duration_ms: u32) -> Self {
        Self {
            kind: SplashExitKind::Fade,
            duration_ms,
            scale_x1000: EXIT_SCALE_IDENTITY_X1000,
        }
    }

    /// Creates a [`SplashExitKind::Fade`] using [`DEFAULT_EXIT_DURATION_MS`].
    #[must_use]
    #[inline]
    pub const fn default_fade() -> Self {
        Self::fade(DEFAULT_EXIT_DURATION_MS)
    }

    /// Creates a simultaneous scale-and-fade exit transition over `duration_ms` milliseconds.
    ///
    /// Converts `scale` safely into `scale_x1000`: non-finite or negative values map to `0` (which
    /// [`validate_splash_exit`] rejects with [`SplashError::Validation`]), and values above
    /// `u32::MAX / EXIT_SCALE_IDENTITY_X1000` saturate to `u32::MAX` (also rejected by validation).
    #[must_use]
    #[inline]
    pub fn scale_fade(duration_ms: u32, scale: f32) -> Self {
        let scale_x1000 = if !scale.is_finite() || scale < 0.0 {
            0
        } else {
            let scaled = (scale as f64 * f64::from(EXIT_SCALE_IDENTITY_X1000)).round();
            if scaled >= u32::MAX as f64 {
                u32::MAX
            } else {
                scaled as u32
            }
        };
        Self {
            kind: SplashExitKind::ScaleFade,
            duration_ms,
            scale_x1000,
        }
    }

    /// Creates a [`SplashExitKind::ScaleFade`] using [`DEFAULT_EXIT_DURATION_MS`] and
    /// [`DEFAULT_EXIT_SCALE_X1000`].
    #[must_use]
    #[inline]
    pub const fn default_scale_fade() -> Self {
        Self {
            kind: SplashExitKind::ScaleFade,
            duration_ms: DEFAULT_EXIT_DURATION_MS,
            scale_x1000: DEFAULT_EXIT_SCALE_X1000,
        }
    }

    /// Validates this exit transition against [`SplashRules`] with zero heap allocation.
    #[inline]
    pub fn validate(&self) -> Result<(), SplashError> {
        validate_splash_exit(self).map_err(SplashError::from)
    }
}

impl SplashMetrics {
    /// Returns zeroed, hidden [`SplashMetrics`] with `has_icon_rect == false`.
    #[must_use]
    #[inline]
    pub const fn empty() -> Self {
        Self {
            visible: false,
            has_icon_rect: false,
            icon_x: 0.0,
            icon_y: 0.0,
            icon_width: 0.0,
            icon_height: 0.0,
            viewport_width: 0.0,
            viewport_height: 0.0,
        }
    }

    /// Validates these geometry metrics against [`SplashRules`] with zero heap allocation.
    #[inline]
    pub fn validate(&self) -> Result<(), SplashError> {
        validate_splash_metrics(self).map_err(SplashError::from)
    }
}

impl ServiceSlot for SplashService {
    const SLOT: ServiceSlotId = SLOT_SPLASH;
}

/// No-op [`SplashBackend`] reporting an already-hidden splash screen when no host provider is
/// registered.
#[derive(Debug, Clone, Copy, Default)]
struct NoopSplash;

impl SplashBackend for NoopSplash {
    #[inline]
    fn prevent_auto_hide(&self) -> Result<(), NvModStatus> {
        Ok(())
    }

    #[inline]
    fn hide(&self, exit: SplashExit) -> Result<(), NvModStatus> {
        validate_splash_exit_if_unchecked(&exit)
    }

    #[inline]
    fn state(&self) -> Result<SplashState, NvModStatus> {
        Ok(SplashState::Hidden)
    }

    #[inline]
    fn metrics(&self) -> Result<SplashMetrics, NvModStatus> {
        Ok(SplashMetrics::empty())
    }
}

/// Adapter bridging `Arc<SplashService>` (resolved from `ServiceSlots`) to [`SplashBackend`].
struct ServiceBackend(Arc<SplashService>);

impl SplashBackend for ServiceBackend {
    #[inline]
    fn prevent_auto_hide(&self) -> Result<(), NvModStatus> {
        self.0.prevent_auto_hide()
    }

    #[inline]
    fn hide(&self, exit: SplashExit) -> Result<(), NvModStatus> {
        self.0.hide(exit)
    }

    #[inline]
    fn state(&self) -> Result<SplashState, NvModStatus> {
        self.0.state()
    }

    #[inline]
    fn metrics(&self) -> Result<SplashMetrics, NvModStatus> {
        self.0.metrics()
    }
}

#[derive(Clone)]
enum SplashSource {
    Backend(Arc<dyn SplashBackend>),
    /// The window's Direct-FFI host, connected afresh for every call so no client outlives the
    /// window binding.
    #[cfg(feature = "view")]
    Host(nativeview_app::DirectHostHandle),
}

/// Cloneable UI-thread handle to any [`SplashBackend`] (`MemorySplash`, `SplashService`, a
/// platform host) or to the window's Direct-FFI splash host.
#[derive(Clone)]
pub struct SplashHandle {
    source: SplashSource,
    _ui_thread: PhantomData<Rc<()>>,
}

impl fmt::Debug for SplashHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SplashHandle")
            .field("state", &self.state())
            .finish()
    }
}

impl SplashHandle {
    /// Wraps any [`SplashBackend`] into a [`SplashHandle`].
    #[must_use]
    #[inline]
    pub fn new(backend: Arc<dyn SplashBackend>) -> Self {
        Self::from_source(SplashSource::Backend(backend))
    }

    #[inline]
    fn from_source(source: SplashSource) -> Self {
        Self {
            source,
            _ui_thread: PhantomData,
        }
    }

    /// Handle that connects `DirectSplashClient` through `host` for every call and behaves like
    /// [`Self::noop`] while the host does not provide the splash module.
    #[cfg(feature = "view")]
    #[must_use]
    #[inline]
    pub fn from_direct_host(host: nativeview_app::DirectHostHandle) -> Self {
        Self::from_source(SplashSource::Host(host))
    }

    /// Returns a lightweight no-op handle reporting [`SplashState::Hidden`].
    #[must_use]
    #[inline]
    pub fn noop() -> Self {
        Self::new(Arc::new(NoopSplash))
    }

    /// Resolves a [`SplashHandle`] from `SLOT_SPLASH` in `slots`, if registered.
    #[must_use]
    pub fn from_slots(slots: &ServiceSlots) -> Option<Self> {
        let service = slots.get_arc::<SplashService>()?;
        Some(Self::new(Arc::new(ServiceBackend(service))))
    }

    #[inline]
    fn with_backend<R>(&self, f: impl FnOnce(&dyn SplashBackend) -> R) -> R {
        match &self.source {
            SplashSource::Backend(backend) => f(&**backend),
            #[cfg(feature = "view")]
            SplashSource::Host(host) => match host.client::<DirectSplashClient>() {
                Some(client) => f(&*client),
                None => f(&NoopSplash),
            },
        }
    }

    /// Instructs the host to hold the native OS launch screen open until [`Self::hide`] is called.
    #[inline]
    pub fn prevent_auto_hide(&self) -> Result<(), SplashError> {
        self.with_backend(|b| b.prevent_auto_hide())
            .map_err(SplashError::from)
    }

    /// Validates `exit` and dismisses the native OS launch screen.
    #[inline]
    pub fn hide(&self, exit: SplashExit) -> Result<(), SplashError> {
        validate_splash_exit(&exit)?;
        self.with_backend(|b| b.hide(exit))
            .map_err(SplashError::from)
    }

    /// Dismisses the native OS launch screen immediately ([`SplashExit::instant`]).
    #[inline]
    pub fn hide_instant(&self) -> Result<(), SplashError> {
        self.hide(SplashExit::instant())
    }

    /// Dismisses the native OS launch screen with a fade over `duration_ms` milliseconds.
    #[inline]
    pub fn hide_fade(&self, duration_ms: u32) -> Result<(), SplashError> {
        self.hide(SplashExit::fade(duration_ms))
    }

    /// Dismisses the native OS launch screen with a scale-and-fade over `duration_ms` milliseconds.
    #[inline]
    pub fn hide_scale_fade(&self, duration_ms: u32, scale: f32) -> Result<(), SplashError> {
        self.hide(SplashExit::scale_fade(duration_ms, scale))
    }

    /// Queries the current [`SplashState`].
    #[inline]
    pub fn state(&self) -> Result<SplashState, SplashError> {
        self.with_backend(|b| b.state()).map_err(SplashError::from)
    }

    /// Queries and validates the current [`SplashMetrics`].
    #[inline]
    pub fn metrics(&self) -> Result<SplashMetrics, SplashError> {
        let metrics = self
            .with_backend(|b| b.metrics())
            .map_err(SplashError::from)?;
        validate_splash_metrics(&metrics)?;
        Ok(metrics)
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;

    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStartedMdx;

    #[doc = include_str!("../docs/shared-element-handoff.mdx")]
    pub struct SharedElementHandoffMdx;

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    pub struct TestingAndPlatformsMdx;
}
