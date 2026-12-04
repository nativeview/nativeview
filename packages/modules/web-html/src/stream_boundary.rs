//! Streaming SSR boundary markers (`nve.stream_boundary`) consumed by Declarative Shadow DOM
//! streaming shell rendering, slot resolution checks, and structural hydration.

use nve_store::{NveTable, Str, WordEnum};

/// DOM attribute marking a pending Declarative Shadow DOM streaming slot root
/// (`<slot name="nve-slot-{id}">` in the streaming SSR shell).
pub const NVE_STREAM_SLOT_ATTR: &str = "data-nve-stream-slot";

/// DOM attribute marking a `<QuerySuspense>` boundary container whose direct children swap from
/// the pending stream slot to resolved content.
pub const NVE_SUSPENSE_ATTR: &str = "data-nve-suspense";

/// DOM attribute distinguishing replaceable output slots from stable input slots.
pub const NVE_STREAM_SLOT_ROLE_ATTR: &str = "data-nve-slot-role";

/// Prefix applied to Declarative Shadow DOM `<slot name="nve-slot-{id}">` markers.
pub const NVE_STREAM_SLOT_NAME_PREFIX: &str = "nve-slot-";

/// Role of a streaming slot boundary ([`NVE_STREAM_SLOT_ROLE_ATTR`]); `None` on the column means
/// "not a stream slot" (no attribute emitted).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum StreamSlotRole {
    /// Replaceable async/live output slot (receives out-of-order Light DOM chunks).
    #[default]
    Output = 0,
    /// Stable input slot hosting active `<Form>` / `<input>` controls (never overwritten live).
    Input = 1,
}

impl StreamSlotRole {
    /// The [`NVE_STREAM_SLOT_ROLE_ATTR`] value.
    #[inline]
    pub const fn as_attr(self) -> &'static str {
        match self {
            Self::Output => "output",
            Self::Input => "input",
        }
    }

    /// Parses an [`NVE_STREAM_SLOT_ROLE_ATTR`] value; unknown values are `None`.
    #[inline]
    pub fn from_attr(value: &str) -> Option<Self> {
        match value {
            "output" => Some(Self::Output),
            "input" => Some(Self::Input),
            _ => None,
        }
    }
}

/// Streaming SSR boundary markers ([`NVE_STREAM_SLOT_ATTR`], [`NVE_SUSPENSE_ATTR`],
/// [`NVE_STREAM_SLOT_ROLE_ATTR`]) consumed by web streaming shell rendering, slot resolution
/// checks, and structural hydration.
#[derive(NveTable)]
#[nve_table(name = "nve.stream_boundary", storage = "sparse", flags = "publish")]
pub struct StreamBoundary {
    #[effect(semantics)]
    pub stream_slot: Str,
    #[effect(semantics)]
    pub suspense: Str,
    #[effect(semantics)]
    pub slot_role: Option<StreamSlotRole>,
}
