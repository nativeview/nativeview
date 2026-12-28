//! History, step, rollback, and disk-operation types for [`super::Project`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nativeview_view_syntax::ByteSpan;

use crate::change::Patch;
use crate::structure::{ElementId, MovedRange};

/// Monotonic identifier assigned to each recorded history step in a [`super::Project`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StepId(pub u64);

/// Outcome of rolling back one or more specific [`StepId`]s via [`super::Project::rollback_step`]
/// or [`super::Project::rollback_steps`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RollbackOutcome {
    /// Rolled back the targeted step(s); apply the returned [`DiskOp`]s to sync files on disk.
    Reverted(Vec<DiskOp>),
    /// Every targeted step was already undone or dropped before rollback ran (no files changed).
    AlreadyUndone,
    /// Rolling back would conflict with newer overlapping edits on these paths; left the project
    /// and newer edits untouched.
    Conflicted(Vec<PathBuf>),
}

/// One recorded entry on the undo or redo stack.
#[derive(Debug, Clone)]
pub(crate) struct HistoryStep {
    pub(crate) id: StepId,
    pub(crate) ops: Vec<StepOp>,
    /// Explicit moved ranges paired with edited paths so undo/redo preserve `ElementId`s even
    /// across identical duplicate subtrees.
    pub(crate) moves: HashMap<PathBuf, Vec<MovedRange>>,
    /// Pre-step `(ByteSpan, ElementId)` identities for nodes deleted/modified by the step so undo
    /// and redo resurrect deleted elements with their exact original `ElementId`.
    pub(crate) restored: HashMap<PathBuf, Vec<(ByteSpan, ElementId)>>,
}

/// One file operation recorded in a unified history step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepOp {
    /// An existing file changed by `patch`.
    Edited {
        /// Path of the edited file.
        path: PathBuf,
        /// Byte changes applied to the file.
        patch: Patch,
    },
    /// A new file created with `text`.
    Created {
        /// Path of the created file.
        path: PathBuf,
        /// Content written when the file was created.
        text: String,
    },
}

impl StepOp {
    /// The file path this operation targets.
    pub fn path(&self) -> &Path {
        match self {
            Self::Edited { path, .. } | Self::Created { path, .. } => path,
        }
    }
}

/// Disk operation produced when a [`super::Project`] step is applied, undone, or redone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskOp {
    /// Create a brand-new file at `path` with `text` (must fail without overwriting if `path`
    /// already exists on disk).
    Create {
        /// Target file path.
        path: PathBuf,
        /// Full content to write.
        text: String,
    },
    /// Replace an existing file at `path` with `text`, verifying its current on-disk bytes match
    /// `expected` so concurrent editor saves are never silently clobbered.
    Replace {
        /// Target file path.
        path: PathBuf,
        /// Expected pre-commit file text.
        expected: String,
        /// Full replacement content to write.
        text: String,
    },
    /// Delete `path` (when undoing a [`StepOp::Created`]), verifying its current on-disk bytes
    /// match `expected` before unlinking.
    Delete {
        /// Target file path.
        path: PathBuf,
        /// Expected on-disk text before deleting.
        expected: String,
    },
}

impl DiskOp {
    /// The file path this disk operation targets.
    pub fn path(&self) -> &Path {
        match self {
            Self::Create { path, .. } | Self::Replace { path, .. } | Self::Delete { path, .. } => {
                path
            }
        }
    }
}
