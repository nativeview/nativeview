//! Headless line and word-level diff engine, collapsible hunk state machine, and unified/split
//! [`DiffView`] component.

pub mod engine;
pub mod rows;
pub mod state;
pub mod view;

pub use engine::{
    compute_inline_diff, compute_line_diff, CollapsedRange, DiffBlock, DiffDocument, DiffHunk,
    DiffRow, DiffRowKind, DiffStats, InlineDiffSegment,
};
pub use state::{use_diff_view, DiffViewHandle, DiffViewLabels, DiffViewMode, DiffViewState};
pub use view::DiffView;
