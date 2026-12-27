//! Dated revision timeline state machine ([`VersionTimelineState`], [`VersionTimelineHandle`])
//! and accessible [`VersionTimeline`] scrubber & comparison selector view.

pub mod handle;
pub mod state;
pub mod stop;
pub mod view;

pub use handle::{use_version_timeline, VersionTimelineHandle};
pub use state::{
    parse_iso_date, RevisionStatus, RevisionStop, VersionTimelineAction, VersionTimelineMode,
    VersionTimelineState,
};
pub use view::VersionTimeline;
