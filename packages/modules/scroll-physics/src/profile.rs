//! Platform-tuned scroll physics presets ([`ScrollPhysicsProfile`]) and [`PlatformScrollPhysics`]
//! engine constructors.

use nativeview_physics::{DecaySpec, RubberBandSpec, SmoothWheelSpec, SpringSpec};

use crate::behavior::{ScrollBehavior, SnapQuery, SpringReturn};
use crate::pool::PooledScrollPhysics;

/// Apple asymptote rubber-band drag resistance: `sign(raw) * c*|raw|*D / (D + c*|raw|)`.
#[inline]
pub fn rubber_band_forward(raw: f32, viewport: f32) -> f32 {
    RubberBandSpec::APPLE.forward(raw, viewport)
}

/// Exact inverse of [`rubber_band_forward`] for smooth drag unwinding.
#[inline]
pub fn rubber_band_inverse(visual: f32, viewport: f32) -> f32 {
    RubberBandSpec::APPLE.inverse(visual, viewport)
}

/// Platform-tuned scroll physics profile (`deceleration`, spring frequency, wheel line step,
/// smooth-wheel time constant, and default rubber-band elasticity).
///
/// # Examples
///
/// ```rust
/// use nativeview_scroll_physics::ScrollPhysicsProfile;
///
/// assert!(ScrollPhysicsProfile::Apple.rubber_band_default());
/// assert!(!ScrollPhysicsProfile::Windows.rubber_band_default());
/// assert_eq!(ScrollPhysicsProfile::Windows.px_per_line(), 48.0);
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nativeview_store::ReprEnum)]
pub enum ScrollPhysicsProfile {
    /// macOS / iOS (`UIScrollView` / `NSScrollView` deceleration, rubber-band on by default).
    Apple = 0,
    /// Android (`OverScroller` deceleration, elastic stretch on by default).
    Android = 1,
    /// Windows desktop (`48 px` wheel line step, clamp by default).
    Windows = 2,
    /// Linux desktop (`40 px` wheel line step, clamp by default).
    Linux = 3,
}

impl Default for ScrollPhysicsProfile {
    #[inline]
    fn default() -> Self {
        Self::platform_default()
    }
}

impl ScrollPhysicsProfile {
    /// Returns the compile-target platform profile.
    #[inline]
    pub const fn platform_default() -> Self {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            Self::Apple
        }
        #[cfg(target_os = "android")]
        {
            Self::Android
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "windows"
        )))]
        {
            Self::Linux
        }
    }

    /// Per-millisecond exponential momentum deceleration factor.
    #[inline]
    pub const fn deceleration_per_ms(self) -> f32 {
        self.decay_spec().deceleration_per_ms.0
    }

    /// Natural angular frequency (rad/s) for overscroll return and snap springs.
    #[inline]
    pub const fn spring_omega(self) -> f32 {
        match self {
            Self::Apple => 18.0,
            Self::Android | Self::Windows | Self::Linux => 20.0,
        }
    }

    /// Smooth-wheel exponential easing time constant in seconds.
    #[inline]
    pub const fn wheel_smooth_tau(self) -> f32 {
        self.smooth_wheel_spec().tau_s
    }

    /// Default logical pixels scrolled per discrete mouse-wheel line step.
    #[inline]
    pub const fn px_per_line(self) -> f32 {
        match self {
            Self::Windows => 48.0,
            Self::Apple | Self::Android | Self::Linux => 40.0,
        }
    }

    /// Whether scroll containers bounce by default under this platform profile.
    #[inline]
    pub const fn rubber_band_default(self) -> bool {
        matches!(self, Self::Apple | Self::Android)
    }

    /// Inertial fling [`DecaySpec`] for this profile.
    #[inline]
    pub const fn decay_spec(self) -> DecaySpec {
        match self {
            Self::Apple => DecaySpec::apple(),
            Self::Android => DecaySpec::android(),
            Self::Windows | Self::Linux => DecaySpec::desktop(),
        }
    }

    /// Critically-damped return/snap [`SpringSpec`] for this profile.
    #[inline]
    pub fn spring_spec(self) -> SpringSpec {
        SpringReturn::from_omega(self.spring_omega()).0
    }

    /// Discrete mouse-wheel [`SmoothWheelSpec`] for this profile.
    #[inline]
    pub const fn smooth_wheel_spec(self) -> SmoothWheelSpec {
        match self {
            Self::Apple => SmoothWheelSpec::apple(),
            Self::Windows => SmoothWheelSpec::windows(),
            Self::Android | Self::Linux => SmoothWheelSpec::default_smooth(),
        }
    }
}

impl ScrollBehavior for ScrollPhysicsProfile {
    #[inline]
    fn bounce_by_default(&self) -> bool {
        self.rubber_band_default()
    }

    #[inline]
    fn rubber_band_spec(&self) -> Option<RubberBandSpec> {
        Some(RubberBandSpec::APPLE)
    }

    #[inline]
    fn decay_spec(&self) -> Option<DecaySpec> {
        Some((*self).decay_spec())
    }

    #[inline]
    fn snap_target(&self, _query: SnapQuery) -> Option<f32> {
        None
    }

    #[inline]
    fn return_spring(&self) -> SpringSpec {
        (*self).spring_spec()
    }

    #[inline]
    fn smooth_wheel_spec(&self) -> Option<SmoothWheelSpec> {
        Some((*self).smooth_wheel_spec())
    }

    #[inline]
    fn px_per_line(&self) -> f32 {
        (*self).px_per_line()
    }
}

/// Platform-preset [`PooledScrollPhysics`] engine ready to install onto `LaidOutScene`,
/// `SkiaBackend`, or `DesktopSession`.
pub type PlatformScrollPhysics = PooledScrollPhysics<ScrollPhysicsProfile>;

impl PlatformScrollPhysics {
    /// Creates an engine using the compile-target platform profile.
    #[inline]
    pub fn platform_default() -> Self {
        Self::new(ScrollPhysicsProfile::platform_default())
    }

    /// Creates an engine tuned with [`ScrollPhysicsProfile::Apple`].
    #[inline]
    pub fn apple() -> Self {
        Self::new(ScrollPhysicsProfile::Apple)
    }

    /// Creates an engine tuned with [`ScrollPhysicsProfile::Android`].
    #[inline]
    pub fn android() -> Self {
        Self::new(ScrollPhysicsProfile::Android)
    }

    /// Creates an engine tuned with [`ScrollPhysicsProfile::Windows`].
    #[inline]
    pub fn windows() -> Self {
        Self::new(ScrollPhysicsProfile::Windows)
    }

    /// Creates an engine tuned with [`ScrollPhysicsProfile::Linux`].
    #[inline]
    pub fn linux() -> Self {
        Self::new(ScrollPhysicsProfile::Linux)
    }

    /// Returns the currently active [`ScrollPhysicsProfile`].
    #[inline]
    pub fn profile(&self) -> ScrollPhysicsProfile {
        *self.behavior()
    }

    /// Switches the active [`ScrollPhysicsProfile`] at runtime.
    #[inline]
    pub fn set_profile(&mut self, profile: ScrollPhysicsProfile) {
        *self.behavior_mut() = profile;
    }
}
