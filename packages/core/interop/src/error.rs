use std::fmt;

use nativeview_abi::SurfaceId;

use crate::surface::LifecycleState;

/// Monotonic subscription identifier for `NvChannelBus` listeners.
pub type SubscriptionId = u64;

/// Unified error type for cross-framework surface orchestration, layout, gesture,
/// channel bus, and island operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteropError {
    /// Referenced surface ID does not exist or has already been destroyed.
    SurfaceNotFound(SurfaceId),
    /// All 24-bit generational surface slots have been exhausted or retired.
    SurfaceSlotsExhausted,
    /// Proposed parent surface ID does not exist.
    ParentNotFound(SurfaceId),
    /// Reparenting `surface` under `proposed_parent` would introduce a cycle.
    InvalidParentCycle {
        /// Surface being reparented.
        surface: SurfaceId,
        /// Proposed ancestor that is already a descendant of `surface` (or `surface` itself).
        proposed_parent: SurfaceId,
    },
    /// Surface cannot legally transition between the given lifecycle states.
    InvalidLifecycleTransition {
        /// Target surface identifier.
        surface: SurfaceId,
        /// Current lifecycle state.
        from: LifecycleState,
        /// Rejected target lifecycle state.
        to: LifecycleState,
    },
    /// Supplied layout constraints failed validation (NaN, negative, or `min > max`).
    InvalidConstraints(String),
    /// Supplied surface environment or override contained non-finite floats.
    InvalidEnvironment(String),
    /// Channel topic name was empty or invalid.
    InvalidTopic(String),
    /// Channel ID does not correspond to any registered channel.
    ChannelNotFound(u32),
    /// Subscription ID does not match any active subscription.
    SubscriptionNotFound(SubscriptionId),
    /// Serialization or deserialization error.
    Serialization(String),
    /// State synchronization delta validation or apply failure.
    SyncDelta(String),
    /// State synchronization transport failure.
    SyncTransport(String),
    /// Plugin host operation failure.
    Plugin(String),
    /// Window manager operation failure.
    Window(String),
}

#[cfg(feature = "window")]
impl From<crate::window::WindowError> for InteropError {
    fn from(value: crate::window::WindowError) -> Self {
        Self::Window(value.to_string())
    }
}

impl fmt::Display for InteropError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SurfaceNotFound(id) => write!(f, "surface {id} not found"),
            Self::SurfaceSlotsExhausted => {
                f.write_str("all 24-bit generational surface slots have been exhausted or retired")
            }
            Self::ParentNotFound(id) => write!(f, "parent surface {id} not found"),
            Self::InvalidParentCycle {
                surface,
                proposed_parent,
            } => write!(
                f,
                "cannot reparent surface {surface} under {proposed_parent}: would create a cycle"
            ),
            Self::InvalidLifecycleTransition { surface, from, to } => write!(
                f,
                "invalid lifecycle transition for surface {surface}: {from:?} -> {to:?}"
            ),
            Self::InvalidConstraints(msg) => write!(f, "invalid size constraints: {msg}"),
            Self::InvalidEnvironment(msg) => write!(f, "invalid environment: {msg}"),
            Self::InvalidTopic(msg) => write!(f, "invalid channel topic: {msg}"),
            Self::ChannelNotFound(id) => write!(f, "channel id {id} not found"),
            Self::SubscriptionNotFound(id) => write!(f, "subscription id {id} not found"),
            Self::Serialization(msg) => write!(f, "serialization error: {msg}"),
            Self::SyncDelta(msg) => write!(f, "sync delta protocol error: {msg}"),
            Self::SyncTransport(msg) => write!(f, "sync transport error: {msg}"),
            Self::Plugin(msg) => write!(f, "plugin host error: {msg}"),
            Self::Window(msg) => write!(f, "window lifecycle error: {msg}"),
        }
    }
}

impl std::error::Error for InteropError {}
