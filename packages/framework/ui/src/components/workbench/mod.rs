//! Interactive component workbench and live `StateSlab` time-travel state-replay inspector
//! ([`ComponentWorkbench`], [`WorkbenchHandle`], [`WorkbenchPreset`], [`TimeTravelTimeline`],
//! [`TimeTravelFrame`], [`TimeTravelHandle`], [`TimeTravelInspector`]).

pub mod handle;
pub mod inspector;
pub mod preview;
pub mod timeline;

pub use handle::{
    use_default_time_travel, use_time_travel, TimeTravelHandle, TimeTravelLoadError,
};
pub use inspector::TimeTravelInspector;
pub use preview::{use_workbench_state, ComponentWorkbench, WorkbenchHandle, WorkbenchPreset};
pub use timeline::{
    TimeTravelFrame, TimeTravelTimeline, DEFAULT_MAX_TIMELINE_FRAMES, MAX_DECODE_TIMELINE_FRAMES,
    MAX_FRAME_LABEL_BYTES, MAX_FRAME_SNAPSHOT_BYTES, TIMELINE_MAGIC, TIMELINE_VERSION,
};
