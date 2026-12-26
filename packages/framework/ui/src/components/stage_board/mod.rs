//! Multi-column stage/pipeline/Kanban board primitive: headless [`StageBoardState`] with 2D
//! keyboard navigation and composable [`StageBoard`] view.

pub mod state;
pub mod view;

pub use state::{
    use_stage_board, StageBoardAction, StageBoardHandle, StageBoardState, StageCard, StageColumn,
    StageCoord, StageTone,
};
pub use view::{StageBoard, StageCardRenderContext};
