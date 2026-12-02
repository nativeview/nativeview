//! Shared camera presentation and facing types used across the `nve.camera.preview` table and
//! pure-Rust negotiation / orientation policy.

/// Physical lens facing direction helper.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nve_store::WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CameraFacing {
    Unknown = 0,
    #[default]
    Back = 1,
    Front = 2,
    External = 3,
}

impl CameraFacing {
    /// Parses a preview facing discriminant (`1..=3`), rejecting `0 = Unknown`.
    #[inline]
    pub const fn from_preview_u8(v: u8) -> Option<Self> {
        match Self::try_from_word(v as u32) {
            Some(Self::Unknown) | None => None,
            some => some,
        }
    }
}
