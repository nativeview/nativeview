//! Interactive component workbench and live `StateSlab` time-travel state-replay inspector
//! ([`ComponentWorkbench`], [`WorkbenchHandle`], [`WorkbenchPreset`], [`TimeTravelTimeline`],
//! [`TimeTravelFrame`], [`TimeTravelHandle`], [`TimeTravelInspector`]).

pub mod catalog;
pub mod handle;
pub mod inspector;
pub mod preview;
pub mod timeline;

pub use catalog::{
    StoryRenderer, WorkbenchCatalog, WorkbenchCatalogHandle, WorkbenchStory, WorkbenchStoryCatalog,
    WorkbenchStoryMatch, use_workbench_catalog,
};
pub use handle::{TimeTravelHandle, TimeTravelLoadError, use_default_time_travel, use_time_travel};
pub use inspector::TimeTravelInspector;
pub use preview::{ComponentWorkbench, WorkbenchHandle, WorkbenchPreset, use_workbench_state};
pub use timeline::{
    DEFAULT_MAX_TIMELINE_FRAMES, MAX_DECODE_TIMELINE_FRAMES, MAX_FRAME_LABEL_BYTES,
    MAX_FRAME_SNAPSHOT_BYTES, TIMELINE_MAGIC, TIMELINE_VERSION, TimeTravelFrame,
    TimeTravelTimeline,
};
