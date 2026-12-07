//! Interactive component workbench and live `StateSlab` time-travel state-replay inspector
//! ([`ComponentWorkbench`], [`WorkbenchHandle`], [`WorkbenchPreset`], [`TimeTravelTimeline`],
//! [`TimeTravelFrame`], [`TimeTravelHandle`], [`TimeTravelInspector`]).

pub mod inspector;
pub mod preview;
pub mod timeline;

pub use inspector::{
    use_default_time_travel, use_time_travel, TimeTravelHandle, TimeTravelInspector,
};
pub use preview::{use_workbench_state, ComponentWorkbench, WorkbenchHandle, WorkbenchPreset};
pub use timeline::{
    TimeTravelFrame, TimeTravelTimeline, DEFAULT_MAX_TIMELINE_FRAMES, MAX_DECODE_TIMELINE_FRAMES,
    TIMELINE_MAGIC, TIMELINE_VERSION,
};
