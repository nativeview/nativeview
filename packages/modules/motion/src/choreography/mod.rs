//! Choreography: per-item delays ([`stagger`], [`StaggerSpec`]) and multi-value schedules
//! ([`Timeline`]) over [`MotionValue`](crate::value::MotionValue)s.
//!
//! For node-level entrances, pass a [`stagger`] delay to `TransitionSpec::delay_ms` or an
//! `EnterExitPreset`; for values a gesture or a timeline drives, build a [`Timeline`].

mod stagger;
mod timeline;

pub use stagger::{stagger, StaggerFrom, StaggerSpec};
pub use timeline::{Timeline, TimelineSegment};
