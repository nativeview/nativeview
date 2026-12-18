//! Named [`SpringSpec`] presets ([`SpringPreset`]) for preset pickers and persisted settings.

use super::SpringSpec;

/// One of the built-in named [`SpringSpec`] constructors.
///
/// # Examples
///
/// ```rust
/// use nativeview_physics::{SpringPreset, SpringSpec};
///
/// assert_eq!(SpringPreset::Bouncy.spec(), SpringSpec::bouncy());
/// assert_eq!(SpringPreset::parse("Gentle"), Some(SpringPreset::Gentle));
/// assert_eq!(SpringPreset::matching(400.2, 30.1, 1.0), Some(SpringPreset::Snappy));
/// assert_eq!(SpringPreset::matching(250.0, 30.0, 1.0), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SpringPreset {
    /// [`SpringSpec::snappy`].
    #[default]
    Snappy,
    /// [`SpringSpec::gentle`].
    Gentle,
    /// [`SpringSpec::bouncy`].
    Bouncy,
    /// [`SpringSpec::stiff`].
    Stiff,
}

impl SpringPreset {
    /// Every preset, in declaration (discriminant) order.
    pub const ALL: [Self; 4] = [Self::Snappy, Self::Gentle, Self::Bouncy, Self::Stiff];

    /// Stable lowercase identifier (`"snappy"`).
    #[inline]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Snappy => "snappy",
            Self::Gentle => "gentle",
            Self::Bouncy => "bouncy",
            Self::Stiff => "stiff",
        }
    }

    /// Human-readable English label (`"Snappy"`).
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Snappy => "Snappy",
            Self::Gentle => "Gentle",
            Self::Bouncy => "Bouncy",
            Self::Stiff => "Stiff",
        }
    }

    /// The preset's spring parameters.
    #[inline]
    pub const fn spec(self) -> SpringSpec {
        match self {
            Self::Snappy => SpringSpec::snappy(),
            Self::Gentle => SpringSpec::gentle(),
            Self::Bouncy => SpringSpec::bouncy(),
            Self::Stiff => SpringSpec::stiff(),
        }
    }

    /// Parses an [`Self::id`] (ASCII case-insensitive, trimmed).
    pub fn parse(id: &str) -> Option<Self> {
        let id = id.trim();
        Self::ALL.into_iter().find(|p| p.id().eq_ignore_ascii_case(id))
    }

    /// The preset whose parameters match `stiffness` / `damping` / `mass` within slider
    /// resolution (`0.5` / `0.25` / `0.04`), if any.
    pub fn matching(stiffness: f32, damping: f32, mass: f32) -> Option<Self> {
        Self::ALL.into_iter().find(|p| {
            let s = p.spec();
            (s.stiffness - stiffness).abs() < 0.5
                && (s.damping - damping).abs() < 0.25
                && (s.mass - mass).abs() < 0.04
        })
    }
}
