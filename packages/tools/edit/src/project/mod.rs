//! Multi-file project state with atomic cross-file edits and a single unified undo/redo stack.

mod types;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_view_syntax::ByteSpan;

use crate::change::Patch;
use crate::document::Document;
use crate::edit::{Edit, EditError};
use crate::rollback::rebase_steps;
use crate::structure::{ElementId, MovedRange};

pub(crate) use types::HistoryStep;
pub use types::{DiskOp, RollbackOutcome, StepId, StepOp};

/// Tracked Rust source files of a project with atomic multi-file steps and one unified undo/redo
/// stack.
///
/// Every step is atomic: applying a multi-file step validates every operation before mutating any
/// file, undoing/redoing reverts or replays every file in the step together, and a foreign save
/// that touches any file of a step drops that whole step (and any older steps on those affected
/// files) so a multi-file step is never half-undone.
#[derive(Debug, Clone, Default)]
pub struct Project {
    pub(crate) files: BTreeMap<PathBuf, Document>,
    next_step_id: u64,
    /// Undo stack, oldest first. Each `Edited` stores the inverse patch from the current text back
    /// to before the step; each `Created` stores the exact created text to verify before deleting.
    pub(crate) undo: Vec<HistoryStep>,
    /// Redo stack, oldest first (top is the next step to redo). Each `Edited` stores the forward
    /// patch from the current text; each `Created` stores the text to recreate.
    pub(crate) redo: Vec<HistoryStep>,
}

impl Project {
    /// An empty project with no tracked files.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a tracked file without recording a history step (e.g. initial load).
    ///
    /// If `path` is already tracked, routes the update through [`Self::external_save`] so any
    /// conflicting undo/redo steps are rebased or invalidated rather than corrupting the new text.
    pub fn insert(&mut self, path: impl Into<PathBuf>, text: impl Into<Arc<str>>) {
        let path = path.into();
        let text: Arc<str> = text.into();
        if self.files.contains_key(&path) {
            self.external_save(&path, &text);
        } else {
            self.files.insert(path, Document::new(text));
        }
    }

    /// Borrows the tracked [`Document`] for `path`, if present.
    pub fn document(&self, path: &Path) -> Option<&Document> {
        self.files.get(path)
    }

    /// Iterates over all tracked `(path, document)` pairs in deterministic path order.
    pub fn documents(&self) -> impl Iterator<Item = (&PathBuf, &Document)> {
        self.files.iter()
    }

