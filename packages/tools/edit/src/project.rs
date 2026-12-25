//! Multi-file project state with atomic cross-file edits and a single unified undo/redo stack.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::change::Patch;
use crate::document::Document;
use crate::edit::{Edit, EditError};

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

/// Disk operation produced when a [`Project`] step is applied, undone, or redone.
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
            Self::Create { path, .. } | Self::Replace { path, .. } | Self::Delete { path, .. } => path,
        }
    }
}

/// Tracked Rust source files of a project with atomic multi-file steps and one unified undo/redo
/// stack.
///
/// Every step is atomic: applying a multi-file step validates every operation before mutating any
/// file, undoing/redoing reverts or replays every file in the step together, and a foreign save
/// that touches any file of a step drops that whole step (and any older steps on those affected
/// files) so a multi-file step is never half-undone.
#[derive(Debug, Clone, Default)]
pub struct Project {
    files: BTreeMap<PathBuf, Document>,
    /// Undo stack, oldest first. Each `Edited` stores the inverse patch from the current text back
    /// to before the step; each `Created` stores the exact created text to verify before deleting.
    undo: Vec<Vec<StepOp>>,
    /// Redo stack, oldest first (top is the next step to redo). Each `Edited` stores the forward
    /// patch from the current text; each `Created` stores the text to recreate.
    redo: Vec<Vec<StepOp>>,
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
        let doc = self.files.entry(path).or_insert_with(|| Document::new(text));
        doc.built_from(id, text);
    }

    /// Drops tracked files for which `keep` returns `false`, invalidating any history steps that
    /// touch removed files.
    pub fn retain_files(&mut self, mut keep: impl FnMut(&Path) -> bool) {
        let removed: Vec<PathBuf> =
            self.files.keys().filter(|path| !keep(path)).cloned().collect();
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
        let doc = self.files.get(path).ok_or_else(|| EditError::MissingFile(path.to_path_buf()))?;
        let patch = doc.patch(offset, required, edit)?;
        if patch.is_empty() {
            return Ok(None);
        }
        self.apply_step(vec![StepOp::Edited { path: path.to_path_buf(), patch: patch.clone() }])?;
        Ok(Some(patch))
    }

    /// Atomically validates and applies a multi-file step, pushing one unified undo entry and
    /// clearing redo.
    ///
    /// Multiple operations targeting the same path within one step are composed cleanly (`Edited`
    /// + `Edited` compose into one exact `Patch`; `Created` + `Edited` fuse into one `Created`).
    /// No-op edits are ignored; if no effective operations remain, returns `Ok(Vec::new())`
    /// without touching undo/redo history.
    ///
    /// # Errors
    /// Fails atomically (leaving every document and history unchanged) if any edited file is
    /// missing, any created file already exists, or any patch does not fit its target file.
    pub fn apply_step(&mut self, ops: Vec<StepOp>) -> Result<Vec<DiskOp>, EditError> {
        // Stage and normalize per path in insertion order before mutating `self`.
        enum Staged {
            Edited { before: String, current: String, patch: Patch },
            Created { text: String },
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
                            Staged::Edited { before, current, patch: prev } => {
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
                        staged.insert(path, Staged::Edited { before, current, patch });
                    }
                }
            }
        }

        let mut undo_step = Vec::new();
        let mut disk_ops = Vec::new();

        // Filter out edited paths whose composed patch became empty (e.g. edit + reverse edit).
        for path in order {
            let entry = staged.remove(&path).expect("staged path present");
            match entry {
                Staged::Created { text } => {
                    self.files.insert(path.clone(), Document::new(text.as_str()));
                    undo_step.push(StepOp::Created { path: path.clone(), text: text.clone() });
                    disk_ops.push(DiskOp::Create { path, text });
                }
                Staged::Edited { before, current, patch } => {
                    if patch.is_empty() {
                        continue;
                    }
                    let inv = patch.inverse(&before);
                    let doc = self.files.get_mut(&path).expect("validated existing doc");
                    doc.apply(&patch);
                    undo_step.push(StepOp::Edited { path: path.clone(), patch: inv });
                    disk_ops.push(DiskOp::Replace { path, expected: before, text: current });
                }
            }
        }

        if !undo_step.is_empty() {
            self.undo.push(undo_step);
            self.redo.clear();
        }
        Ok(disk_ops)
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
            if !self.can_apply_undo_step(&step) {
                let blocked: HashSet<PathBuf> = step.iter().map(|op| op.path().to_path_buf()).collect();
                rebase_steps(&mut self.undo, &HashMap::new(), &blocked);
                continue;
            }
            let mut redo_step = Vec::with_capacity(step.len());
            let mut disk_ops = Vec::with_capacity(step.len());
            for op in step {
                match op {
                    StepOp::Edited { path, patch } => {
                        let doc = self.files.get_mut(&path).expect("verified existing doc");
                        let expected = doc.text().to_owned();
                        let fwd = patch.inverse(&expected);
                        doc.apply(&patch);
                        let text = doc.text().to_owned();
                        redo_step.push(StepOp::Edited { path: path.clone(), patch: fwd });
                        disk_ops.push(DiskOp::Replace { path, expected, text });
                    }
                    StepOp::Created { path, text } => {
                        self.files.remove(&path);
                        redo_step.push(StepOp::Created { path: path.clone(), text: text.clone() });
                        disk_ops.push(DiskOp::Delete { path, expected: text });
                    }
                }
            }
            self.redo.push(redo_step);
            return Some(disk_ops);
        }
        None
    }

    /// Undoes the most recent unified step and discards it from the redo stack (used for automatic
    /// rollback when a build rejects an automated edit).
    pub fn rollback_last(&mut self) -> Option<Vec<DiskOp>> {
        let disk_ops = self.undo()?;
        self.redo.pop();
        Some(disk_ops)
    }

    /// Redoes the most recently undone unified step, returning the resulting [`DiskOp`]s.
    pub fn redo(&mut self) -> Option<Vec<DiskOp>> {
        while let Some(step) = self.redo.pop() {
            if !self.can_apply_redo_step(&step) {
                let blocked: HashSet<PathBuf> = step.iter().map(|op| op.path().to_path_buf()).collect();
                rebase_steps(&mut self.redo, &HashMap::new(), &blocked);
                continue;
            }
            let mut undo_step = Vec::with_capacity(step.len());
            let mut disk_ops = Vec::with_capacity(step.len());
            for op in step {
                match op {
                    StepOp::Edited { path, patch } => {
                        let doc = self.files.get_mut(&path).expect("verified existing doc");
                        let expected = doc.text().to_owned();
                        let inv = patch.inverse(&expected);
                        doc.apply(&patch);
                        let text = doc.text().to_owned();
                        undo_step.push(StepOp::Edited { path: path.clone(), patch: inv });
                        disk_ops.push(DiskOp::Replace { path, expected, text });
                    }
                    StepOp::Created { path, text } => {
                        self.files.insert(path.clone(), Document::new(text.as_str()));
                        undo_step.push(StepOp::Created { path: path.clone(), text: text.clone() });
                        disk_ops.push(DiskOp::Create { path, text });
                    }
                }
            }
            self.undo.push(undo_step);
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
        if again { self.can_redo() } else { self.can_undo() }
    }

    /// Number of steps currently on the undo stack (or redo stack when `again` is true).
    pub fn step_count(&self, again: bool) -> usize {
        if again { self.redo.len() } else { self.undo.len() }
    }

    /// Paths touched by the top undo step (or top redo step when `again` is true).
    pub fn next_step_paths(&self, again: bool) -> Option<Vec<PathBuf>> {
        let stack = if again { &self.redo } else { &self.undo };
        stack.last().map(|step| step.iter().map(|op| op.path().to_path_buf()).collect())
    }

    fn can_apply_undo_step(&self, step: &[StepOp]) -> bool {
        step.iter().all(|op| match op {
            StepOp::Edited { path, patch } => self.files.get(path).is_some_and(|d| patch.fits(d.text())),
            StepOp::Created { path, text } => self.files.get(path).is_some_and(|d| d.text() == text.as_str()),
        })
    }

    fn can_apply_redo_step(&self, step: &[StepOp]) -> bool {
        step.iter().all(|op| match op {
            StepOp::Edited { path, patch } => self.files.get(path).is_some_and(|d| patch.fits(d.text())),
            StepOp::Created { path, .. } => !self.files.contains_key(path),
        })
    }
}

