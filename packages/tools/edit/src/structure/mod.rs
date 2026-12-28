//! Parsed `view!` forest, persistent [`ElementId`] tracking across edits, line-level
//! [`PlaceMove`] derivation, structural `view!` edit operations (`Insert`, `Remove`, `Move`,
//! `Wrap`, `Unwrap`, `ExtractComponent`), and build-vs-current `LiveTemplate` structural diffing.

mod extract;
mod format;
mod free_vars;
mod identity;
mod imports;
mod insert;
mod locate;
mod mv;
mod place_moves;
mod remove;
pub(crate) mod template;
mod tree;
mod wrap;

pub(crate) use format::{detect_newline, is_strictly_inside, line_start};
pub(crate) use tree::{decode_single_string_token, is_pub_preceding, normalize_tokens_in_span};

use std::collections::HashMap;
use std::path::Path;

use crate::change::Patch;
use crate::edit::EditError;
use crate::project::{DiskOp, Project, StepId, StepOp};

pub use identity::{ElementId, ElementMap, MovedRange};
pub(crate) use imports::scope_declares_item;
pub use place_moves::{PlaceMove, compute_place_moves};
pub use tree::{ParsedSite, TreeNode, TreeNodeId, ViewForest, ViewNodeKind};

/// Where to place an inserted or moved `view!` node relative to a target node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Immediately before the target sibling.
    Before,
    /// Immediately after the target sibling.
    After,
    /// As the first child inside the target container.
    InsideFirst,
    /// As the last child inside the target container.
    InsideLast,
    /// At 0-based child index inside the target container (`0..=children.len()`).
    InsideAt(usize),
}

/// Atomic single-file structural edit carrying exact [`MovedRange`]s and post-edit focus offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuralEdit {
    /// Non-overlapping byte changes for the target file.
    pub patch: Patch,
    /// Explicit moved ranges for [`crate::Document::apply_with_moves`] /
    /// [`Project::apply_step_with_moves`] so `ElementId`s and `PlaceMove`s stay exact.
    pub moves: Vec<MovedRange>,
    /// Post-edit byte offset of the newly focused node, if any.
    pub new_focus_offset: Option<usize>,
}

/// Outcome of applying a structural edit onto a [`Project`] as one unified undoable step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuralApplied {
    /// The applied [`StructuralEdit`] (patch, moves, and post-edit focus offset).
    pub edit: StructuralEdit,
    /// Recorded [`StepId`] on the undo stack (`None` for a no-op move).
    pub step_id: Option<StepId>,
    /// Disk operations produced by applying this step.
    pub disk_ops: Vec<DiskOp>,
}

/// Plans inserting a new `view!` element at `(target_offset, placement)` in standalone `src`.
pub fn plan_insert(
    src: &str,
    target_offset: usize,
    placement: Placement,
    tag: &str,
    props: &[(String, String)],
    text: Option<&str>,
) -> Result<StructuralEdit, EditError> {
    insert::plan_insert_in(
        src,
        None,
        None,
        target_offset,
        placement,
        insert::InsertSpec { tag, props, text },
    )
}

/// Plans removing the `view!` node at `target_offset` in standalone `src`.
pub fn plan_remove(src: &str, target_offset: usize) -> Result<StructuralEdit, EditError> {
    remove::plan_remove_in(src, target_offset)
}

/// Plans moving the `view!` node at `source_offset` to `(dest_offset, placement)` in standalone
/// `src`.
pub fn plan_move(
    src: &str,
    source_offset: usize,
    dest_offset: usize,
    placement: Placement,
) -> Result<StructuralEdit, EditError> {
    mv::plan_move_in(src, None, None, source_offset, dest_offset, placement)
}

/// Plans wrapping the `view!` node at `target_offset` in `tag(props...) { ... }` in standalone
/// `src`.
pub fn plan_wrap(
    src: &str,
    target_offset: usize,
    tag: &str,
    props: &[(String, String)],
) -> Result<StructuralEdit, EditError> {
    wrap::plan_wrap_in(src, None, None, target_offset, tag, props)
}

/// Plans unwrapping the container element at `target_offset` in standalone `src`.
pub fn plan_unwrap(
    src: &str,
    target_offset: usize,
    force: bool,
) -> Result<StructuralEdit, EditError> {
    wrap::plan_unwrap_in(src, target_offset, force)
}

/// Plans extracting the `view!` subtree at `target_offset` into a new `#[component] fn <name>`
/// below the enclosing function in standalone `src`.
pub fn plan_extract_component(
    src: &str,
    target_offset: usize,
    name: &str,
) -> Result<StructuralEdit, EditError> {
    extract::plan_extract_in(src, target_offset, name)
}