    /// Whether `path` is currently tracked.
    pub fn contains(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    /// Number of tracked files.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether the project has no tracked files.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Records that build `id` was made from the current text of every tracked file.
    pub fn built(&mut self, id: u64) {
        for doc in self.files.values_mut() {
            doc.built(id);
        }
    }

    /// Records that build `id` was made from `text` for `path`, inserting `path` if not yet
    /// tracked.
    pub fn built_from(&mut self, path: impl Into<PathBuf>, id: u64, text: &str) {
        let path = path.into();
        let doc = self
            .files
            .entry(path)
            .or_insert_with(|| Document::new(text));
        doc.built_from(id, text);
    }

    /// Drops tracked files for which `keep` returns `false`, invalidating any history steps that
    /// touch removed files.
    pub fn retain_files(&mut self, mut keep: impl FnMut(&Path) -> bool) {
        let removed: Vec<PathBuf> = self
            .files
            .keys()
            .filter(|path| !keep(path))
            .cloned()
            .collect();
        for path in removed {
            self.external_delete(&path);
        }
    }

    /// Finds where `(line, column)` from build `id` stands now in `path`.
    pub fn find(&self, path: &Path, build_id: u64, line: u32, column: u32) -> Option<usize> {
        self.files.get(path)?.find(build_id, line, column)
    }

    /// Computes and applies a single-file [`Edit`] at `offset` as one unified undo step.
    /// Returns `Ok(None)` if the edit produces no byte changes (no history step is recorded and
    /// redo is preserved).
    ///
    /// # Errors
    /// Returns [`EditError::MissingFile`] if `path` is not tracked, or the underlying [`EditError`]
    /// if the edit does not fit. No state changes on error.
    pub fn edit(
        &mut self,
        path: &Path,
        offset: usize,
        required: &[String],
        edit: &Edit,
    ) -> Result<Option<Patch>, EditError> {
        let doc = self
            .files
            .get(path)
            .ok_or_else(|| EditError::MissingFile(path.to_path_buf()))?;
        let patch = doc.patch(offset, required, edit)?;
        if patch.is_empty() {
            return Ok(None);
        }
        self.apply_step(vec![StepOp::Edited {
            path: path.to_path_buf(),
            patch: patch.clone(),
        }])?;
        Ok(Some(patch))
    }

    /// Atomically validates and applies a multi-file step, pushing one unified undo entry and
    /// clearing redo.
    ///
    /// Returns `(Some(step_id), disk_ops)` when a step was recorded, or `(None, Vec::new())` if
    /// all operations were no-ops (leaving undo/redo history untouched).
    ///
    /// Multiple operations targeting the same path within one step are composed cleanly (`Edited`
    /// + `Edited` compose into one exact `Patch`; `Created` + `Edited` fuse into one `Created`).
    ///
    /// # Errors
    /// Fails atomically (leaving every document and history unchanged) if any edited file is
    /// missing, any created file already exists, or any patch does not fit its target file.
    pub fn apply_step(
        &mut self,
        ops: Vec<StepOp>,
    ) -> Result<(Option<StepId>, Vec<DiskOp>), EditError> {
        self.apply_step_with_moves(ops, HashMap::new())
    }

    /// Atomically validates and applies a multi-file step carrying explicit Studio [`MovedRange`]s
    /// per path so `ElementId`s survive structural moves, undo, and redo with zero guessing.
    pub fn apply_step_with_moves(
        &mut self,
        ops: Vec<StepOp>,
        moves_by_path: HashMap<PathBuf, Vec<MovedRange>>,
    ) -> Result<(Option<StepId>, Vec<DiskOp>), EditError> {
        // Stage and normalize per path in insertion order before mutating `self`.
        enum Staged {
            Edited {
                before: String,
                current: String,
                patch: Patch,
            },
            Created {
                text: String,
            },
        }
        let mut order: Vec<PathBuf> = Vec::new();
        let mut staged: HashMap<PathBuf, Staged> = HashMap::new();

        for op in ops {
            match op {
                StepOp::Created { path, text } => {
                    if self.files.contains_key(&path) || staged.contains_key(&path) {
                        return Err(EditError::FileExists(path));
                    }
                    order.push(path.clone());
                    staged.insert(path, Staged::Created { text });
                }
                StepOp::Edited { path, patch } => {
                    if let Some(entry) = staged.get_mut(&path) {
                        match entry {
                            Staged::Created { text } => {
                                if !patch.fits(text) {
                                    return Err(EditError::InvalidPatch(path));
                                }
                                if !patch.is_empty() {
                                    *text = patch.apply(text);
                                }
                            }
                            Staged::Edited {
                                before,
                                current,
                                patch: prev,
                            } => {
                                if !patch.fits(current) {
                                    return Err(EditError::InvalidPatch(path));
                                }
                                if !patch.is_empty() {
                                    let next_text = patch.apply(current);
                                    *prev = prev.compose(&patch, before, current);
                                    *current = next_text;
                                }
                            }
                        }
                    } else {
                        let doc = self
                            .files
                            .get(&path)
                            .ok_or_else(|| EditError::MissingFile(path.clone()))?;
                        if !patch.fits(doc.text()) {
                            return Err(EditError::InvalidPatch(path));
                        }
                        if patch.is_empty() {
                            continue;
                        }
                        let before = doc.text().to_owned();
                        let current = patch.apply(&before);
                        order.push(path.clone());
                        staged.insert(
                            path,
                            Staged::Edited {
                                before,
                                current,
                                patch,
                            },
                        );
                    }
                }
            }
        }

        let mut undo_step = Vec::new();
        let mut undo_moves: HashMap<PathBuf, Vec<MovedRange>> = HashMap::new();
        let mut undo_restored: HashMap<PathBuf, Vec<(ByteSpan, ElementId)>> = HashMap::new();
        let mut disk_ops = Vec::new();

        // Filter out edited paths whose composed patch became empty (e.g. edit + reverse edit).
        for path in order {
            let entry = staged.remove(&path).expect("staged path present");
            match entry {
                Staged::Created { text } => {
                    self.files
                        .insert(path.clone(), Document::new(text.as_str()));
                    undo_step.push(StepOp::Created {
                        path: path.clone(),
                        text: text.clone(),
                    });
                    disk_ops.push(DiskOp::Create { path, text });
                }
                Staged::Edited {
                    before,
                    current,
                    patch,
                } => {
                    if patch.is_empty() {
                        continue;
                    }
                    let inv = patch.inverse(&before);
                    let path_moves = moves_by_path.get(&path).map(Vec::as_slice).unwrap_or(&[]);
                    let doc = self.files.get_mut(&path).expect("validated existing doc");
                    let affected = doc.affected_identities(&patch);
                    if !affected.is_empty() {
                        undo_restored.insert(path.clone(), affected);
                    }
                    doc.apply_with_moves(&patch, path_moves);
                    if !path_moves.is_empty() {
                        undo_moves.insert(
                            path.clone(),
                            path_moves.iter().map(|m| m.inverse()).collect(),
                        );
                    }
                    undo_step.push(StepOp::Edited {
                        path: path.clone(),
                        patch: inv,
                    });
                    disk_ops.push(DiskOp::Replace {
                        path,
                        expected: before,
                        text: current,
                    });
                }
            }
        }

        let step_id = if !undo_step.is_empty() {
            self.next_step_id += 1;
            let id = StepId(self.next_step_id);
            self.undo.push(HistoryStep {
                id,
                ops: undo_step,
                moves: undo_moves,
                restored: undo_restored,
            });
            self.redo.clear();
            Some(id)
        } else {
            None
        };
        Ok((step_id, disk_ops))
    }

    /// Takes over `text` saved externally on disk for `path`, rebasing both undo and redo stacks.
    ///
    /// Any step whose edited bytes are touched by this foreign save (or a `Created` step whose
    /// file was externally modified or created on disk) is dropped as a whole along with any older
    /// steps on those affected files so no multi-file step can ever be half-undone.
    pub fn external_save(&mut self, path: &Path, text: &str) -> Patch {
        if let Some(doc) = self.files.get_mut(path) {
            let patch = doc.replace(text);
            if !patch.is_empty() {
                let mut ext = HashMap::new();
                ext.insert(path.to_path_buf(), patch.clone());
                rebase_steps(&mut self.undo, &ext, &HashSet::new());
                rebase_steps(&mut self.redo, &ext, &HashSet::new());
            }
            patch
        } else {
            // An untracked file appeared on disk: invalidate any redo step that would create it.
            let mut blocked = HashSet::new();
            blocked.insert(path.to_path_buf());
            rebase_steps(&mut self.redo, &HashMap::new(), &blocked);
            Patch::default()
        }
    }

    /// Records that `path` was deleted externally on disk, dropping any undo/redo step touching
    /// `path` (and older steps on affected files of those steps).
    pub fn external_delete(&mut self, path: &Path) -> bool {
        let existed = self.files.remove(path).is_some();
        let mut blocked = HashSet::new();
        blocked.insert(path.to_path_buf());
        rebase_steps(&mut self.undo, &HashMap::new(), &blocked);
        rebase_steps(&mut self.redo, &HashMap::new(), &blocked);
        existed
    }

    /// Undoes the most recent unified step, returning the resulting [`DiskOp`]s.
    ///
    /// A [`StepOp::Created`] file is deleted only when its current tracked text still matches the
    /// created text; if any op in the step cannot be cleanly undone, that step (and any older
    /// steps on its affected files) is dropped without partial mutation and `undo` moves on to the
    /// next valid step, or returns `None`.
    pub fn undo(&mut self) -> Option<Vec<DiskOp>> {
        while let Some(step) = self.undo.pop() {
            if !self.can_apply_undo_step(&step.ops) {
                let blocked: HashSet<PathBuf> =
                    step.ops.iter().map(|op| op.path().to_path_buf()).collect();
                rebase_steps(&mut self.undo, &HashMap::new(), &blocked);
                continue;
            }
            let mut redo_step = Vec::with_capacity(step.ops.len());
            let mut redo_moves: HashMap<PathBuf, Vec<MovedRange>> = HashMap::new();
            let mut redo_restored: HashMap<PathBuf, Vec<(ByteSpan, ElementId)>> = HashMap::new();
            let mut disk_ops = Vec::with_capacity(step.ops.len());
            for op in step.ops {
                match op {
                    StepOp::Edited { path, patch } => {
                        let doc = self.files.get_mut(&path).expect("verified existing doc");
                        let expected = doc.text().to_owned();
                        let fwd = patch.inverse(&expected);
                        let affected = doc.affected_identities(&patch);
                        if !affected.is_empty() {
                            redo_restored.insert(path.clone(), affected);
                        }
                        let path_moves = step.moves.get(&path).map(Vec::as_slice).unwrap_or(&[]);
                        let path_restored =
                            step.restored.get(&path).map(Vec::as_slice).unwrap_or(&[]);
                        doc.apply_with_moves_and_restore(&patch, path_moves, path_restored);
                        if !path_moves.is_empty() {
                            redo_moves.insert(
                                path.clone(),
                                path_moves.iter().map(|m| m.inverse()).collect(),
                            );
                        }
                        let text = doc.text().to_owned();
                        redo_step.push(StepOp::Edited {
                            path: path.clone(),
                            patch: fwd,
                        });
                        disk_ops.push(DiskOp::Replace {
                            path,
                            expected,
                            text,
                        });
                    }
                    StepOp::Created { path, text } => {
                        self.files.remove(&path);
                        redo_step.push(StepOp::Created {
                            path: path.clone(),
                            text: text.clone(),
                        });
                        disk_ops.push(DiskOp::Delete {
                            path,
                            expected: text,
                        });
                    }
                }
            }
            self.redo.push(HistoryStep {
                id: step.id,
                ops: redo_step,
                moves: redo_moves,
                restored: redo_restored,
            });
            return Some(disk_ops);
        }
        None
    }

    /// Redoes the most recently undone unified step, returning the resulting [`DiskOp`]s.
    pub fn redo(&mut self) -> Option<Vec<DiskOp>> {
        while let Some(step) = self.redo.pop() {
            if !self.can_apply_redo_step(&step.ops) {
                let blocked: HashSet<PathBuf> =
                    step.ops.iter().map(|op| op.path().to_path_buf()).collect();
                rebase_steps(&mut self.redo, &HashMap::new(), &blocked);
                continue;
            }
            let mut undo_step = Vec::with_capacity(step.ops.len());
            let mut undo_moves: HashMap<PathBuf, Vec<MovedRange>> = HashMap::new();
            let mut undo_restored: HashMap<PathBuf, Vec<(ByteSpan, ElementId)>> = HashMap::new();
            let mut disk_ops = Vec::with_capacity(step.ops.len());
            for op in step.ops {
                match op {
                    StepOp::Edited { path, patch } => {
                        let doc = self.files.get_mut(&path).expect("verified existing doc");
                        let expected = doc.text().to_owned();
                        let inv = patch.inverse(&expected);
                        let affected = doc.affected_identities(&patch);
                        if !affected.is_empty() {
                            undo_restored.insert(path.clone(), affected);
                        }
                        let path_moves = step.moves.get(&path).map(Vec::as_slice).unwrap_or(&[]);
                        let path_restored =
                            step.restored.get(&path).map(Vec::as_slice).unwrap_or(&[]);
                        doc.apply_with_moves_and_restore(&patch, path_moves, path_restored);
                        if !path_moves.is_empty() {
                            undo_moves.insert(
                                path.clone(),
                                path_moves.iter().map(|m| m.inverse()).collect(),
                            );
                        }
                        let text = doc.text().to_owned();
                        undo_step.push(StepOp::Edited {
                            path: path.clone(),
                            patch: inv,
                        });
                        disk_ops.push(DiskOp::Replace {
                            path,
                            expected,
                            text,
                        });
                    }
                    StepOp::Created { path, text } => {
                        self.files
                            .insert(path.clone(), Document::new(text.as_str()));
                        undo_step.push(StepOp::Created {
                            path: path.clone(),
                            text: text.clone(),
                        });
                        disk_ops.push(DiskOp::Create { path, text });
                    }
                }
            }
            self.undo.push(HistoryStep {
                id: step.id,
                ops: undo_step,
                moves: undo_moves,
                restored: undo_restored,
            });
            return Some(disk_ops);
        }
        None
    }

    /// Whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Whether there is a step to undo, or with `again` one to redo.
    pub fn can_step(&self, again: bool) -> bool {
        if again {
            self.can_redo()
        } else {
            self.can_undo()
        }
    }

    /// Number of steps currently on the undo stack (or redo stack when `again` is true).
    pub fn step_count(&self, again: bool) -> usize {
        if again {
            self.redo.len()
        } else {
            self.undo.len()
        }
    }

    /// Identifier of the top undo step (or top redo step when `again` is true).
    pub fn top_step_id(&self, again: bool) -> Option<StepId> {
        let stack = if again { &self.redo } else { &self.undo };
        stack.last().map(|s| s.id)
    }

    /// Paths touched by the top undo step (or top redo step when `again` is true).
    pub fn next_step_paths(&self, again: bool) -> Option<Vec<PathBuf>> {
        let stack = if again { &self.redo } else { &self.undo };
        stack
            .last()
            .map(|step| step.ops.iter().map(|op| op.path().to_path_buf()).collect())
    }

    /// Returns `true` when `id` is currently present on the undo stack.
    pub fn has_undo_step(&self, id: StepId) -> bool {
        self.undo.iter().any(|step| step.id == id)
    }

    /// Collects the deduplicated file paths touched by any of `ids` currently on the undo stack.
    pub fn step_paths_for(&self, ids: &[StepId]) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for step in &self.undo {
            if ids.contains(&step.id) {
                for op in &step.ops {
                    let path = op.path().to_path_buf();
                    if !out.contains(&path) {
                        out.push(path);
                    }
                }
            }
        }
        out
    }

    pub(crate) fn can_apply_undo_step(&self, step: &[StepOp]) -> bool {
        step.iter().all(|op| match op {
            StepOp::Edited { path, patch } => {
                self.files.get(path).is_some_and(|d| patch.fits(d.text()))
            }
            StepOp::Created { path, text } => self
                .files
                .get(path)
                .is_some_and(|d| d.text() == text.as_str()),
        })
    }

    fn can_apply_redo_step(&self, step: &[StepOp]) -> bool {
        step.iter().all(|op| match op {
            StepOp::Edited { path, patch } => {
                self.files.get(path).is_some_and(|d| patch.fits(d.text()))
            }
            StepOp::Created { path, .. } => !self.files.contains_key(path),
        })
    }
}
