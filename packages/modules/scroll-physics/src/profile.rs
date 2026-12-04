//! Platform-tuned scroll physics presets ([`ScrollPhysicsProfile`]) and [`PlatformScrollPhysics`]
//! engine constructors.

use nativeview_physics::{DecaySpec, RubberBandSpec, SmoothWheelSpec, SpringSpec};

use crate::axis::{
    MAX_VELOCITY_PX_S, SMOOTH_WHEEL_EPS_PX, SPRING_POS_EPS_PX, SPRING_VEL_EPS_PX_S,
    VELOCITY_STOP_EPS_PX_S,
};
use crate::behavior::{ScrollBehavior, SnapQuery};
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
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollPhysicsProfile {
    Apple = 0,
    Android = 1,
    Windows = 2,
    Linux = 3,
}

impl Default for ScrollPhysicsProfile {
    #[inline]
    fn default() -> Self {
        Self::platform_default()
    }
}

impl ScrollPhysicsProfile {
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

    #[inline]
    pub const fn deceleration_per_ms(self) -> f32 {
        match self {
            Self::Apple => 0.998,
            Self::Android => 0.997,
            Self::Windows | Self::Linux => 0.996,
        }
    }

    #[inline]
    pub const fn spring_omega(self) -> f32 {
        match self {
            Self::Apple => 18.0,
            Self::Android | Self::Windows | Self::Linux => 20.0,
        }
    }

    #[inline]
    pub const fn wheel_smooth_tau(self) -> f32 {
        match self {
            Self::Apple => 0.045,
            Self::Windows => 0.060,
            Self::Android | Self::Linux => 0.050,
        }
    }

    #[inline]
    pub const fn px_per_line(self) -> f32 {
        match self {
            Self::Windows => 48.0,
            Self::Apple | Self::Android | Self::Linux => 40.0,
        }
    }

    #[inline]
    pub const fn rubber_band_default(self) -> bool {
        matches!(self, Self::Apple | Self::Android)
    }

    #[inline]
    pub const fn decay_spec(self) -> DecaySpec {
        DecaySpec {
            deceleration_per_ms: self.deceleration_per_ms(),
            stop_velocity_eps: VELOCITY_STOP_EPS_PX_S,
            max_velocity: MAX_VELOCITY_PX_S,
        }
    }

    #[inline]
    pub fn spring_spec(self) -> SpringSpec {
        SpringSpec::from_omega(self.spring_omega())
            .with_rest_thresholds(SPRING_POS_EPS_PX, SPRING_VEL_EPS_PX_S)
    }

    #[inline]
    pub const fn smooth_wheel_spec(self) -> SmoothWheelSpec {
        SmoothWheelSpec::new(self.wheel_smooth_tau(), SMOOTH_WHEEL_EPS_PX)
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
    #[inline]
    pub fn platform_default() -> Self {
        Self::new(ScrollPhysicsProfile::platform_default())
    }

    #[inline]
    pub fn apple() -> Self {
        Self::new(ScrollPhysicsProfile::Apple)
    }

    #[inline]
    pub fn android() -> Self {
        Self::new(ScrollPhysicsProfile::Android)
    }

    #[inline]
    pub fn windows() -> Self {
        Self::new(ScrollPhysicsProfile::Windows)
    }

    #[inline]
    pub fn linux() -> Self {
        Self::new(ScrollPhysicsProfile::Linux)
    }

    #[inline]
    pub fn profile(&self) -> ScrollPhysicsProfile {
        *self.behavior()
    }

    #[inline]
    pub fn set_profile(&mut self, profile: ScrollPhysicsProfile) {
        *self.behavior_mut() = profile;
    }
}
