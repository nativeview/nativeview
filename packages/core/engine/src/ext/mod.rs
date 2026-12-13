//! Named extension points of the engine ([INV:extension-point-has-consumers]): every `pub trait`
//! here ships with at least two non-test implementations or registrations.

pub mod frame;
pub mod gesture;
pub mod input;
pub mod slot_registry;
#[cfg(feature = "physics")]
pub mod vrr;
pub mod vsync;