impl Project {
    /// Plans and atomically applies `Insert` on `path` with full project component signature
    /// validation, auto-import resolution, exact [`MovedRange`] tracking, and unified undo/redo.
    pub fn insert_node(
        &mut self,
        path: &Path,
        target_offset: usize,
        placement: Placement,
        tag: &str,
        props: &[(String, String)],
        text: Option<&str>,
    ) -> Result<StructuralApplied, EditError> {
        let src = self
            .document(path)
            .ok_or_else(|| EditError::MissingFile(path.to_path_buf()))?
            .text()
            .to_owned();
        let edit = insert::plan_insert_in(
            &src,
            Some(self),
            Some(path),
            target_offset,
            placement,
            insert::InsertSpec { tag, props, text },
        )?;
        self.apply_structural_edit(path, edit)
    }

    /// Plans and atomically applies `Remove` on `path` with unified undo/redo and exact
    /// [`ElementId`] restoration on undo.
    pub fn remove_node(
        &mut self,
        path: &Path,
        target_offset: usize,
    ) -> Result<StructuralApplied, EditError> {
        let src = self
            .document(path)
            .ok_or_else(|| EditError::MissingFile(path.to_path_buf()))?
            .text()
            .to_owned();
        let edit = remove::plan_remove_in(&src, target_offset)?;
        self.apply_structural_edit(path, edit)
    }

    /// Plans and atomically applies `Move` on `path` with cross-scope capture validation, exact
    /// [`MovedRange`] tracking, and unified undo/redo.
    pub fn move_node(
        &mut self,
        path: &Path,
        source_offset: usize,
        dest_offset: usize,
        placement: Placement,
    ) -> Result<StructuralApplied, EditError> {
        let src = self
            .document(path)
            .ok_or_else(|| EditError::MissingFile(path.to_path_buf()))?
            .text()
            .to_owned();
        let edit = mv::plan_move_in(
            &src,
            Some(self),
            Some(path),
            source_offset,
            dest_offset,
            placement,
        )?;
        self.apply_structural_edit(path, edit)
    }

    /// Plans and atomically applies `Wrap` on `path` with full project component signature
    /// validation, auto-import resolution, exact [`MovedRange`] tracking, and unified undo/redo.
    pub fn wrap_node(
        &mut self,
        path: &Path,
        target_offset: usize,
        tag: &str,
        props: &[(String, String)],
    ) -> Result<StructuralApplied, EditError> {
        let src = self
            .document(path)
            .ok_or_else(|| EditError::MissingFile(path.to_path_buf()))?
            .text()
            .to_owned();
        let edit = wrap::plan_wrap_in(&src, Some(self), Some(path), target_offset, tag, props)?;
        self.apply_structural_edit(path, edit)
    }

    /// Plans and atomically applies `Unwrap` on `path` with exact per-child [`MovedRange`]
    /// tracking and unified undo/redo.
    pub fn unwrap_node(
        &mut self,
        path: &Path,
        target_offset: usize,
        force: bool,
    ) -> Result<StructuralApplied, EditError> {
        let src = self
            .document(path)
            .ok_or_else(|| EditError::MissingFile(path.to_path_buf()))?
            .text()
            .to_owned();
        let edit = wrap::plan_unwrap_in(&src, target_offset, force)?;
        self.apply_structural_edit(path, edit)
    }

    /// Plans and atomically applies `ExtractComponent` on `path` as one unified undoable step.
    pub fn extract_component(
        &mut self,
        path: &Path,
        target_offset: usize,
        name: &str,
    ) -> Result<StructuralApplied, EditError> {
        let src = self
            .document(path)
            .ok_or_else(|| EditError::MissingFile(path.to_path_buf()))?
            .text()
            .to_owned();
        let edit = extract::plan_extract_in(&src, target_offset, name)?;
        self.apply_structural_edit(path, edit)
    }

    fn apply_structural_edit(
        &mut self,
        path: &Path,
        edit: StructuralEdit,
    ) -> Result<StructuralApplied, EditError> {
        if edit.patch.is_empty() {
            return Ok(StructuralApplied {
                edit,
                step_id: None,
                disk_ops: Vec::new(),
            });
        }
        let mut moves = HashMap::new();
        if !edit.moves.is_empty() {
            moves.insert(path.to_path_buf(), edit.moves.clone());
        }
        let (step_id, disk_ops) = self.apply_step_with_moves(
            vec![StepOp::Edited {
                path: path.to_path_buf(),
                patch: edit.patch.clone(),
            }],
            moves,
        )?;
        Ok(StructuralApplied {
            edit,
            step_id,
            disk_ops,
        })
    }
}