/// Moves history `steps` (oldest first, top applies to the text before `external`) past external
/// saves in `external` and deleted/conflicting files in `initially_blocked`.
///
/// Whenever any op in a step touches an external save or a blocked file, that entire step is
/// dropped and **every** file in that step is added to `blocked` so no older step on those files
/// can apply out of order and no multi-file step is ever half-undone.
fn rebase_steps(
    steps: &mut Vec<Vec<StepOp>>,
    external: &HashMap<PathBuf, Patch>,
    initially_blocked: &HashSet<PathBuf>,
) {
    let mut pending = external.clone();
    let mut blocked = initially_blocked.clone();
    let mut kept = Vec::with_capacity(steps.len());

    for step in steps.iter().rev() {
        let touches_blocked = step.iter().any(|op| blocked.contains(op.path()));
        if touches_blocked {
            for op in step {
                blocked.insert(op.path().to_path_buf());
            }
            continue;
        }
        let mut rebased_ops = Vec::with_capacity(step.len());
        let mut next_pending_updates: Vec<(PathBuf, Patch)> = Vec::new();
        let mut conflict = false;

        for op in step {
            match op {
                StepOp::Edited { path, patch } => {
                    if let Some(other) = pending.get(path) {
                        if let (Some(after), Some(before)) = (patch.after(other), other.after(patch)) {
                            rebased_ops.push(StepOp::Edited { path: path.clone(), patch: after });
                            next_pending_updates.push((path.clone(), before));
                        } else {
                            conflict = true;
                            break;
                        }
                    } else {
                        rebased_ops.push(op.clone());
                    }
                }
                StepOp::Created { path, .. } => {
                    // Any non-empty foreign edit on a created file invalidates deleting it on undo.
                    if pending.get(path).is_some_and(|p| !p.is_empty()) {
                        conflict = true;
                        break;
                    }
                    rebased_ops.push(op.clone());
                }
            }
        }

        if conflict {
            for op in step {
                blocked.insert(op.path().to_path_buf());
            }
        } else {
            for (path, before) in next_pending_updates {
                pending.insert(path, before);
            }
            kept.push(rebased_ops);
        }
    }

    kept.reverse();
    *steps = kept;
}
