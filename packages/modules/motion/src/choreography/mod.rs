//! Choreography: per-item delays ([`stagger`], [`StaggerSpec`]), multi-value schedules
//! ([`Timeline`]), and reusable pop-and-fly target flights ([`TargetFlightPool`]) over
//! [`MotionValue`](crate::value::MotionValue)s.
//!
//! For node-level entrances, pass a [`stagger`] delay to `TransitionSpec::delay_ms` or an
//! `EnterExitPreset`; for values a gesture or a timeline drives, build a [`Timeline`]; for
//! concurrent pooled flights from a tap or source point to a target rect, use
//! [`TargetFlightPool`].

mod flight;
mod stagger;
mod timeline;

pub use flight::{FlightLaunch, FlightPoint, FlightSlot, TargetFlightPool, TargetFlightSpec};
#[cfg(feature = "view")]
pub use flight::{target_flight_overlay, use_target_flight};
pub use stagger::{stagger, StaggerFrom, StaggerSpec};
pub use timeline::{Timeline, TimelineSegment, TimelineValue};
