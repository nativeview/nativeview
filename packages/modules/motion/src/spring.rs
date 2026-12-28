//! Re-exports closed-form damped harmonic oscillator spring physics ([`SpringSpec`],
//! [`SpringState`]) from `nativeview-physics` alongside the [`MotionPreference`] reduced-motion
//! policy derived from [`MediaEnv`].

use nativeview_tables::media::MediaEnv;

pub use nativeview_physics::{
    DEFAULT_REST_DISPLACEMENT, DEFAULT_REST_VELOCITY, SpringPreset, SpringSpec, SpringState,
};

pub use crate::spec::MotionPreference;

impl MotionPreference {
    /// Converts a boolean `prefers-reduced-motion` flag into [`MotionPreference`].
    #[inline]
    pub const fn from_reduced_motion(reduced: bool) -> Self {
        if reduced {
            Self::Reduce
        } else {
            Self::Full
        }
    }

    /// Derives [`MotionPreference`] directly from a live [`MediaEnv`] snapshot.
    #[inline]
    pub const fn from_media_env(env: &MediaEnv) -> Self {
        Self::from_reduced_motion(env.reduced_motion)
    }

    /// Returns `true` when reduced motion is active.
    #[inline]
    pub const fn is_reduced(self) -> bool {
        matches!(self, Self::Reduce)
    }
}
